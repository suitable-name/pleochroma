//! Classifies an unusable settings file and preserves its original bytes.

use super::{
    SettingsFile, defaults_for_existing_install,
    publication::{claim_path, parent_or_cwd},
    reading::{DocumentProblem, Reading, Unread, read_document},
};
use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
};
use tracing::{info, warn};

/// The result of opening the settings file, independent of the session settings it produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingsLoadOutcome {
    New,
    Loaded,
    PreservedCorruption { backup: PathBuf },
    Corrupt { backup_error: String },
    Inaccessible { reason: String },
    Incompatible { reason: String },
}

impl SettingsLoadOutcome {
    pub(crate) const fn permits_writes(&self) -> bool {
        matches!(self, Self::New | Self::Loaded)
    }
}

/// A missing final component is safe only when every existing ancestor resolves to a
/// directory. A dangling symlink or an inaccessible path can also fail a read.
pub(super) fn confirmed_absent(path: &Path) -> bool {
    if !matches!(fs::symlink_metadata(path), Err(e) if e.kind() == io::ErrorKind::NotFound) {
        return false;
    }
    for parent in path
        .ancestors()
        .skip(1)
        .filter(|path| !path.as_os_str().is_empty())
    {
        match fs::symlink_metadata(parent) {
            Ok(_) => return fs::metadata(parent).is_ok_and(|metadata| metadata.is_dir()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => (),
            Err(_) => return false,
        }
    }
    true
}

pub(super) fn load_from(
    path: &Path,
    read: io::Result<Vec<u8>>,
    preserve: impl FnOnce(&Path, &[u8]) -> io::Result<PathBuf>,
) -> (Reading, SettingsLoadOutcome) {
    let outcome = match read {
        Ok(bytes) => match read_document(&bytes) {
            Ok(reading) => return (reading, SettingsLoadOutcome::Loaded),
            Err(DocumentProblem::Incompatible(reason)) => {
                warn!(
                    "Settings file at {} is incompatible with this version: {reason}",
                    path.display()
                );
                SettingsLoadOutcome::Incompatible { reason }
            }
            Err(DocumentProblem::Corrupt) => match preserve(path, &bytes) {
                Ok(backup) => {
                    warn!(
                        "Corrupt settings at {} preserved at {}",
                        path.display(),
                        backup.display()
                    );
                    SettingsLoadOutcome::PreservedCorruption { backup }
                }
                Err(error) => {
                    warn!(
                        "Could not preserve corrupt settings at {}: {error}",
                        path.display()
                    );
                    SettingsLoadOutcome::Corrupt {
                        backup_error: error.to_string(),
                    }
                }
            },
        },
        Err(error) if error.kind() == io::ErrorKind::NotFound && confirmed_absent(path) => {
            info!("No settings file at {} yet; using defaults", path.display());
            return (Reading::of(SettingsFile::default()), SettingsLoadOutcome::New);
        }
        Err(error) => {
            warn!("Could not read settings at {}: {error}", path.display());
            SettingsLoadOutcome::Inaccessible {
                reason: error.to_string(),
            }
        }
    };
    (Reading::of(defaults_for_existing_install()), outcome)
}

/// Copies the file beside itself when a part of it could not be read, so that the original
/// text survives the saves of this session. Gives the copy, or `None` when there is none.
pub(super) fn keep_original(
    path: &Path,
    bytes: &[u8],
    unread: &[Unread],
    preserve: impl FnOnce(&Path, &[u8]) -> io::Result<PathBuf>,
) -> Option<PathBuf> {
    if unread.is_empty() {
        return None;
    }
    preserve(path, bytes)
        .inspect_err(|error| {
            warn!(
                "Could not keep a copy of the settings at {}: {error}",
                path.display()
            );
        })
        .ok()
}

/// Keeps the bytes of an unusable settings file in a copy beside it. A copy that already
/// holds exactly these bytes is used again.
pub(super) fn preserve_corruption(path: &Path, bytes: &[u8]) -> io::Result<PathBuf> {
    if let Some(copy) = existing_copy(path, bytes) {
        return Ok(copy);
    }
    let backup = super::unique_sibling(path, ".corrupt");
    create_verified_copy(&backup, bytes)?;
    Ok(backup)
}

/// The first copy by name, among those made of the settings file at `path`, that is a
/// regular file holding exactly `bytes`. `None` also when the folder cannot be listed.
fn existing_copy(path: &Path, bytes: &[u8]) -> Option<PathBuf> {
    let prefix = format!("{}.corrupt-", path.file_name()?.to_string_lossy());
    let length = u64::try_from(bytes.len()).ok()?;
    let mut copies: Vec<PathBuf> = fs::read_dir(parent_or_cwd(path))
        .ok()?
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().starts_with(&prefix))
        .map(|entry| entry.path())
        .collect();
    copies.sort();
    // The length is compared first, so that a big foreign file is never read.
    copies.into_iter().find(|copy| {
        fs::symlink_metadata(copy).is_ok_and(|metadata| metadata.len() == length)
            && verify_backup(copy, bytes).is_ok()
    })
}

