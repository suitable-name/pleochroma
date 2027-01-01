//! The pending-entry registry: mint, hash, constant-time compare, TTL sweep and cap. The
//! security rationale is in the `crate::enroll` module doc.

use crate::{
    blocks::clock::{Clock, SystemClock},
    pki,
};
use pleochroma_net::{messages::PeerRole, tls::Fingerprint, token};
use std::{
    fmt,
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};
use subtle::ConstantTimeEq;
use zeroize::Zeroizing;

use super::{MAX_PENDING, TOKEN_TTL_SECS};

/// Why issuing a pending enrollment failed (see [`EnrollRegistry::issue_for_role`]).
///
/// The `Issue` arm of [`super::connection::handle_enroll_connection`] sends the
/// [`Display`](fmt::Display) text to the peer as the `reason` of
/// [`pleochroma_net::enroll::EnrollResponse::IssueRefused`]. Other callers match on the variant.
#[derive(Debug)]
pub enum EnrollIssueError {
    /// Minting the client-certificate bundle failed -- see
    /// [`pki::issue_client_in_memory`] and [`pki::PkiError`].
    Pki(Box<pki::PkiError>),
    /// The system CSPRNG ([`random_bytes`]) failed to produce randomness -- extremely
    /// rare.
    Csprng,
    /// [`MAX_PENDING`] enrollments are already pending.
    TooManyPending,
    /// Enrollment for this role is not available here: a monitor or admin certificate needs
    /// remote administration to be switched on (see [`EnrollRegistry::register_allowlist`]).
    UnsupportedRole(PeerRole),
    /// Pairing is switched off ([`EnrollRegistry::close`]): nothing is issued or claimed.
    Closed,
}

impl fmt::Display for EnrollIssueError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Pki(e) => write!(f, "{e}"),
            Self::Closed => write!(
                f,
                "pairing is switched off on this coordinator -- switch Allow pairing on first"
            ),
            Self::UnsupportedRole(role @ (PeerRole::Monitor | PeerRole::Admin)) => write!(
                f,
                "enrollment for {} certificates needs remote administration to be switched on \
                 (not supported here)",
                pki::role::role_name(*role)
            ),
            Self::UnsupportedRole(role) => write!(
                f,
                "this listener does not enroll {} certificates (no allowlist is registered for them)",
                pki::role::role_name(*role)
            ),
            Self::Csprng => write!(f, "system CSPRNG failed to produce randomness"),
            Self::TooManyPending => write!(
                f,
                "{MAX_PENDING} enrollments are already pending -- claim or wait for one to expire before issuing \
                 another"
            ),
        }
    }
}

impl std::error::Error for EnrollIssueError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Pki(e) => Some(e.as_ref()),
            Self::Csprng | Self::TooManyPending | Self::UnsupportedRole(_) | Self::Closed => None,
        }
    }
}

impl From<pki::PkiError> for EnrollIssueError {
    fn from(e: pki::PkiError) -> Self {
        Self::Pki(Box::new(e))
    }
}

// Wire protocol: `pleochroma_net::enroll`, shared with `apps/pleochroma-cut`.

/// A freshly minted client-certificate bundle held in memory for one pending enrollment.
/// `client_key_pem` is wrapped in [`Zeroizing`] so the key bytes are wiped on drop.
pub(super) struct EnrollBundle {
    pub(super) ca_pem: String,
    pub(super) client_cert_pem: String,
    pub(super) client_key_pem: Zeroizing<String>,
    pub(super) client_fingerprint: Fingerprint,
    /// When the client certificate ends, in seconds since the Unix epoch.
    pub(super) client_not_after: i64,
}

impl From<pki::InMemoryClientBundle> for EnrollBundle {
    fn from(b: pki::InMemoryClientBundle) -> Self {
        Self {
            ca_pem: b.ca_pem,
            client_cert_pem: b.client_cert_pem,
            client_key_pem: b.client_key_pem,
            client_fingerprint: b.client_fingerprint,
            client_not_after: b.not_after.unix_timestamp(),
        }
    }
}

