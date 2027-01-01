//! The coordinators this computer manages remotely.
//!
//! `remotes.toml` and the credentials in `remotes/<id>/{ca.pem, client.pem, client.key}`, both in
//! the per-user settings folder (the folder `coordinator.toml` is in).
//!
//! A coordinator is added by redeeming a monitor or administrator pairing code
//! ([`add_from_link`], or [`add_from_code`] for a bare `GW1-` code and a typed address). The
//! claimed certificate bundle is stored with the private key written owner-only, and one entry
//! records the name, the addresses, the access level and the fingerprint of the coordinator's
//! certificate authority. [`remove`] deletes both. Forgetting a coordinator here does not
//! revoke its certificate on the coordinator; that takes "Remove access" there.
//!
//! The file is read as `CoordinatorSettings::load` reads its file: a file that is not there is an
//! empty list, a file that cannot be read stops every write (nothing is overwritten with a list
//! that was only assumed), and a file that is not TOML is set aside as
//! `remotes.toml.broken-<stamp>`. An entry this build does not understand (an unknown role, an id
//! it would not make: a newer version's file, a hand edit) is kept as it is and written back with
//! the others.
//!
//! No function in this module logs, prints or returns a code, a pairing link or a key.

use pleochroma_net::{
    admin::status::AccessRole,
    enroll::{ClaimAnyOutcome, ClaimedBundle, claim_any},
    messages::PeerRole,
    pairing::PairingLink,
    tls,
};
use serde::{Deserialize, Serialize};
use std::{
    io,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    path::{Path, PathBuf},
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};

mod storage;
#[cfg(test)]
mod tests;

use storage::{CredentialPaths, CredentialVersion, Rename, swap_credentials};

/// The file that lists the remote coordinators.
pub const REMOTES_FILE: &str = "remotes.toml";

/// The folder (inside the settings folder) that holds one credentials folder per coordinator.
pub const REMOTES_DIR: &str = "remotes";

/// The port a coordinator serves its viewers on when the typed address names none.
pub const DEFAULT_VIEWER_PORT: u16 = 7878;

/// The longest id, in characters.
const MAX_ID_LEN: usize = 40;

/// Serializes every read and write of `remotes.toml` and the credentials folders.
static FILES: Mutex<()> = Mutex::new(());

/// A stable short name for one saved coordinator; it names its credentials folder.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RemoteId(pub String);

impl std::fmt::Display for RemoteId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// One saved coordinator.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteEntry {
    /// The stable id (also the credentials folder name).
    pub id: RemoteId,
    /// The coordinator's display name.
    pub name: String,
    /// Where it listens for viewers, as `ip:port`, the address that answered last first.
    pub addresses: Vec<String>,
    /// What this computer may do there: [`AccessRole::Monitor`] or [`AccessRole::Admin`].
    pub role: AccessRole,
    /// The fingerprint of the coordinator's certificate authority, 64 lowercase hex characters.
    pub ca_fingerprint: String,
    /// When this computer last had a session with it, in seconds since 1970 (UTC).
    pub last_seen: Option<u64>,
}

/// `remotes.toml` as it is read: one raw table per coordinator.
#[derive(Debug, Default, Deserialize)]
struct RawFile {
    /// One table per coordinator.
    #[serde(default)]
    remote: Vec<toml::Table>,
}

/// What `remotes.toml` holds: the entries this build understands and the tables it does not.
#[derive(Debug, Default)]
struct Loaded {
    /// The usable entries, in file order.
    entries: Vec<RemoteEntry>,
    /// Tables kept as they were read, written back after the entries.
    unknown: Vec<toml::Table>,
}

impl Loaded {
    /// Every id the file uses, understood or not: a new id must not be one of them (its
    /// credentials folder would be shared).
    fn taken_ids(&self) -> Vec<String> {
        self.entries
            .iter()
            .map(|e| e.id.0.clone())
            .chain(
                self.unknown
                    .iter()
                    .filter_map(|t| t.get("id").and_then(toml::Value::as_str).map(str::to_owned)),
            )
            .collect()
    }
}

/// One `[[remote]]` table.
#[derive(Debug, Serialize, Deserialize)]
struct DiskEntry {
    id: String,
    name: String,
    #[serde(default)]
    addresses: Vec<String>,
    role: String,
    ca_fingerprint: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    last_seen: Option<u64>,
}

