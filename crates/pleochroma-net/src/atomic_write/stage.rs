use std::{
    fmt,
    fs::{self, File, Metadata, OpenOptions, Permissions},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::atomic::Ordering,
    time::{SystemTime, UNIX_EPOCH},
};

use super::{FileVersion, TEMP_COUNTER, move_new, parent_of, place::same_entry, sync_dir};

/// Whether the stage and its destination folder are synced to disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Durability {
    Synced,
    Unsynced,
}

/// A file prepared beside its destination and removed on drop until published or kept.
#[derive(Debug)]
pub struct StagedFile {
    path: PathBuf,
    file: Option<File>,
    finished: bool,
    durability: Durability,
    private: bool,
    armed: bool,
}

impl StagedFile {
    /// Creates an empty stage beside the target. On Unix a stage for an existing regular
    /// target starts owner-only until replacement restores the target's permissions. A new
    /// destination uses ordinary access permissions.
    ///
    /// # Errors
    ///
    /// Returns an error if the stage cannot be created. Its parent must already exist.
    pub fn beside(target: &Path) -> io::Result<Self> {
        Self::create(target, false)
    }

    /// Creates an empty stage beside the target, with mode 0600 on Unix.
    ///
    /// # Errors
    ///
    /// Returns an error if the stage cannot be created. Its parent must already exist.
    pub fn private_beside(target: &Path) -> io::Result<Self> {
        Self::create(target, true)
    }