/// Names one pending enrollment, so it can be cancelled with [`EnrollRegistry::remove`]
/// and matched to the [`ClaimEvent`] it later produces.
///
/// A plain counter value, unrelated to the secret: it is safe to show, log and keep.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TokenId(pub u64);

/// What [`EnrollRegistry::issue_for_role`] returns: the encoded token, and the id that
/// cancels it. `Debug` hides the token.
pub struct IssuedEnrollment {
    /// Cancels this enrollment with [`EnrollRegistry::remove`].
    pub id: TokenId,
    /// The encoded `GW1-...` token. A bearer secret: never log or print it.
    pub token: String,
    /// The role the claimed certificate gets.
    pub role: PeerRole,
    /// The token's lifetime in seconds, counted from the moment it was issued.
    pub expires_in_secs: u64,
}

impl fmt::Debug for IssuedEnrollment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("IssuedEnrollment")
            .field("id", &self.id)
            .field("token", &format_args!("<redacted>"))
            .field("role", &self.role)
            .field("expires_in_secs", &self.expires_in_secs)
            .finish_non_exhaustive()
    }
}

/// One successful claim, sent to every [`EnrollRegistry::subscribe`] receiver so a screen
/// can say "Paired from <address>". Carries no secret: the fingerprint is public.
#[derive(Debug, Clone)]
pub struct ClaimEvent {
    /// The token that was claimed.
    pub id: TokenId,
    /// The role of the certificate that was handed out.
    pub role: PeerRole,
    /// The certificate's allowlist label (its Common Name).
    pub name: String,
    /// SHA-256 fingerprint of the issued client certificate (what the allowlist holds).
    pub fingerprint: Fingerprint,
    /// The address the claim came from. `0.0.0.0:0` if the socket could not report one.
    pub peer: SocketAddr,
}

/// A claim subscriber: passes the event on and says whether its channel is still alive.
type Subscriber = Box<dyn Fn(&ClaimEvent) -> bool + Send>;

pub(super) struct PendingEnrollment {
    id: TokenId,
    role: PeerRole,
    /// `SHA-256(secret)`, never the secret itself.
    secret_hash: Zeroizing<[u8; 32]>,
    expires_at: Instant,
    name: String,
    bundle: EnrollBundle,
}

/// The result of a successful [`EnrollRegistry::claim`]: everything
/// [`handle_enroll_connection`] needs to both reply to the claiming client and append to
/// the claimed role's allowlist.
pub(super) struct ClaimedEnrollment {
    pub(super) id: TokenId,
    pub(super) role: PeerRole,
    pub(super) name: String,
    pub(super) bundle: EnrollBundle,
    /// Kept so [`EnrollRegistry::restore`] can put the entry back unchanged.
    secret_hash: Zeroizing<[u8; 32]>,
    expires_at: Instant,
}

/// All unclaimed, unexpired enrollments of one enrollment listener of this `serve`.
///
/// One registry per listener, so a token only ever claims where it was issued. It lives as
/// long as one `serve` process: a restart drops every pending token, by design.
///
/// Each pending token has its own role, chosen when it is issued
/// ([`Self::issue_for_role`]); the registry's own role is the one that needs no registered
/// allowlist. A claim sends a [`ClaimEvent`] to every [`Self::subscribe`] receiver.
/// There is no `Debug`: the table holds hashes and key material.
pub struct EnrollRegistry {
    pub(super) pending: Mutex<Vec<PendingEnrollment>>,
    role: PeerRole,
    /// The secret an `Issue` request must present (`<pki_dir>/issue.secret`). `None`
    /// refuses every `Issue`: a registry nobody configured a secret for issues nothing.
    operator_secret: Option<Zeroizing<[u8; token::SECRET_LEN]>>,
    next_id: AtomicU64,
    subscribers: Mutex<Vec<Subscriber>>,
    /// Allowlists for roles other than [`Self::role`], see [`Self::register_allowlist`].
    allowlists: Mutex<Vec<(PeerRole, PathBuf)>>,
    /// Raised by [`Self::close`] (pairing switched off): nothing is issued or claimed until
    /// [`Self::reopen`].
    closed: AtomicBool,
    /// The time source of expiry: the system clock, or a hand-driven one in tests.
    clock: Arc<dyn Clock + Send + Sync>,
    /// How many secret hashes [`Self::claim`] has compared so far (tests count them to show
    /// that one claim compares every pending entry, whatever matches).
    #[cfg(test)]
    comparisons: AtomicU64,
    /// Run between the minting of a certificate and the lock that registers it, so a test can
    /// let another issue take the last slot in that gap.
    #[cfg(test)]
    after_mint: Option<AfterMint>,
}

