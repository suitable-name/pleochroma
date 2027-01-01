//! Pairing destination checks and recoverable credential swaps.

use std::{
    fs::{self, Metadata},
    io::{self, Read},
    path::{Path, PathBuf},
};

use pleochroma_net::atomic_write::{FileVersion, Published, StagedFile};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::{
    blocks::atomic_write::{StagedFolder, existing_ancestor},
    pki::{CA_CERT_FILE, CLIENT_CERT_FILE, CLIENT_KEY_FILE},
};

use super::{REMOTES_DIR, REMOTES_FILE, RemoteId};

pub(super) type Rename<'a> = dyn Fn(&Path, &Path) -> io::Result<()> + 'a;

const BUNDLE_FILES: [&str; 3] = [CA_CERT_FILE, CLIENT_CERT_FILE, CLIENT_KEY_FILE];
const DIGEST_BUFFER_SIZE: usize = 8192;

pub(super) struct CredentialPaths {
    root: PathBuf,
    pub(super) target: PathBuf,
    pub(super) backup: PathBuf,
    rollback: PathBuf,
    // Recognize a staging name left by earlier builds without removing its contents.
    legacy_stage: PathBuf,
}

impl CredentialPaths {
    pub(super) fn new(base: &Path, id: &RemoteId) -> Self {
        let root = base.join(REMOTES_DIR);
        Self {
            target: root.join(&id.0),
            backup: root.join(format!(".old-{}", id.0)),
            rollback: root.join(format!(".rollback-{}", id.0)),
            legacy_stage: root.join(format!(".staging-{}", id.0)),
            root,
        }
    }

    /// Returns whether a listed coordinator has a lone backup that can be restored.
    /// This check never changes the directory or the list.
    pub(super) fn check(&self, listed: bool) -> Result<bool, String> {
        directory_present(&self.root, "The coordinator access folder")?;
        if metadata(&self.legacy_stage)?.is_some() {
            return Err(
                "A previous staging path is occupied. Move it out of the coordinator access folder before trying again."
                    .to_owned(),
            );
        }
        if metadata(&self.rollback)?.is_some() {
            return Err(
                "A previous rollback folder is still present. It was kept. Resolve it before trying again."
                    .to_owned(),
            );
        }
        let target = complete_credentials_present(&self.target, "The credentials destination")?;
        let backup = complete_credentials_present(&self.backup, "The credentials backup")?;
        if target && backup {
            return Err(
                "The coordinator has both active and backup credentials. Both were kept. Resolve the two folders before trying again."
                    .to_owned(),
            );
        }
        if !listed && (target || backup) {
            return Err(
                "The credentials destination contains access that is not listed. It was kept. Move it before trying again."
                    .to_owned(),
            );
        }
        if backup {
            self.check_restorable_backup()?;
        }
        Ok(backup)
    }

    fn check_restorable_backup(&self) -> Result<(), String> {
        let authority = self.backup.join(CA_CERT_FILE);
        let certificate = self.backup.join(CLIENT_CERT_FILE);
        let key = self.backup.join(CLIENT_KEY_FILE);
        if pleochroma_net::tls::load_certs(&authority).is_err()
            || crate::certs::load_certified_key(&certificate, &key).is_err()
        {
            return Err(
                "The backup credentials could not be loaded. The backup was kept.".to_owned(),
            );
        }
        Ok(())
    }

    pub(super) fn probe_key(&self) -> Result<(), String> {
        // This destination is absent and inside the access folder. Files directly in the
        // access folder, such as an unrelated ca.pem, are not the prospective bundle.
        crate::enroll_client::check_bundle_folder(&self.legacy_stage)
    }

    pub(super) fn stage(&self) -> Result<StagedFolder, String> {
        fs::create_dir_all(&self.root)
            .and_then(|()| StagedFolder::in_folder(&self.root))
            .map_err(|error| format!("Could not prepare the coordinator access folder: {error}"))
    }

    pub(super) fn sync_installed(&self) -> Result<(), String> {
        crate::blocks::atomic_write::sync_dir(&self.root)
            .map_err(|error| format!("Could not sync the coordinator credentials: {error}"))
    }

    pub(super) fn restore(&self, rename: &Rename<'_>) -> Result<(), String> {
        rename(&self.backup, &self.target).map_err(|error| {
            format!(
                "Could not restore the previous access ({error}). Its credentials were kept in the backup folder."
            )
        })
    }

    /// Once the list is durable, remove only the earlier credentials we moved to the backup.
    pub(super) fn retire_backup(&self, previous: &CredentialVersion) {
        let retired = previous
            .verify(&self.backup)
            .and_then(|files| withdraw_bundle(&self.backup, &files));
        if let Err(error) = retired {
            tracing::warn!(%error, "The new coordinator access is saved. Remaining backup contents were kept");
        }
    }

