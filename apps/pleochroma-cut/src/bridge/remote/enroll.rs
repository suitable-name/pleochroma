//! Redeeming a worker's one-time enrollment token directly from the viewer, instead of
//! requiring the user to install `pleochroma-worker` and run `cert claim` in a terminal.
//!
//! The actual claim -- the pinned-CA TLS handshake and wire exchange -- is
//! [`pleochroma_net::enroll::claim`], shared with `apps/pleochroma-worker`'s own `cert
//! claim`. This module is everything specific to being the viewer side of that: where a
//! freshly claimed bundle gets written on disk, and how a [`ClaimError`] reads as a
//! message a person looking at a dialog can act on.
//!
//! # Where the bundle goes, and why the user never chooses
//!
//! Each attempt owns a private, versioned directory with a random name. It lives until
//! its settings commit succeeds or the attempt is dropped. Existing bundles are never reused.
//!
//! # The folder comes first, the code last
//!
//! A token works once. [`claim_into_folder`] therefore makes the folder and proves that it can
//! hold a protected private key before the code is sent, so a full or read-only disk does not
//! use the code up.
//!
//! # Why claiming runs on a background thread
//!
//! [`claim_and_write_bundle`] performs a real TCP connect and TLS handshake against a host
//! the operator typed in, which may be slow or unreachable. It is a blocking call, like
//! `bridge::remote::remote_render::test_connection`, and must stay off the Slint UI thread.
//! A claim is one request and one response, so it needs no cancellation or progress.

use crate::{
    gui::{thread_start::start_view_worker, window_thread},
    settings::{RemoteEndpoint, SettingsPersister, persist::SettingsWriteError},
};
use folders::{
    BUNDLES_DIR_NAME, BundleFolders, Files, Ownership, create_attempt, managed_name, regular,
};
use pleochroma_net::enroll::{ClaimError, ClaimedBundle};
use same_file::Handle;
use std::{
    fs::{File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::Arc,
};

pub mod folders;

/// The directory belongs to the attempt until the settings writer accepts it.
pub struct StagedBundle {
    dir: PathBuf,
    ownership: Option<Ownership>,
    written: Files,
}

impl std::fmt::Debug for StagedBundle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StagedBundle")
            .field("dir", &self.dir)
            .finish_non_exhaustive()
    }
}

impl Drop for StagedBundle {
    fn drop(&mut self) {
        let Some(ownership) = self.ownership.take() else {
            return;
        };
        let written = std::mem::take(&mut self.written);
        if window_thread::is_current() {
            if let Err(error) =
                start_view_worker("remote-cert-cleanup", move || abandon(ownership, &written))
            {
                tracing::warn!(%error, "The certificate cleanup worker could not start. The attempt was kept for later cleanup.");
            }
        } else {
            abandon(ownership, &written);
        }
    }
}

fn abandon(ownership: Ownership, written: &Files) {
    window_thread::note_blocking("certificate bundle cleanup");
    if let Err(error) = ownership.abandon(written) {
        tracing::warn!(%error, "The staged certificate folder was kept because safe cleanup could not be confirmed.");
    }
}

impl StagedBundle {
    fn create(settings_dir: &Path) -> Result<Self, String> {
        window_thread::note_blocking("certificate bundle staging");
        let (dir, ownership) = create_attempt(settings_dir).map_err(|error| {
            format!(
                "Could not create and lock a private certificate folder in {}: {error}. Use a settings folder on a drive that supports file locks",
                settings_dir.display()
            )
        })?;
        let staged = Self {
            dir,
            ownership: Some(ownership),
            written: Files::new(),
        };
        if staged.path().to_str().is_none() {
            return Err(
                "The certificate folder cannot be stored in the settings, because its path is not \
                 valid Unicode."
                    .into(),
            );
        }
        Ok(staged)
    }

