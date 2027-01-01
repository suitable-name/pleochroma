//! Writing a claimed bundle to a folder, all or nothing.

use crate::{
    blocks::atomic_write::{
        FileSet, StagedFolder, check_file_set, existing_ancestor, recover_file_set,
        replace_file_set,
    },
    pki,
};
use pleochroma_net::enroll::ClaimedBundle;
use std::{fs, io, path::Path};

/// The files of a client certificate.
const BUNDLE: FileSet = FileSet {
    name: "pleochroma-bundle",
    files: &[
        pki::CLIENT_CERT_FILE,
        pki::CLIENT_KEY_FILE,
        pki::CA_CERT_FILE,
    ],
};

const LOCK_DIRECTORY: &str = "bundle-locks";

/// Holds exclusive bundle access for worker processes sharing the same per-user application data.
///
/// The lock lives in private app state, independent of the output and coordinator settings.
/// It closes on drop or process exit. The empty lock file stays in place so every process
/// opens the same file. Callers hold it for filesystem work only.
pub struct BundleAccess<'a> {
    folder: &'a Path,
    _lock: fs::File,
}

#[cfg(test)]
thread_local! {
    static TEST_STATE: crate::test_support::TempDir = crate::test_support::TempDir::new("bundle-state");
}

impl<'a> BundleAccess<'a> {
    pub fn acquire(folder: &'a Path) -> io::Result<Self> {
        #[cfg(not(test))]
        let data = crate::platform::user_data_dir();
        #[cfg(test)]
        let data = TEST_STATE.with(|state| Some(state.path().to_path_buf()));

        let data = data.filter(|path| path.is_absolute()).ok_or_else(|| {
            io::Error::other("no private application-state folder for the certificate lock")
        })?;
        Self::acquire_in(&data, folder).map_err(|error| {
            io::Error::new(
                error.kind(),
                format!("could not lock certificates in {}: {error}", data.display()),
            )
        })
    }

    fn acquire_in(data: &Path, folder: &'a Path) -> io::Result<Self> {
        let lock_dir = data.join(LOCK_DIRECTORY);
        if output_is_lock_directory(folder, &lock_dir)? {
            return Err(io::Error::other(
                "the private certificate lock directory cannot hold a certificate bundle",
            ));
        }
        let lock = open_bundle_lock(data)?;
        lock.lock()?;
        Ok(Self {
            folder,
            _lock: lock,
        })
    }

    #[cfg(feature = "worker")]
    pub const fn folder(&self) -> &Path {
        self.folder
    }

    pub fn recover(&self) -> io::Result<()> {
        recover_file_set(self.folder, BUNDLE)
    }

    #[cfg(feature = "worker")]
    pub fn publish(&self, bundle: &ClaimedBundle) -> Result<(), String> {
        self.put_with(bundle, pleochroma_net::tls::write_private_key_pem)
            .map_err(|error| bundle_write_error(self.folder, &error))
    }

    fn put_with(
        &self,
        bundle: &ClaimedBundle,
        write_key: impl FnOnce(&Path, &str) -> Result<(), String>,
    ) -> io::Result<()> {
        replace_file_set(self.folder, BUNDLE, |staging| {
            fs::write(staging.join(pki::CA_CERT_FILE), &bundle.ca_pem)?;
            fs::write(staging.join(pki::CLIENT_CERT_FILE), &bundle.client_cert_pem)?;
            write_key(&staging.join(pki::CLIENT_KEY_FILE), &bundle.client_key_pem)
                .map_err(io::Error::other)
        })
    }
}

fn output_is_lock_directory(folder: &Path, lock_dir: &Path) -> io::Result<bool> {
    if folder == lock_dir {
        return Ok(true);
    }
    if let Ok(meta) = fs::symlink_metadata(folder)
        && (meta.file_type().is_symlink() || is_reparse_point(&meta))
        && !folder.exists()
    {
        return Err(io::Error::other(format!(
            "the certificate folder link {} does not resolve",
            folder.display(),
        )));
    }
    let Ok(output) = resolve_location(folder) else {
        return Ok(false);
    };
    let state = resolve_location(lock_dir)?;
    if cfg!(windows) {
        return Ok(output.as_os_str().eq_ignore_ascii_case(state.as_os_str()));
    }
    Ok(output == state)
}

/// Resolves aliases through the nearest existing path without creating the missing suffix.
fn resolve_location(path: &Path) -> io::Result<std::path::PathBuf> {
    let path = if path.as_os_str().is_empty() {
        Path::new(".")
    } else {
        path
    };
    let absolute = std::path::absolute(path)?;
    let ancestor = existing_ancestor(&absolute)?;
    let remaining = absolute.strip_prefix(&ancestor).map_err(io::Error::other)?;
    Ok(fs::canonicalize(ancestor)?.join(remaining))
}

