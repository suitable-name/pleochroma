//! The folder of a video that nobody can continue: what it wrote is remembered in memory.

use std::{cell::RefCell, io, path::Path};

use pleochroma_net::atomic_write::Published;
use pleochroma_render_jobs::job::new_job_token;

use super::VideoFolder;

/// How a folder remembers which frames are its own.
pub(super) enum Keeping {
    /// A render job: receipts and manifests on disk, so that it can go on later.
    ForLater,
    /// A video of this run only: what it wrote is remembered here.
    ThisRun(RefCell<Vec<Published>>),
}

impl VideoFolder {
    /// Claims a free folder for a video of this run only.
    ///
    /// The name is found as by [`Self::acquire_unique`]. Only the marker is written, without a
    /// disk sync; it keeps a render job from taking the folder while the video runs.
    pub(in crate::gui) fn for_one_run(candidate: &Path) -> io::Result<Self> {
        crate::gui::window_thread::note_blocking("claim a video folder");
        let root = Self::create_unique(candidate, &[])?;
        Self::claim(
            &root,
            &new_job_token(),
            Keeping::ThisRun(RefCell::new(Vec::new())),
        )
    }
}