    fn create(target: &Path, private: bool) -> io::Result<Self> {
        let mut options = OpenOptions::new();
        options.read(true).write(true).create_new(true);
        #[cfg(unix)]
        if private || fs::symlink_metadata(target).is_ok_and(|entry| entry.is_file()) {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let (path, file) = first_free(parent_of(target), &mut stage_name, |path| {
            options.open(path)
        })?;
        Ok(Self {
            path,
            file: Some(file),
            finished: false,
            durability: Durability::Synced,
            private,
            armed: true,
        })
    }

    /// Returns the path of the prepared file.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Removes old staging entries beside this file, using its own timestamp as the clock.
    ///
    /// # Errors
    ///
    /// Returns an error if the stage timestamp or its parent cannot be read.
    pub fn remove_abandoned_siblings(&self) -> io::Result<usize> {
        super::folder::remove_abandoned_siblings(&self.path)
    }

    /// Borrows the file for writing while its handle is open.
    ///
    /// # Errors
    ///
    /// Returns an error once the file has been released or finished.
    pub fn file(&mut self) -> io::Result<&mut File> {
        self.file
            .as_mut()
            .ok_or_else(|| io::Error::other("the staged file is closed already"))
    }

    /// Writes all the bytes to the open stage.
    ///
    /// # Errors
    ///
    /// Returns an error if the stage is closed or the bytes cannot all be written.
    pub fn write_all(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.file()?.write_all(bytes)
    }

    /// Closes the handle so another program can write to the stage's path.
    pub fn release(&mut self) {
        drop(self.file.take());
    }

    /// Syncs and closes the prepared file. Repeating this has no effect.
    ///
    /// # Errors
    ///
    /// Returns an error if the stage is no longer a regular file we can finish,
    /// if a released stage cannot be reopened, or if syncing fails.
    pub fn finish(&mut self) -> io::Result<()> {
        if self.finished {
            return Ok(());
        }
        self.finish_with_permissions(None)
    }

    fn finish_with_permissions(&mut self, preserved: Option<Permissions>) -> io::Result<()> {
        let metadata = self.stage_metadata()?;
        let needs_sync = self.durability == Durability::Synced && !self.finished;
        let private = private_permissions(self.private, &metadata);
        let reopened = if self.file.is_some() {
            None
        } else if needs_sync {
            Some(OpenOptions::new().write(true).open(&self.path)?)
        } else if private.is_some() {
            Some(File::open(&self.path)?)
        } else if preserved.is_some() {
            File::open(&self.path).ok()
        } else {
            None
        };
        if let Some(file) = self.file.as_ref().or(reopened.as_ref()) {
            let opened = file.metadata()?;
            if !same_entry(&metadata, &opened) {
                self.armed = false;
                return Err(io::Error::other(
                    "the staged file changed before it could be finished",
                ));
            }
            if has_multiple_links(&opened) {
                self.armed = false;
                return Err(io::Error::other("the staged file has another hard link"));
            }
            if let Some(private) = private {
                file.set_permissions(private)?;
            } else if let Some(preserved) = preserved {
                let _ = file.set_permissions(preserved);
            }
            if needs_sync {
                file.sync_all()?;
            }
        }
        self.release();
        self.finished = true;
        Ok(())
    }

    fn stage_metadata(&mut self) -> io::Result<Metadata> {
        if !self.armed {
            return Err(io::Error::other("the staged file is no longer owned"));
        }
        let metadata = fs::symlink_metadata(&self.path)?;
        if !metadata.is_file() {
            self.armed = false;
            return Err(io::Error::other("the stage is not a regular file"));
        }
        if has_multiple_links(&metadata) {
            self.armed = false;
            return Err(io::Error::other("the staged file has another hard link"));
        }
        Ok(metadata)
    }

    /// Closes the file and keeps it at the returned path.
    #[must_use]
    pub fn keep(mut self) -> PathBuf {
        self.armed = false;
        std::mem::take(&mut self.path)
    }

    /// Skips syncing the file and its destination folder.
    ///
    /// Only for a file that is worthless after a crash, such as a frame of a
    /// video that nobody can continue.
    #[must_use]
    pub const fn unsynced(mut self) -> Self {
        self.durability = Durability::Unsynced;
        self
    }

    /// Puts the complete file at an unused destination.
    ///
    /// # Errors
    ///
    /// Returns the stage with the error if finishing or publishing fails.
    /// An occupied destination returns `AlreadyExists`.
    pub fn publish_new(self, target: &Path) -> Result<Published, PublishError> {
        self.publish_with(target, move_new, None)
    }

    /// Puts the complete file in place, replacing a file already there.
    ///
    /// # Errors
    ///
    /// Returns the stage with the error if finishing or renaming fails.
    pub fn replace(self, target: &Path) -> Result<Published, PublishError> {
        let permissions = if self.private {
            None
        } else {
            target_permissions(target)
        };
        self.publish_with(target, |from, to| fs::rename(from, to), permissions)
    }

    fn publish_with(
        mut self,
        target: &Path,
        place: impl FnOnce(&Path, &Path) -> io::Result<()>,
        preserved: Option<Permissions>,
    ) -> Result<Published, PublishError> {
        if let Err(error) = self.finish_with_permissions(preserved) {
            return Err(PublishError::new(error, self));
        }
        let staged_version = match self.stage_metadata() {
            Ok(metadata) => FileVersion::from_metadata(&metadata).ok(),
            Err(error) => return Err(PublishError::new(error, self)),
        };
        if let Err(error) = place(&self.path, target) {
            return Err(PublishError::new(error, self));
        }
        self.armed = false;

        let durable = self.durability == Durability::Synced && folder_synced(parent_of(target));
        let version = FileVersion::read(target).ok().flatten().filter(|current| {
            staged_version
                .as_ref()
                .is_some_and(|staged| staged.same_file(current))
        });
        Ok(Published {
            path: target.to_path_buf(),
            version,
            durable,
        })
    }
}

impl Drop for StagedFile {
    fn drop(&mut self) {
        self.release();
        if self.armed
            && let Err(error) = fs::remove_file(&self.path)
            && error.kind() != io::ErrorKind::NotFound
        {
            tracing::warn!(path = %self.path.display(), %error, "Could not remove the stage");
        }
    }
}

#[cfg(unix)]
fn target_permissions(target: &Path) -> Option<Permissions> {
    fs::symlink_metadata(target)
        .ok()
        .filter(Metadata::is_file)
        .map(|metadata| metadata.permissions())
}

#[cfg(not(unix))]
fn target_permissions(_target: &Path) -> Option<Permissions> {
    None
}

#[cfg(unix)]
fn private_permissions(private: bool, metadata: &Metadata) -> Option<Permissions> {
    use std::os::unix::fs::PermissionsExt;

    (private && metadata.permissions().mode() & 0o7777 != 0o600)
        .then(|| Permissions::from_mode(0o600))
}

#[cfg(not(unix))]
fn private_permissions(_private: bool, _metadata: &Metadata) -> Option<Permissions> {
    None
}

#[cfg(unix)]
fn has_multiple_links(metadata: &Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;

    metadata.nlink() > 1
}

#[cfg(not(unix))]
fn has_multiple_links(_metadata: &Metadata) -> bool {
    false
}

pub(super) fn first_free<T>(
    folder: &Path,
    next_name: &mut dyn FnMut() -> String,
    create: impl Fn(&Path) -> io::Result<T>,
) -> io::Result<(PathBuf, T)> {
    loop {
        let path = folder.join(next_name());
        match create(&path) {
            Ok(value) => return Ok((path, value)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
}

pub(super) fn stage_name() -> String {
    let pid = std::process::id();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.subsec_nanos());
    let counter = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    format!(".pleochroma-stage-{pid}-{nanos}-{counter}.part")
}

/// Recognizes the exact name pattern used for staging entries.
#[must_use]
pub fn is_stage_name(name: &str) -> bool {
    let Some(parts) = name
        .strip_prefix(".pleochroma-stage-")
        .and_then(|name| name.strip_suffix(".part"))
    else {
        return false;
    };
    let mut groups = parts.split('-');
    (0..3).all(|_| {
        groups.next().is_some_and(|group| {
            !group.is_empty() && group.bytes().all(|byte| byte.is_ascii_digit())
        })
    }) && groups.next().is_none()
}

/// The first of `folder` and its ancestors that exists ("." for an empty path).
///
/// # Errors
///
/// The error of looking at a folder, other than that it is not there.
pub fn existing_ancestor(folder: &Path) -> io::Result<PathBuf> {
    ancestor_metadata(folder, |_| Ok(())).map(|(path, _)| path)
}

/// Finds the nearest existing path. The caller can inspect a path reported missing before
/// the search continues, for example to reject a dangling link when planning a directory write.
pub(super) fn ancestor_metadata(
    folder: &Path,
    missing: impl Fn(&Path) -> io::Result<()>,
) -> io::Result<(PathBuf, Metadata)> {
    for ancestor in folder.ancestors() {
        let ancestor = if ancestor.as_os_str().is_empty() {
            Path::new(".")
        } else {
            ancestor
        };
        match fs::metadata(ancestor) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => missing(ancestor)?,
            Err(error) => return Err(error),
            Ok(meta) => return Ok((ancestor.to_path_buf(), meta)),
        }
    }
    Err(io::ErrorKind::NotFound.into())
}

/// Syncs a destination folder after publication, warning if it cannot be synced.
#[must_use]
pub fn folder_synced(folder: &Path) -> bool {
    match sync_dir(folder) {
        Ok(()) => true,
        Err(error) => {
            tracing::warn!(folder = %folder.display(), %error, "Could not sync the destination folder");
            false
        }
    }
}

/// A published or observed file and the information needed to identify it again.
#[derive(Debug)]
pub struct Published {
    path: PathBuf,
    version: Option<FileVersion>,
    durable: bool,
}

impl Published {
    /// Observes the regular file now at this path, without syncing it.
    ///
    /// # Errors
    ///
    /// Returns `NotFound` if the path is absent, or an error if it is unreadable
    /// or specifically names something other than a regular file.
    pub fn observe(path: PathBuf) -> io::Result<Self> {
        let version = FileVersion::read(&path)?.ok_or(io::ErrorKind::NotFound)?;
        Ok(Self {
            path,
            version: Some(version),
            durable: false,
        })
    }

    /// Returns the path at which the file was published or observed.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Returns the observed version, if the file could be identified.
    #[must_use]
    pub const fn version(&self) -> Option<&FileVersion> {
        self.version.as_ref()
    }

    /// Reports whether the file and destination folder were synced here.
    #[must_use]
    pub const fn is_durable(&self) -> bool {
        self.durable
    }

    /// Removes the file if it still matches this publication.
    ///
    /// Returns true if it was removed or is already gone, and false if the
    /// file at the path cannot be identified as this publication.
    ///
    /// # Errors
    ///
    /// Returns an error if the path cannot be checked or the matching file
    /// cannot be removed.
    pub fn withdraw(&self) -> io::Result<bool> {
        let Some(current) = FileVersion::read(&self.path)? else {
            return Ok(true);
        };
        if !self
            .version
            .as_ref()
            .is_some_and(|version| version.same_file(&current))
        {
            return Ok(false);
        }
        match fs::remove_file(&self.path) {
            Ok(()) => Ok(true),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(true),
            Err(error) => Err(error),
        }
    }
}

/// An error putting an entry in place, together with the stage for retry or recovery.
pub struct PublishError<S = StagedFile> {
    error: io::Error,
    stage: S,
}

impl<S> PublishError<S> {
    pub(super) const fn new(error: io::Error, stage: S) -> Self {
        Self { error, stage }
    }

    /// Constructs a publication failure for caller tests.
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub const fn for_test(error: io::Error, stage: S) -> Self {
        Self::new(error, stage)
    }

    /// Returns the kind of I/O failure.
    #[must_use]
    pub fn kind(&self) -> io::ErrorKind {
        self.error.kind()
    }

    /// Returns the I/O error and the stage for another attempt or recovery.
    #[must_use]
    pub fn into_parts(self) -> (io::Error, S) {
        (self.error, self.stage)
    }
}

impl<S> fmt::Display for PublishError<S> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.error, formatter)
    }
}

impl<S> fmt::Debug for PublishError<S> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PublishError")
            .field("error", &self.error)
            .finish_non_exhaustive()
    }
}

impl<S> std::error::Error for PublishError<S> {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.error)
    }
}

impl<S> From<PublishError<S>> for io::Error {
    fn from(error: PublishError<S>) -> Self {
        error.error
    }
}

#[cfg(test)]
mod tests;
