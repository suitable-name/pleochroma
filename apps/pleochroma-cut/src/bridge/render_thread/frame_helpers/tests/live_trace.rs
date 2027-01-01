//! Accepted-frame receipts and the live trace deadlines in virtual time.

use super::{
    FrameActivityFlags, RenderPhase, TRACE_IDLE_CAP, TRACE_TOTAL_CAP, TraceFrame, TraceStamp,
    TraceWatch, frame_flags, trace_frame,
};
use std::time::Duration;

#[test]
fn only_an_accepted_still_final_frame_carries_trace_samples() {
    let stamp = TraceStamp::next();
    let flags = frame_flags(stamp);
    let shown = TraceFrame { scene: 7, frame: 11, samples: 1, target: 2, converged: false };
    assert_eq!(trace_frame(10, 11, 7, flags), Some(shown));
    assert_eq!(trace_frame(10, 10, 7, flags), None);
    assert_eq!(trace_frame(10, 11, 7, FrameActivityFlags { camera_moving: true, ..flags }), None);
    for phase in [RenderPhase::Bootstrap, RenderPhase::Moving] {
        assert_eq!(trace_frame(10, 11, 7, FrameActivityFlags { phase, ..flags }), None);
    }
    let complete = FrameActivityFlags { samples: 2, converged: true, ..flags };
    assert_eq!(
        trace_frame(11, 12, 7, complete),
        Some(TraceFrame { frame: 12, samples: 2, converged: true, ..shown }),
    );
}

#[test]
fn live_trace_watch_uses_sample_advance_and_has_two_deadlines() {
    let mut watch = TraceWatch::new();
    let mut frame = TraceFrame { scene: 7, frame: 11, samples: 1, target: 256, converged: false };
    let seconds = Duration::from_secs;
    assert!(!watch.has_progress());
    assert!(!watch.finished(None, true), "a local preview cannot count as settled");
    assert!(watch.finished(None, false), "other routes retain their own completion checks");
    for (at, samples) in [(299, 64), (597, 128), (850, 200)] {
        assert!(!watch.expired(seconds(at)));
        frame.frame += 1;
        frame.samples = samples;
        watch.observe(seconds(at), Some(7), Some(frame), Some(frame.frame), 10, true)
            .expect("a new accepted sample count");
        assert!(watch.has_progress());
        assert!(!watch.finished(Some(frame), true));
    }
    assert!(watch.expired(TRACE_TOTAL_CAP));
    frame.frame += 1;
    frame.samples = 256;
    frame.converged = true;
    assert!(watch.finished(Some(frame), true));
    watch.observe(TRACE_TOTAL_CAP, Some(7), Some(frame), Some(frame.frame), 10, false)
        .expect("nothing can extend the cap");
    assert!(watch.expired(TRACE_TOTAL_CAP));
}

#[test]
fn live_trace_watch_does_not_count_duplicates_late_samples_or_wiped_frames() {
    let mut watch = TraceWatch::new();
    let first = TraceFrame { scene: 7, frame: 11, samples: 80, target: 256, converged: false };
    watch.observe(Duration::ZERO, Some(7), Some(first), Some(11), 10, true)
        .expect("first accepted samples");
    let duplicate = TraceFrame { frame: 12, ..first };
    let almost = Duration::from_secs(299);
    watch.observe(almost, Some(7), Some(duplicate), Some(12), 10, true)
        .expect("a repeated sample count changes nothing");
    assert_eq!(
        watch.observe(almost, Some(7), None, Some(12), 10, true),
        Err("the live trace lost its stable frame while settling"),
    );
    let late = TraceFrame { frame: 13, samples: 196, ..first };
    watch.observe(TRACE_IDLE_CAP, Some(7), Some(late), Some(13), 10, true)
        .expect("a late report cannot buy time");
    assert!(watch.expired(TRACE_IDLE_CAP));
    assert!(!watch.finished(Some(late), true));
}
