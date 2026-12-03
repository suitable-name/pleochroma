//! The vertical pass of a design video: writes the files of [`crate::series_plan`] beside the
//! landscape master and has ffmpeg make the vertical video from them.
//!
//! For a video `<stem>` in the series folder: `<stem>.landscape.mp4` is the master the recorder
//! wrote, `<stem>.track.json` what the recording logged (enough to render again without filming
//! again), `<stem>.cmd` and `<stem>.ass` the camera and the captions, and `<stem>.mp4` the
//! vertical video (1080 x 1920). A design filmed in parts gets `<stem>-part1.mp4`, ... instead.
//! A video is written as `<name>.mp4.part` and renamed when ffmpeg has finished, so a failed pass
//! leaves the video before it untouched.

use crate::series_plan::{Files, Part, Track, ass_file, cmd_file, ffmpeg_args, parts, plan};
use std::{
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

/// How much of ffmpeg's error output a message carries.
const STDERR_TAIL: usize = 2000;

/// One vertical video the pass wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rendered {
    /// The video file.
    pub output: PathBuf,
    /// How many frames it has.
    pub frames: u64,
}

/// What a pass wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pass {
    /// The videos, in order (one, or one per part).
    pub videos: Vec<Rendered>,
    /// Whether the captions are in the picture: this ffmpeg has the `ass` filter.
    pub captions: bool,
}

/// Whether `ffmpeg` can burn captions in (it lists a filter called `ass`).
fn has_ass_filter(ffmpeg: &Path) -> bool {
    Command::new(ffmpeg)
        .args(["-hide_banner", "-filters"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .is_ok_and(|output| {
            String::from_utf8_lossy(&output.stdout)
                .lines()
                .any(|line| line.split_whitespace().nth(1) == Some("ass"))
        })
}

/// Writes `text` to `path`.
fn write(path: &Path, text: &str) -> Result<(), String> {
    fs::write(path, text).map_err(|error| {
        format!(
            "cannot write {}: {error}",
            path.file_name().unwrap_or_default().to_string_lossy()
        )
    })
}

/// Renders the vertical video (or videos, with `split`) of `track` from `master`.
///
/// `master` lies in `dir`, where everything is written under the name `stem`. `ffmpeg` is the
/// executable the recorder used.
///
/// # Errors
///
/// A file cannot be written, ffmpeg cannot be started, or it fails (with the end of what it
/// said).
pub fn render(
    ffmpeg: &Path,
    dir: &Path,
    stem: &str,
    master: &Path,
    track: &Track,
    split: bool,
) -> Result<Pass, String> {
    let master_name = master
        .file_name()
        .and_then(OsStr::to_str)
        .ok_or("the master has no plain file name")?;
    let log = serde_json::to_string_pretty(track).map_err(|error| error.to_string())?;
    write(&dir.join(format!("{stem}.track.json")), &log)?;
    let captions = has_ass_filter(ffmpeg);
    let pieces = if split {
        parts(track)
    } else {
        // A track that marks cuts is still one video unless the table asks for parts.
        vec![Part {
            track: track.clone(),
            first_frame: 0,
        }]
    };
    let several = pieces.len() > 1;
    let mut videos = Vec::with_capacity(pieces.len());
    for (index, piece) in pieces.iter().enumerate() {
        let name = if several {
            format!("{stem}-part{}", index + 1)
        } else {
            stem.to_owned()
        };
        let made = plan(&piece.track);
        let (commands, first) = cmd_file(&made, piece.track.frames, piece.track.fps);
        let commands_name = format!("{name}.cmd");
        let captions_name = format!("{name}.ass");
        write(&dir.join(&commands_name), &commands)?;
        write(&dir.join(&captions_name), &ass_file(&made, &piece.track))?;
        let output = dir.join(format!("{name}.mp4"));
        let part_name = format!("{name}.mp4.part");
        let slice = several.then_some((piece.first_frame, piece.track.frames));
        let files = Files {
            master: master_name,
            commands: &commands_name,
            captions: captions.then_some(captions_name.as_str()),
            output: &part_name,
        };
        let args = ffmpeg_args(&made, first, piece.track.fps, slice, files);
        let part = dir.join(&part_name);
        let _ = fs::remove_file(&part);
        let run = Command::new(ffmpeg)
            .current_dir(dir)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .output()
            .map_err(|error| format!("cannot start ffmpeg for the vertical pass: {error}"))?;
        if !run.status.success() {
            let _ = fs::remove_file(&part);
            let said = String::from_utf8_lossy(&run.stderr);
            let tail: String = said
                .chars()
                .skip(said.chars().count().saturating_sub(STDERR_TAIL))
                .collect();
            return Err(format!(
                "ffmpeg failed in the vertical pass of {name} ({}): {}",
                run.status,
                tail.trim()
            ));
        }
        fs::rename(&part, &output).map_err(|error| format!("cannot finish {name}.mp4: {error}"))?;
        videos.push(Rendered {
            output,
            frames: piece.track.frames,
        });
    }
    Ok(Pass { videos, captions })
}