impl DiskEntry {
    /// The entry as the program uses it, or `None` for an unusable id or role.
    fn into_entry(self) -> Option<RemoteEntry> {
        let role = match self.role.as_str() {
            "monitor" => AccessRole::Monitor,
            "admin" => AccessRole::Admin,
            _ => return None,
        };
        valid_id(&self.id).then_some(RemoteEntry {
            id: RemoteId(self.id),
            name: self.name,
            addresses: self.addresses,
            role,
            ca_fingerprint: self.ca_fingerprint,
            last_seen: self.last_seen,
        })
    }
}

impl From<&RemoteEntry> for DiskEntry {
    fn from(entry: &RemoteEntry) -> Self {
        Self {
            id: entry.id.0.clone(),
            name: entry.name.clone(),
            addresses: entry.addresses.clone(),
            role: match entry.role {
                AccessRole::Admin => "admin",
                // `Local` is never stored; reading it back as a monitor is the safe side.
                AccessRole::Monitor | AccessRole::Local => "monitor",
            }
            .to_owned(),
            ca_fingerprint: entry.ca_fingerprint.clone(),
            last_seen: entry.last_seen,
        }
    }
}

/// True for an id this module would make: lower-case letters, digits and dashes.
#[must_use]
pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_ID_LEN
        && !id.starts_with('-')
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// The per-user settings folder, or `None` before the settings are loaded.
#[must_use]
pub fn base_dir() -> Option<PathBuf> {
    let file = super::settings_file()?;
    Some(
        file.parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map_or_else(|| PathBuf::from("."), Path::to_path_buf),
    )
}

/// Seconds since 1970 now.
#[must_use]
pub fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

/// The folder that holds one coordinator's `ca.pem`, `client.pem` and `client.key`.
#[must_use]
pub fn cert_dir_in(base: &Path, id: &RemoteId) -> PathBuf {
    base.join(REMOTES_DIR).join(&id.0)
}

fn lock() -> std::sync::MutexGuard<'static, ()> {
    crate::blocks::lock::lock(&FILES)
}

/// Every saved coordinator, in the order they were added; empty before the settings load.
#[must_use]
pub fn list() -> Vec<RemoteEntry> {
    base_dir().map_or_default(|dir| list_in(&dir))
}

/// Redeems a monitor or administrator pairing link and saves the coordinator.
///
/// # Errors
///
/// Plain words: the text is not a pairing link, the code is for a phone, a viewer or a
/// render computer, the coordinator cannot be reached or refuses the code, or the credentials
/// cannot be saved.
pub fn add_from_link(link: &str) -> Result<RemoteId, String> {
    add_from_link_with(link, base_dir().as_deref(), redeem)
}

fn add_from_link_with(
    link: &str,
    base: Option<&Path>,
    claim: impl FnOnce(&str, &[SocketAddr]) -> Result<ClaimAnyOutcome, String>,
) -> Result<RemoteId, String> {
    let parsed = PairingLink::parse(link).map_err(|e| e.to_string())?;
    check_link_role(parsed.role)?;
    let base = base.ok_or_else(settings_not_ready)?;
    let ca_fingerprint = tls::fingerprint_to_hex(
        &pleochroma_net::token::decode(parsed.token())
            .map_err(|_| "That is not a valid pairing code.".to_owned())?
            .ca_fingerprint,
    );
    let enroll_addrs: Vec<SocketAddr> = parsed
        .addrs
        .iter()
        .map(|a| SocketAddr::new(a.ip(), parsed.enroll_port))
        .collect();
    let name = display_name(&parsed.name);
    check_pairing_destination(base, &name, &ca_fingerprint)?;
    let outcome = claim(parsed.token(), &enroll_addrs)?;

    // The address that answered goes first.
    let mut addresses: Vec<String> = Vec::with_capacity(parsed.addrs.len());
    for addr in parsed
        .addrs
        .iter()
        .filter(|a| a.ip() == outcome.addr.ip())
        .chain(parsed.addrs.iter().filter(|a| a.ip() != outcome.addr.ip()))
    {
        addresses.push(addr.to_string());
    }
    add_in(base, &name, addresses, &ca_fingerprint, &outcome.bundle).map_err(after_redemption)
}

/// Redeems a bare `GW1-` code against the computer at `address` and saves it.
///
/// `address` is the coordinator's viewer address, `ip` or `ip:port` (port 7878 when left out);
/// its enrollment listener is the next port up. The access level comes from the certificate the
/// coordinator issues.
///
/// # Errors
///
/// As [`add_from_link`], plus an address that is not an IPv4 address.
pub fn add_from_code(code: &str, address: &str) -> Result<RemoteId, String> {
    add_from_code_with(code, address, base_dir().as_deref(), redeem)
}