    /// Makes the folder of an attempt and proves that it can hold a protected private key.
    ///
    /// Blocking: call it from a worker.
    ///
    /// # Errors
    ///
    /// The folder cannot be made or protected, or its key file cannot be written and restricted.
    /// Cleanup preserves any folder whose ownership or contents cannot be confirmed.
    pub fn prepare(settings_dir: &Path) -> Result<Self, String> {
        Self::prepare_with(settings_dir, |key| {
            pleochroma_net::tls::write_private_key_pem(key, "")
        })
    }

    /// [`Self::prepare`] with the key writer as a parameter. The real key later replaces the
    /// empty file through the same writer.
    fn prepare_with(
        settings_dir: &Path,
        write_key: impl FnOnce(&Path) -> Result<(), String>,
    ) -> Result<Self, String> {
        let mut staged = Self::create(settings_dir)?;
        staged.check_contents()?;
        let key = staged.path().join("client.key");
        write_key(&key)?;
        staged.track_key(&key)?;
        Ok(staged)
    }

    pub fn path(&self) -> &Path {
        &self.dir
    }

    pub fn keep(mut self) {
        // A saved or possibly published attempt must never take the staged abort path.
        drop(self.ownership.take());
    }

    fn keep_as_active(mut self, folders: &BundleFolders) {
        if let Some(ownership) = self.ownership.take() {
            // Transfer the original shared lease without releasing it between owners.
            folders.hold_staged(ownership);
        }
    }

    fn check_contents(&self) -> Result<(), String> {
        self.ownership
            .as_ref()
            .ok_or_else(|| "The certificate attempt has no ownership record.".to_owned())?
            .verify_staged(&self.written)
            .map_err(|error| {
                format!("The staged certificate folder could not be verified: {error}")
            })
    }

    fn track_certificate(&mut self, name: &'static str, file: File) -> Result<(), String> {
        let id = Handle::from_file(file)
            .map_err(|error| format!("Could not identify the staged {name}: {error}"))?;
        self.written.insert(name, id);
        Ok(())
    }

    fn track_key(&mut self, key: &Path) -> Result<(), String> {
        let id =
            regular(key).map_err(|error| format!("Could not identify the staged key: {error}"))?;
        self.written.insert("client.key", id);
        Ok(())
    }

    /// Whether all three files load. Blocking: call it from a worker.
    ///
    /// # Errors
    ///
    /// A sentence naming what is missing or damaged.
    pub fn validate(&self) -> Result<(), String> {
        window_thread::note_blocking("the certificate folder check");
        validate_bundle(self.path())
    }

    fn sync(&self, settings_dir: &Path) -> Result<(), String> {
        for dir in [
            self.path(),
            &settings_dir.join(BUNDLES_DIR_NAME),
            settings_dir,
        ] {
            pleochroma_net::atomic_write::sync_dir(dir)
                .map_err(|error| format!("Could not sync {}: {error}", dir.display()))?;
        }
        Ok(())
    }
}

