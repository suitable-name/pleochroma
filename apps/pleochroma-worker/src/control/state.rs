//! The state behind the control API: what `serve` hands over ([`ControlParts`]), what the API
//! methods share ([`ControlState`]) and the event thread that forwards claims and expiries.
//!
//! The API itself sits in the sibling modules: pairing codes in [`super::pairing`], devices
//! (list, remove, rename) in [`super::devices`], and the commands of a `ServeCore` (jobs,
//! disconnects, live settings) in [`super::actions`].

use super::{
    events::{EventHub, EventReceiver},
    pairing::TokenRecord,
    table::ConnectionTable,
};
use crate::{
    blocks::thread_start::{SystemThreads, ThreadStarter},
    cli::ServeArgs,
    enroll::{ClaimEvent, EnrollRegistry},
    pki,
    serve::Auth,
};
use pleochroma_net::{admin::status::PendingToken, messages::PeerRole};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, Weak,
        atomic::AtomicU64,
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
    },
    time::{Duration, Instant},
};

/// What wakes the event thread.
pub(super) enum Pump {
    /// An enrollment of `role`'s registry was claimed.
    Claim(PeerRole, ClaimEvent),
    /// A code was issued or cancelled: the next expiry may have moved.
    Changed,
    /// The state was dropped.
    Stop,
}

/// The event thread: blocks until a claim or a change arrives or the next code expires, then
/// forwards the claims and reports the codes that ran out. Ends when the state is dropped.
pub(super) fn run_pump(state: &Weak<Inner>, queue: &Receiver<Pump>) {
    loop {
        let wait = match state.upgrade() {
            Some(inner) => inner.until_next_expiry(Instant::now()),
            None => return,
        };
        let first = wait.map_or_else(
            || queue.recv().map_err(|_| RecvTimeoutError::Disconnected),
            |wait| queue.recv_timeout(wait),
        );
        let mut claims = Vec::new();
        match first {
            Ok(Pump::Stop) | Err(RecvTimeoutError::Disconnected) => return,
            Ok(Pump::Claim(side, claim)) => claims.push((side, claim)),
            Ok(Pump::Changed) | Err(RecvTimeoutError::Timeout) => {}
        }
        while let Ok(more) = queue.try_recv() {
            match more {
                Pump::Stop => return,
                Pump::Claim(side, claim) => claims.push((side, claim)),
                Pump::Changed => {}
            }
        }
        let Some(inner) = state.upgrade() else {
            return;
        };
        inner.pump_once(claims, Instant::now());
    }
}

/// What [`ControlState::with_table`] needs to know about the running `serve`.
pub struct ControlParts {
    /// The folder holding the CA and the allowlists (`None` without TLS: nothing can be
    /// issued).
    pub pki_dir: Option<PathBuf>,
    /// The viewer enrollment listener's registry, if that listener runs.
    pub viewer_registry: Option<Arc<EnrollRegistry>>,
    /// The worker enrollment listener's registry, if that listener runs.
    pub worker_registry: Option<Arc<EnrollRegistry>>,
    /// The allowlist files in force (viewers and workers). Empty with
    /// `--trust-any-client-cert` or without TLS.
    pub allowlists: Vec<PathBuf>,
    /// Whether remote administration is on (`--allow-remote-admin`, with TLS): monitor and
    /// admin codes are then issued through the viewer registry.
    pub remote_admin: bool,
}

impl ControlParts {
    /// The parts for a `serve` started with `args`.
    ///
    /// `viewer_auth` is the viewer transport's [`Auth`] (`None` without TLS) and the registries are
    /// those of the two enrollment listeners.
    #[must_use]
    pub fn from_args(
        args: &ServeArgs,
        viewer_auth: Option<&Auth>,
        viewer_registry: Option<Arc<EnrollRegistry>>,
        worker_registry: Option<Arc<EnrollRegistry>>,
    ) -> Self {
        let mut allowlists: Vec<PathBuf> = Vec::new();
        if let Some(path) = viewer_auth.and_then(|auth| auth.allowlist.clone()) {
            allowlists.push(path);
        }
        // Also with `--trust-any-client-cert`: the lists are kept so the switch can be turned
        // off while running, and what they hold is shown.
        if !args.insecure_no_tls() {
            let worker_list = args
                .worker_allowlist()
                .map(Path::to_path_buf)
                .or_else(|| args.ca.as_deref().map(pki::default_worker_allowlist_path));
            if let Some(path) = worker_list
                && !allowlists.contains(&path)
            {
                allowlists.push(path);
            }
        }
        Self {
            pki_dir: args.ca.as_deref().map(pki::role::pki_dir_of),
            viewer_registry,
            worker_registry,
            allowlists,
            remote_admin: args.allow_remote_admin && !args.insecure_no_tls(),
        }
    }
}