    pub(super) fn undo_save(
        &self,
        candidate: &CredentialVersion,
        had_previous: bool,
        rename: &Rename<'_>,
    ) -> Result<(), String> {
        let aside = || {
            candidate.verify(&self.target)?;
            if metadata(&self.rollback)?.is_some() {
                return Err("The rollback path is already occupied.".to_owned());
            }
            rename(&self.target, &self.rollback)
                .map_err(|error| format!("Could not move the new credentials aside: {error}."))
        };
        if let Err(error) = aside() {
            let status = "The destination was kept.";
            let backup = if had_previous {
                " The previous credentials were kept in the backup folder."
            } else {
                ""
            };
            return Err(format!("{error} {status}{backup}"));
        }
        // The rollback path is separate from the automatically cleaned staging folder.
        // Recheck after moving so an entry that arrived during the move is also kept.
        let restored = if had_previous {
            self.restore(rename)
        } else {
            Ok(())
        };
        let withdrawn = candidate
            .verify(&self.rollback)
            .and_then(|files| withdraw_bundle(&self.rollback, &files))
            .map_err(|error| {
                format!("{error} Remaining entries were kept in the rollback folder.")
            });
        match (restored, withdrawn) {
            (Err(restore), Err(withdraw)) => Err(format!("{restore} {withdraw}")),
            (Err(error), Ok(())) | (Ok(()), Err(error)) => Err(error),
            (Ok(()), Ok(())) => Ok(()),
        }
    }
}

/// Identifies each file of a staged bundle without retaining its secret contents.
pub(super) struct CredentialVersion {
    versions: [FileVersion; 3],
    digests: [[u8; 32]; 3],
}

impl CredentialVersion {
    pub(super) fn capture(path: &Path) -> Result<Self, String> {
        let files = observe_bundle(path)?;
        let [authority, certificate, key] = files.each_ref().map(|file| {
            file.version()
                .cloned()
                .ok_or_else(|| "Could not identify all of the credentials.".to_owned())
        });
        let versions = [authority?, certificate?, key?];
        let [authority, certificate, key] = files.each_ref().map(|file| digest(file.path()));
        Ok(Self {
            versions,
            digests: [authority?, certificate?, key?],
        })
    }

    fn verify(&self, path: &Path) -> Result<[Published; 3], String> {
        let files = observe_bundle(path)?;
        for (index, file) in files.iter().enumerate() {
            if !file
                .version()
                .is_some_and(|version| self.versions[index].same_file(version))
                || digest(file.path())? != self.digests[index]
            {
                return Err("The credentials changed during the save.".to_owned());
            }
        }
        Ok(files)
    }
}

fn digest(path: &Path) -> Result<[u8; 32], String> {
    let read_error = |error| format!("Could not read the credentials: {error}");
    let mut file = fs::File::open(path).map_err(read_error)?;
    let mut buffer = Zeroizing::new([0; DIGEST_BUFFER_SIZE]);
    let mut hasher = Sha256::new();
    loop {
        match file.read(&mut buffer[..]) {
            Ok(0) => return Ok(hasher.finalize().into()),
            Ok(read) => hasher.update(&buffer[..read]),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(read_error(error)),
        }
    }
}

fn observe_bundle(path: &Path) -> Result<[Published; 3], String> {
    if !complete_credentials_present(path, "The saved credentials folder")? {
        return Err("The credentials folder is missing.".to_owned());
    }
    let [authority, certificate, key] = BUNDLE_FILES.map(|name| {
        Published::observe(path.join(name))
            .map_err(|error| format!("Could not identify the credentials: {error}"))
    });
    Ok([authority?, certificate?, key?])
}

fn withdraw_bundle(path: &Path, files: &[Published; 3]) -> Result<(), String> {
    for file in files {
        if !file
            .withdraw()
            .map_err(|error| format!("Could not remove our credentials: {error}."))?
        {
            return Err("The credentials changed during cleanup.".to_owned());
        }
    }
    fs::remove_dir(path)
        .map_err(|error| format!("Could not remove the empty credentials folder: {error}."))
}

fn metadata(path: &Path) -> Result<Option<Metadata>, String> {
    match fs::symlink_metadata(path) {
        Ok(info) => Ok(Some(info)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!(
            "Could not inspect the pairing destination: {error}"
        )),
    }
}

#[cfg(windows)]
fn is_link(info: &Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    info.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(not(windows))]
fn is_link(info: &Metadata) -> bool {
    info.file_type().is_symlink()
}

fn directory_present(path: &Path, subject: &str) -> Result<bool, String> {
    match metadata(path)? {
        None => Ok(false),
        Some(info) if info.is_dir() && !is_link(&info) => Ok(true),
        Some(_) => Err(format!(
            "{subject} is occupied by another entry. Move it before trying again."
        )),
    }
}