/// The hook [`EnrollRegistry::with_after_mint`] installs.
#[cfg(test)]
type AfterMint = Arc<dyn Fn(&EnrollRegistry) + Send + Sync>;

impl Default for EnrollRegistry {
    fn default() -> Self {
        Self::for_role(PeerRole::Viewer)
    }
}

impl EnrollRegistry {
    /// A VIEWER enrollment registry.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// An enrollment registry minting certificates of `role`.
    #[must_use]
    pub fn for_role(role: PeerRole) -> Self {
        Self {
            pending: Mutex::new(Vec::new()),
            role,
            operator_secret: None,
            next_id: AtomicU64::new(1),
            subscribers: Mutex::new(Vec::new()),
            allowlists: Mutex::new(Vec::new()),
            closed: AtomicBool::new(false),
            clock: Arc::new(SystemClock),
            #[cfg(test)]
            comparisons: AtomicU64::new(0),
            #[cfg(test)]
            after_mint: None,
        }
    }

    /// The number of secret hashes compared by [`Self::claim`] so far.
    #[cfg(test)]
    pub(super) fn comparisons(&self) -> u64 {
        self.comparisons.load(Ordering::Relaxed)
    }

    /// This registry, running `hook` after each certificate is minted and before it is
    /// registered.
    #[cfg(test)]
    #[must_use]
    pub(super) fn with_after_mint(mut self, hook: AfterMint) -> Self {
        self.after_mint = Some(hook);
        self
    }

    /// This registry, measuring expiry with `clock` (tests drive a clock by hand).
    #[must_use]
    pub fn with_clock(mut self, clock: Arc<dyn Clock + Send + Sync>) -> Self {
        self.clock = clock;
        self
    }

    /// Switches pairing off for this registry: every pending enrollment is cancelled (its key
    /// material wiped), and until [`Self::reopen`] nothing is issued and no claim succeeds,
    /// not even one that is being handled right now. Returns how many pending enrollments
    /// were cancelled.
    pub fn close(&self) -> usize {
        // Raised first, so a claim that starts now already fails; the clear below then removes
        // what a claim that was ahead of the flag could still have matched.
        self.closed.store(true, Ordering::SeqCst);
        let mut pending = self.lock_pending();
        let cancelled = pending.len();
        pending.clear();
        cancelled
    }

    /// Switches pairing on again after [`Self::close`].
    pub fn reopen(&self) {
        self.closed.store(false, Ordering::SeqCst);
    }

