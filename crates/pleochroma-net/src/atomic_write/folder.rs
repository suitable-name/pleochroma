use std::{
    fs::{self, Metadata},
    io,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use super::{
    PublishError, folder_synced, is_stage_name, parent_of,
    place::same_entry,
    stage::{first_free, stage_name},
    sync_tree,
};

const ABANDONED_AFTER: Duration = Duration::from_hours(24);

/// A directory prepared beside its eventual destination.
#[derive(Debug)]
pub struct StagedFolder {
    path: PathBuf,
    armed: bool,
}

impl StagedFolder {
    /// Creates an empty staging directory in an existing parent directory.
    ///
    /// # Errors
    ///
    /// Returns an error if the staging directory cannot be created.
    pub fn in_folder(parent: &Path) -> io::Result<Self> {
        let (path, ()) = first_free(parent, &mut stage_name, |path| fs::create_dir(path))?;
        Ok(Self { path, armed: true })
    }

    /// Returns the staging directory for the caller to populate.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Syncs the prepared tree and publishes it at a new directory name.
    ///
    /// # Errors
    ///
    /// Returns the stage if the tree cannot be synced or put in place.
    /// An occupied destination returns `AlreadyExists`.
    pub fn publish_new(self, target: &Path) -> Result<(), PublishError<Self>> {
        self.publish_new_with(target, |from, to| fs::rename(from, to))
    }

    fn publish_new_with(
        mut self,
        target: &Path,
        rename: impl FnMut(&Path, &Path) -> io::Result<()>,
    ) -> Result<(), PublishError<Self>> {
        let result = sync_tree(&self.path).and_then(|()| place_folder(&self.path, target, rename));
        if let Err(error) = result {
            return Err(PublishError::new(error, self));
        }
        self.armed = false;
        let _ = folder_synced(parent_of(target));
        Ok(())
    }

    /// Removes old staging entries beside this directory, using its own timestamp as the clock.
    ///
    /// # Errors
    ///
    /// Returns an error if the stage timestamp or its parent cannot be read.
    pub fn remove_abandoned_siblings(&self) -> io::Result<usize> {
        remove_abandoned_siblings(&self.path)
    }
}

impl Drop for StagedFolder {
    fn drop(&mut self) {
        if self.armed
            && let Err(error) = fs::remove_dir_all(&self.path)
            && error.kind() != io::ErrorKind::NotFound
        {
            tracing::warn!(path = %self.path.display(), %error, "Could not remove the staging directory");
        }
    }
}

fn place_folder(
    staged: &Path,
    target: &Path,
    mut rename: impl FnMut(&Path, &Path) -> io::Result<()>,
) -> io::Result<()> {
    fs::create_dir(target)?;
    let reservation = fs::symlink_metadata(target)?;
    if !reservation.is_dir() {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    if rename(staged, target).is_ok() {
        return Ok(());
    }

    // Some filesystems reject a rename over an empty directory. remove_dir
    // refuses a nonempty one. The reservation must stay ours between the check
    // and removal, and the name must stay free until the retry.
    if !fs::symlink_metadata(target)
        .is_ok_and(|entry| entry.is_dir() && same_entry(&entry, &reservation))
        || fs::remove_dir(target).is_err()
    {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    match fs::symlink_metadata(target) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => rename(staged, target),
        Err(error) => Err(error),
        Ok(_) => Err(io::ErrorKind::AlreadyExists.into()),
    }
}

pub(super) fn remove_abandoned_siblings(own: &Path) -> io::Result<usize> {
    let now = fs::symlink_metadata(own)?.modified()?;
    sweep(parent_of(own), own, now)
}

fn sweep(folder: &Path, own: &Path, now: SystemTime) -> io::Result<usize> {
    let mut abandoned = Vec::new();
    for entry in fs::read_dir(folder)? {
        let Ok(entry) = entry else { continue };
        let path = entry.path();
        if path != own
            && entry.file_name().to_str().is_some_and(is_stage_name)
            && abandoned_metadata(&path, now).is_some()
        {
            abandoned.push(path);
        }
    }
    Ok(remove_each(&abandoned, |path| {
        let metadata = abandoned_metadata(path, now)
            .ok_or_else(|| io::Error::other("the stage is no longer abandoned"))?;
        if metadata.is_dir() {
            fs::remove_dir_all(path)
        } else {
            fs::remove_file(path)
        }
    }))
}

fn abandoned_metadata(path: &Path, now: SystemTime) -> Option<Metadata> {
    let metadata = fs::symlink_metadata(path).ok()?;
    let mut newest = metadata.modified().ok()?;
    if metadata.is_dir() {
        for entry in fs::read_dir(path).ok()? {
            let time = entry.ok()?.metadata().ok()?.modified().ok()?;
            newest = newest.max(time);
        }
    } else if !metadata.is_file() {
        return None;
    }
    is_abandoned(now, newest).then_some(metadata)
}

fn is_abandoned(now: SystemTime, newest: SystemTime) -> bool {
    now.duration_since(newest).is_ok_and(|age| age > ABANDONED_AFTER)
}

fn remove_each(abandoned: &[PathBuf], remove: impl Fn(&Path) -> io::Result<()>) -> usize {
    abandoned
        .iter()
        .filter(|path| match remove(path) {
            Ok(()) => true,
            Err(error) => {
                tracing::warn!(path = %path.display(), %error, "Could not remove an abandoned stage");
                false
            }
        })
        .count()
}

#[cfg(test)]
mod tests;