fn complete_credentials_present(path: &Path, subject: &str) -> Result<bool, String> {
    if !directory_present(path, subject)? {
        return Ok(false);
    }
    let entries =
        fs::read_dir(path).map_err(|error| format!("{subject} could not be read: {error}"))?;
    let unavailable = |error| format!("{subject} could not be read: {error}");
    let unexpected =
        || format!("{subject} does not contain only a complete certificate bundle. It was kept.");
    let mut count = 0_usize;
    for entry in entries {
        let entry = entry.map_err(unavailable)?;
        let name = entry.file_name();
        let kind = fs::symlink_metadata(entry.path()).map_err(unavailable)?;
        if !BUNDLE_FILES.iter().any(|expected| name == *expected)
            || !kind.is_file()
            || is_link(&kind)
        {
            return Err(unexpected());
        }
        count += 1;
    }
    if count != BUNDLE_FILES.len() {
        return Err(unexpected());
    }
    Ok(true)
}

pub(super) fn list_present(base: &Path) -> Result<bool, String> {
    let path = base.join(REMOTES_FILE);
    match metadata(&path)? {
        None => Ok(false),
        Some(info) if info.is_file() && !is_link(&info) => {
            #[cfg(windows)]
            check_list_replacement(&path, &info)?;
            Ok(true)
        }
        Some(_) => Err("The coordinator list path is occupied by another entry.".to_owned()),
    }
}

#[cfg(windows)]
fn check_list_replacement(path: &Path, info: &Metadata) -> Result<(), String> {
    use std::os::windows::fs::OpenOptionsExt;
    const DELETE_ACCESS: u32 = 0x0001_0000;
    if info.permissions().readonly() {
        return Err("The coordinator list is read-only.".to_owned());
    }
    fs::OpenOptions::new()
        .access_mode(DELETE_ACCESS)
        .open(path)
        .map(|_| ())
        .map_err(|error| format!("The coordinator list cannot be replaced: {error}"))
}

pub(super) fn probe_list_parent(base: &Path) -> Result<(), String> {
    let probe = || {
        let parent = existing_ancestor(base)?;
        let mut file = StagedFile::beside(&parent.join(REMOTES_FILE))?;
        file.write_all(b"remote = []\n")?;
        file.finish()
    };
    probe().map_err(|error| format!("The coordinator list folder cannot be written: {error}"))
}

/// Reports publication and directory durability separately, so pairing does not roll
/// back credentials referenced by a list already visible at its destination.
pub(super) fn publish_list(base: &Path, text: &str) -> Result<bool, String> {
    let list = base.join(REMOTES_FILE);
    let mut stage = StagedFile::beside(&list)
        .map_err(|error| format!("Could not stage the list of coordinators: {error}"))?;
    stage
        .write_all(text.as_bytes())
        .map_err(|error| format!("Could not write the list of coordinators: {error}"))?;
    let published = stage
        .replace(&list)
        .map_err(|error| format!("Could not replace the list of coordinators: {error}"))?;
    Ok(published.is_durable())
}

/// Puts the prepared bundle in place. If restoring the previous bundle fails, the
/// backup remains in its reserved directory so that the next attempt can restore it.
pub(super) fn swap_credentials(
    candidate: &Path,
    target: &Path,
    backup: &Path,
    rename: &Rename<'_>,
) -> io::Result<bool> {
    match fs::symlink_metadata(backup) {
        Ok(_) => {
            return Err(io::Error::other(
                "The backup path is already occupied. It was kept.",
            ));
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    let had_previous = target.try_exists()?;
    if had_previous {
        rename(target, backup)?;
    }
    if let Err(error) = rename(candidate, target) {
        if had_previous && let Err(restore) = rename(backup, target) {
            return Err(io::Error::other(format!(
                "{error}. Could not restore the previous access ({restore}). Its credentials were kept in the backup folder."
            )));
        }
        return Err(error);
    }
    Ok(had_previous)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    #[test]
    fn a_credential_digest_includes_changes_at_the_end_of_a_larger_file() {
        let dir = TempDir::new("remote-streaming-digest");
        let file = dir.join(CLIENT_KEY_FILE);
        let mut bytes = vec![b'a'; 2 * DIGEST_BUFFER_SIZE + 13];
        fs::write(&file, &bytes).unwrap();
        let original = digest(&file).unwrap();
        let expected: [u8; 32] = Sha256::digest(&bytes).into();
        assert_eq!(original, expected);

        *bytes.last_mut().expect("a nonempty fixture") = b'b';
        fs::write(&file, &bytes).unwrap();
        let changed = digest(&file).unwrap();
        let expected: [u8; 32] = Sha256::digest(&bytes).into();
        assert_eq!(changed, expected);
        assert_ne!(changed, original);
    }
}