fn add_from_code_with(
    code: &str,
    address: &str,
    base: Option<&Path>,
    claim: impl FnOnce(&str, &[SocketAddr]) -> Result<ClaimAnyOutcome, String>,
) -> Result<RemoteId, String> {
    let viewer = parse_viewer_address(address)?;
    let enroll_port = viewer
        .port()
        .checked_add(1)
        .ok_or_else(|| "That address uses a port that cannot be paired on.".to_owned())?;
    let decoded = pleochroma_net::token::decode(code.trim())
        .map_err(|_| "That is not a valid pairing code.".to_owned())?;
    let ca_fingerprint = tls::fingerprint_to_hex(&decoded.ca_fingerprint);
    drop(decoded);
    let base = base.ok_or_else(settings_not_ready)?;
    let name = format!("Computer at {}", viewer.ip());
    check_pairing_destination(base, &name, &ca_fingerprint)?;
    let outcome = claim(code.trim(), &[SocketAddr::new(viewer.ip(), enroll_port)])?;
    add_in(
        base,
        &name,
        vec![viewer.to_string()],
        &ca_fingerprint,
        &outcome.bundle,
    )
    .map_err(after_redemption)
}

fn after_redemption(mut error: String) -> String {
    if error.ends_with('.') {
        error.pop();
    }
    crate::enroll_client::token_spent(error)
}

fn redeem(token: &str, addrs: &[SocketAddr]) -> Result<ClaimAnyOutcome, String> {
    claim_any(token, addrs).map_err(|error| error.to_string())
}

fn check_pairing_destination(base: &Path, name: &str, ca_fingerprint: &str) -> Result<(), String> {
    let _guard = lock();
    let check = || {
        let loaded = load_for_pairing(base)?;
        let (existing, id) = pairing_slot(&loaded, name, ca_fingerprint);
        let paths = CredentialPaths::new(base, &id);
        paths.check(existing.is_some())?;
        storage::probe_list_parent(base)?;
        paths.probe_key()
    };
    check().map_err(|error| format!("{}. The code was not used.", error.trim_end_matches('.')))
}

/// Forgets a coordinator on this computer: deletes its credentials folder and its entry. It
/// cannot revoke the certificate on the coordinator. An unknown id is ignored.
///
/// # Errors
///
/// Plain words when the credentials could not be deleted (a key file in use) or the list could
/// not be read or written: the coordinator is then still saved, and the answer says so.
pub fn remove(id: &RemoteId) -> Result<(), String> {
    let base = base_dir().ok_or_else(settings_not_ready)?;
    remove_in(&base, id)
}

/// The saved coordinator with `id`.
#[must_use]
pub fn find_in(base: &Path, id: &RemoteId) -> Option<RemoteEntry> {
    list_in(base).into_iter().find(|e| &e.id == id)
}

/// Changes one saved entry and writes the file. Returns false when the id is unknown, the file
/// cannot be read (nothing is written then) or cannot be written.
pub fn update_in(base: &Path, id: &RemoteId, change: impl FnOnce(&mut RemoteEntry)) -> bool {
    let _guard = lock();
    let Ok(mut loaded) = load_checked(base) else {
        return false;
    };
    let Some(entry) = loaded.entries.iter_mut().find(|e| &e.id == id) else {
        return false;
    };
    change(entry);
    save_unlocked(base, &loaded).is_ok()
}

/// Every entry in `base/remotes.toml` that this build understands. A file that cannot be read
/// lists nothing (and is not written to).
#[must_use]
pub fn list_in(base: &Path) -> Vec<RemoteEntry> {
    let _guard = lock();
    load_checked(base).map_or_else(
        |reason| {
            tracing::warn!("{reason}");
            Vec::new()
        },
        |loaded| loaded.entries,
    )
}

/// Writes `entries` as `base/remotes.toml`, keeping the tables this build does not understand.
///
/// # Errors
///
/// Plain words when the file cannot be read or written.
pub fn save_in(base: &Path, entries: &[RemoteEntry]) -> Result<(), String> {
    let _guard = lock();
    let mut loaded = load_checked(base)?;
    loaded.entries = entries.to_vec();
    save_unlocked(base, &loaded)
}

