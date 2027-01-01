//! What stays beside a finished tilt video, and what is said about it.
//!
//! The dialog's run and the render queue both end through [`settle_frames`], so the frames are
//! kept or deleted by one rule.

use std::{
    io,
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};

use super::{
    encode::{EncodeJob, EncodeOutcome, VideoColor, write_readme},
    frames::frame_path,
    ownership::OwnedFrames,
    params::FramePlan,
};

/// The frames that stay beside a finished video.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::gui) struct KeptFrames {
    /// The folder of the frames.
    pub dir: PathBuf,
    /// The instructions for making an MP4 of them, when there are some.
    pub readme: Option<PathBuf>,
}

/// Deletes the frames (`None`) or keeps them, as the outcome and the cutter's choice ask.
///
/// Frames that stay get every number of `plan`, and when no MP4 was made they get a
/// `README.txt`. Not for a cancelled encode.
///
/// # Errors
///
/// The sentence for the cutter: the frames could not be removed, or not be numbered.
pub(in crate::gui) fn settle_frames(
    owned: &OwnedFrames<'_>,
    job: &EncodeJob<'_>,
    outcome: &EncodeOutcome,
    keep: bool,
    plan: &FramePlan,
) -> Result<Option<KeptFrames>, String> {
    if !keep && !outcome.needs_the_frames() {
        // Every number, not the paths ffmpeg got: the copies of an earlier run go too.
        let total = plan.total();
        let paths: Vec<PathBuf> = (0..total)
            .map(|index| frame_path(owned.dir(), index, total))
            .collect();
        return match owned.discard(&paths) {
            Ok(()) => Ok(None),
            Err(error) => Err(format!(
                "Published {}, but could not remove owned frames: {error}",
                video_of(outcome).unwrap_or_else(|| owned.dir()).display()
            )),
        };
    }
    // Before the instructions, whose command needs every number.
    if let Err(error) = owned.lay_out(plan) {
        return Err(unnumbered(outcome, &error));
    }
    let readme = match outcome {
        EncodeOutcome::Gif { .. } | EncodeOutcome::FramesOnly { .. } => instructions(|| {
            let color = VideoColor::of(job.color_space)
                .ok_or_else(|| "There is no command for this color space.".to_owned())?;
            // The video is finished, so nothing can cancel here.
            write_readme(job, color, owned.dir(), &AtomicBool::new(false))
        }),
        EncodeOutcome::Mp4 { .. } | EncodeOutcome::Cancelled => None,
    };
    Ok(Some(KeptFrames {
        dir: owned.dir().to_path_buf(),
        readme,
    }))
}

/// The file that was written, when there is one.
fn video_of(outcome: &EncodeOutcome) -> Option<&Path> {
    match outcome {
        EncodeOutcome::Mp4 { path, .. } | EncodeOutcome::Gif { path, .. } => Some(path),
        EncodeOutcome::FramesOnly { .. } | EncodeOutcome::Cancelled => None,
    }
}

/// The sentence about frames that did not get every number.
fn unnumbered(outcome: &EncodeOutcome, error: &io::Error) -> String {
    if let Some(path) = video_of(outcome) {
        return format!(
            "Exported {}, but the PNG frames could not be numbered: {error}",
            path.display()
        );
    }
    let reason = match outcome {
        EncodeOutcome::FramesOnly { error } => error.as_str(),
        _ => "",
    };
    format!("The video could not be made. {reason} The PNG frames could not be numbered: {error}")
}

/// The path of the instructions `write` wrote. One that cannot be written is a warning.
fn instructions(write: impl FnOnce() -> Result<PathBuf, String>) -> Option<PathBuf> {
    write()
        .inspect_err(|error| {
            tracing::warn!("The instructions for the video frames could not be written: {error}");
        })
        .ok()
}

