//! Removes this job's own frames from the generations that no run can use again.

use std::{
    fs, io,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

use pleochroma_net::atomic_write::Published;

use super::{GENERATION_FILE, REVISION_FILE, VideoFolder, record_path, remove_proven};

impl VideoFolder {
    /// Removes this job's own frames from every generation older than `newest`: no run can use
    /// them again. A frame is this job's own when a receipt of its generation names it and has
    /// its length and hash; every other file stays. `stop` ends it between two frames; the next
    /// run goes on.
    pub(in crate::gui) fn drop_superseded(
        &self,
        newest: u64,
        stop: &AtomicBool,
    ) -> io::Result<()> {
        self.drop_superseded_with(newest, stop, &Published::withdraw)
    }

    /// [`Self::drop_superseded`] with `remove` in place of the removal of a proven picture.
    pub(super) fn drop_superseded_with(
        &self,
        newest: u64,
        stop: &AtomicBool,
        remove: &dyn Fn(&Published) -> io::Result<bool>,
    ) -> io::Result<()> {
        let mut failed = None;
        for (dir, number) in self.numbered()? {
            // A folder that is not proven to be ours is left as it is.
            if number >= newest || !matches!(self.matches_generation(&dir, number), Ok(true)) {
                continue;
            }
            if let Err(error) = self.clear_generation(&dir, number, stop, remove) {
                failed.get_or_insert(error);
            }
        }
        failed.map_or(Ok(()), Err)
    }

    /// Removes the proven frames of generation `number` in `dir`, then the folder when only its
    /// record files are left. An error at one frame keeps it and the walk goes on; the first
    /// error is returned.
    fn clear_generation(
        &self,
        dir: &Path,
        number: u64,
        stop: &AtomicBool,
        remove: &dyn Fn(&Published) -> io::Result<bool>,
    ) -> io::Result<()> {
        let mut frames = Vec::new();
        for entry in fs::read_dir(dir)? {
            let name = entry?.file_name();
            if let Some(frame) = name
                .to_str()
                .and_then(|name| name.strip_prefix('.')?.strip_suffix(".record.json"))
            {
                frames.push(dir.join(frame));
            }
        }
        let mut failed = None;
        for frame in frames {
            if stop.load(Ordering::Relaxed) {
                return failed.map_or(Ok(()), Err);
            }
            if let Err(error) = self.drop_frame(&frame, number, remove) {
                failed.get_or_insert(error);
            }
        }
        // The root holds the video and the owner marker; it is never removed.
        if number > 0
            && !stop.load(Ordering::Relaxed)
            && let Err(error) = remove_emptied(dir)
        {
            failed.get_or_insert(error);
        }
        failed.map_or(Ok(()), Err)
    }

    /// Removes one frame of generation `number` and its receipt, when the receipt proves it.
    fn drop_frame(
        &self,
        frame: &Path,
        number: u64,
        remove: &dyn Fn(&Published) -> io::Result<bool>,
    ) -> io::Result<()> {
        let Some(record) = self.own_receipt(frame, number)? else {
            return Ok(());
        };
        match remove_proven(frame, &record, remove) {
            Ok(true) => fs::remove_file(record_path(frame)?),
            Ok(false) => Ok(()),
            // There is no picture, so the receipt describes nothing.
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                fs::remove_file(record_path(frame)?)
            }
            Err(error) => Err(error),
        }
    }
}

/// Removes a generation's folder in which only its two record files are left.
fn remove_emptied(dir: &Path) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let record = name.to_str() == Some(REVISION_FILE) || name.to_str() == Some(GENERATION_FILE);
        if !record || !entry.file_type()?.is_file() {
            return Ok(());
        }
    }
    // The manifest goes last: without it the folder would no longer be known as ours.
    for name in [REVISION_FILE, GENERATION_FILE] {
        match fs::remove_file(dir.join(name)) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    match fs::remove_dir(dir) {
        Err(error) if error.kind() != io::ErrorKind::DirectoryNotEmpty => Err(error),
        _ => Ok(()),
    }
}
