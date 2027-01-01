//! Which messages of a running job reach the window thread: [`ProgressGate`].

use pleochroma_render_jobs::{JobProgress, JobStage};
use std::time::Instant;

/// Decides which messages of a running job reach the window thread.
#[derive(Default)]
pub(super) struct ProgressGate {
    last: Option<Instant>,
    last_stage: Option<&'static str>,
}

impl ProgressGate {
    /// Whether `progress`, which came at `now`, is shown.
    pub(super) fn lets_through(&mut self, now: Instant, progress: &JobProgress) -> bool {
        let stage = progress.stage.map(JobStage::label);
        // The last tick, a note and a changed stage (also to none) are never dropped.
        let urgent =
            progress.fraction >= 1.0 || progress.note.is_some() || stage != self.last_stage;
        let too_soon = self
            .last
            .is_some_and(|at| now.duration_since(at) < super::PROGRESS_INTERVAL);
        if too_soon && !urgent {
            return false;
        }
        self.last = Some(now);
        self.last_stage = stage;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn a_changed_stage_passes_the_limit_and_a_repeated_one_waits() {
        let base = Instant::now();
        let message = |fraction: f32, stage: Option<JobStage>, note: Option<&str>| JobProgress {
            frames_done: 0,
            frames_total: 1,
            fraction,
            eta_secs: None,
            stage,
            note: note.map(str::to_owned),
        };
        let shadow = |f| Some(JobStage::StoneShadow { fraction: f });
        let diagnostics = Some(JobStage::Diagnostics);
        let calls = [
            (0, message(0.0, shadow(0.0), None), true),
            (10, message(0.0, shadow(0.5), None), false),
            (249, message(0.0, shadow(0.6), None), false),
            (250, message(0.0, shadow(0.7), None), true),
            (260, message(0.0, None, None), true),
            (270, message(0.1, None, None), false),
            (280, message(0.1, None, Some("Slow.")), true),
            (290, message(0.2, diagnostics, None), true),
            (300, message(1.0, diagnostics, None), true),
            (310, message(0.5, diagnostics, None), false),
            (550, message(0.5, diagnostics, None), true),
        ];
        let mut gate = ProgressGate::default();
        for (ms, progress, through) in calls {
            let now = base + Duration::from_millis(ms);
            assert_eq!(gate.lets_through(now, &progress), through, "at {ms} ms");
        }
    }

    #[test]
    fn every_message_of_the_encoding_passes_the_limit_of_the_window() {
        let base = Instant::now();
        let message = |fraction: f32, stage: Option<JobStage>| JobProgress {
            frames_done: 180,
            frames_total: 181,
            fraction,
            eta_secs: None,
            stage,
            note: None,
        };
        let encoding = |f| Some(JobStage::Encoding { fraction: f });
        let calls = [
            (0, message(0.99, None), true),
            (10, message(0.991, None), false),
            (20, message(1.0, encoding(0.0)), true),
            (30, message(1.0, encoding(0.01)), true),
        ];
        let mut gate = ProgressGate::default();
        for (ms, progress, through) in calls {
            let now = base + Duration::from_millis(ms);
            assert_eq!(gate.lets_through(now, &progress), through, "at {ms} ms");
        }
    }
}
