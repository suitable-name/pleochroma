//! What a running job reports and how a run ends: the types the desktop executor and the
//! command-line renderer share, and the progress line text.

use crate::{
    num::whole_u32,
    state::{
        APP_CLOSING_NOTE, JobState, RunEnd, StopRequest, queue_continues_after, state_after_run,
    },
};
use std::path::PathBuf;

/// How far a running job has come.
#[derive(Debug, Clone, PartialEq)]
pub struct JobProgress {
    /// Frames finished so far (0 or 1 for a still).
    pub frames_done: u32,
    /// Frames in the job (1 for a still).
    pub frames_total: u32,
    /// The whole job's progress, `0.0..=1.0`.
    pub fraction: f32,
    /// The estimated time left, in seconds, when there is an estimate.
    pub eta_secs: Option<f64>,
    /// What runs instead of the samples; `None` while the samples are traced.
    pub stage: Option<JobStage>,
    /// A note for the person, such as a fallback from the remote worker.
    pub note: Option<String>,
}

/// Work of a picture that is not the tracing of its samples.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum JobStage {
    /// The stone shadow is being computed; `fraction` (0 to 1) is of that build.
    StoneShadow {
        /// How far the build has come, 0 to 1.
        fraction: f32,
    },
    /// The optical diagnostics are traced over the finished picture.
    Diagnostics,
    /// The frames are done and are being joined into the video; `fraction` (0 to 1) is of the
    /// encoding.
    Encoding {
        /// How far the encoder has come, 0 to 1.
        fraction: f32,
    },
}

impl JobStage {
    /// The words of the stage, the same for every fraction.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::StoneShadow { .. } => "Computing the stone shadow...",
            Self::Diagnostics => "Tracing Optical Diagnostics",
            Self::Encoding { .. } => "Encoding the video...",
        }
    }

    /// The label; the shadow and the encoding add a space and their percent once that is
    /// above 0.
    #[must_use]
    pub fn text(self) -> String {
        let label = self.label();
        match self {
            Self::StoneShadow { fraction } | Self::Encoding { fraction } => {
                // A fraction that is not a number reads as 0.
                let percent =
                    whole_u32(f64::from(fraction.clamp(0.0, 1.0) * 100.0).round()).unwrap_or(0);
                if percent > 0 {
                    format!("{label} {percent}%")
                } else {
                    label.to_string()
                }
            }
            Self::Diagnostics => label.to_string(),
        }
    }
}

/// What kind of problem failed a job. The command-line renderer maps it to an exit code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureKind {
    /// The job cannot be used: invalid values, a missing or changed HDR map, a frame
    /// folder that belongs to something else.
    Input,
    /// A file or folder could not be read or written.
    Output,
    /// The render itself failed.
    Render,
}

/// How a run ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JobOutcome {
    /// Everything was written.
    Done {
        /// The picture or video written, or the frame folder when no video was made.
        result: PathBuf,
        /// Something the person should know, such as why only frames were kept.
        note: Option<String>,
    },
    /// The render stopped when asked to.
    Stopped {
        /// Frames finished when it ended, or `None` when the run ended before it looked: the
        /// count the caller has stays right.
        frames_done: Option<u32>,
    },
    /// The render failed.
    Failed {
        /// What kind of problem it was.
        kind: FailureKind,
        /// One plain sentence for the person.
        message: String,
        /// Frames finished when it ended, or `None` when the run ended before it looked: the
        /// count the caller has stays right.
        frames_done: Option<u32>,
    },
}

impl JobOutcome {
    /// The run end this outcome is, for the state machine.
    #[must_use]
    pub const fn end(&self) -> RunEnd {
        match self {
            Self::Done { .. } => RunEnd::Finished,
            Self::Stopped { .. } => RunEnd::Stopped,
            Self::Failed { .. } => RunEnd::Failed,
        }
    }

    /// Frames finished: all of `frames_total` after a finished run.
    ///
    /// `None` when the run ended before it looked at them.
    #[must_use]
    pub const fn frames_done(&self, frames_total: u32) -> Option<u32> {
        match self {
            Self::Done { .. } => Some(frames_total),
            Self::Stopped { frames_done } | Self::Failed { frames_done, .. } => *frames_done,
        }
    }
}

