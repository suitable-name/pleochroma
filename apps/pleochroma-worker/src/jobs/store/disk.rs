//! The file operations of the store that can fail and leave something behind: removals,
//! sizes and state writes.
//!
//! A removal that fails is reported, never ignored: the caller keeps the file counted and
//! tries again (see `cleanup`). A path with no file at it, or with a folder (which the store
//! never writes as a job's file and which holds no counted bytes), counts as removed.

use super::{
    JobError,
    state_file::{
        Record, asset_file_name, checkpoint_file_name, job_file_name, persist, removing_file_name,
        result_file_name, state_file_name,
    },
};
use crate::blocks::atomic_write::sync_dir;
use pleochroma_net::messages::{JobId, job_id_hex};
use pleochroma_render_jobs::JobState;
use std::{
    fs, io,
    path::{Path, PathBuf},
};

/// What stands at a path.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Size {
    /// Nothing.
    #[default]
    Absent,
    /// A regular file of this many bytes.
    File(u64),
    /// Something that is not a regular file.
    Other,
}

impl Size {
    /// The bytes a file here holds (`0` without a file).
    pub(super) const fn bytes(self) -> u64 {
        match self {
            Self::File(bytes) => bytes,
            Self::Absent | Self::Other => 0,
        }
    }
}

/// The job folder as the store changes it.
#[derive(Debug, Clone)]
pub(super) struct Disk {
    dir: PathBuf,
    /// The failures and pauses a test asks of this one store.
    #[cfg(test)]
    pub(super) faults: std::sync::Arc<faults::Faults>,
}

impl Disk {
    pub(super) fn new(dir: &Path) -> Self {
        Self {
            dir: dir.to_path_buf(),
            #[cfg(test)]
            faults: std::sync::Arc::default(),
        }
    }

    pub(super) fn dir(&self) -> &Path {
        &self.dir
    }

    /// Removes the file `name`; `Ok` when no file is left there.
    pub(super) fn remove(&self, name: &str) -> io::Result<()> {
        let path = self.dir.join(name);
        #[cfg(test)]
        self.faults.check(faults::Fault::Remove, name)?;
        match fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(_) if fs::symlink_metadata(&path).is_ok_and(|meta| meta.is_dir()) => Ok(()),
            Err(error) => {
                tracing::warn!("jobs: could not remove {name}: {error}");
                Err(error)
            }
        }
    }

    /// What stands at `name`.
    ///
    /// # Errors
    ///
    /// The I/O error when that cannot be told; it says nothing about the file.
    pub(super) fn size(&self, name: &str) -> io::Result<Size> {
        #[cfg(test)]
        self.faults.check(faults::Fault::Metadata, name)?;
        match fs::metadata(self.dir.join(name)) {
            Ok(meta) if meta.is_file() => Ok(Size::File(meta.len())),
            Ok(_) => Ok(Size::Other),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Size::Absent),
            Err(error) => Err(error),
        }
    }

    /// The bytes of the file `name`, or `known` when they cannot be read now.
    pub(super) fn bytes_or(&self, name: &str, known: u64) -> u64 {
        self.size(name).map_or(known, Size::bytes)
    }

    /// Writes the state file of job `id`, all or nothing.
    ///
    /// # Errors
    ///
    /// [`JobError::Io`] when the file cannot be written.
    pub(super) fn persist(&self, id: &JobId, record: &Record) -> Result<(), JobError> {
        #[cfg(test)]
        self.faults
            .check(faults::Fault::Write, &state_file_name(id))
            .map_err(|error| JobError::Io(format!("could not save the job state: {error}")))?;
        persist(&self.dir, id, record)
    }

    /// Commits the removal of job `id`: its state file is renamed to the name of a job being
    /// deleted (see `cleanup`). A job without a state file has nothing that could bring it
    /// back.
    ///
    /// # Errors
    ///
    /// The rename that failed; the removal is then not committed.
    pub(super) fn mark_removing(&self, id: &JobId) -> io::Result<()> {
        let state = state_file_name(id);
        #[cfg(test)]
        self.faults.check(faults::Fault::Rename, &state)?;
        let marked = self.dir.join(removing_file_name(id));
        match fs::rename(self.dir.join(state), marked) {
            Ok(()) => {
                // The rename stands for this process and the next; only a power loss could
                // still undo it.
                if let Err(error) = sync_dir(&self.dir) {
                    tracing::warn!("jobs: could not sync the job folder: {error}");
                }
                Ok(())
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
        }
    }

    /// Removes every file of job `id`. The state file, under either of its names, goes last,
    /// and only once the others are gone, so whatever is left still has its owner on disk
    /// after a restart.
    ///
    /// # Errors
    ///
    /// The first removal that failed; every other file was still tried.
    pub(super) fn remove_job_files(&self, id: &JobId) -> io::Result<()> {
        let mut failed = None;
        for name in [
            job_file_name(id),
            result_file_name(id),
            asset_file_name(id),
            checkpoint_file_name(id),
        ] {
            if let Err(error) = self.remove(&name) {
                failed.get_or_insert(error);
            }
        }
        if let Some(error) = failed {
            return Err(error);
        }
        self.remove(&state_file_name(id))?;
        self.remove(&removing_file_name(id))
    }

    /// Removes what the ended job `id` no longer needs: its HDR map, its checkpoint and, unless
    /// it is done, a picture that was never published. A file that stays keeps its bytes on
    /// `record`, which is then marked as having a leftover.
    pub(super) fn release(&self, id: &JobId, record: &mut Record) {
        let mut leftover = false;
        let map = asset_file_name(id);
        if self.remove(&map).is_ok() {
            record.asset_len = 0;
        } else {
            record.asset_len = self.bytes_or(&map, record.asset_len);
            leftover = true;
        }
        leftover |= self.remove(&checkpoint_file_name(id)).is_err();
        if record.state != JobState::Done {
            leftover |= !self.drop_unpublished(id, record);
        }
        record.leftover = leftover;
        if leftover {
            tracing::warn!(
                "jobs: job {} left a file behind; its removal is retried",
                job_id_hex(id)
            );
        }
    }

    /// Removes the picture of a job that has none published. `false` when it stays, and is then
    /// counted on `record`.
    pub(super) fn drop_unpublished(&self, id: &JobId, record: &mut Record) -> bool {
        let picture = result_file_name(id);
        let removed = self.remove(&picture).is_ok();
        record.unpublished_len = if removed {
            0
        } else {
            self.bytes_or(&picture, record.unpublished_len)
        };
        removed
    }
}