/// [`remove`] for the settings folder `base`.
///
/// # Errors
///
/// As [`remove`].
pub fn remove_in(base: &Path, id: &RemoteId) -> Result<(), String> {
    remove_with(base, id, &|path: &Path| std::fs::remove_dir_all(path))
}

/// [`remove_in`] with the way a folder is deleted given.
fn remove_with(
    base: &Path,
    id: &RemoteId,
    delete: &dyn Fn(&Path) -> io::Result<()>,
) -> Result<(), String> {
    if !valid_id(&id.0) {
        return Ok(());
    }
    let _guard = lock();
    let mut loaded = load_checked(base)?;
    let dir = cert_dir_in(base, id);
    // The credentials go first and a failure stops here: the coordinator stays listed, so the
    // window never says "forgotten" about a key that is still on the disk.
    match delete(&dir) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => {
            return Err(format!(
                "The access for this coordinator could not be deleted ({e}), so it is still saved. Close anything that uses the folder {} and try again.",
                dir.display()
            ));
        }
    }
    let before = loaded.entries.len();
    loaded.entries.retain(|e| &e.id != id);
    if loaded.entries.len() != before {
        save_unlocked(base, &loaded)?;
    }
    Ok(())
}

/// Stores a claimed bundle and its entry under `base`. A coordinator that is already saved
/// (same authority) keeps its id and gets the new credentials.
///
/// # Errors
///
/// Plain words: the certificate is not a monitor or administrator certificate, or the list, the
/// credentials or the file cannot be read or written. An interrupted restoration leaves
/// the previous credentials in the backup folder.
pub fn add_in(
    base: &Path,
    name: &str,
    addresses: Vec<String>,
    ca_fingerprint: &str,
    bundle: &ClaimedBundle,
) -> Result<RemoteId, String> {
    add_with(
        base,
        name,
        addresses,
        ca_fingerprint,
        bundle,
        &|from, to| std::fs::rename(from, to),
        &save_for_pairing,
    )
}

fn pairing_slot(loaded: &Loaded, name: &str, ca_fingerprint: &str) -> (Option<usize>, RemoteId) {
    let existing = loaded
        .entries
        .iter()
        .position(|entry| entry.ca_fingerprint == ca_fingerprint);
    let id = existing.map_or_else(
        || RemoteId(unique_id(name, &loaded.taken_ids())),
        |index| loaded.entries[index].id.clone(),
    );
    (existing, id)
}

/// [`add_in`] with the way a folder is renamed and the way the list is saved given.
fn add_with(
    base: &Path,
    name: &str,
    addresses: Vec<String>,
    ca_fingerprint: &str,
    bundle: &ClaimedBundle,
    rename: &Rename<'_>,
    save: &dyn Fn(&Path, &Loaded) -> Result<bool, String>,
) -> Result<RemoteId, String> {
    let _guard = lock();
    let mut loaded = load_for_pairing(base)?;
    let (existing, id) = pairing_slot(&loaded, name, ca_fingerprint);
    let paths = CredentialPaths::new(base, &id);
    let restore = paths.check(existing.is_some())?;
    let stage = paths.stage()?;
    let candidate = stage.path().join("candidate");
    let role = stage_bundle(&candidate, bundle)?;
    let candidate_version = CredentialVersion::capture(&candidate)?;

    if restore {
        paths.restore(rename)?;
    }
    let previous = paths
        .target
        .try_exists()
        .map_err(|error| format!("Could not inspect the previous access: {error}"))?
        .then(|| CredentialVersion::capture(&paths.target))
        .transpose()?;
    let had_previous = swap_credentials(&candidate, &paths.target, &paths.backup, rename)
        .map_err(|error| format!("Could not save the coordinator access: {error}"))?;
    let entry = RemoteEntry {
        id: id.clone(),
        name: name.to_owned(),
        addresses,
        role,
        ca_fingerprint: ca_fingerprint.to_owned(),
        last_seen: Some(unix_now()),
    };
    if let Some(index) = existing {
        loaded.entries[index] = entry;
    } else {
        loaded.entries.push(entry);
    }
    match paths.sync_installed().and_then(|()| save(base, &loaded)) {
        Ok(true) => {
            if let Some(previous) = previous {
                paths.retire_backup(&previous);
            }
            Ok(id)
        }
        Ok(false) => {
            let backup = if had_previous {
                " The previous credentials were kept in the backup folder."
            } else {
                ""
            };
            Err(format!(
                "The new access is in place, but the coordinator list could not be synced.{backup}"
            ))
        }
        Err(reason) => Err(
            match paths.undo_save(&candidate_version, had_previous, rename) {
                Ok(()) => reason,
                Err(error) => format!("{}. {error}", reason.trim_end_matches('.')),
            },
        ),
    }
}