/// What a finished run leaves behind in a queue, apart from the frames and the written file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FinishRule {
    /// The state to write.
    pub new_state: JobState,
    /// The failure sentence, or the note a closing app leaves.
    pub error_text: Option<String>,
    /// Whether the queue goes on (before the next job is looked for: a queue with nothing
    /// left stops itself).
    pub queue_goes_on: bool,
}

/// What a run that ended with `outcome`, after `stop` (everything the person asked of it),
/// leaves behind on a queue that was `queue_running`.
///
/// The one rule of the desktop queue and the browser's still queue.
#[must_use]
pub fn finish_rule(
    outcome: &JobOutcome,
    stop: StopRequest,
    queue_running: bool,
) -> FinishRule {
    let new_state = state_after_run(outcome.end(), stop);
    let error_text = match outcome {
        JobOutcome::Failed { message, .. } => Some(message.clone()),
        _ if new_state == JobState::Paused && stop.closing() => {
            Some(APP_CLOSING_NOTE.to_string())
        }
        _ => None,
    };
    FinishRule {
        new_state,
        error_text,
        queue_goes_on: queue_running && queue_continues_after(stop),
    }
}

/// Receives a job's progress. Called from the thread that renders.
pub trait JobSink {
    /// The job's progress changed.
    fn progress(&mut self, progress: &JobProgress);
    /// A frame is finished and on disk.
    fn frame_finished(&mut self, frames_done: u32, frames_total: u32);
}

/// How long is left, in words: `about 40 s left`, `about 3 min left`,
/// `about 2 h 10 min left`.
///
/// The time is rounded to the nearest unit it is shown in: whole seconds under a minute, whole
/// minutes from there on (so 119 s reads `about 2 min` and 3599 s reads `about 1 h`). A number
/// that is not a positive finite one reads as one second.
#[must_use]
pub fn format_eta(secs: f64) -> String {
    let seconds = if secs.is_finite() && secs > 0.0 {
        u64::from(whole_u32(secs.round()).unwrap_or(u32::MAX))
    } else {
        0
    };
    if seconds < 60 {
        return format!("about {} s left", seconds.max(1));
    }
    let minutes_total = (seconds + 30) / 60;
    if minutes_total < 60 {
        format!("about {minutes_total} min left")
    } else {
        let hours = minutes_total / 60;
        let minutes = minutes_total % 60;
        if minutes == 0 {
            format!("about {hours} h left")
        } else {
            format!("about {hours} h {minutes} min left")
        }
    }
}

/// One progress line.
///
/// For a terminal (`terminal` true), a line that is rewritten in place:
/// `render  42%  about 3 min left` or
/// `tilt-video  frame 37 of 181  21%  about 12 min left`. Otherwise, for logs:
/// `render: 40%` or `tilt-video: frame 37 of 181 done, about 12 min left`. A job with one
/// frame is a still. The estimate is left out when there is none. On a terminal a stage
/// (`JobProgress::stage`) is shown in place of the percent.
#[must_use]
pub fn format_progress_line(command_word: &str, progress: &JobProgress, terminal: bool) -> String {
    // Clamped to 0..=1 and scaled to 0..=100; a fraction that is not a number reads as 0.
    let percent =
        whole_u32(f64::from(progress.fraction.clamp(0.0, 1.0) * 100.0).round()).unwrap_or(0);
    let figure = progress
        .stage
        .map_or_else(|| format!("{percent}%"), JobStage::text);
    let eta = progress
        .eta_secs
        .filter(|secs| secs.is_finite())
        .map(format_eta);
    // Only a video shows which frame it is at; a still has one frame and never shows it.
    let frame = (progress.frames_total > 1).then(|| {
        format!(
            "frame {} of {}",
            progress.frames_done, progress.frames_total
        )
    });
    match (terminal, frame) {
        (true, None) => join_parts("  ", format!("{command_word}  {figure}"), eta),
        (true, Some(frame)) => {
            join_parts("  ", format!("{command_word}  {frame}  {figure}"), eta)
        }
        (false, None) => join_parts(", ", format!("{command_word}: {percent}%"), eta),
        (false, Some(frame)) => join_parts(", ", format!("{command_word}: {frame} done"), eta),
    }
}