/// Creates the app's lock directory with owner-only access on Unix. On Windows the
/// directory inherits access rights from the user's local application data.
fn open_bundle_lock(data: &Path) -> io::Result<fs::File> {
    let path = data.join(LOCK_DIRECTORY);
    let mut directory = fs::DirBuilder::new();
    directory.recursive(true);
    let mut options = fs::OpenOptions::new();
    options.write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
        directory.mode(0o700);
        options.mode(0o600);
    }
    if checked_lock_entry(&path, fs::Metadata::is_dir)?.is_none() {
        directory.create(&path)?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let metadata = checked_lock_entry(&path, fs::Metadata::is_dir)?
            .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
        if metadata.permissions().mode() & 0o077 != 0 {
            return Err(io::Error::other(
                "the certificate lock directory is accessible to other users",
            ));
        }
    }
    #[cfg(not(unix))]
    checked_lock_entry(&path, fs::Metadata::is_dir)?
        .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
    let file = path.join("worker-bundles.lock");
    if checked_lock_entry(&file, fs::Metadata::is_file)?.is_none() {
        match options.create_new(true).open(&file) {
            Ok(lock) => return Ok(lock),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => (),
            Err(error) => return Err(error),
        }
        checked_lock_entry(&file, fs::Metadata::is_file)?;
    }
    options.create_new(false).open(file)
}

fn checked_lock_entry(
    path: &Path,
    expected: impl Fn(&fs::Metadata) -> bool,
) -> io::Result<Option<fs::Metadata>> {
    match fs::symlink_metadata(path) {
        Ok(meta)
            if expected(&meta) && !meta.file_type().is_symlink() && !is_reparse_point(&meta) =>
        {
            Ok(Some(meta))
        }
        Ok(_) => Err(io::Error::other(format!(
            "unexpected certificate lock entry at {}",
            path.display()
        ))),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

#[cfg(windows)]
fn is_reparse_point(meta: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(not(windows))]
const fn is_reparse_point(_meta: &fs::Metadata) -> bool {
    false
}

/// Writes a claimed bundle to `out` as `ca.pem`, `client.pem` and `client.key`.
///
/// Other files in `out` stay as they are. The layout is what `cert issue-client`
/// writes, shared by `cert claim` and `join --token`.
///
/// # Errors
///
/// A human-readable message if `out` or a file in it can't be written.
pub fn write_bundle(out: &Path, bundle: &ClaimedBundle) -> Result<(), String> {
    put_bundle(out, bundle).map_err(|error| bundle_write_error(out, &error))
}

fn bundle_write_error(out: &Path, error: &io::Error) -> String {
    format!("could not write the bundle to {}: {error}", out.display())
}

/// Puts `bundle` into `out` all or nothing. Every other entry of `out` stays as it is.
///
/// # Errors
///
/// Returns an error if the certificate files cannot be staged or placed in `out`.
pub fn put_bundle(out: &Path, bundle: &ClaimedBundle) -> io::Result<()> {
    write_bundle_with(out, bundle, pleochroma_net::tls::write_private_key_pem)
}

/// [`put_bundle`] with the private-key writer as a parameter, so a test can make the last
/// file fail after the first two were staged.
fn write_bundle_with(
    out: &Path,
    bundle: &ClaimedBundle,
    write_key: impl FnOnce(&Path, &str) -> Result<(), String>,
) -> io::Result<()> {
    BundleAccess::acquire(out)?.put_with(bundle, write_key)
}

/// Checks the bundle's destination entries and tries saving a protected key in `folder`
/// without leaving anything behind.
///
/// Ask before a code is redeemed: it works once.
///
/// # Errors
///
/// The reason why no certificate can be saved there.
pub fn check_bundle_folder(folder: &Path) -> Result<(), String> {
    check_bundle_folder_with(folder, |key| {
        pleochroma_net::tls::write_private_key_pem(key, "")
    })
}

/// [`check_bundle_folder`] with the private-key writer as a parameter. The folder may not be
/// there yet and is not made here, so the try runs in the nearest one that exists.
fn check_bundle_folder_with(
    folder: &Path,
    write_key: impl FnOnce(&Path) -> Result<(), String>,
) -> Result<(), String> {
    {
        let _access = BundleAccess::acquire(folder).map_err(|error| error.to_string())?;
        check_file_set(folder, BUNDLE).map_err(|error| error.to_string())?;
    }
    let found = existing_ancestor(folder).map_err(|error| error.to_string())?;
    let stage = StagedFolder::in_folder(&found).map_err(|error| error.to_string())?;
    write_key(&stage.path().join(pki::CLIENT_KEY_FILE))
}

/// Finishes a certificate that a crash left half in place. A failure is logged.
pub fn recover_bundle(folder: &Path) {
    if let Err(error) = BundleAccess::acquire(folder).and_then(|access| access.recover()) {
        tracing::warn!(path = %folder.display(), %error, "could not recover the certificate bundle");
    }
}

#[cfg(test)]
mod tests;