/// The path to report and the sentence to show once the frames have been encoded.
///
/// The path is the video or GIF written, or `out_dir` when only the frames are left. `kept` is
/// what [`settle_frames`] answered.
pub(in crate::gui) fn encode_outcome_message(
    outcome: &EncodeOutcome,
    kept: Option<&KeptFrames>,
    out_dir: &Path,
) -> (PathBuf, String) {
    let dir = kept.map_or(out_dir, |kept| kept.dir.as_path()).display();
    let frames = if kept.is_some_and(|kept| kept.readme.is_some()) {
        format!(
            "The PNG frames are in {dir}, and README.txt there says how to make an MP4 from them."
        )
    } else {
        format!("The PNG frames are in {dir}.")
    };
    match outcome {
        EncodeOutcome::Mp4 { path, reduced_to } => {
            let message = reduced_to.map_or_else(
                || format!("Exported {}", path.display()),
                |(width, height)| {
                    format!(
                        "Exported {} at {width} x {height} to fit this app's H.264 frame size \
                         limit. The full-size PNG frames are in {dir}.",
                        path.display()
                    )
                },
            );
            (path.clone(), message)
        }
        EncodeOutcome::Gif {
            path,
            mp4_failure_reason,
        } => {
            let why = mp4_failure_reason.as_ref().map_or_else(
                || "ffmpeg was not found, so the video is".to_owned(),
                |reason| format!("ffmpeg could not make an MP4 ({reason}), so the video is"),
            );
            let message = format!("{why} an animated GIF: {}. {frames}", path.display());
            (path.clone(), message)
        }
        EncodeOutcome::FramesOnly { error } => (
            out_dir.to_path_buf(),
            format!("The video could not be made. {error} The PNG frames are in {dir}."),
        ),
        EncodeOutcome::Cancelled => (out_dir.to_path_buf(), "Video export cancelled.".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        super::{
            frames::tests::test_dir,
            ownership::{FramePicture, VideoFolder},
        },
        *,
    };
    use pleochroma::color::ColorSpace;

    /// Publishes a picture of its own at every frame of `plan` that repeats no earlier one.
    fn publish_pictures(owned: &OwnedFrames<'_>, plan: &FramePlan) {
        let picture = FramePicture {
            width: 8,
            height: 8,
            rgba: &[7; 8 * 8 * 4],
            color_space: ColorSpace::Srgb,
        };
        let total = plan.total();
        for index in (0..total).filter(|&index| !plan.is_repeat(index)) {
            owned
                .publish_png(&frame_path(owned.dir(), index, total), &picture)
                .unwrap();
        }
    }

    fn png_count(dir: &Path) -> usize {
        std::fs::read_dir(dir)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "png"))
            .count()
    }

    const fn job_of<'a>(dir: &'a Path, paths: &'a [PathBuf]) -> EncodeJob<'a> {
        EncodeJob {
            out_dir: dir,
            frame_paths: paths,
            fps: 30,
            size: (8, 8),
            color_space: ColorSpace::Srgb,
            out_name: "clip",
        }
    }

    fn gif() -> EncodeOutcome {
        EncodeOutcome::Gif {
            path: PathBuf::from("out/v.gif"),
            mp4_failure_reason: None,
        }
    }

    fn mp4(reduced_to: Option<(u32, u32)>) -> EncodeOutcome {
        EncodeOutcome::Mp4 {
            path: PathBuf::from("out/v.mp4"),
            reduced_to,
        }
    }

    fn only_frames() -> EncodeOutcome {
        EncodeOutcome::FramesOnly {
            error: "no".to_owned(),
        }
    }

    #[test]
    fn a_fallback_gif_keeps_the_frames_and_the_instructions() {
        /// One row: what was encoded, the switch, and what is left.
        struct Row {
            name: &'static str,
            outcome: EncodeOutcome,
            keep: bool,
            pictures: usize,
            readme: bool,
            kept: bool,
        }
        let row = |name, outcome, keep, pictures, readme, kept| Row {
            name,
            outcome,
            keep,
            pictures,
            readme,
            kept,
        };
        let plan = FramePlan::of(&[0], 0.0, 2.0, 1.0);
        for case in [
            row("settle_gif", gif(), false, 3, true, true),
            row("settle_gif_keep", gif(), true, 3, true, true),
            row("settle_mp4", mp4(None), false, 0, false, false),
            row("settle_mp4_keep", mp4(None), true, 3, false, true),
            row(
                "settle_reduced",
                mp4(Some((5968, 5968))),
                false,
                3,
                false,
                true,
            ),
            row("settle_frames_only", only_frames(), false, 3, true, true),
        ] {
            let dir = test_dir(case.name);
            let folder = VideoFolder::acquire(&dir, "fixture").unwrap();
            let (owned, _) = folder.frames("revision", &plan).unwrap();
            publish_pictures(&owned, &plan);
            let paths: Vec<PathBuf> = (0..3).map(|index| frame_path(&dir, index, 3)).collect();

            let answer = settle_frames(
                &owned,
                &job_of(&dir, &paths),
                &case.outcome,
                case.keep,
                &plan,
            )
            .unwrap();

            assert_eq!(png_count(&dir), case.pictures, "{}", case.name);
            assert_eq!(
                dir.join("README.txt").exists(),
                case.readme,
                "{}",
                case.name
            );
            assert_eq!(answer.is_some(), case.kept, "{}", case.name);
            if let Some(kept) = answer {
                assert_eq!(kept.readme.is_some(), case.readme, "{}", case.name);
            }
            drop(folder);
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn instructions_that_cannot_be_written_fail_nothing() {
        let written = PathBuf::from("out/README.txt");
        assert_eq!(instructions(|| Ok(written.clone())), Some(written));
        assert_eq!(instructions(|| Err("denied".to_owned())), None);
    }

    #[test]
    fn every_outcome_says_what_was_written_and_where_the_frames_are() {
        let out = Path::new("out");
        let video = Path::new("out/v.mp4").display().to_string();
        let gif_file = Path::new("out/v.gif").display().to_string();
        let folder = out.display().to_string();
        let kept = |readme: bool| KeptFrames {
            dir: out.to_path_buf(),
            readme: readme.then(|| out.join("README.txt")),
        };
        let failed_gif = EncodeOutcome::Gif {
            path: PathBuf::from("out/v.gif"),
            mp4_failure_reason: Some("boom".to_owned()),
        };
        let instructed = format!(
            "The PNG frames are in {folder}, and README.txt there says how to make an MP4 from them."
        );
        for (outcome, frames, expected) in [
            (mp4(None), None, format!("Exported {video}")),
            (
                mp4(Some((5968, 5968))),
                Some(kept(false)),
                format!(
                    "Exported {video} at 5968 x 5968 to fit this app's H.264 frame size limit. The full-size PNG frames are in {folder}."
                ),
            ),
            (
                gif(),
                Some(kept(true)),
                format!(
                    "ffmpeg was not found, so the video is an animated GIF: {gif_file}. {instructed}"
                ),
            ),
            (
                gif(),
                Some(kept(false)),
                format!(
                    "ffmpeg was not found, so the video is an animated GIF: {gif_file}. The PNG frames are in {folder}."
                ),
            ),
            (
                failed_gif,
                Some(kept(true)),
                format!(
                    "ffmpeg could not make an MP4 (boom), so the video is an animated GIF: {gif_file}. {instructed}"
                ),
            ),
            (
                only_frames(),
                Some(kept(false)),
                format!("The video could not be made. no The PNG frames are in {folder}."),
            ),
        ] {
            let (path, message) = encode_outcome_message(&outcome, frames.as_ref(), out);
            assert_eq!(message, expected, "{outcome:?}");
            assert_eq!(path, video_of(&outcome).unwrap_or(out), "{outcome:?}");
        }
    }

    #[test]
    fn a_sequence_that_cannot_be_numbered_is_said() {
        let dir = test_dir("unnumbered");
        let plan = FramePlan::of(&[0, 2], -2.0, 2.0, 2.0);
        let folder = VideoFolder::acquire(&dir, "fixture").unwrap();
        let (owned, _) = folder.frames("revision", &plan).unwrap();
        publish_pictures(&owned, &plan);
        std::fs::remove_file(frame_path(&dir, 0, 9)).unwrap();
        let paths: Vec<PathBuf> = (0..9)
            .map(|index| frame_path(&dir, plan.picture_of(index), 9))
            .collect();
        let job = job_of(&dir, &paths);
        let exported = format!("Exported {}", Path::new("out/v.gif").display());

        let error = settle_frames(&owned, &job, &gif(), false, &plan).unwrap_err();
        assert!(error.starts_with(&exported), "{error}");
        assert!(
            error.contains(", but the PNG frames could not be numbered: "),
            "{error}"
        );
        let error = settle_frames(&owned, &job, &only_frames(), false, &plan).unwrap_err();
        assert!(
            error.starts_with(
                "The video could not be made. no The PNG frames could not be numbered: "
            ),
            "{error}"
        );
        let left = settle_frames(&owned, &job, &mp4(None), false, &plan);
        assert_eq!(left, Ok(None));
        assert_eq!(png_count(&dir), 0);
        drop(folder);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