#[derive(Debug)]
pub enum RecoveryBackup {
    Existing(PathBuf),
    Export(PathBuf),
}

pub(super) struct VerifiedBackup {
    pub(super) path: PathBuf,
    bytes: Vec<u8>,
}

impl VerifiedBackup {
    pub(super) fn revalidate(&self, source: &Path) -> io::Result<()> {
        verify_backup(&self.path, &self.bytes)?;
        verify_bytes(
            source,
            &self.bytes,
            "The settings file changed during recovery. Use Retry Reading to check it again.",
        )
    }

    pub(super) fn is_preserved(&self) -> bool {
        verify_backup(&self.path, &self.bytes).is_ok()
    }
}

impl RecoveryBackup {
    pub(super) fn verify(self, source: &Path) -> io::Result<VerifiedBackup> {
        let bytes = fs::read(source)?;
        if read_document(&bytes).is_ok() {
            return Err(io::Error::other(
                "The settings file can be read again. Press Retry Reading.",
            ));
        }
        let backup = match self {
            Self::Existing(backup) => {
                ensure_backup_location(source, &backup)?;
                verify_backup(&backup, &bytes)?;
                backup
            }
            Self::Export(backup) => {
                ensure_backup_location(source, &backup)?;
                create_verified_copy(&backup, &bytes)?;
                backup
            }
        };
        Ok(VerifiedBackup {
            path: backup,
            bytes,
        })
    }
}

fn ensure_backup_location(source: &Path, backup: &Path) -> io::Result<()> {
    // The backup must be neither the settings file nor its lock, also through an alias of the
    // folder.
    let lock = claim_path(source);
    if fs::canonicalize(parent_or_cwd(source))? == fs::canonicalize(parent_or_cwd(backup))?
        && [source, &lock].iter().any(|path| {
            path.file_name()
                .zip(backup.file_name())
                .is_some_and(|(writer, backup)| writer.eq_ignore_ascii_case(backup))
        })
    {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "Choose a separate backup file",
        ));
    }
    Ok(())
}

pub(super) fn create_verified_copy(path: &Path, bytes: &[u8]) -> io::Result<()> {
    create_verified_copy_with(
        path,
        bytes,
        verify_backup,
        pleochroma_net::atomic_write::sync_dir,
    )
}

/// [`create_verified_copy`] with the check of the content and the folder sync passed in.
///
/// A copy that the check refuses is removed. A folder that cannot be synced only warns: the
/// copy is written and verified, and the sync only makes its name survive a power cut.
fn create_verified_copy_with(
    path: &Path,
    bytes: &[u8],
    check: impl FnOnce(&Path, &[u8]) -> io::Result<()>,
    sync_folder: impl FnOnce(&Path) -> io::Result<()>,
) -> io::Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut copy = options.open(path)?;
    let result = (|| -> io::Result<()> {
        copy.write_all(bytes)?;
        copy.sync_all()?;
        drop(copy);
        check(path, bytes)
    })();
    if result.is_err() {
        let _ = fs::remove_file(path);
        return result;
    }
    if let Err(error) = sync_folder(parent_or_cwd(path)) {
        warn!(
            "Could not sync the folder of the copy {}: {error}",
            path.display()
        );
    }
    Ok(())
}

pub(super) fn verify_backup(path: &Path, expected: &[u8]) -> io::Result<()> {
    if !fs::symlink_metadata(path)?.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "The backup must be a regular file",
        ));
    }
    verify_bytes(
        path,
        expected,
        "The backup does not match the original settings.",
    )
}

fn verify_bytes(path: &Path, expected: &[u8], mismatch: &'static str) -> io::Result<()> {
    if fs::read(path)? == expected {
        Ok(())
    } else {
        Err(io::Error::new(io::ErrorKind::InvalidData, mismatch))
    }
}

#[cfg(test)]
mod tests;
