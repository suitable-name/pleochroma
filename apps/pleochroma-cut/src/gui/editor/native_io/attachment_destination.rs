//! Applies the editor's checked overwrite and atomic publication to attachment exports.

use crate::{
    MainWindow,
    gui::pickers::save_dialog_asks,
    publish::{FinalTarget, real_file},
};
use std::path::{Path, PathBuf};

use super::confirm::{PickedDestination, approve_final_path};

pub(in crate::gui) struct AttachmentDestination {
    target: FinalTarget,
    vault_path: Option<PathBuf>,
}

/// Approves the destination of an attachment export. The disk is looked at on a worker
/// ([`approve_final_path`]), never on the window thread.
pub(in crate::gui) fn approve_attachment_destination(
    ui: &MainWindow,
    path: &Path,
    vault_path: Option<PathBuf>,
    accepted: impl FnOnce(&MainWindow, AttachmentDestination) + 'static,
) {
    let destination = PickedDestination {
        picked: path.to_path_buf(),
        path: path.to_path_buf(),
        native_backup: false,
        library: vault_path.clone(),
        dialog_asked: save_dialog_asks(),
    };
    approve_final_path(ui, destination, move |ui, target| {
        accepted(ui, AttachmentDestination { target, vault_path });
    });
}

impl AttachmentDestination {
    pub(in crate::gui) fn name(&self) -> String {
        self.target.path().display().to_string()
    }

    pub(in crate::gui) fn write(&self, bytes: &[u8]) -> Result<(), String> {
        check_destination(self.target.path(), self.vault_path.as_deref())?;
        self.target.write(bytes)
    }
}

#[cfg(test)]
impl AttachmentDestination {
    /// The destination as [`approve_attachment_destination`] hands it on once the cutter agreed,
    /// without the window's question; the disk is read on the calling thread.
    pub(in crate::gui) fn approved(
        path: &Path,
        vault_path: Option<PathBuf>,
    ) -> Result<Self, String> {
        use super::confirm::{FinalApproval, plan_final_path};

        let destination = PickedDestination {
            picked: path.to_path_buf(),
            path: path.to_path_buf(),
            native_backup: false,
            library: vault_path.clone(),
            dialog_asked: false,
        };
        match plan_final_path(&destination) {
            FinalApproval::Write(target) | FinalApproval::Ask { target, .. } => {
                Ok(Self { target, vault_path })
            }
            FinalApproval::Refuse(sentence) => Err(sentence),
        }
    }
}

fn protected_file(vault: &Path) -> Vec<PathBuf> {
    let canonical = std::fs::canonicalize(vault).ok();
    [Some(vault.to_path_buf()), canonical]
        .into_iter()
        .flatten()
        .flat_map(|path| {
            ["", "-wal", "-shm", "-journal"]
                .into_iter()
                .map(move |suffix| {
                    let mut name = path.as_os_str().to_os_string();
                    name.push(suffix);
                    PathBuf::from(name)
                })
        })
        .collect()
}

fn normalized(path: &Path) -> Option<PathBuf> {
    std::fs::canonicalize(path).ok().or_else(|| {
        let name = path.file_name()?;
        let parent = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        Some(std::fs::canonicalize(parent).ok()?.join(name))
    })
}

/// Refuses the library file and the files beside it as a destination. It reads the disk.
pub(super) fn check_destination(path: &Path, vault: Option<&Path>) -> Result<(), String> {
    if let Some(vault) = vault {
        // A link to a protected file that does not exist yet would be written through.
        let candidate = real_file(path).ok().and_then(|file| normalized(&file));
        for protected in protected_file(vault) {
            if path == protected
                || candidate
                    .as_ref()
                    .is_some_and(|path| normalized(&protected).as_ref() == Some(path))
                || same_existing_file(path, &protected)
            {
                return Err(
                    "Choose a destination outside the library file and the files beside it that \
                     belong to it."
                        .to_owned(),
                );
            }
        }
    }
    Ok(())
}

#[cfg(unix)]
fn same_existing_file(left: &Path, right: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    // Opening and closing a separate descriptor to the live SQLite inode can release its locks.
    matches!(
        (std::fs::metadata(left), std::fs::metadata(right)),
        (Ok(a), Ok(b)) if (a.dev(), a.ino()) == (b.dev(), b.ino())
    )
}

#[cfg(not(unix))]
fn same_existing_file(left: &Path, right: &Path) -> bool {
    same_file::is_same_file(left, right).unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::AttachmentDestination;
    use std::fs;

    /// The library is refused again when the bytes are written, not only at the approval.
    #[test]
    fn an_attachment_destination_is_checked_again_when_it_is_written() {
        let folder = tempfile::tempdir().expect("folder");
        let vault = folder.path().join("vault.sqlite");
        fs::write(&vault, b"library").expect("library file");
        let out = folder.path().join("out.pdf");
        let approved = AttachmentDestination::approved(&out, Some(vault.clone())).expect("free");
        approved.write(b"x").expect("written");
        assert_eq!(fs::read(&out).expect("the export"), b"x");

        #[cfg(unix)]
        {
            let link = folder.path().join("out2.pdf");
            let approved =
                AttachmentDestination::approved(&link, Some(vault.clone())).expect("free");
            std::os::unix::fs::symlink(&vault, &link).expect("link to the library");
            assert_eq!(
                approved.write(b"y"),
                Err(
                    "Choose a destination outside the library file and the files beside it \
                     that belong to it."
                        .to_owned()
                )
            );
            assert_eq!(fs::read(&vault).expect("the library"), b"library");

            // A link to a side file that is not there yet would be written through.
            let side = folder.path().join("out3.pdf");
            std::os::unix::fs::symlink(folder.path().join("vault.sqlite-wal"), &side)
                .expect("link to a side file");
            assert!(super::check_destination(&side, Some(&vault)).is_err());
        }
    }
}
