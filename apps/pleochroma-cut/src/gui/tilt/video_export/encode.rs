//! Encodes only the verified frame sequence and publishes complete files without replacement.

mod color;
mod ffmpeg;
mod gif;
#[cfg(test)]
mod progress_tests;
mod readme;
mod status;
#[cfg(test)]
mod tests;

use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

use pleochroma::color::ColorSpace;
use pleochroma_formats::native::design::{MAX_FILE_STEM_CHARS, portable_file_stem};
use pleochroma_render_jobs::paths::reserve_unique_file;

pub(in crate::gui) use self::ffmpeg::{Mp4Support, mp4_support};
pub(in crate::gui::tilt::video_export) use self::{color::VideoColor, readme::write_readme};
use self::{ffmpeg::mux_mp4, gif::mux_gif};
use super::params;
use crate::publish::{PublishError, Published, StagedFile, stage_in_folder_of};

/// The longest path programs on Windows open, without the closing zero.
const MAX_OPEN_PATH: usize = 259;

/// The finished frames and what the video made of them shall be.
#[derive(Clone, Copy)]
pub(in crate::gui) struct EncodeJob<'a> {
    /// The folder the video is written into.
    pub out_dir: &'a Path,
    /// One entry for each frame, in order.
    pub frame_paths: &'a [PathBuf],
    /// Frames per second of the video.
    pub fps: u32,
    /// The width and height of every frame.
    pub size: (u32, u32),
    /// The color space of the frames' pixels.
    pub color_space: ColorSpace,
    /// The file stem of the video, cut where the path would be too long to open.
    pub out_name: &'a str,
}

#[derive(Debug)]
pub(in crate::gui) enum EncodeOutcome {
    Mp4 {
        path: PathBuf,
        /// The size of the file, when it is smaller than the frames.
        reduced_to: Option<(u32, u32)>,
    },
    Gif {
        path: PathBuf,
        mp4_failure_reason: Option<String>,
    },
    FramesOnly {
        error: String,
    },
    Cancelled,
}

impl EncodeOutcome {
    /// Whether the PNG frames hold something that the written video does not: true for
    /// everything but an MP4 in the size of the frames.
    pub(in crate::gui) const fn needs_the_frames(&self) -> bool {
        !matches!(
            self,
            Self::Mp4 {
                reduced_to: None,
                ..
            }
        )
    }
}

/// The stem of the video file `name` in `folder`, cut so that the whole path can be opened.
///
/// `folder` is absolute. Lengths count UTF-16 units, as Windows does.
fn video_stem(folder: &Path, name: &str) -> String {
    // The separator, the extension and a number such as " (12)".
    const AROUND: usize = 1 + 4 + 5;
    const SMALLEST: usize = 8;
    let units = folder.to_string_lossy().encode_utf16().count();
    let room = MAX_OPEN_PATH.saturating_sub(units + AROUND);
    let mut used = 0;
    let cut: String = name
        .chars()
        .take_while(|c| {
            used += c.len_utf16();
            used <= room
        })
        .collect();
    let stem = portable_file_stem(&cut, MAX_FILE_STEM_CHARS);
    if room < SMALLEST || stem.is_empty() {
        "video".to_owned()
    } else {
        stem
    }
}

fn staged_output(
    requested: &Path,
    cancel: &AtomicBool,
    write: impl FnOnce(&mut StagedFile) -> Result<(), String>,
) -> Result<PathBuf, String> {
    staged_output_with(requested, cancel, write, StagedFile::publish_new)
}

fn staged_output_with(
    requested: &Path,
    cancel: &AtomicBool,
    write: impl FnOnce(&mut StagedFile) -> Result<(), String>,
    place: impl Fn(StagedFile, &Path) -> Result<Published, PublishError>,
) -> Result<PathBuf, String> {
    let failed = |error: &dyn std::fmt::Display| format!("{}: {error}", requested.display());
    let mut stage = stage_in_folder_of(requested).map_err(|error| failed(&error))?;
    write(&mut stage).map_err(|error| failed(&error))?;
    let mut taken = Vec::new();
    loop {
        if cancelled(cancel) {
            return Err("Video encoding was cancelled".into());
        }
        let target = reserve_unique_file(requested, &taken, &|path| {
            fs::symlink_metadata(path).is_ok()
        });
        match place(stage, &target) {
            Ok(_) => return Ok(target),
            Err(refused) => {
                let (error, back) = refused.into_parts();
                if error.kind() != io::ErrorKind::AlreadyExists {
                    return Err(failed(&error));
                }
                taken.push(target);
                stage = back;
            }
        }
    }
}

fn cancelled(cancel: &AtomicBool) -> bool {
    cancel.load(Ordering::Relaxed)
}

/// Joins the frames of `job` into an MP4, or a GIF when there is none.
///
/// `progress` gets the share (0..=1) of the frames that are encoded. It starts at 0 again when
/// the GIF takes over from a failed MP4. `support` is asked now, after the frames, so that an
/// ffmpeg installed in the meantime is used.
pub(in crate::gui) fn encode(
    job: &EncodeJob<'_>,
    cancel: &AtomicBool,
    support: fn() -> Mp4Support,
    progress: &mut dyn FnMut(f32),
) -> EncodeOutcome {
    if cancelled(cancel) {
        return EncodeOutcome::Cancelled;
    }
    let Some(color) = VideoColor::of(job.color_space) else {
        return EncodeOutcome::FramesOnly {
            error: "ACEScg pictures cannot be made into a video.".into(),
        };
    };
    encode_with_muxer(job, color, cancel, support(), progress)
}

fn encode_with_muxer(
    job: &EncodeJob<'_>,
    color: VideoColor,
    cancel: &AtomicBool,
    support: Mp4Support,
    progress: &mut dyn FnMut(f32),
) -> EncodeOutcome {
    let EncodeJob {
        out_dir,
        frame_paths,
        size,
        out_name,
        ..
    } = *job;
    if frame_paths.is_empty() {
        return EncodeOutcome::FramesOnly {
            error: "There are no frames to encode".into(),
        };
    }
    let folder = std::path::absolute(out_dir).unwrap_or_else(|_| out_dir.to_path_buf());
    let stem = video_stem(&folder, out_name);
    let mp4_path = out_dir.join(format!("{stem}.mp4"));
    let mp4_failure_reason = if support == Mp4Support::Ready {
        progress(0.0);
        match staged_output(&mp4_path, cancel, |stage| {
            mux_mp4(job, color, stage, cancel, progress)
        }) {
            Ok(path) => {
                let written = params::playable_size(size.0, size.1);
                return EncodeOutcome::Mp4 {
                    path,
                    reduced_to: (written != size).then_some(written),
                };
            }
            Err(_) if cancelled(cancel) => return EncodeOutcome::Cancelled,
            Err(error) => Some(error),
        }
    } else {
        (support == Mp4Support::NoEncoder).then(|| "it has no H.264 encoder (libx264)".to_owned())
    };
    let gif_path = out_dir.join(format!("{stem}.gif"));
    progress(0.0);
    match staged_output(&gif_path, cancel, |stage| {
        mux_gif(job, stage, || cancelled(cancel), progress)
    }) {
        Ok(path) => EncodeOutcome::Gif {
            path,
            mp4_failure_reason,
        },
        Err(_) if cancelled(cancel) => EncodeOutcome::Cancelled,
        Err(error) => {
            let reason = mp4_failure_reason.unwrap_or_else(|| "ffmpeg is not there".into());
            EncodeOutcome::FramesOnly {
                error: format!("MP4: {reason}. GIF: {error}"),
            }
        }
    }
}
