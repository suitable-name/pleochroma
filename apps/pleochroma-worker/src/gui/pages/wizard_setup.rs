//! Writing the first-run setup to disk, all or nothing.
//!
//! The wizard's finish step writes the settings file and, for a coordinator run on this
//! computer, the certificate folder (`pki/`: CA, server certificate and key, allowlists). Both
//! are built so a failure half-way leaves the computer exactly as it was, still on its first
//! run:
//!
//! - The whole `pki/` folder is built in a staging folder next to it
//!   ([`replace_dir_atomic_then`]) and swapped in at the end; on any error the staging folder is
//!   removed. Subfolders of an existing `pki/` folder are kept.
//! - "A CA is there" means the certificate and the key both load, not that one file exists.
//!   A half-written CA of an earlier try is replaced, never reused.
//! - The server certificate is the one the coordinator would issue for itself
//!   ([`issue_server_certificate`]): the fixed name, `localhost` and the physical adapters'
//!   addresses plus the settings' extra names. No computer name is put in as a DNS name.
//! - Keys of an existing coordinator folder are written through the private-key writer (the
//!   restricted access rights), other files through a temporary file and a rename.
//! - The settings file is saved when the certificates are in place, so it never exists without
//!   them; when it cannot be saved, the old folder comes back.

use crate::{
    blocks::atomic_write::{replace_dir_atomic_then, write_atomic},
    certs::{ServerFiles, issue_server_certificate, load_certified_key},
    pki,
    settings::model::CoordinatorSettings,
};
use pleochroma_net::{netinfo::LanAddress, tls::write_private_key_pem};
use std::{
    cell::RefCell,
    fs, io,
    path::{Path, PathBuf},
};

/// What the finish step writes.
pub struct Setup<'a> {
    /// The settings to save.
    pub settings: &'a CoordinatorSettings,
    /// Where the settings file goes.
    pub settings_file: &'a Path,
    /// The certificate folder to build; `None` when no coordinator runs on this computer (only
    /// the settings file is written then).
    pub pki_dir: Option<&'a Path>,
    /// The `pki/` folder of an existing coordinator whose keys and allowlists are taken over.
    pub take_over_from: Option<&'a Path>,
    /// The addresses of this computer's network adapters, for the server certificate.
    pub lan: &'a [LanAddress],
}

/// Writes the setup. Nothing is changed when it fails.
///
/// # Errors
///
/// A reason in plain words: the certificates could not be made or copied, or the settings could
/// not be saved.
pub fn write(setup: &Setup<'_>) -> Result<(), String> {
    write_with(setup, |setup| {
        setup
            .settings
            .save(setup.settings_file)
            .map_err(io::Error::other)
    })
}

