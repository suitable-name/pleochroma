//! The one report of light lost to failed crystal boundary solves, shared by every frame loop.

use pleochroma::optics::raytracer::FrameSolveReport;
use std::{
    borrow::Cow,
    sync::{Mutex, PoisonError},
};

/// The note of a picture in which a crystal boundary solve failed.
pub const SOLVE_NOTE: &str =
    "Some pixels are missing light because a crystal boundary solve failed";

/// [`SOLVE_NOTE`] as a sentence when `report` holds failures, for a picture's note line.
#[must_use]
pub fn solve_sentence(report: &FrameSolveReport) -> Option<String> {
    (!report.is_clean()).then(|| format!("{SOLVE_NOTE}."))
}

/// `note` followed by [`SOLVE_NOTE`] when the picture lost light to a failed field solve.
#[must_use]
pub fn with_solve_note(note: Option<Cow<'static, str>>, lost: bool) -> Option<Cow<'static, str>> {
    if !lost {
        return note;
    }
    Some(Cow::Owned(note.map_or_else(
        || format!("{SOLVE_NOTE}."),
        |note| format!("{note} {SOLVE_NOTE}."),
    )))
}

/// Logs a warning when `report` holds failures; a clean report says nothing.
pub fn warn_solve_failures(report: &FrameSolveReport) {
    if !report.is_clean() {
        tracing::warn!(
            pixels = report.pixel_count(),
            solves_at_least = report.solve_count(),
            "crystal boundary solves failed; those pixels are missing some light"
        );
    }
}

/// Merges one thread's own report into the frame's; a clean one takes no lock.
pub fn merge_report(frame: &Mutex<FrameSolveReport>, own: FrameSolveReport) {
    if own.is_clean() {
        return;
    }
    frame
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .merge(own);
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma::optics::raytracer::FieldSolveFailures;

    /// Fails if a picture that lost light gets no sentence, or a clean one
    /// gets one, or if a thread's report is dropped on the way into the frame's.
    #[test]
    fn a_lossy_report_gives_the_sentence_and_survives_the_merge() {
        let mut failures = FieldSolveFailures::NONE;
        failures.record(3);
        let mut own = FrameSolveReport::default();
        own.record(7, failures);
        let frame = Mutex::new(FrameSolveReport::default());
        merge_report(&frame, FrameSolveReport::default());
        let clean = frame.lock().unwrap_or_else(PoisonError::into_inner).clone();
        assert_eq!(solve_sentence(&clean), None);
        merge_report(&frame, own.clone());
        let merged = frame.into_inner().unwrap_or_else(PoisonError::into_inner);
        assert_eq!(merged, own);
        assert_eq!(solve_sentence(&merged), Some(format!("{SOLVE_NOTE}.")));
    }

    /// Fails if a finished job or video loses the note its progress showed.
    #[test]
    fn a_done_note_keeps_the_solve_note_the_progress_showed() {
        assert_eq!(with_solve_note(None, false), None);
        assert_eq!(
            with_solve_note(Some("GIF.".into()), true).as_deref(),
            Some(format!("GIF. {SOLVE_NOTE}.").as_str())
        );
    }
}
