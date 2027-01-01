//! The vertical pass of a design video: writes the files of [`crate::series_plan`] beside the
//! landscape master and has ffmpeg make the vertical video from them.
//!
//! For a video `<stem>` in the series folder: `<stem>.landscape.mp4` is the master the recorder
//! wrote, `<stem>.track.json` what the recording logged (enough to render again without filming
//! again: [`render_again`] reads it), `<stem>.cmd` and `<stem>.ass` the camera and the captions, and `<stem>.mp4` the
//! vertical video (1080 x 1920). A design filmed in parts gets `<stem>-part1.mp4`, ... instead.
//! A video is written into a hidden stage file in the same folder and renamed when ffmpeg has
//! finished, so a failed pass leaves the video before it untouched; a finished video that cannot
//! be renamed stays as `<name>.new.mp4`.

use crate::{
    series_ass::ass_file,
    series_encode::{Files, Part, ffmpeg_args, parts, path_arg},
    series_plan::{Plan, Track, cmd_file, plan},
    series_table::MAX_PARTS,
    video_publish::{finish_video, write_text},
};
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

/// One video of a pass, planned and with its files written, that the encoder has yet to write.
struct Job {
    name: String,
    plan: Plan,
    first: [i64; 4],
    /// Whether the camera ever moves: the command file has a line.
    moves: bool,
}

/// What a pass wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pass {
    /// The videos, in order (one, or one per part).
    pub videos: Vec<Rendered>,
    /// Whether the captions are in the picture: this ffmpeg has the `ass` filter.
    pub captions: bool,
    /// The frame rate of the videos.
    pub fps: u32,
}

impl Pass {
    /// What a run prints for each video it wrote: its file, length and frame count.
    #[must_use]
    pub fn lines(&self) -> Vec<String> {
        let fps = u64::from(self.fps.max(1));
        self.videos
            .iter()
            .map(|video| {
                let seconds = video.frames / fps;
                format!(
                    "tutorial-videos: wrote videos/series/{} ({:02}:{:02}, {} frames)",
                    video
                        .output
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy(),
                    seconds / 60,
                    seconds % 60,
                    video.frames
                )
            })
            .collect()
    }

    /// What a run says about the episode `id` when the captions are not in the picture.
    #[must_use]
    pub fn captions_note(&self, id: &str) -> Option<String> {
        (!self.captions).then(|| {
            format!(
                "{id}: this ffmpeg has no `ass` filter, so the captions are not in the picture; \
                 they are in the .ass file beside the video"
            )
        })
    }
}

/// What the table says now about the texts of a video.
pub struct Wording<'a> {
    /// The title above the window; empty to keep the title of the log.
    pub title: &'a str,
    /// The line under the window.
    pub footer: &'a str,
    /// The font family of the captions.
    pub font: &'a str,
}

/// Reads the recording log `{stem}.track.json` in `dir`.
///
/// # Errors
///
/// The file cannot be read, or it is not a recording log.
pub fn read_track(dir: &Path, stem: &str) -> Result<Track, String> {
    let text = fs::read_to_string(dir.join(format!("{stem}.track.json"))).map_err(|error| {
        format!("{stem}.track.json cannot be read: {error}; film the episode first")
    })?;
    serde_json::from_str(&text)
        .map_err(|error| format!("{stem}.track.json is not a recording log: {error}"))
}

/// The log with the texts the table gives now.
///
/// Footer and font are replaced; the title only when the table has one.
#[must_use]
pub fn reworded(mut track: Track, wording: &Wording<'_>) -> Track {
    wording.footer.clone_into(&mut track.footer);
    wording.font.clone_into(&mut track.font);
    if !wording.title.is_empty() {
        wording.title.clone_into(&mut track.title);
    }
    track
}

/// Renders the vertical video (or videos) of `stem` again from its log and landscape master.
///
/// Nothing is filmed: `{stem}.track.json` and `{stem}.landscape.mp4` in `dir` are all it
/// needs, and the texts come from `wording`.
///
/// # Errors
///
/// The log cannot be read, the master is missing, or the pass fails as [`render`] does.
pub fn render_again(
    ffmpeg: &Path,
    dir: &Path,
    stem: &str,
    wording: &Wording<'_>,
    split: bool,
) -> Result<Pass, String> {
    let track = reworded(read_track(dir, stem)?, wording);
    let master = dir.join(format!("{stem}.landscape.mp4"));
    if !master.is_file() {
        return Err(format!(
            "the recording {stem}.landscape.mp4 is missing; film the episode first"
        ));
    }
    render(ffmpeg, dir, stem, &master, &track, split)
}

