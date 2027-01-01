//! Gives every frame number of a kept sequence its file.
//!
//! While a video is made, a repeated picture has no file of its own: ffmpeg gets the pictures by
//! path, and a path can come twice. The numbered copies are made at the end, only when the frames
//! stay. A copy of a render job gets its receipt first, because a receipt is the only proof by
//! which a later run may remove a frame.

use std::{fs, io, path::Path};

use pleochroma_net::atomic_write::Published;

use super::{
    super::{frames::frame_path, params::FramePlan},
    Keeping, OwnedFrames,
    records::record_path,
};
use crate::publish::link_or_copy_new;

impl OwnedFrames<'_> {
    /// Makes the file of every repeated frame of `plan` that has none, as a link to its picture
    /// where the drive allows it.
    ///
    /// A file that is at a number already stays as it is.
    ///
    /// # Errors
    ///
    /// A picture that is gone, or a copy that cannot be written.
    pub(in crate::gui) fn lay_out(&self, plan: &FramePlan) -> io::Result<()> {
        let total = plan.total();
        for index in (0..total).filter(|&index| plan.is_repeat(index)) {
            let picture = frame_path(&self.dir, plan.picture_of(index), total);
            let copy = frame_path(&self.dir, index, total);
            if is_there(&copy)? {
                continue;
            }
            match &self.folder.keeping {
                Keeping::ForLater => {
                    if self.prove_copy(&picture, &copy)? {
                        link_or_copy_new(&picture, &copy)?;
                    }
                }
                Keeping::ThisRun(written) => {
                    link_or_copy_new(&picture, &copy)?;
                    written.borrow_mut().push(Published::observe(copy)?);
                }
            }
        }
        Ok(())
    }

    /// Records `copy` as the picture at `picture`, without a disk sync.
    ///
    /// `false`: the name of the receipt is taken by a file that does not prove this copy, which
    /// is then not made.
    fn prove_copy(&self, picture: &Path, copy: &Path) -> io::Result<bool> {
        let record = self
            .receipt(picture)?
            .ok_or_else(|| io::Error::other("The earlier frame has no record"))?;
        if is_there(&record_path(copy)?)? {
            return Ok(self
                .folder
                .own_receipt(copy, self.number)?
                .is_some_and(|own| own.len == record.len && own.hash == record.hash));
        }
        self.write_receipt(copy, record.len, record.hash, None, false)?;
        Ok(true)
    }
}

/// Whether something is at `path`; a link is not followed.
fn is_there(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}