fn join_parts(separator: &str, mut line: String, tail: Option<String>) -> String {
    if let Some(tail) = tail {
        line.push_str(separator);
        line.push_str(&tail);
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::StopReason;

    #[test]
    fn a_closing_note_goes_with_a_paused_job_only() {
        let stopped = JobOutcome::Stopped {
            frames_done: Some(3),
        };
        let done = JobOutcome::Done {
            result: PathBuf::from("a.png"),
            note: None,
        };
        let asked = |reasons: &[StopReason]| {
            reasons
                .iter()
                .fold(StopRequest::default(), |all, &reason| all.with(reason))
        };
        let rule = |outcome: &JobOutcome, reasons: &[StopReason], running: bool| {
            finish_rule(outcome, asked(reasons), running)
        };
        let left = |new_state, note: Option<&str>, queue_goes_on| FinishRule {
            new_state,
            error_text: note.map(str::to_string),
            queue_goes_on,
        };
        assert_eq!(
            rule(&stopped, &[StopReason::AppClosing], true),
            left(JobState::Paused, Some("Stopped when the app closed."), false)
        );
        assert_eq!(
            rule(&stopped, &[StopReason::Cancel, StopReason::AppClosing], true),
            left(JobState::Cancelled, None, false)
        );
        assert_eq!(
            rule(&stopped, &[StopReason::Pause], true),
            left(JobState::Paused, None, true)
        );
        assert_eq!(
            rule(&done, &[StopReason::AppClosing], true),
            left(JobState::Done, None, false)
        );
        assert_eq!(
            rule(&stopped, &[StopReason::Pause], false),
            left(JobState::Paused, None, false)
        );
    }

    fn progress(done: u32, total: u32, fraction: f32, eta: Option<f64>) -> JobProgress {
        JobProgress {
            frames_done: done,
            frames_total: total,
            fraction,
            eta_secs: eta,
            stage: None,
            note: None,
        }
    }

    #[test]
    fn a_stage_reads_as_its_label_and_the_shadow_adds_its_percent() {
        let shadow = |fraction: f32| JobStage::StoneShadow { fraction }.text();
        assert_eq!(
            JobStage::StoneShadow { fraction: 0.0 }.label(),
            "Computing the stone shadow..."
        );
        assert_eq!(JobStage::Diagnostics.label(), "Tracing Optical Diagnostics");
        assert_eq!(shadow(0.0), "Computing the stone shadow...");
        assert_eq!(shadow(0.004), "Computing the stone shadow...");
        assert_eq!(shadow(0.006), "Computing the stone shadow... 1%");
        assert_eq!(shadow(0.45), "Computing the stone shadow... 45%");
        assert_eq!(shadow(1.0), "Computing the stone shadow... 100%");
        assert_eq!(shadow(1.7), "Computing the stone shadow... 100%");
        assert_eq!(shadow(-0.2), "Computing the stone shadow...");
        assert_eq!(shadow(f32::NAN), "Computing the stone shadow...");
        assert_eq!(JobStage::Diagnostics.text(), "Tracing Optical Diagnostics");
    }

    #[test]
    fn the_terminal_line_shows_the_stage_in_place_of_the_percent() {
        let staged = |base: JobProgress, stage| JobProgress {
            stage: Some(stage),
            ..base
        };
        let shadow = JobStage::StoneShadow { fraction: 0.45 };
        assert_eq!(
            format_progress_line("render", &staged(progress(0, 1, 0.0, None), shadow), true),
            "render  Computing the stone shadow... 45%"
        );
        assert_eq!(
            format_progress_line(
                "tilt-video",
                &staged(progress(37, 181, 0.21, Some(720.0)), JobStage::Diagnostics),
                true
            ),
            "tilt-video  frame 37 of 181  Tracing Optical Diagnostics  about 12 min left"
        );
        assert_eq!(
            format_progress_line("render", &staged(progress(0, 1, 0.4, None), shadow), false),
            "render: 40%"
        );
        assert_eq!(
            format_progress_line(
                "tilt-video",
                &staged(progress(37, 181, 0.2, Some(720.0)), JobStage::Diagnostics),
                false
            ),
            "tilt-video: frame 37 of 181 done, about 12 min left"
        );
    }

    #[test]
    fn eta_boundaries() {
        assert_eq!(format_eta(0.0), "about 1 s left");
        assert_eq!(format_eta(29.0), "about 29 s left");
        assert_eq!(format_eta(30.0), "about 30 s left");
        assert_eq!(format_eta(40.4), "about 40 s left");
        assert_eq!(format_eta(59.0), "about 59 s left");
        assert_eq!(format_eta(60.0), "about 1 min left");
        assert_eq!(format_eta(190.0), "about 3 min left");
        assert_eq!(format_eta(3600.0), "about 1 h left");
        assert_eq!(format_eta(7800.0), "about 2 h 10 min left");
        assert_eq!(format_eta(f64::NAN), "about 1 s left");
        assert_eq!(format_eta(f64::INFINITY), "about 1 s left");
        assert_eq!(format_eta(-5.0), "about 1 s left");
        assert!(format_eta(1e300).starts_with("about 1193046 h"));
    }

    /// the time is rounded to the nearest unit, not cut down, which would read 119 s as
    /// `about 1 min` and 3599 s as `about 59 min`.
    #[test]
    fn the_eta_rounds_to_the_nearest_unit() {
        assert_eq!(format_eta(119.0), "about 2 min left");
        assert_eq!(format_eta(89.0), "about 1 min left");
        assert_eq!(format_eta(90.0), "about 2 min left");
        assert_eq!(format_eta(59.6), "about 1 min left");
        assert_eq!(format_eta(3599.0), "about 1 h left");
        assert_eq!(format_eta(3569.0), "about 59 min left");
        assert_eq!(format_eta(7199.0), "about 2 h left");
    }

    /// a still has one frame and its line never carries the frame text.
    #[test]
    fn a_still_line_holds_no_frame_text() {
        for terminal in [true, false] {
            let line = format_progress_line("render", &progress(0, 1, 0.5, Some(10.0)), terminal);
            assert!(!line.contains("frame"), "{line}");
        }
    }

    #[test]
    fn terminal_lines() {
        assert_eq!(
            format_progress_line("render", &progress(0, 1, 0.42, Some(190.0)), true),
            "render  42%  about 3 min left"
        );
        assert_eq!(
            format_progress_line("render", &progress(0, 1, 0.42, None), true),
            "render  42%"
        );
        assert_eq!(
            format_progress_line("tilt-video", &progress(37, 181, 0.21, Some(720.0)), true),
            "tilt-video  frame 37 of 181  21%  about 12 min left"
        );
        assert_eq!(
            format_progress_line("tilt-video", &progress(37, 181, 0.21, None), true),
            "tilt-video  frame 37 of 181  21%"
        );
    }

    #[test]
    fn plain_lines() {
        assert_eq!(
            format_progress_line("render", &progress(0, 1, 0.4, None), false),
            "render: 40%"
        );
        assert_eq!(
            format_progress_line("render", &progress(0, 1, 0.4, Some(45.0)), false),
            "render: 40%, about 45 s left"
        );
        assert_eq!(
            format_progress_line("tilt-video", &progress(37, 181, 0.2, Some(720.0)), false),
            "tilt-video: frame 37 of 181 done, about 12 min left"
        );
        assert_eq!(
            format_progress_line("tilt-video", &progress(37, 181, 0.2, None), false),
            "tilt-video: frame 37 of 181 done"
        );
    }

    #[test]
    fn the_fraction_is_clamped_and_a_bad_eta_is_left_out() {
        assert_eq!(
            format_progress_line("render", &progress(0, 1, 1.7, None), false),
            "render: 100%"
        );
        assert_eq!(
            format_progress_line("render", &progress(0, 1, -0.2, None), false),
            "render: 0%"
        );
        assert_eq!(
            format_progress_line("render", &progress(0, 1, 0.5, Some(f64::NAN)), false),
            "render: 50%"
        );
    }

    #[test]
    fn outcomes_map_to_run_ends_and_frame_counts() {
        let done = JobOutcome::Done {
            result: PathBuf::from("a.png"),
            note: None,
        };
        assert_eq!(done.end(), RunEnd::Finished);
        assert_eq!(done.frames_done(181), Some(181));
        for (count, expected) in [(Some(37), Some(37)), (None, None)] {
            let stopped = JobOutcome::Stopped { frames_done: count };
            assert_eq!(stopped.end(), RunEnd::Stopped);
            assert_eq!(stopped.frames_done(181), expected);
        }
        for (count, expected) in [(Some(5), Some(5)), (None, None)] {
            let failed = JobOutcome::Failed {
                kind: FailureKind::Render,
                message: "x".to_string(),
                frames_done: count,
            };
            assert_eq!(failed.end(), RunEnd::Failed);
            assert_eq!(failed.frames_done(181), expected);
        }
    }
}