/// Runs `run` for every chosen episode, also after one that failed.
///
/// # Errors
///
/// One line `{slug}: {reason}` for each episode that failed; an empty `chosen` is an error
/// too.
pub fn render_each<T>(
    chosen: &[T],
    slug: impl Fn(&T) -> &str,
    mut run: impl FnMut(&T) -> Result<(), String>,
) -> Result<(), Vec<String>> {
    if chosen.is_empty() {
        return Err(vec![
            "no episode of the table is named by the arguments".to_owned(),
        ]);
    }
    let failed: Vec<String> = chosen
        .iter()
        .filter_map(|episode| {
            run(episode)
                .err()
                .map(|reason| format!("{}: {reason}", slug(episode)))
        })
        .collect();
    if failed.is_empty() {
        Ok(())
    } else {
        Err(failed)
    }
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
    // A name that starts with a dash would be read as an ffmpeg option.
    if stem.starts_with('-') || master_name.starts_with('-') {
        return Err(format!("{stem}: file names must not start with a dash"));
    }
    let captions = has_ass_filter(ffmpeg);
    render_with(
        dir,
        stem,
        master_name,
        track,
        split,
        captions,
        |name, args| encode(ffmpeg, dir, name, args),
    )
}

/// The pass behind [`render`], with the encoder handed in.
///
/// `run` gets the video's name and the ffmpeg arguments. The output is written into a hidden
/// stage file in the same folder and renamed when ffmpeg has finished; a finished video that
/// cannot be renamed stays as `<name>.new.mp4`. Everything but the process is the production
/// path, so a test reaches the writing and publishing without ffmpeg.
///
/// # Errors
///
/// As [`render`]; with `split`, also a track whose camera does not rest on the whole window
/// where a part begins, which is refused before anything is written.
pub fn render_with(
    dir: &Path,
    stem: &str,
    master_name: &str,
    track: &Track,
    split: bool,
    captions: bool,
    mut run: impl FnMut(&str, Vec<String>) -> Result<(), String>,
) -> Result<Pass, String> {
    let pieces = if split {
        parts(track).map_err(|reason| format!("{stem}: {reason}"))?
    } else {
        // A track that marks cuts is still one video unless the table asks for parts.
        vec![Part {
            track: track.clone(),
            first_frame: 0,
        }]
    };
    // The run reserved the part files up to MAX_PARTS (`series_table::episode_files`).
    if pieces.len() > MAX_PARTS {
        return Err(format!(
            "{stem}: the track has {} parts, more than the {MAX_PARTS} the run reserves files for",
            pieces.len()
        ));
    }
    let several = pieces.len() > 1;
    // Everything is planned and written before the first encoder run: a file that cannot be
    // written stops the pass with the old videos untouched.
    let log = serde_json::to_string_pretty(track).map_err(|error| error.to_string())?;
    write_text(dir, &format!("{stem}.track.json"), &log)?;
    let mut jobs = Vec::with_capacity(pieces.len());
    for (index, piece) in pieces.iter().enumerate() {
        let name = if several {
            format!("{stem}-part{}", index + 1)
        } else {
            stem.to_owned()
        };
        let made = plan(&piece.track);
        let (commands, first) = cmd_file(&made, piece.track.frames, piece.track.fps);
        write_text(dir, &format!("{name}.cmd"), &commands)?;
        write_text(dir, &format!("{name}.ass"), &ass_file(&made, &piece.track))?;
        jobs.push(Job {
            name,
            plan: made,
            first,
            moves: !commands.is_empty(),
        });
    }
    let mut videos = Vec::with_capacity(pieces.len());
    for (job, piece) in jobs.iter().zip(&pieces) {
        let slice = several.then_some((piece.first_frame, piece.track.frames));
        let name = job.name.as_str();
        let output = finish_video(dir, name, |part_name| {
            let master = path_arg(master_name);
            let commands = path_arg(&format!("{name}.cmd"));
            let captions_file = path_arg(&format!("{name}.ass"));
            let part = path_arg(part_name);
            let files = Files {
                master: &master,
                commands: job.moves.then_some(commands.as_str()),
                captions: captions.then_some(captions_file.as_str()),
                output: &part,
            };
            run(
                name,
                ffmpeg_args(&job.plan, job.first, piece.track.fps, slice, files),
            )
        })?;
        videos.push(Rendered {
            output,
            frames: piece.track.frames,
        });
    }
    Ok(Pass {
        videos,
        captions,
        fps: track.fps,
    })
}

/// Runs ffmpeg in `dir` with `args`.
fn encode(ffmpeg: &Path, dir: &Path, name: &str, args: Vec<String>) -> Result<(), String> {
    let run = Command::new(ffmpeg)
        .current_dir(dir)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .output()
        .map_err(|error| format!("cannot start ffmpeg for the vertical pass: {error}"))?;
    if run.status.success() {
        return Ok(());
    }
    let said = String::from_utf8_lossy(&run.stderr);
    let tail: String = said
        .chars()
        .skip(said.chars().count().saturating_sub(STDERR_TAIL))
        .collect();
    Err(format!(
        "ffmpeg failed in the vertical pass of {name} ({}): {}",
        run.status,
        tail.trim()
    ))
}