/// Writes the bundle into `dir` and returns the access level of its certificate.
fn stage_bundle(dir: &Path, bundle: &ClaimedBundle) -> Result<AccessRole, String> {
    crate::enroll_client::write_bundle(dir, bundle)?;

    let certs = tls::load_certs(&dir.join(crate::pki::CLIENT_CERT_FILE))
        .map_err(|_| "The coordinator sent a certificate this computer cannot read.".to_owned())?;
    let first = certs
        .first()
        .ok_or_else(|| "The coordinator sent no certificate.".to_owned())?;
    let role = crate::pki::role_of_certificate(first)
        .map_err(|_| "The coordinator sent a certificate this computer cannot read.".to_owned())?;
    match role {
        PeerRole::Monitor => Ok(AccessRole::Monitor),
        PeerRole::Admin => Ok(AccessRole::Admin),
        PeerRole::Viewer | PeerRole::Worker => Err(wrong_role_text(role).to_owned()),
    }
}

/// Refuses a link whose code is not for remote management.
fn check_link_role(role: PeerRole) -> Result<(), String> {
    match role {
        PeerRole::Monitor | PeerRole::Admin => Ok(()),
        PeerRole::Viewer | PeerRole::Worker => Err(wrong_role_text(role).to_owned()),
    }
}

/// The plain refusal for a code of the wrong kind.
const fn wrong_role_text(role: PeerRole) -> &'static str {
    if matches!(role, PeerRole::Worker) {
        "This code is for a render computer, not for managing a coordinator. On the \
         coordinator, make a monitor or admin code instead."
    } else {
        "This code is for a phone or viewer, not for managing a coordinator. On the \
         coordinator, make a monitor or admin code instead."
    }
}

fn settings_not_ready() -> String {
    "The settings folder is not ready yet. Try again in a moment.".to_owned()
}

/// The name a pairing link gives its coordinator: the link's own name, or "Coordinator" when the
/// link has none. The "Add a coordinator" card shows the same name that gets saved.
#[must_use]
pub fn display_name(link_name: &str) -> String {
    if link_name.trim().is_empty() {
        "Coordinator".to_owned()
    } else {
        link_name.to_owned()
    }
}

/// `ip` or `ip:port` as a viewer address.
///
/// # Errors
///
/// Plain words when the text is no IPv4 address, is the unspecified address, or has port 0.
pub fn parse_viewer_address(text: &str) -> Result<SocketAddr, String> {
    let text = text.trim();
    let bad =
        || "Type the coordinator's address like 192.168.1.20 or 192.168.1.20:7878.".to_owned();
    if let Ok(addr) = text.parse::<SocketAddr>() {
        return match addr.ip() {
            IpAddr::V4(ip) if !ip.is_unspecified() && addr.port() != 0 => {
                Ok(SocketAddr::new(IpAddr::V4(ip), addr.port()))
            }
            _ => Err(bad()),
        };
    }
    match text.parse::<Ipv4Addr>() {
        Ok(ip) if !ip.is_unspecified() => Ok(SocketAddr::new(IpAddr::V4(ip), DEFAULT_VIEWER_PORT)),
        _ => Err(bad()),
    }
}

/// A short id from `name` that no id in `taken` uses yet.
fn unique_id(name: &str, taken: &[String]) -> String {
    let base = slug(name);
    let is_taken = |candidate: &str| taken.iter().any(|id| id == candidate);
    if !is_taken(&base) {
        return base;
    }
    (2_u32..=u32::MAX)
        .map(|n| format!("{base}-{n}"))
        .find(|candidate| !is_taken(candidate))
        .unwrap_or_else(|| base.clone())
}

/// Lower-case letters and digits of `name`, joined by single dashes.
fn slug(name: &str) -> String {
    let mut out = String::new();
    let mut pending_dash = false;
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            if pending_dash && !out.is_empty() {
                out.push('-');
            }
            pending_dash = false;
            out.push(c.to_ascii_lowercase());
        } else {
            pending_dash = true;
        }
    }
    out.truncate(MAX_ID_LEN - 6);
    while out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() {
        "coordinator".to_owned()
    } else {
        out
    }
}