/// Maps a [`ClaimError`] to the text a person redeeming a token should see.
///
/// Each variant has its own wording. [`ClaimError::Refused`] names "mistyped", "used" and "expired"
/// together: the server answers all three alike, so a failed claim cannot reveal which one
/// happened.
#[must_use]
pub fn claim_error_message(err: &ClaimError) -> String {
    match err {
        // Plain words only: the underlying error can name a character of the token.
        ClaimError::InvalidToken(_) => "That doesn't look like a valid enrollment token. \
             Check that it was copied completely."
            .to_string(),
        ClaimError::InvalidAddr(msg) => format!("Enrollment address is invalid: {msg}"),
        ClaimError::Connect { addr, source } => format!(
            "Could not reach {addr}: {source}. Check the address and that the coordinator is \
             running."
        ),
        ClaimError::Handshake { addr, source } => {
            format!("Could not establish a secure connection to {addr}: {source}.")
        }
        ClaimError::CaFingerprintMismatch { addr } => format!(
            "Security warning: {addr} did not present the certificate authority this token was \
             issued for. This is not an ordinary connection problem -- it means either the \
             address is wrong, or something between you and the coordinator is impersonating it. \
             Do not retry against a different address without confirming it with whoever gave \
             you this token."
        ),
        ClaimError::Protocol(msg) => {
            format!("The connection was interrupted while redeeming the token: {msg}")
        }
        ClaimError::Refused => "This token was not accepted -- it may be mistyped, already \
             used, or expired (tokens are single-use and expire 180 seconds after being \
             issued). Ask for a fresh one and try again."
            .to_string(),
        // The listener's words go to the log only: a dialog shows no text another computer
        // chose.
        ClaimError::Rejected { reason } => {
            tracing::warn!("The coordinator refused the enrollment request: {reason:?}");
            "The coordinator refused this request. Create a new token there and try again."
                .to_string()
        }
        ClaimError::UnexpectedResponse => {
            "The coordinator gave an answer this version does not understand. It may run \
             another version of Pleochroma."
                .to_string()
        }
        // `ClaimError` can gain variants; a failure this build has no wording for still names
        // its cause.
        other => format!("The token could not be redeemed: {other}."),
    }
}

/// The worker's default `serve --bind` port (`pleochroma-worker`'s `DEFAULT_BIND`); this
/// crate cannot depend on the worker binary, so the number is repeated here.
const DEFAULT_WORKER_SERVE_PORT: u16 = 7878;

/// The render address to suggest after a token was redeemed at `enroll_addr`: the
/// same host on the worker's default serve port. A guess the user can edit, never a
/// value the protocol guarantees (the enrollment listener and the render listener are
/// separate binds).
#[must_use]
pub fn suggested_serve_address(enroll_addr: &str) -> String {
    format!(
        "{}:{DEFAULT_WORKER_SERVE_PORT}",
        host_part(enroll_addr.trim())
    )
}

/// `addr` without its port: a bracketed IPv6 literal keeps its brackets, and a
/// trailing `:digits` is dropped; anything else is returned unchanged.
fn host_part(addr: &str) -> &str {
    if addr.starts_with('[') {
        return addr.find(']').map_or(addr, |end| &addr[..=end]);
    }
    match addr.rsplit_once(':') {
        Some((host, port)) if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) => host,
        _ => addr,
    }
}

#[cfg(test)]
mod suggested_address_tests {
    use super::suggested_serve_address;

    #[test]
    fn replaces_the_enrollment_port_with_the_default_serve_port() {
        assert_eq!(
            suggested_serve_address("192.168.1.20:7879"),
            "192.168.1.20:7878"
        );
        assert_eq!(
            suggested_serve_address(" workstation.local:9001 "),
            "workstation.local:7878"
        );
    }

    #[test]
    fn keeps_a_bare_host_and_bracketed_ipv6_literals() {
        assert_eq!(suggested_serve_address("workstation"), "workstation:7878");
        assert_eq!(suggested_serve_address("[fe80::1]:7879"), "[fe80::1]:7878");
    }
}

/// What becomes of the staged folder after a commit.
enum BundleEnd {
    Keep,
    /// Nobody can say whether the settings name the folder; a later sweep decides.
    KeepUnsure,
    Drop,
}

const fn after_commit(result: &Result<u64, SettingsWriteError>) -> BundleEnd {
    match result {
        Ok(_) => BundleEnd::Keep,
        Err(SettingsWriteError::WriterDisconnected | SettingsWriteError::WriterTimedOut) => {
            BundleEnd::KeepUnsure
        }
        Err(_) => BundleEnd::Drop,
    }
}