/// Per-store failures and pauses for tests.
#[cfg(test)]
pub(super) mod faults {
    use std::{
        collections::{BTreeMap, BTreeSet},
        io,
        sync::Mutex,
    };

    /// The operation that fails.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    pub(in crate::jobs) enum Fault {
        Remove,
        Metadata,
        Write,
        Rename,
    }

    /// Where an operation can be paused.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    pub(in crate::jobs) enum Point {
        /// Between writing a picture and publishing it.
        Written,
        /// Before the state file of an ended job is written.
        Commit,
        /// Between choosing a result and reading its bytes.
        Read,
        /// Between committing a removal and removing the files.
        Removing,
        /// After a submission reserved its room.
        Reserved,
        /// When an eviction finds its victim being removed by another thread; passed
        /// under the store lock, so the pause must not call the store.
        Waiting,
    }

    type Pause = Box<dyn FnOnce() + Send>;

    #[derive(Default)]
    pub(in crate::jobs) struct Faults {
        failing: Mutex<BTreeSet<(Fault, String)>>,
        pauses: Mutex<BTreeMap<Point, Pause>>,
    }

    impl std::fmt::Debug for Faults {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("Faults")
        }
    }

    impl Faults {
        /// Makes `fault` fail for the file `name` until [`Self::clear`]; the file is untouched.
        pub(in crate::jobs) fn fail(&self, fault: Fault, name: &str) {
            crate::blocks::lock::lock(&self.failing).insert((fault, name.to_owned()));
        }

        pub(in crate::jobs) fn clear(&self) {
            crate::blocks::lock::lock(&self.failing).clear();
        }

        /// Runs `pause` once, at the next pass of `point`.
        pub(in crate::jobs) fn pause(&self, point: Point, pause: impl FnOnce() + Send + 'static) {
            crate::blocks::lock::lock(&self.pauses).insert(point, Box::new(pause));
        }

        pub(in crate::jobs) fn pass(&self, point: Point) {
            let pause = crate::blocks::lock::lock(&self.pauses).remove(&point);
            if let Some(pause) = pause {
                pause();
            }
        }

        pub(super) fn check(&self, fault: Fault, name: &str) -> io::Result<()> {
            let fails =
                crate::blocks::lock::lock(&self.failing).contains(&(fault, name.to_owned()));
            if fails {
                return Err(io::Error::other(format!("injected failure for {name}")));
            }
            Ok(())
        }
    }
}