/// Where one instance's token counter starts: a random value below 2^48 (so counting up from
/// it never wraps and every id stays an exact JSON number). Two coordinators do not hand out
/// the same id, so a window that switched coordinators cannot cancel a code of the other one.
fn first_token_id() -> u64 {
    use ring::rand::SecureRandom;
    let mut bytes = [0_u8; 8];
    let drawn = ring::rand::SystemRandom::new().fill(&mut bytes).is_ok();
    let seed = if drawn {
        u64::from_le_bytes(bytes)
    } else {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| u64::try_from(since.as_nanos()).unwrap_or(0))
            ^ u64::from(std::process::id()).rotate_left(32)
    };
    (seed & 0x0000_FFFF_FFFF_FFFF).max(1)
}

/// What every API method of [`ControlState`] shares.
pub(super) struct Inner {
    pub(super) parts: ControlParts,
    pub(super) hub: EventHub,
    pub(super) table: ConnectionTable,
    pub(super) tokens: Mutex<Vec<TokenRecord>>,
    pub(super) next_token: AtomicU64,
    /// The queue of the event thread: registries and API calls wake it through this.
    wake: Sender<Pump>,
}

impl Drop for Inner {
    fn drop(&mut self) {
        // The registries keep senders of their own, so the thread would not see the queue
        // close; this ends it at once.
        let _ = self.wake.send(Pump::Stop);
    }
}

impl Inner {
    /// Tells the event thread that a code was issued or cancelled.
    pub(super) fn wake_pump(&self) {
        let _ = self.wake.send(Pump::Changed);
    }

    /// How long until the first pending code expires (`None` without one).
    pub(super) fn until_next_expiry(&self, now: Instant) -> Option<Duration> {
        self.lock_tokens()
            .iter()
            .map(|record| record.expires.saturating_duration_since(now))
            .min()
    }

    pub(super) fn lock_tokens(&self) -> MutexGuard<'_, Vec<TokenRecord>> {
        crate::blocks::lock::lock(&self.tokens)
    }

    /// The registry a code of `side` is made by, open or closed (`None` without a listener,
    /// or for a monitor or admin code while remote administration is off).
    pub(super) const fn registry_slot(&self, side: PeerRole) -> Option<&Arc<EnrollRegistry>> {
        match side {
            PeerRole::Viewer => self.parts.viewer_registry.as_ref(),
            PeerRole::Worker => self.parts.worker_registry.as_ref(),
            // Remote administration roles enroll on the viewer listener, only while on.
            PeerRole::Monitor | PeerRole::Admin => {
                if self.parts.remote_admin {
                    self.parts.viewer_registry.as_ref()
                } else {
                    None
                }
            }
        }
    }

    /// [`Self::registry_slot`] when its pairing is on: a registry that was switched off
    /// issues nothing.
    pub(super) fn registry_for(&self, side: PeerRole) -> Option<&Arc<EnrollRegistry>> {
        self.registry_slot(side)
            .filter(|registry| !registry.is_closed())
    }

    /// The allowlist files to search: the configured ones plus the monitor and admin lists
    /// that exist next to the CA.
    pub(super) fn allowlist_paths(&self) -> Vec<PathBuf> {
        let mut paths = self.parts.allowlists.clone();
        if let Some(dir) = &self.parts.pki_dir {
            for role in [PeerRole::Monitor, PeerRole::Admin] {
                let path = pki::role::allowlist_in(dir, role);
                if path.exists() && !paths.contains(&path) {
                    paths.push(path);
                }
            }
        }
        paths
    }
}

/// The state behind the control API. Clones share it.
#[derive(Clone)]
pub struct ControlState {
    pub(super) inner: Arc<Inner>,
}

