//! Where a recorder writes, and how its video, captions and chapters take their names together.
//!
//! The recorder writes into a [`StagedFile`] beside the video; its captions and chapters take
//! names beside that stage. When all three are there the video replaces the old one first, since
//! it is the one a player holds open, and the two texts follow. A finished video that cannot take
//! its name stays as `<name>.new.mp4`, with its texts beside it.

use crate::video_publish::put_in_place;
use pleochroma_net::atomic_write::{StagedFile, is_stage_name, write_atomic};
use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

/// The files of one recording, by what follows the stem.
pub const RECORDING_FILES: [&str; 3] = ["mp4", "srt", "chapters.txt"];

/// The two text files of a recording: what an error calls each, and what follows the stem.
const TEXTS: [(&str, &str); 2] = [("captions", "srt"), ("chapters", "chapters.txt")];

/// How old a file a killed recorder left has to be before it is removed.
const ABANDONED_AFTER: Duration = Duration::from_hours(24);

/// Where a recorder writes until its video, captions and chapters are complete.
pub struct RecordingStage {
    stage: Option<StagedFile>,
    path: PathBuf,
    output: PathBuf,
    /// The video stays under the stage's name, so the texts beside it are its own.
    keeps_texts: bool,
}

impl RecordingStage {
    /// Reserves a stage beside `output`, the MP4 the recording is for.
    ///
    /// # Errors
    ///
    /// The folder of `output` cannot be made or takes no file.
    pub fn beside(output: &Path) -> Result<Self, String> {
        let refused = |error: std::io::Error| {
            format!("cannot reserve a file for {}: {error}", file_name_of(output))
        };
        let folder = folder_of(output);
        fs::create_dir_all(folder).map_err(refused)?;
        let mut stage = StagedFile::beside(output).map_err(refused)?;
        // Clears the stages of a crashed run; a failure to do so costs this recording nothing.
        let _ = stage.remove_abandoned_siblings();
        stage.release();
        drop_abandoned_leftovers(folder, SystemTime::now());
        let path = stage.path().to_path_buf();
        Ok(Self {
            stage: Some(stage),
            path,
            output: output.to_path_buf(),
            keeps_texts: false,
        })
    }

    /// The file the recorder writes its video to.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The MP4 the recording is for.
    #[must_use]
    pub fn output(&self) -> &Path {
        &self.output
    }

    /// Puts the video, the captions and the chapters in place of the old ones.
    ///
    /// # Errors
    ///
    /// A text of the recording cannot be read (nothing is replaced then); the video cannot
    /// replace the old one (it is kept beside it); or a text cannot take its name, and then no
    /// old text of that name stays.
    pub fn publish(mut self) -> Result<(), String> {
        let mut texts = Vec::with_capacity(TEXTS.len());
        for (what, extension) in TEXTS {
            let bytes = fs::read(self.path.with_extension(extension))
                .map_err(|error| format!("cannot read the {what} of the recording: {error}"))?;
            texts.push((extension, bytes));
        }
        let Some(stage) = self.stage.take() else {
            return Err("the recording is published already".to_owned());
        };
        let folder = folder_of(&self.output);
        let name = self
            .output
            .file_stem()
            .map_or_default(|stem| stem.to_string_lossy().into_owned());
        if let Err(refused) = put_in_place(stage, folder, &name) {
            let kept = folder.join(&refused.kept);
            for (extension, bytes) in &texts {
                // The message names the video; a text that cannot be written beside it changes
                // nothing about that.
                let _ = write_atomic(&kept.with_extension(extension), bytes);
            }
            self.keeps_texts = is_stage_name(&refused.kept);
            return Err(refused.message);
        }
        let mut failed = Vec::new();
        for (extension, bytes) in &texts {
            let target = self.output.with_extension(extension);
            if let Err(error) = write_atomic(&target, bytes) {
                // An old text must not stay beside the new video.
                let _ = fs::remove_file(&target);
                failed.push(format!(
                    "{} could not be written: {error}",
                    file_name_of(&target)
                ));
            }
        }
        if failed.is_empty() {
            Ok(())
        } else {
            Err(format!("the video is new, but {}", failed.join("; ")))
        }
    }
}

impl Drop for RecordingStage {
    fn drop(&mut self) {
        if self.keeps_texts {
            return;
        }
        for (_, extension) in TEXTS {
            // A text the recorder never wrote is no error.
            let _ = fs::remove_file(self.path.with_extension(extension));
        }
    }
}

/// Whether `name` is a file a recorder leaves beside a stage: `<stage>.part`, or the stage's
/// captions or chapters.
pub(crate) fn is_leftover(name: &str) -> bool {
    name.strip_suffix(".part").is_some_and(is_stage_name)
        || TEXTS.iter().any(|(_, extension)| {
            name.strip_suffix(extension)
                .and_then(|rest| rest.strip_suffix('.'))
                .is_some_and(|stem| is_stage_name(&format!("{stem}.part")))
        })
}

/// Removes the files a killed recorder left in `folder` more than a day before `now`.
///
/// Such a video can be hundreds of megabytes, and the sweep of the stages knows only the stage's
/// own name. Every error is passed over.
pub(crate) fn drop_abandoned_leftovers(folder: &Path, now: SystemTime) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        if !is_leftover(&entry.file_name().to_string_lossy()) {
            continue;
        }
        let old_file = entry.metadata().is_ok_and(|metadata| {
            metadata.is_file()
                && metadata
                    .modified()
                    .ok()
                    .and_then(|modified| now.duration_since(modified).ok())
                    .is_some_and(|age| age > ABANDONED_AFTER)
        });
        if old_file {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// The folder `output` lies in.
fn folder_of(output: &Path) -> &Path {
    output
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
}

/// The last part of `path` as text.
fn file_name_of(path: &Path) -> String {
    path.file_name()
        .map_or_default(|name| name.to_string_lossy().into_owned())
}
