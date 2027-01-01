//! The parts of a design video and the ffmpeg command of the vertical pass.
//!
//! [`parts`] splits a track at the marked steps, [`ffmpeg_args`] is the command that writes one
//! video from the master.

use crate::series_plan::{BAND, CANVAS, Event, Plan, Track, plan, to_i64};
use std::fmt::Write as _;

/// How long the whole window rests on each side of a cut, at least.
const PART_REST_MS: u64 = 1000;

/// One part of a design video.
#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    /// The part's own track: its times count from the part's first frame.
    pub track: Track,
    /// The frame of the master the part starts at.
    pub first_frame: u64,
}

/// When `event` happens (a glide and typing: when they start).
const fn time_of(event: &Event) -> u64 {
    match event {
        Event::Cursor { from_ms, .. } | Event::Type { from_ms, .. } => *from_ms,
        Event::Shot { t, .. } | Event::Step { t, .. } => *t,
    }
}

/// `event` as it reads in a part that starts `by` milliseconds into the video.
fn shifted(event: &Event, by: u64) -> Event {
    let mut moved = event.clone();
    match &mut moved {
        Event::Cursor { from_ms, to_ms, .. } | Event::Type { from_ms, to_ms, .. } => {
            *from_ms = from_ms.saturating_sub(by);
            *to_ms = to_ms.saturating_sub(by);
        }
        Event::Shot { t, .. } | Event::Step { t, .. } => *t = t.saturating_sub(by),
    }
    moved
}

/// Whether the whole window rests on both sides of a cut at `at` milliseconds of `whole`.
fn rests_at(whole: &Plan, at: u64) -> bool {
    let before = at.saturating_sub(PART_REST_MS) as f64;
    whole
        .wholes
        .iter()
        .any(|&(start, stop)| start < at && stop >= at + PART_REST_MS)
        && whole.camera_at(before) == whole.geometry.whole_camera()
}

/// The parts of `track`: a new part starts with every step marked `opens_part`.
///
/// A track without such a step is one part, the track itself. The whole window at the start and
/// at the end of a part is filmed, not added here; the footer says which part of how many it is.
///
/// # Errors
///
/// The camera does not rest on the whole window for [`PART_REST_MS`] on both sides of a cut.
pub fn parts(track: &Track) -> Result<Vec<Part>, String> {
    let fps = u64::from(track.fps.max(1));
    // The first frame and the title of every step that opens a part.
    let mut cuts: Vec<(u64, &str)> = Vec::new();
    for event in &track.events {
        if let Event::Step {
            t,
            title,
            opens_part: true,
            ..
        } = event
        {
            let frame = *t * fps / 1000;
            if frame > cuts.last().map_or_default(|cut| cut.0) && frame < track.frames {
                cuts.push((frame, title));
            }
        }
    }
    if cuts.is_empty() {
        return Ok(vec![Part {
            track: track.clone(),
            first_frame: 0,
        }]);
    }
    let whole = plan(track);
    if let Some((_, title)) = cuts
        .iter()
        .find(|cut| !rests_at(&whole, cut.0 * 1000 / fps))
    {
        return Err(format!(
            "the part that starts with {title:?} does not start and end on the resting whole window"
        ));
    }
    let mut bounds = vec![0_u64];
    bounds.extend(cuts.iter().map(|cut| cut.0));
    bounds.push(track.frames);
    let count = bounds.len() - 1;
    let pieces = bounds
        .windows(2)
        .enumerate()
        .map(|(index, pair)| {
            let (first, last) = (pair[0], pair[1]);
            let (start, stop) = (first * 1000 / fps, last * 1000 / fps);
            let events: Vec<Event> = track
                .events
                .iter()
                .filter(|event| (start..stop).contains(&time_of(event)))
                .map(|event| shifted(event, start))
                .collect();
            let part = format!("Part {} of {count}", index + 1);
            let footer = if track.footer.is_empty() {
                part
            } else {
                format!("{part} \u{b7} {}", track.footer)
            };
            Part {
                track: Track {
                    frames: last - first,
                    footer,
                    events,
                    ..track.clone()
                },
                first_frame: first,
            }
        })
        .collect();
    Ok(pieces)
}

/// The file names of one ffmpeg run.
///
/// They are relative: the run's working folder is the one that holds them, so no path needs
/// escaping inside the filter graph.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Files<'a> {
    /// The landscape master.
    pub master: &'a str,
    /// The `sendcmd` file (`series_plan::cmd_file`); `None` when the camera never moves: ffmpeg
    /// refuses a file without a command.
    pub commands: Option<&'a str>,
    /// The `ass` file (`series_ass::ass_file`); `None` when this ffmpeg cannot burn captions in.
    pub captions: Option<&'a str>,
    /// The vertical video.
    pub output: &'a str,
}

/// `name` as ffmpeg takes it: relative to the working folder with a `./` in front, so no file
/// name can be read as an option.
#[must_use]
pub fn path_arg(name: &str) -> String {
    format!("./{name}")
}

/// The arguments of the ffmpeg run that writes the vertical video from the master.
///
/// `first` is the crop of the first frame (`series_plan::cmd_file`). `slice` is the first frame
/// of the master and the number of frames to take, for a part; `None` takes the whole master.
#[must_use]
pub fn ffmpeg_args(
    plan: &Plan,
    first: [i64; 4],
    fps: u32,
    slice: Option<(u64, u64)>,
    files: Files<'_>,
) -> Vec<String> {
    let Files {
        master,
        commands,
        captions,
        output,
    } = files;
    let geometry = &plan.geometry;
    let mut graph = commands.map_or_default(|file| format!("sendcmd=f={file},"));
    let _ = write!(
        graph,
        "pad={}:{}:0:{}:color={BAND},crop@cam=w={}:h={}:x={}:y={},\
         scale={}:{}:flags=lanczos",
        geometry.master.0,
        geometry.padded_h,
        geometry.pad_top,
        first[0],
        first[1],
        first[2],
        first[3],
        to_i64(CANVAS.0),
        to_i64(CANVAS.1)
    );
    if let Some(captions) = captions {
        let _ = write!(graph, ",ass={captions}");
    }
    let mut args: Vec<String> = ["-hide_banner", "-loglevel", "error", "-y"]
        .iter()
        .map(|part| (*part).to_owned())
        .collect();
    if let Some((first_frame, _)) = slice {
        let seconds = first_frame as f64 / f64::from(fps.max(1));
        args.extend(["-ss".to_owned(), format!("{seconds:.5}")]);
    }
    args.extend(["-i", master, "-vf", graph.as_str()].map(str::to_owned));
    if let Some((_, frames)) = slice {
        args.extend(["-frames:v".to_owned(), frames.to_string()]);
    }
    args.extend(["-r".to_owned(), fps.to_string()]);
    args.extend(
        [
            "-c:v",
            "libx264",
            "-preset",
            "slow",
            "-crf",
            "18",
            "-pix_fmt",
            "yuv420p",
            "-movflags",
            "+faststart",
            "-an",
            "-f",
            "mp4",
            output,
        ]
        .map(str::to_owned),
    );
    args
}