impl ControlState {
    /// A state over a hub and a connection table that already exist, with its event thread
    /// started.
    ///
    /// The listeners started before the state (the worker port) can register their connections
    /// in the same table and publish into the same stream. `table` must publish to `hub`.
    ///
    /// # Errors
    ///
    /// A sentence when the event thread cannot be started: without it no claim is forwarded
    /// and no code expires, so `serve` must not run on.
    pub fn with_table(
        parts: ControlParts,
        hub: EventHub,
        table: ConnectionTable,
    ) -> Result<Self, String> {
        Self::with_table_using(parts, hub, table, &SystemThreads)
    }

    /// [`Self::with_table`] with the thread start handed in, so a test can refuse it.
    ///
    /// # Errors
    ///
    /// The same sentence as [`Self::with_table`].
    pub fn with_table_using(
        parts: ControlParts,
        hub: EventHub,
        table: ConnectionTable,
        starter: &impl ThreadStarter,
    ) -> Result<Self, String> {
        let (inner, pump) = Self::build(parts, hub, table);
        let weak = Arc::downgrade(&inner);
        starter
            .start("control-events", move || run_pump(&weak, &pump))
            .map_err(|error| format!("The coordinator's event thread did not start ({error})."))?;
        Ok(Self { inner })
    }

    /// A state without an event thread, for tests that drive the pump by hand. The second
    /// value is the pump's queue: nothing reads it.
    #[cfg(test)]
    pub(super) fn without_thread(parts: ControlParts) -> (Self, Receiver<Pump>) {
        let hub = EventHub::new();
        let table = ConnectionTable::new(hub.clone());
        let (inner, pump) = Self::build(parts, hub, table);
        (Self { inner }, pump)
    }

    /// A state without an event thread and without a queue, for tests that never claim.
    #[cfg(test)]
    pub(super) fn new(parts: ControlParts) -> Self {
        Self::without_thread(parts).0
    }

    /// The shared state and the queue its registries and API calls wake the pump through.
    fn build(
        parts: ControlParts,
        hub: EventHub,
        table: ConnectionTable,
    ) -> (Arc<Inner>, Receiver<Pump>) {
        let (wake, pump) = mpsc::channel();
        for (side, registry) in [
            (PeerRole::Viewer, parts.viewer_registry.as_ref()),
            (PeerRole::Worker, parts.worker_registry.as_ref()),
        ] {
            if let Some(registry) = registry {
                registry.subscribe_with(wake.clone(), move |claim| Pump::Claim(side, claim));
            }
        }
        let inner = Arc::new(Inner {
            parts,
            table,
            hub,
            tokens: Mutex::new(Vec::new()),
            next_token: AtomicU64::new(first_token_id()),
            wake,
        });
        (inner, pump)
    }

    /// The table of live viewer connections (for the accept loop and the status).
    #[must_use]
    pub fn table(&self) -> ConnectionTable {
        self.inner.table.clone()
    }

    /// The folder holding the CA and the allowlists, when there is one (TLS).
    #[must_use]
    pub fn pki_dir(&self) -> Option<PathBuf> {
        self.inner.parts.pki_dir.clone()
    }

    /// Whether remote administration is on for this coordinator.
    #[must_use]
    pub fn remote_admin(&self) -> bool {
        self.inner.parts.remote_admin
    }

    /// The event hub, so other parts of `serve` can publish into the same stream.
    #[must_use]
    pub fn hub(&self) -> EventHub {
        self.inner.hub.clone()
    }

    /// A new receiver of every event from now on.
    #[must_use]
    pub fn events(&self) -> EventReceiver {
        self.inner.hub.subscribe()
    }

    /// The pairing codes that were issued and are neither claimed, cancelled nor expired,
    /// newest last. Never carries a code.
    #[must_use]
    pub fn pending_tokens(&self) -> Vec<PendingToken> {
        let now = Instant::now();
        self.inner
            .lock_tokens()
            .iter()
            .filter(|record| record.expires > now)
            .map(|record| PendingToken {
                id: record.id,
                role: record.role,
                name: record.name.clone(),
                expires: record.expires_unix,
            })
            .collect()
    }
}