/// [`write`] with the last step, the save of the settings, as a parameter.
fn write_with(
    setup: &Setup<'_>,
    save: impl FnOnce(&Setup<'_>) -> io::Result<()>,
) -> Result<(), String> {
    // The same check every other change to the settings goes through, before anything is written.
    setup.settings.validate()?;
    let Some(pki_dir) = setup.pki_dir else {
        return save(setup).map_err(|e| e.to_string());
    };
    // The reasons of the build and of the save are sentences already; a failure of a folder
    // operation is the bare text of the system and gets the folder's name.
    let reason = RefCell::new(None);
    let keep = |error: io::Error| {
        *reason.borrow_mut() = Some(error.to_string());
        error
    };
    replace_dir_atomic_then(
        pki_dir,
        |stage| build(stage, pki_dir, setup).map_err(keep),
        || save(setup).map_err(keep),
    )
    .map_err(|e| {
        reason.take().unwrap_or_else(|| {
            format!(
                "The certificate folder {} could not be put in place: {e}",
                pki_dir.display()
            )
        })
    })
}

/// Fills the staging folder `stage` with the complete new `pki/` content.
fn build(stage: &Path, current: &Path, setup: &Setup<'_>) -> io::Result<()> {
    keep_usable_files(current, stage)?;
    if let Some(from) = setup.take_over_from {
        take_over(from, stage)?;
    }
    ensure_authority(stage)?;
    ensure_server_pair(stage, setup)
}

/// Whether the folder `dir` holds a CA that loads (certificate and key).
fn authority_loads(dir: &Path) -> bool {
    pki::load_ca(dir).is_ok()
}

/// Whether the server certificate and key of `dir` load.
fn server_pair_loads(dir: &Path) -> bool {
    let files = ServerFiles::in_dir(dir);
    load_certified_key(&files.cert, &files.key).is_ok()
}

/// Carries over what the current `pki/` folder holds that still works: its CA and server pair
/// only when they load, every other file (the allowlists) as it is.
fn keep_usable_files(current: &Path, stage: &Path) -> io::Result<()> {
    if !current.is_dir() {
        return Ok(());
    }
    let authority = authority_loads(current);
    let pair = authority && server_pair_loads(current);
    copy_files(current, stage, &|name| match name {
        pki::CA_CERT_FILE | pki::CA_KEY_FILE => authority,
        pki::SERVER_CERT_FILE | pki::SERVER_KEY_FILE => pair,
        _ => true,
    })
}

/// Copies the files of an existing coordinator's `pki/` folder that the stage does not have
/// yet, so every paired device stays paired.
fn take_over(from: &Path, stage: &Path) -> io::Result<()> {
    if !from.is_dir() {
        return Err(io::Error::other(format!(
            "Could not read that folder: {} is not a folder",
            from.display()
        )));
    }
    copy_files(from, stage, &|_| true)
}

/// Copies every file and folder of `from` into `to` that `keep` accepts and `to` does not have;
/// a folder both have is filled up. An entry that cannot be read, or that is neither a file nor a
/// folder (a link to a folder counts as that), is an error, never skipped.
fn copy_files(from: &Path, to: &Path, keep: &dyn Fn(&str) -> bool) -> io::Result<()> {
    let entries = fs::read_dir(from)
        .map_err(|e| io::Error::other(format!("Could not read that folder: {e}")))?;
    copy_entries(entries, to, keep)
}

/// [`copy_files`] over the entries of an already opened folder.
fn copy_entries(
    entries: impl IntoIterator<Item = io::Result<fs::DirEntry>>,
    to: &Path,
    keep: &dyn Fn(&str) -> bool,
) -> io::Result<()> {
    for entry in entries {
        let entry =
            entry.map_err(|e| io::Error::other(format!("Could not read that folder: {e}")))?;
        let name = entry.file_name();
        let label = name.to_string_lossy().into_owned();
        let (source, target): (PathBuf, PathBuf) = (entry.path(), to.join(&name));
        if !keep(&label) {
            continue;
        }
        let failed = |e: io::Error| io::Error::other(format!("Could not copy {label}: {e}"));
        // The type of the entry itself: a link is not followed into a folder.
        let kind = entry.file_type().map_err(failed)?;
        if target.exists() {
            if kind.is_dir() && target.is_dir() {
                copy_files(&source, &target, keep)?;
            }
        } else if kind.is_dir() {
            fs::create_dir(&target).map_err(failed)?;
            copy_files(&source, &target, &|_| true)?;
        } else if source.is_file() {
            copy_file(&source, &target).map_err(failed)?;
        } else {
            return Err(failed(io::Error::other("it is neither a file nor a folder")));
        }
    }
    Ok(())
}

/// Copies one file: a key through the private-key writer (so it gets the restricted access
/// rights of this computer, not those of the folder), any other file through a temporary file
/// and a rename.
fn copy_file(from: &Path, to: &Path) -> io::Result<()> {
    if from.extension().is_some_and(|extension| extension == "key") {
        let pem = fs::read_to_string(from)?;
        write_private_key_pem(to, &pem).map_err(io::Error::other)
    } else {
        write_atomic(to, &fs::read(from)?)
    }
}

/// Makes sure the stage has a CA that loads: makes one when there is none, refuses a broken one
/// (never silently replaced: every paired device would be lost).
fn ensure_authority(stage: &Path) -> io::Result<()> {
    let present = stage.join(pki::CA_CERT_FILE).exists() || stage.join(pki::CA_KEY_FILE).exists();
    if !present {
        pki::init(stage)
            .map_err(|e| io::Error::other(format!("Could not create the certificates: {e}")))?;
    }
    pki::load_ca(stage).map(|_| ()).map_err(|e| {
        io::Error::other(format!(
            "The certificate authority in that folder cannot be used: {e}"
        ))
    })
}

/// Makes sure the stage has a server certificate and key that load, issuing them with the same
/// names the coordinator would use for itself.
fn ensure_server_pair(stage: &Path, setup: &Setup<'_>) -> io::Result<()> {
    let files = ServerFiles::in_dir(stage);
    if !server_pair_loads(stage) {
        issue_server_certificate(&files, &setup.settings.extra_cert_names, setup.lan).map_err(
            |e| io::Error::other(format!("Could not create the server certificate: {e}")),
        )?;
    }
    load_certified_key(&files.cert, &files.key)
        .map(|_| ())
        .map_err(|e| {
            io::Error::other(format!(
                "The server certificate does not match its key: {e}"
            ))
        })
}

#[cfg(test)]
mod tests;