    /// Whether [`Self::close`] switched this registry off.
    #[must_use]
    pub fn is_closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst)
    }

    /// A receiver that gets one [`ClaimEvent`] for every enrollment claimed from now on.
    ///
    /// Each call makes a new, independent channel; dropping the receiver unsubscribes it.
    /// Events are sent after the claimed fingerprint was appended to the allowlist and the
    /// reply carrying the certificate was written to the claiming device; a claim whose reply
    /// could not be written sends none.
    #[must_use]
    pub fn subscribe(&self) -> mpsc::Receiver<ClaimEvent> {
        let (tx, rx) = mpsc::channel();
        self.subscribe_with(tx, |event| event);
        rx
    }

    /// Like [`Self::subscribe`], but every claim goes into the caller's channel `tx` as
    /// `wrap(event)`, so one receiver can wait on several registries and other messages. The
    /// subscription ends when the receiver of `tx` is dropped.
    pub fn subscribe_with<T: Send + 'static>(
        &self,
        tx: mpsc::Sender<T>,
        wrap: impl Fn(ClaimEvent) -> T + Send + 'static,
    ) {
        self.lock_subscribers()
            .push(Box::new(move |event| tx.send(wrap(event.clone())).is_ok()));
    }

    /// Cancels the pending enrollment `id`, wiping its key material. `true` if it was still
    /// pending; `false` if it was already claimed, expired or removed.
    pub fn remove(&self, id: TokenId) -> bool {
        let mut pending = self.lock_pending();
        let before = pending.len();
        pending.retain(|p| p.id != id);
        pending.len() != before
    }

    /// Tells a claim of `role` to append its fingerprint to `path`, for roles other than the
    /// registry's own (whose path the connection handler is given directly).
    ///
    /// A claim of such a role with no registered path is refused rather than handed an unlisted
    /// certificate.
    pub fn register_allowlist(&self, role: PeerRole, path: PathBuf) {
        let mut lists = crate::blocks::lock::lock(&self.allowlists);
        lists.retain(|(r, _)| *r != role);
        lists.push((role, path));
    }

    /// The path registered for `role` by [`Self::register_allowlist`].
    pub(super) fn allowlist_for(&self, role: PeerRole) -> Option<PathBuf> {
        let lists = crate::blocks::lock::lock(&self.allowlists);
        lists
            .iter()
            .find(|(r, _)| *r == role)
            .map(|(_, p)| p.clone())
    }

    /// Sends `event` to every live subscriber and forgets the ones that went away.
    pub(super) fn notify_claimed(&self, event: &ClaimEvent) {
        self.lock_subscribers().retain(|send| send(event));
    }

    fn lock_subscribers(&self) -> MutexGuard<'_, Vec<Subscriber>> {
        crate::blocks::lock::lock(&self.subscribers)
    }

    /// This registry, authorising `Issue` requests that present `secret`.
    #[must_use]
    pub fn with_operator_secret(mut self, secret: Zeroizing<[u8; token::SECRET_LEN]>) -> Self {
        self.operator_secret = Some(secret);
        self
    }

    /// Whether `presented` is the operator secret, compared in constant time. `false`
    /// when no operator secret is configured.
    #[must_use]
    pub fn operator_secret_matches(&self, presented: &[u8; token::SECRET_LEN]) -> bool {
        self.operator_secret
            .as_ref()
            .is_some_and(|secret| bool::from(secret.ct_eq(presented)))
    }

    /// The pending table, tolerating a poisoned lock: a panic in one enrollment
    /// connection must not disable enrollment for every other.
    fn lock_pending(&self) -> MutexGuard<'_, Vec<PendingEnrollment>> {
        crate::blocks::lock::lock(&self.pending)
    }

    /// The certificate role this registry mints.
    #[must_use]
    pub const fn role(&self) -> PeerRole {
        self.role
    }

    /// Mints a client-certificate bundle of this registry's role for `name`, with a TTL of the
    /// caller's choosing: [`Self::issue_for_role`] with the registry's own role, so tests can
    /// use a short TTL. Every real caller uses [`TOKEN_TTL_SECS`] through
    /// [`Self::issue_for_role`].
    #[cfg(test)]
    pub(super) fn issue_with_ttl(
        &self,
        pki_dir: &Path,
        name: &str,
        ttl: Duration,
    ) -> Result<(String, u64), EnrollIssueError> {
        let IssuedEnrollment {
            token,
            expires_in_secs,
            ..
        } = self.issue_role_with_ttl(pki_dir, name, self.role, ttl)?;
        Ok((token, expires_in_secs))
    }

    /// Mints a client-certificate bundle of `role` for `name` and registers it as pending under
    /// a fresh 256-bit CSPRNG secret; the role belongs to this one token.
    ///
    /// `name` is the bare label (a worker certificate's Common Name gets the `worker:` prefix).
    /// It goes through one name rule first ([`clean_enrollment_name`]: `\r`, `\n` and `#`
    /// become `_`, other control characters are dropped, the text is trimmed and cut to
    /// [`pleochroma_net::pairing::MAX_NAME_BYTES`] bytes), so the certificate's Common Name and
    /// the allowlist line appended on claim carry the same safe string.
    ///
    /// # Errors
    ///
    /// See [`EnrollIssueError`]'s variants: pairing switched off, too many enrollments already
    /// pending, certificate minting failed, or the CSPRNG failed (extremely rare). Also
    /// [`EnrollIssueError::UnsupportedRole`] for a role other than the registry's own while no
    /// allowlist is registered for it with [`Self::register_allowlist`]: a claim of such a
    /// token could not be listed, so none is issued. The pending cap is checked before the
    /// certificate is minted, so a full table costs no key generation.
    pub fn issue_for_role(
        &self,
        pki_dir: &Path,
        name: &str,
        role: PeerRole,
    ) -> Result<IssuedEnrollment, EnrollIssueError> {
        self.issue_role_with_ttl(pki_dir, name, role, Duration::from_secs(TOKEN_TTL_SECS))
    }

    /// The implementation behind [`Self::issue_for_role`] and [`Self::issue_with_ttl`].
    pub(super) fn issue_role_with_ttl(
        &self,
        pki_dir: &Path,
        name: &str,
        role: PeerRole,
        ttl: Duration,
    ) -> Result<IssuedEnrollment, EnrollIssueError> {
        if self.is_closed() {
            return Err(EnrollIssueError::Closed);
        }
        // Fail closed: a certificate of another role than the registry's own is minted only where
        // its claim can be listed, which is exactly when an allowlist was registered for it.
        if role != self.role && self.allowlist_for(role).is_none() {
            return Err(EnrollIssueError::UnsupportedRole(role));
        }
        // A full table is refused before the (costly) key generation; the check is made again
        // under the lock below, where another issue may have filled the last slot meanwhile.
        {
            let now = self.clock.now();
            let mut pending = self.lock_pending();
            pending.retain(|p| p.expires_at > now);
            if pending.len() >= MAX_PENDING {
                return Err(EnrollIssueError::TooManyPending);
            }
        }
        let label = clean_enrollment_name(name);
        let bundle = pki::issue_client_in_memory(pki_dir, &label, role)?;
        // The allowlist label is the Common Name (`worker:<name>` for a worker).
        let name = bundle.common_name.clone();

        let mut secret = [0u8; token::SECRET_LEN];
        random_bytes(&mut secret)?;
        let secret_hash = sha256(&secret);
        let encoded = token::encode(&secret, &bundle.ca_fingerprint);
        secret.zeroize_local();

        #[cfg(test)]
        if let Some(hook) = &self.after_mint {
            hook(self);
        }
        let mut pending = self.lock_pending();
        // Checked again under the lock: a `close` that ran while the certificate was minted
        // has cleared the table, and nothing may be added behind it.
        if self.is_closed() {
            return Err(EnrollIssueError::Closed);
        }
        // Expired entries do not count against the cap.
        let now = self.clock.now();
        pending.retain(|p| p.expires_at > now);
        if pending.len() >= MAX_PENDING {
            return Err(EnrollIssueError::TooManyPending);
        }
        let id = TokenId(self.next_id.fetch_add(1, Ordering::Relaxed));
        pending.push(PendingEnrollment {
            id,
            role,
            secret_hash: Zeroizing::new(secret_hash),
            expires_at: now + ttl,
            name,
            bundle: EnrollBundle::from(bundle),
        });
        drop(pending);

        Ok(IssuedEnrollment {
            id,
            token: encoded,
            role,
            expires_in_secs: ttl.as_secs(),
        })
    }

    /// Attempts to claim the pending enrollment whose secret hashes to `secret`'s hash.
    ///
    /// First sweeps and drops every entry already past `expires_at`. Then checks the
    /// candidate's SHA-256 against every *remaining* entry using
    /// [`subtle::ConstantTimeEq::ct_eq`], never short-circuiting on the first match, so
    /// total comparison work doesn't leak which entry (if any) matched via timing. On a
    /// match, that entry is removed before being returned -- single use.
    ///
    /// Returns `None` for "expired", "wrong secret", and "no such token" alike -- the
    /// caller collapses all of these to the same [`EnrollResponse::ClaimFailed`].
    pub(super) fn claim(&self, secret: &[u8; token::SECRET_LEN]) -> Option<ClaimedEnrollment> {
        let candidate_hash = sha256(secret);
        let now = self.clock.now();

        let mut pending = self.lock_pending();
        // Under the lock, so a `close` (which raises the flag, then clears the table under this
        // lock) either finds the entry or makes this claim fail.
        if self.is_closed() {
            return None;
        }
        pending.retain(|p| p.expires_at > now); // expired entries dropped (and zeroized) here

        let mut matched_index = None;
        for (i, p) in pending.iter().enumerate() {
            #[cfg(test)]
            self.comparisons.fetch_add(1, Ordering::Relaxed);
            let is_match: bool = candidate_hash.ct_eq(&*p.secret_hash).into();
            if is_match {
                matched_index = Some(i);
                // No `break`: every remaining entry is still compared (timing safety).
            }
        }

        let entry = pending.remove(matched_index?);
        drop(pending);
        Some(ClaimedEnrollment {
            id: entry.id,
            role: entry.role,
            name: entry.name,
            bundle: entry.bundle,
            secret_hash: entry.secret_hash,
            expires_at: entry.expires_at,
        })
    }

    /// Puts a claimed enrollment back as pending, with its original expiry, so the device can
    /// claim again. Used when the reply to a claim could not be written: the code is not spent
    /// until a device has received its certificate.
    ///
    /// Returns `false` (and drops the entry, wiping its key) when pairing was switched off in
    /// the meantime or the code has expired.
    pub(super) fn restore(&self, claimed: ClaimedEnrollment) -> bool {
        let mut pending = self.lock_pending();
        if self.is_closed() || claimed.expires_at <= self.clock.now() {
            return false;
        }
        pending.push(PendingEnrollment {
            id: claimed.id,
            role: claimed.role,
            secret_hash: claimed.secret_hash,
            expires_at: claimed.expires_at,
            name: claimed.name,
            bundle: claimed.bundle,
        });
        true
    }
}

