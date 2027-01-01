//! How the vertical pass publishes its files.
//!
//! - A derived text file (log, camera commands, captions) is written with `write_atomic`.
//! - A video is encoded into a [`StagedFile`] beside `<name>.mp4` and replaces it only after the
//!   encoder succeeded, so a failed encoder leaves the video before it untouched. A finished
//!   video that cannot replace the old one is never deleted: it stays as `<name>.new.mp4`.
//! - Both are synced to disk before the rename.
//!
//! No window and no process: the encoder is a closure, so the tests drive the production path.

use pleochroma_net::atomic_write::{PublishError, Published, StagedFile, write_atomic};
use std::{
    io,
    path::{Path, PathBuf},
};

/// Writes `text` as the file `name` of `dir`, all or nothing.
///
/// # Errors
///
/// The file cannot be written or put in place; a file already there is untouched then.
pub fn write_text(dir: &Path, name: &str, text: &str) -> Result<(), String> {
    write_atomic(&dir.join(name), text.as_bytes())
        .map_err(|error| format!("cannot write {name}: {error}"))
}

/// Makes the video `<name>.mp4` of `dir`.
///
/// An empty stage file is made in `dir` and `encode` is handed its name (relative to `dir`) to
/// overwrite; only when the encoder succeeds the stage replaces `<name>.mp4`. A failed encoder
/// leaves the old video as it was and no partial file.
///
/// # Errors
///
/// No stage file can be made, the encoder's own error, or the video cannot replace the old one;
/// the message then names the file the finished video stays in.
pub fn finish_video(
    dir: &Path,
    name: &str,
    encode: impl FnOnce(&str) -> Result<(), String>,
) -> Result<PathBuf, String> {
    let output = dir.join(format!("{name}.mp4"));
    let mut stage = StagedFile::beside(&output)
        .map_err(|error| format!("cannot reserve a file for {name}.mp4: {error}"))?;
    // Clears partial videos of a crashed run; a failure to do so costs this pass nothing.
    let _ = stage.remove_abandoned_siblings();
    stage.release();
    let part = file_name_of(stage.path());
    encode(&part)?;
    put_in_place(stage, dir, name).map_err(|refused| refused.message)
}

/// A finished video that could not take the name of the old one.
pub(crate) struct RefusedVideo {
    /// The name the finished video has now.
    pub kept: String,
    /// The sentence that says so.
    pub message: String,
}

/// Puts the finished video in place as `<name>.mp4` of `dir`; when that is refused, keeps it as
/// `<name>.new.mp4`.
///
/// # Errors
///
/// The name of the kept file, with the reason.
pub(crate) fn put_in_place(
    stage: StagedFile,
    dir: &Path,
    name: &str,
) -> Result<PathBuf, RefusedVideo> {
    let output = dir.join(format!("{name}.mp4"));
    match stage.replace(&output) {
        Ok(_) => Ok(output),
        Err(refused) => {
            let (error, finished) = refused.into_parts();
            let kept = keep_beside(finished, dir, name, StagedFile::publish_new);
            let message = format!(
                "cannot replace {name}.mp4: {error}. The finished video is {kept}; close the \
                 program that uses the old one and rename it"
            );
            Err(RefusedVideo { kept, message })
        }
    }
}

/// Keeps a finished video that could not replace `<name>.mp4`, and returns the name it has.
///
/// `publish` puts it at `<name>.new.mp4`, or at the next free `<name>.new-<number>.mp4`. On any
/// other failure the stage file itself is kept.
pub(crate) fn keep_beside(
    mut stage: StagedFile,
    dir: &Path,
    name: &str,
    mut publish: impl FnMut(StagedFile, &Path) -> Result<Published, PublishError>,
) -> String {
    let mut number = 1_u32;
    loop {
        let kept = if number == 1 {
            format!("{name}.new.mp4")
        } else {
            format!("{name}.new-{number}.mp4")
        };
        let Err(refused) = publish(stage, &dir.join(&kept)) else {
            return kept;
        };
        let (error, returned) = refused.into_parts();
        if error.kind() != io::ErrorKind::AlreadyExists {
            return file_name_of(&returned.keep());
        }
        stage = returned;
        number += 1;
    }
}

/// The last part of `path` as text.
fn file_name_of(path: &Path) -> String {
    path.file_name()
        .map_or_default(|name| name.to_string_lossy().into_owned())
}