/// Commits `endpoint`. The attempt is kept once the settings writer publishes it, and the
/// folder of the endpoint it replaces or removes is then deleted unless somebody uses it.
pub fn commit_settings(
    settings: &SettingsPersister,
    folders: Arc<BundleFolders>,
    revision: u64,
    endpoint: Option<RemoteEndpoint>,
    bundle: Option<StagedBundle>,
    complete: impl FnOnce(Result<u64, SettingsWriteError>) + Send + 'static,
) {
    // Only texts are compared here; the folders resolve them on the settings writer.
    let (current, previous) = settings.remote_snapshot();
    let old = previous
        .filter(|_| current == revision)
        .map(|endpoint| endpoint.connection.cert_dir);
    let new = endpoint
        .as_ref()
        .map(|endpoint| endpoint.connection.cert_dir.clone());
    settings.commit_remote(revision, endpoint, move |result| {
        match after_commit(&result) {
            BundleEnd::Keep => {
                match bundle {
                    Some(bundle)
                        if new
                            .as_deref()
                            .is_some_and(|path| folders.staging_matches(bundle.path(), path)) =>
                    {
                        bundle.keep_as_active(&folders);
                    }
                    Some(bundle) => {
                        folders.hold(new.as_deref());
                        bundle.keep();
                    }
                    None => folders.hold(new.as_deref()),
                }
                if let Some(old) = &old {
                    folders.retire(old, new.as_deref());
                }
            }
            BundleEnd::KeepUnsure => {
                if let Some(bundle) = bundle {
                    bundle.keep();
                }
            }
            BundleEnd::Drop => drop(bundle),
        }
        complete(result);
    });
}

/// Whose folder the form names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FolderUse {
    /// The attempt that is staged now.
    Staged,
    /// A folder saved before, or one of the user's own.
    Other,
}

/// Checks the folder a Save names. Blocking: call it from a worker.
///
/// The form can name a previously saved attempt, or keep the path of an abandoned one after a
/// failed Save, so every folder of ours is checked for completeness. A folder that cannot be
/// ours is accepted without asking the disk for it.
///
/// # Errors
///
/// A sentence when a folder of ours is incomplete or gone.
pub fn check_cert_folder(
    cert_dir: &Path,
    staged: Option<&Path>,
    settings_dir: &Path,
) -> Result<FolderUse, String> {
    crate::gui::window_thread::note_blocking("the certificate folder check");
    let root = settings_dir.join(BUNDLES_DIR_NAME);
    let Some(name) = managed_name(cert_dir, &root) else {
        return Ok(FolderUse::Other);
    };
    let same =
        staged.filter(|staged| managed_name(staged, &root).as_deref() == Some(name.as_str()));
    if let Some(staged) = same {
        validate_bundle(staged)?;
        Ok(FolderUse::Staged)
    } else {
        validate_bundle(&root.join(name))?;
        Ok(FolderUse::Other)
    }
}

fn validate_bundle(dir: &Path) -> Result<(), String> {
    use pleochroma_net::tls;
    crate::gui::window_thread::note_blocking("the certificate folder check");
    let validate = || {
        let ca = tls::load_ca(&dir.join("ca.pem"))?;
        let cert = tls::load_certs(&dir.join("client.pem"))?;
        let key = tls::load_private_key(&dir.join("client.key"))?;
        tls::client_config(ca, cert, key)
    };
    validate()
        .map(|_| ())
        .map_err(|error| format!("The certificate folder is incomplete: {error}"))
}

/// Why no certificates were stored.
#[derive(Debug)]
pub enum EnrollFailure<E> {
    /// The folder could not be made ready; the code was not sent.
    Folder(String),
    /// The claim itself failed.
    Claim(E),
    /// The code was accepted, but its certificates could not be written: it is used up.
    Spent(String),
}

