//! The video reporter reads its own clock for the time left.

use super::*;
use std::cell::{Cell, RefCell};
use std::time::Duration;

/// Keeps every report and every finished frame.
#[derive(Default)]
struct Log {
    progress: RefCell<Vec<JobProgress>>,
    finished: RefCell<Vec<(u32, u32)>>,
}

impl Log {
    fn last(&self) -> JobProgress {
        self.progress.borrow().last().cloned().expect("a report")
    }
}

struct Keeps<'a>(&'a Log);

impl JobSink for Keeps<'_> {
    fn progress(&mut self, progress: &JobProgress) {
        self.0.progress.borrow_mut().push(progress.clone());
    }

    fn frame_finished(&mut self, frames_done: u32, frames_total: u32) {
        self.0.finished.borrow_mut().push((frames_done, frames_total));
    }
}

fn assert_left(progress: &JobProgress, expected: f64) {
    assert!(
        progress
            .eta_secs
            .is_some_and(|left| (left - expected).abs() < 1.0),
        "{progress:?}"
    );
}

fn inside(
    index: usize,
    total: usize,
    note: Option<String>,
    lost_light: bool,
) -> FrameProgress {
    FrameProgress {
        index,
        total,
        fraction: 0.5,
        stage: None,
        note,
        lost_light,
    }
}

/// A changed whole percent of the encoding is posted, a repeated one is not; a GIF that takes
/// over from a failed MP4 starts again at 0.
#[test]
fn the_queue_is_told_each_percent_of_the_encoding_once() {
    let log = Log::default();
    let mut sink = Keeps(&log);
    let now = Instant::now;
    let mut reporter = SinkReporter::starting(&mut sink, 181, &now);
    for share in [0.0, 0.004, 0.01, 0.01, 1.0, 0.0] {
        reporter.encode_progress(share);
    }

    let posted = log.progress.borrow();
    let shares: Vec<f32> = posted
        .iter()
        .filter_map(|progress| match progress.stage {
            Some(JobStage::Encoding { fraction }) => Some(fraction),
            _ => None,
        })
        .collect();
    assert_eq!(shares, [0.0, 0.01, 1.0, 0.0]);
    assert_eq!(posted.len(), 4);
    for progress in posted.iter() {
        assert_eq!((progress.frames_done, progress.frames_total), (181, 181));
        assert_eq!(progress.fraction.to_bits(), 1.0_f32.to_bits());
        assert_eq!(progress.eta_secs, None);
        assert_eq!(progress.note, None);
    }
}

#[test]
fn a_video_has_an_estimate_after_its_first_frame() {
    let log = Log::default();
    let mut sink = Keeps(&log);
    let t0 = Instant::now();
    let clock = Cell::new(t0);
    let now = || clock.get();
    let mut reporter = SinkReporter::starting(&mut sink, 0, &now);
    reporter.work_done(0.01);
    clock.set(t0 + Duration::from_secs(120));
    reporter.frame_saved(0, 1, 100, 120.0);

    let last = log.last();
    assert_eq!(last.frames_done, 1);
    assert_eq!(last.fraction.to_bits(), 0.01_f32.to_bits());
    assert_left(&last, 11_880.0);
    assert_eq!(*log.finished.borrow(), [(1, 100)]);
}

#[test]
fn a_resumed_video_estimates_from_its_own_work() {
    for (work, expected) in [(Some(1.0 / 141.0), 8_400.0), (None, 204.9)] {
        let log = Log::default();
        let mut sink = Keeps(&log);
        let t0 = Instant::now();
        let clock = Cell::new(t0);
        let now = || clock.get();
        let mut reporter = SinkReporter::starting(&mut sink, 40, &now);
        if let Some(work) = work {
            reporter.work_done(work);
        }
        clock.set(t0 + Duration::from_secs(60));
        reporter.frame_saved(40, 41, 181, 60.0);
        assert_left(&log.last(), expected);
    }
}

#[test]
fn a_progress_inside_a_frame_counts_down_and_marks_lost_light() {
    let log = Log::default();
    let mut sink = Keeps(&log);
    let t0 = Instant::now();
    let clock = Cell::new(t0);
    let now = || clock.get();
    let mut reporter = SinkReporter::starting(&mut sink, 0, &now);
    reporter.work_done(0.01);
    clock.set(t0 + Duration::from_secs(120));
    reporter.frame_saved(0, 1, 100, 120.0);
    clock.set(t0 + Duration::from_secs(150));
    reporter.frame_progress(inside(1, 100, Some("n".into()), false));
    let last = log.last();
    assert_eq!(last.frames_done, 1);
    assert!((last.fraction - 0.015).abs() < 1e-6, "{last:?}");
    assert_eq!(last.note.as_deref(), Some("n"));
    assert_left(&last, 11_850.0);

    let log = Log::default();
    let mut sink = Keeps(&log);
    let mut reporter = SinkReporter::starting(&mut sink, 0, &now);
    reporter.frame_progress(inside(0, 0, None, false));
    let last = log.last();
    assert_eq!(last.eta_secs, None);
    assert_eq!(last.fraction.to_bits(), 0.5_f32.to_bits());

    assert!(!reporter.lost_light);
    let sentence = with_solve_note(None, true)
        .expect("a sentence")
        .into_owned();
    reporter.frame_progress(inside(0, 2, Some(sentence), true));
    assert!(reporter.lost_light);
    reporter.frame_progress(inside(0, 2, Some("n".into()), false));
    assert!(reporter.lost_light);
}

#[test]
fn a_hanging_frame_ends_the_time_left_of_the_job() {
    struct Last(Option<f64>);
    impl JobSink for Last {
        fn progress(&mut self, progress: &JobProgress) {
            self.0 = progress.eta_secs;
        }
        fn frame_finished(&mut self, _: u32, _: u32) {}
    }

    let t0 = Instant::now();
    let clock = Cell::new(t0);
    let now = || clock.get();
    let mut sink = Last(None);
    let third = t0 + Duration::from_secs(120);
    for (after, expected) in [(30, Some(390.0)), (100, Some(360.0)), (181, None)] {
        let mut reporter = SinkReporter {
            sink: &mut sink,
            eta: EtaEstimator::default(),
            frames_done: 0,
            work: None,
            lost_light: false,
            percent: PercentSteps::default(),
            now: &now,
        };
        for frame in 0..3_u32 {
            clock.set(t0 + Duration::from_secs(60 * u64::from(frame)));
            reporter.frame_saved(frame as usize, frame as usize + 1, 10, 60.0);
        }
        clock.set(third + Duration::from_secs(after));
        reporter.frame_progress(FrameProgress {
            index: 3,
            total: 10,
            fraction: 0.5,
            stage: None,
            note: None,
            lost_light: false,
        });
        assert_eq!(reporter.frames_done, 3);
        match expected {
            Some(expected) => assert!(
                sink.0.is_some_and(|left| (left - expected).abs() < 0.1),
                "{after} s: {:?}",
                sink.0
            ),
            None => assert_eq!(sink.0, None, "{after} s"),
        }
    }
}