/// The one rule an enrollment name follows before it becomes a certificate's Common Name and an
/// allowlist label: [`pleochroma_net::tls::sanitize_allowlist_label`], the single definition
/// (line breaks, `#` and path separators become `_`, other control characters are dropped, the
/// text is trimmed and cut to [`pleochroma_net::pairing::MAX_NAME_BYTES`] bytes on a character
/// boundary). An empty result is refused by the certificate code (`EmptyClientName`), not here.
pub fn clean_enrollment_name(name: &str) -> String {
    pleochroma_net::tls::sanitize_allowlist_label(name)
}

/// Fills `dest` with cryptographically secure random bytes via [`ring::rand::SystemRandom`].
///
/// # Errors
///
/// [`EnrollIssueError::Csprng`] in the (extremely rare, effectively "the OS RNG is
/// unavailable") case `ring` itself reports failure.
pub(super) fn random_bytes(dest: &mut [u8]) -> Result<(), EnrollIssueError> {
    use ring::rand::SecureRandom;
    ring::rand::SystemRandom::new()
        .fill(dest)
        .map_err(|_| EnrollIssueError::Csprng)
}

fn sha256(data: &[u8]) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    Sha256::digest(data).into()
}

/// Small local extension so a stack-allocated `[u8; N]` secret can be explicitly
/// zeroized in place without promoting it to a heap-allocated `Zeroizing<Vec<u8>>` just
/// for that one call.
pub(super) trait ZeroizeLocal {
    fn zeroize_local(&mut self);
}

impl<const N: usize> ZeroizeLocal for [u8; N] {
    fn zeroize_local(&mut self) {
        use zeroize::Zeroize;
        self.zeroize();
    }
}