/// Reads the list for pairing without moving a damaged file aside. A refusal must leave
/// the settings and credentials as they were.
fn load_for_pairing(base: &Path) -> Result<Loaded, String> {
    if !storage::list_present(base)? {
        return Ok(Loaded::default());
    }
    let text = std::fs::read_to_string(base.join(REMOTES_FILE))
        .map_err(|error| format!("The coordinator list could not be read: {error}."))?;
    parse(&text)
        .map_err(|_| "The coordinator list is damaged. Repair it before pairing.".to_owned())
}

/// Reads `base/remotes.toml`: not there is an empty list; a file that cannot be read is an error
/// (every write stops on it); a file that is not TOML is set aside as
/// `remotes.toml.broken-<stamp>` and the list starts empty.
fn load_checked(base: &Path) -> Result<Loaded, String> {
    let path = base.join(REMOTES_FILE);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Loaded::default()),
        Err(e) => {
            return Err(format!(
                "The list of coordinators could not be read ({e}), so nothing was changed. Close anything that uses {} and try again.",
                path.display()
            ));
        }
    };
    if let Ok(loaded) = parse(&text) {
        Ok(loaded)
    } else {
        let kept = broken_path(&path);
        std::fs::rename(&path, &kept).map_err(|e| {
            format!(
                "The list of coordinators is damaged and could not be set aside ({e}), so nothing was changed."
            )
        })?;
        tracing::warn!(
            "the list of coordinators was damaged and is kept as {}",
            kept.display()
        );
        Ok(Loaded::default())
    }
}

/// The new name of an unreadable list: `remotes.toml.broken-<YYYYMMDD-HHMMSS>` (UTC), with `-2`,
/// `-3` ... added when that name is taken, so an earlier kept copy is never overwritten.
fn broken_path(path: &Path) -> PathBuf {
    let stamp = super::utc_stamp();
    let file = path.file_name().map_or_else(
        || REMOTES_FILE.to_owned(),
        |n| n.to_string_lossy().into_owned(),
    );
    let mut candidate = path.with_file_name(format!("{file}.broken-{stamp}"));
    let mut n = 2_u32;
    while candidate.exists() {
        candidate = path.with_file_name(format!("{file}.broken-{stamp}-{n}"));
        n += 1;
    }
    candidate
}

/// Splits the text of `remotes.toml` into the entries this build understands and the tables it
/// does not.
fn parse(text: &str) -> Result<Loaded, toml::de::Error> {
    let file: RawFile = toml::from_str(text)?;
    let mut loaded = Loaded::default();
    for table in file.remote {
        match toml::Value::Table(table.clone())
            .try_into::<DiskEntry>()
            .ok()
            .and_then(DiskEntry::into_entry)
        {
            Some(entry) => loaded.entries.push(entry),
            None => loaded.unknown.push(table),
        }
    }
    Ok(loaded)
}

fn list_text(loaded: &Loaded) -> Result<String, toml::ser::Error> {
    let mut remote = Vec::with_capacity(loaded.entries.len() + loaded.unknown.len());
    for entry in &loaded.entries {
        remote.push(toml::Value::try_from(DiskEntry::from(entry))?);
    }
    remote.extend(loaded.unknown.iter().cloned().map(toml::Value::Table));
    let mut file = toml::Table::new();
    file.insert("remote".to_owned(), toml::Value::Array(remote));
    toml::to_string_pretty(&file)
}

/// Writes the entries, then the tables kept as they were read, to a temporary file and renames it
/// over `base/remotes.toml`.
fn save_unlocked(base: &Path, loaded: &Loaded) -> Result<(), String> {
    let text = list_text(loaded)
        .map_err(|error| format!("Could not write the list of coordinators: {error}"))?;
    std::fs::create_dir_all(base)
        .map_err(|e| format!("Could not create the settings folder: {e}"))?;
    // Synced before the rename, so a crash cannot leave a zero-length list.
    crate::blocks::atomic_write::write_atomic(&base.join(REMOTES_FILE), text.as_bytes())
        .map_err(|error| format!("Could not write the list of coordinators: {error}"))
}

fn save_for_pairing(base: &Path, loaded: &Loaded) -> Result<bool, String> {
    let text = list_text(loaded)
        .map_err(|error| format!("Could not write the list of coordinators: {error}"))?;
    storage::publish_list(base, &text)
}