/// Makes a folder ready, then calls `claim`, then writes what it got into the folder.
///
/// Blocking: call it from a worker.
///
/// # Errors
///
/// See [`EnrollFailure`]; a failed attempt is removed when its ownership and contents are proven.
pub fn claim_into_folder<T, E>(
    settings_dir: &Path,
    claim: impl FnOnce() -> Result<(ClaimedBundle, T), E>,
) -> Result<(StagedBundle, T), EnrollFailure<E>> {
    let staged = StagedBundle::prepare(settings_dir)
        .map_err(|error| EnrollFailure::Folder(sentence(&error)))?;
    let (bundle, extra) = claim().map_err(EnrollFailure::Claim)?;
    let staged = fill_bundle(staged, &bundle, settings_dir, |_| Ok(()))
        .map_err(|error| EnrollFailure::Spent(sentence(&error)))?;
    Ok((staged, extra))
}

/// `text` with its first letter in upper case and a full stop at the end; empty stays empty.
fn sentence(text: &str) -> String {
    let mut chars = text.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };
    let mut result: String = first.to_uppercase().chain(chars).collect();
    if !result.ends_with('.') {
        result.push('.');
    }
    result
}

/// The words of a failed token redemption.
fn enroll_failure_text(failure: &EnrollFailure<ClaimError>) -> String {
    match failure {
        EnrollFailure::Folder(error) => format!(
            "The token was not used, because its certificates could not be stored here. {error}"
        ),
        EnrollFailure::Claim(error) => claim_error_message(error),
        EnrollFailure::Spent(error) => format!(
            "The token is used up, but its certificates could not be stored. {error} Ask for a \
             new token."
        ),
    }
}

/// Redeems an enrollment token into an owned staged bundle. The caller must commit its
/// settings before retaining the new directory. This operation blocks on the claim.
///
/// # Errors
///
/// A plain sentence for the user that says whether the token can still be used.
pub fn claim_and_write_bundle(
    token: &str,
    addr: &str,
    settings_dir: &Path,
) -> Result<StagedBundle, String> {
    claim_into_folder(settings_dir, || {
        pleochroma_net::enroll::claim(token, addr).map(|bundle| (bundle, ()))
    })
    .map(|(staged, ())| staged)
    .map_err(|failure| enroll_failure_text(&failure))
}

/// Writes and validates all three files in an exclusive directory. Production code goes
/// through [`claim_into_folder`], which prepares the folder before the claim.
#[cfg(test)]
fn write_bundle(bundle: &ClaimedBundle, settings_dir: &Path) -> Result<StagedBundle, String> {
    let staged = StagedBundle::prepare(settings_dir)?;
    fill_bundle(staged, bundle, settings_dir, |_| Ok(()))
}

/// Writes and validates all three files in the prepared folder of `staged`.
fn fill_bundle(
    mut staged: StagedBundle,
    bundle: &ClaimedBundle,
    settings_dir: &Path,
    mut after_write: impl FnMut(&Path) -> Result<(), String>,
) -> Result<StagedBundle, String> {
    for (name, pem) in [
        ("ca.pem", &bundle.ca_pem),
        ("client.pem", &bundle.client_cert_pem),
    ] {
        staged.check_contents()?;
        let path = staged.path().join(name);
        let file = write_cert(&path, pem)?;
        staged.track_certificate(name, file)?;
        after_write(&path)?;
    }
    staged.check_contents()?;
    let key = staged.path().join("client.key");
    pleochroma_net::tls::write_private_key_pem(&key, &bundle.client_key_pem)?;
    staged.track_key(&key)?;
    after_write(&key)?;
    staged.check_contents()?;
    staged.validate()?;
    staged.sync(settings_dir)?;
    Ok(staged)
}

/// Creates a file exclusively for a new staging attempt, including its ownership artifacts.
fn create_bundle_file(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(path)
}

fn write_cert(path: &Path, pem: &str) -> Result<File, String> {
    let write = || {
        let mut file = create_bundle_file(path)?;
        file.write_all(pem.as_bytes())?;
        file.sync_all()?;
        Ok::<_, io::Error>(file)
    };
    write().map_err(|error| format!("Could not write {}: {error}", path.display()))
}

#[cfg(test)]
pub mod fixture;
#[cfg(test)]
mod tests;
