//! The progress sink of `render` and `tilt-video`: lines and notes written to the progress
//! writer.

use pleochroma_render_jobs::{JobProgress, JobSink, JobStage, run::format_progress_line};
use std::{
    io::Write,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

/// The longest a plain still stays silent while an estimate exists.
const PLAIN_LINE_INTERVAL: Duration = Duration::from_secs(60);

/// Streams progress lines and notes to a writer, in the layout `render` and `tilt-video` use.
pub(super) struct StreamSink<'a> {
    out: &'a mut dyn Write,
    word: &'static str,
    terminal: bool,
    quiet: bool,
    /// The width of the line a terminal is showing now, 0 when no line is open.
    open_len: usize,
    /// The tens of percent a plain still has already reported.
    last_decile: u32,
    /// When a plain still printed its latest line.
    last_line: Option<Instant>,
    /// The latest estimate, which a plain video line repeats.
    last_eta: Option<f64>,
    notes: Vec<String>,
    /// The stage labels a plain run has already printed.
    stages_said: Vec<&'static str>,
    /// Set at the first progress report that shows a traced sample, which ends the watch for
    /// the shader-compiling line.
    samples_started: Option<&'a AtomicBool>,
}

impl<'a> StreamSink<'a> {
    pub(super) fn new(
        out: &'a mut dyn Write,
        word: &'static str,
        terminal: bool,
        quiet: bool,
    ) -> Self {
        Self {
            out,
            word,
            terminal,
            quiet,
            open_len: 0,
            last_decile: 0,
            last_line: None,
            last_eta: None,
            notes: Vec::new(),
            stages_said: Vec::new(),
            samples_started: None,
        }
    }

    /// Sets `flag` when the first sample has been traced.
    pub(super) const fn with_samples_started(mut self, flag: &'a AtomicBool) -> Self {
        self.samples_started = Some(flag);
        self
    }

    /// Ends the line a terminal is rewriting, so the next text starts on a fresh one.
    fn end_line(&mut self) {
        if self.open_len > 0 {
            let _ = writeln!(self.out);
            self.open_len = 0;
        }
    }

    /// Prints `note: {note}` on its own line, unless this note was printed already.
    pub(super) fn note(&mut self, note: &str) {
        if self.notes.iter().any(|seen| seen == note) {
            return;
        }
        self.end_line();
        let _ = writeln!(self.out, "note: {note}");
        self.notes.push(note.to_string());
    }

    /// Ends the open line and flushes.
    pub(super) fn finish(&mut self) {
        self.end_line();
        let _ = self.out.flush();
    }
}

/// The percent (0 to 100, rounded half up) a progress fraction stands for; a fraction outside
/// 0 to 1 is clamped and one that is not a number is 0.
pub(super) fn percent_of(fraction: f32) -> u32 {
    if fraction.is_nan() {
        return 0;
    }
    pleochroma::cast::f32_to_u32((fraction.clamp(0.0, 1.0) * 100.0).round())
}

impl JobSink for StreamSink<'_> {
    fn progress(&mut self, progress: &JobProgress) {
        if progress.fraction > 0.0
            && let Some(flag) = self.samples_started
        {
            flag.store(true, Ordering::Release);
        }
        if let Some(note) = &progress.note {
            self.note(note);
        }
        self.last_eta = progress.eta_secs;
        if self.quiet {
            return;
        }
        if !self.terminal
            && let Some(label) = progress.stage.map(JobStage::label)
            && !self.stages_said.contains(&label)
        {
            self.stages_said.push(label);
            let _ = writeln!(self.out, "{}: {label}", self.word);
        }
        if self.terminal {
            let line = format_progress_line(self.word, progress, true);
            let width = self.open_len;
            let _ = write!(self.out, "\r{line:<width$}");
            let _ = self.out.flush();
            self.open_len = line.chars().count();
        } else if progress.frames_total <= 1 {
            let percent = percent_of(progress.fraction);
            let decile = percent / 10;
            let due = self
                .last_line
                .is_none_or(|at| at.elapsed() >= PLAIN_LINE_INTERVAL);
            if decile > self.last_decile || (due && progress.eta_secs.is_some() && percent > 0) {
                self.last_decile = decile.max(self.last_decile);
                self.last_line = Some(Instant::now());
                let _ = writeln!(
                    self.out,
                    "{}",
                    format_progress_line(self.word, progress, false)
                );
            }
        }
    }

    fn frame_finished(&mut self, frames_done: u32, frames_total: u32) {
        if self.quiet || self.terminal || frames_total <= 1 {
            return;
        }
        let progress = JobProgress {
            frames_done,
            frames_total,
            fraction: frames_done as f32 / frames_total as f32,
            eta_secs: self.last_eta,
            stage: None,
            note: None,
        };
        let _ = writeln!(
            self.out,
            "{}",
            format_progress_line(self.word, &progress, false)
        );
    }
}
