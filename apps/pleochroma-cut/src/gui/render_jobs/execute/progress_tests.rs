//! What a still and a video hand to the job sink, message by message.

use super::*;
use crate::bridge::{export_thread::TracingTick, solve_note::SOLVE_NOTE};

#[test]
fn a_still_reports_its_stage_keeps_its_bar_and_carries_a_note() {
    let now = Instant::now();
    let mut timeline = PictureTimeline::default();
    let tick = |fraction, done| {
        ExportProgress::Tracing(TracingTick {
            fraction,
            samples_done: done,
            samples_total: 10,
            preview: None,
        })
    };
    let base = JobProgress {
        frames_done: 0,
        frames_total: 1,
        fraction: 0.0,
        eta_secs: None,
        stage: None,
        note: None,
    };
    assert_eq!(
        still_progress(
            &mut timeline,
            now,
            ExportProgress::Shadow { fraction: 0.45 }
        ),
        JobProgress {
            stage: Some(JobStage::StoneShadow { fraction: 0.45 }),
            ..base.clone()
        }
    );
    assert_eq!(
        still_progress(&mut timeline, now, tick(0.5, 5)),
        JobProgress {
            fraction: 0.5,
            ..base.clone()
        }
    );
    assert_eq!(
        still_progress(&mut timeline, now, ExportProgress::Note("Slow.".to_owned())),
        JobProgress {
            fraction: 0.5,
            note: Some("Slow.".to_owned()),
            ..base
        }
    );
    assert_eq!(
        still_progress(&mut timeline, now, ExportProgress::LostLight),
        JobProgress {
            fraction: 0.5,
            note: Some(format!("{SOLVE_NOTE}.")),
            ..base
        }
    );
    assert_eq!(
        still_progress(
            &mut timeline,
            now,
            ExportProgress::Diagnostics { fraction: 0.75 }
        ),
        JobProgress {
            fraction: 0.75,
            stage: Some(JobStage::Diagnostics),
            ..base
        }
    );
}

#[test]
fn a_videos_job_progress_carries_the_stage_of_its_frame() {
    struct Seen(Vec<JobProgress>);
    impl JobSink for Seen {
        fn progress(&mut self, progress: &JobProgress) {
            self.0.push(progress.clone());
        }
        fn frame_finished(&mut self, _: u32, _: u32) {}
    }

    let mut seen = Seen(Vec::new());
    {
        let mut reporter = SinkReporter {
            sink: &mut seen,
            eta: EtaEstimator::default(),
            frames_done: 2,
            work: None,
            lost_light: false,
            percent: PercentSteps::default(),
            now: &Instant::now,
        };
        reporter.frame_progress(FrameProgress {
            index: 2,
            total: 10,
            fraction: 0.5,
            stage: Some(JobStage::Diagnostics),
            note: None,
            lost_light: false,
        });
        assert!(!reporter.lost_light);
        reporter.frame_progress(FrameProgress {
            index: 2,
            total: 10,
            fraction: 0.5,
            stage: None,
            note: Some(format!("{SOLVE_NOTE}.")),
            lost_light: true,
        });
        assert!(reporter.lost_light);
    }
    let first = JobProgress {
        frames_done: 2,
        frames_total: 10,
        fraction: 0.25,
        eta_secs: None,
        stage: Some(JobStage::Diagnostics),
        note: None,
    };
    assert_eq!(seen.0[0], first);
    assert_eq!(seen.0[1].stage, None);
    assert_eq!(seen.0[1].fraction, 0.25);
    assert_eq!(seen.0[1].note, Some(format!("{SOLVE_NOTE}.")));
}
