//! What the window shows of the trace: the progress bar and the "Rendering" activity.
//!
//! Announcements, pictures and stops reach the window on routes without an order among each
//! other, so each takes a [`TraceStamp`] when the render loop makes it and the window applies
//! one only when it is newer than the last applied one.

use super::{
    frame_helpers::{FrameActivityFlags, ProgressAfterStop},
    progress::Stage,
};
use crate::ActivityModel;
use slint::ComponentHandle;
use std::sync::atomic::{AtomicU64, Ordering};

/// The stamp of the next message; one counter for the process, so a render loop that is built
/// again never starts below the numbers a window has seen.
static NEXT_STAMP: AtomicU64 = AtomicU64::new(1);

/// The place of a message about the trace in the order the render loop made them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct TraceStamp(u64);

impl TraceStamp {
    /// Below every stamp [`Self::next`] hands out; a message with it is never applied.
    pub(super) const NONE: Self = Self(0);

    /// A stamp above every one handed out before.
    pub(super) fn next() -> Self {
        Self(NEXT_STAMP.fetch_add(1, Ordering::Relaxed))
    }
}

/// What the window shows of the trace.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct ShownTrace {
    /// The id of the running "Rendering" activity.
    activity: Option<i32>,
    /// The stamp of the last applied message.
    last: u64,
}

/// The status strip and the progress line, as the trace writes them.
pub trait TraceDisplay {
    /// Registers an indeterminate, non-cancellable rendering activity and returns its id.
    fn start_trace_activity(&self) -> i32;
    /// Finishes the activity `id` names.
    fn finish_trace_activity(&self, id: i32);
    /// Takes the progress back: nothing renders, so no stage, counts or remaining time.
    fn clear_trace_progress(&self);
    /// Reports preparation before the first image and committed final progress.
    fn update_trace_progress(
        &self,
        stage: &Stage,
        scene_generation: u64,
        completed: u32,
        target: u32,
    );
}

/// A window the render threads can show a trace in.
pub trait TraceActivitySink: TraceDisplay + ComponentHandle {}

impl<T: TraceDisplay + ComponentHandle> TraceActivitySink for T {}

impl TraceDisplay for crate::MainWindow {
    fn start_trace_activity(&self) -> i32 {
        self.global::<ActivityModel>().invoke_start_external(
            "trace".into(),
            "Rendering".into(),
            false,
        )
    }

    fn finish_trace_activity(&self, id: i32) {
        self.global::<ActivityModel>().invoke_finish_external(id);
    }

    fn clear_trace_progress(&self) {
        super::progress::stop(self);
    }

    fn update_trace_progress(
        &self,
        stage: &Stage,
        scene_generation: u64,
        completed: u32,
        target: u32,
    ) {
        super::progress::update_progress(self, stage, scene_generation, completed, target);
    }
}

/// Finishes the running trace activity, if there is one.
fn end_activity<T: TraceDisplay>(ui: &T, trace: &mut ShownTrace) {
    if let Some(id) = trace.activity.take() {
        ui.finish_trace_activity(id);
    }
}

/// Applies an announcement or a picture, unless something newer has been applied.
///
/// A "Rendering" activity starts with the first frame that is neither a camera-orbit redraw nor
/// converged, and a converged frame that is no preview ends it, so orbiting does not flicker the
/// status strip.
pub(super) fn show<T: TraceDisplay>(
    ui: &T,
    trace: &mut ShownTrace,
    generation: u64,
    flags: FrameActivityFlags,
) {
    if flags.stamp.0 <= trace.last {
        return;
    }
    trace.last = flags.stamp.0;
    if !flags.camera_moving && trace.activity.is_none() && !flags.converged {
        trace.activity = Some(ui.start_trace_activity());
    }
    if flags.converged && !flags.phase.is_preview() {
        end_activity(ui, trace);
    }
    ui.update_trace_progress(
        &Stage::of(flags.phase, flags.samples),
        generation,
        flags.samples,
        flags.target_samples,
    );
}

/// Ends the trace, unless something newer has been applied.
pub(super) fn stop<T: TraceDisplay>(
    ui: &T,
    trace: &mut ShownTrace,
    stamp: TraceStamp,
    progress: ProgressAfterStop,
) {
    if stamp.0 <= trace.last {
        return;
    }
    trace.last = stamp.0;
    end_activity(ui, trace);
    if progress == ProgressAfterStop::Clear {
        ui.clear_trace_progress();
    }
}

/// One call a [`CountingTrace`] received.
#[cfg(test)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum TraceCall {
    Started(i32),
    Finished(i32),
    Cleared,
    /// The stage, the samples and the target.
    Progress(Stage, u32, u32),
}

/// A display that records what it was told; its activity ids count from 1.
#[cfg(test)]
#[derive(Default)]
pub(super) struct CountingTrace {
    calls: std::cell::RefCell<Vec<TraceCall>>,
    ids: std::cell::Cell<i32>,
}

#[cfg(test)]
impl CountingTrace {
    /// Everything recorded since the last read.
    pub(super) fn take(&self) -> Vec<TraceCall> {
        self.calls.take()
    }

    fn record(&self, call: TraceCall) {
        self.calls.borrow_mut().push(call);
    }
}

#[cfg(test)]
impl TraceDisplay for CountingTrace {
    fn start_trace_activity(&self) -> i32 {
        let id = self.ids.get() + 1;
        self.ids.set(id);
        self.record(TraceCall::Started(id));
        id
    }

    fn finish_trace_activity(&self, id: i32) {
        self.record(TraceCall::Finished(id));
    }

    fn clear_trace_progress(&self) {
        self.record(TraceCall::Cleared);
    }

    fn update_trace_progress(&self, stage: &Stage, _: u64, completed: u32, target: u32) {
        self.record(TraceCall::Progress(stage.clone(), completed, target));
    }
}

#[cfg(test)]
mod tests {
    use super::{super::local_preview::RenderPhase, *};

    /// The announcement of a final trace of two samples, stamped `stamp`.
    fn announcement(stamp: u64) -> FrameActivityFlags {
        FrameActivityFlags {
            phase: RenderPhase::Final,
            samples: 0,
            target_samples: 2,
            camera_moving: false,
            converged: false,
            stamp: TraceStamp(stamp),
        }
    }

    /// The finished picture of the same trace.
    fn finished(stamp: u64) -> FrameActivityFlags {
        FrameActivityFlags {
            samples: 2,
            converged: true,
            ..announcement(stamp)
        }
    }

    #[test]
    fn an_announcement_older_than_the_shown_picture_changes_nothing() {
        let (ui, mut trace) = (CountingTrace::default(), ShownTrace::default());
        show(&ui, &mut trace, 7, finished(2));
        show(&ui, &mut trace, 7, announcement(1));
        assert_eq!(ui.take(), [TraceCall::Progress(Stage::Rendering, 2, 2)]);

        let (ui, mut trace) = (CountingTrace::default(), ShownTrace::default());
        show(&ui, &mut trace, 7, announcement(1));
        show(&ui, &mut trace, 7, finished(2));
        assert_eq!(
            ui.take(),
            [
                TraceCall::Started(1),
                TraceCall::Progress(Stage::PreparingTrace, 0, 2),
                TraceCall::Finished(1),
                TraceCall::Progress(Stage::Rendering, 2, 2),
            ]
        );
    }

    #[test]
    fn a_stop_is_not_undone_by_an_older_picture() {
        let (ui, mut trace) = (CountingTrace::default(), ShownTrace::default());
        show(&ui, &mut trace, 7, announcement(1));
        stop(&ui, &mut trace, TraceStamp(3), ProgressAfterStop::Keep);
        let frame = FrameActivityFlags {
            samples: 1,
            ..announcement(2)
        };
        show(&ui, &mut trace, 7, frame);
        stop(&ui, &mut trace, TraceStamp(3), ProgressAfterStop::Keep);
        assert_eq!(
            ui.take(),
            [
                TraceCall::Started(1),
                TraceCall::Progress(Stage::PreparingTrace, 0, 2),
                TraceCall::Finished(1),
            ]
        );
    }

    #[test]
    fn a_stop_clears_the_progress_only_when_nothing_can_be_drawn() {
        let stopped = |running: bool, progress| {
            let (ui, mut trace) = (CountingTrace::default(), ShownTrace::default());
            if running {
                show(&ui, &mut trace, 7, announcement(1));
                let _ = ui.take();
            }
            stop(&ui, &mut trace, TraceStamp(2), progress);
            ui.take()
        };
        assert_eq!(
            stopped(true, ProgressAfterStop::Clear),
            [TraceCall::Finished(1), TraceCall::Cleared]
        );
        assert_eq!(
            stopped(true, ProgressAfterStop::Keep),
            [TraceCall::Finished(1)]
        );
        assert_eq!(
            stopped(false, ProgressAfterStop::Clear),
            [TraceCall::Cleared]
        );
        assert_eq!(stopped(false, ProgressAfterStop::Keep), [] as [TraceCall; 0]);
    }

    /// One activity per picture. Fails when `show` starts an activity without asking whether
    /// one runs (the condition `trace.activity.is_none()` dropped): four starts, not one.
    #[test]
    fn the_rendering_activity_starts_once_and_ends_with_the_final_picture() {
        let (ui, mut trace) = (CountingTrace::default(), ShownTrace::default());
        for (stamp, samples) in (1..=5).zip(0..=4) {
            let frame = FrameActivityFlags {
                samples,
                target_samples: 4,
                converged: samples == 4,
                ..announcement(stamp)
            };
            show(&ui, &mut trace, 7, frame);
        }
        assert_eq!(
            ui.take(),
            [
                TraceCall::Started(1),
                TraceCall::Progress(Stage::PreparingTrace, 0, 4),
                TraceCall::Progress(Stage::Rendering, 1, 4),
                TraceCall::Progress(Stage::Rendering, 2, 4),
                TraceCall::Progress(Stage::Rendering, 3, 4),
                TraceCall::Finished(1),
                TraceCall::Progress(Stage::Rendering, 4, 4),
            ]
        );
    }

    /// A moving camera starts nothing and a preview ends nothing. Fails when `show` ends the
    /// activity for a preview too (the condition `!flags.phase.is_preview()` dropped).
    #[test]
    fn a_camera_drag_and_a_preview_leave_the_activity_alone() {
        let of_four = |stamp| FrameActivityFlags {
            target_samples: 4,
            ..announcement(stamp)
        };
        let (ui, mut trace) = (CountingTrace::default(), ShownTrace::default());
        let moving = FrameActivityFlags {
            phase: RenderPhase::Moving,
            camera_moving: true,
            ..of_four(1)
        };
        show(&ui, &mut trace, 7, moving);
        assert_eq!(ui.take(), [TraceCall::Progress(Stage::CameraPreview, 0, 4)]);

        let (ui, mut trace) = (CountingTrace::default(), ShownTrace::default());
        show(&ui, &mut trace, 7, of_four(1));
        let bootstrap = FrameActivityFlags {
            phase: RenderPhase::Bootstrap,
            converged: true,
            ..of_four(2)
        };
        show(&ui, &mut trace, 7, bootstrap);
        assert_eq!(
            ui.take(),
            [
                TraceCall::Started(1),
                TraceCall::Progress(Stage::PreparingTrace, 0, 4),
                TraceCall::Progress(Stage::ScenePreview, 0, 4),
            ]
        );

        let dragged = FrameActivityFlags {
            samples: 4,
            camera_moving: true,
            converged: true,
            ..of_four(3)
        };
        show(&ui, &mut trace, 7, dragged);
        assert_eq!(
            ui.take(),
            [
                TraceCall::Finished(1),
                TraceCall::Progress(Stage::Rendering, 4, 4),
            ]
        );
    }

    #[test]
    fn stamps_only_grow_and_a_message_without_one_is_ignored() {
        let a = TraceStamp::next();
        let b = TraceStamp::next();
        assert!(TraceStamp::NONE < a && a < b);

        let (ui, mut trace) = (CountingTrace::default(), ShownTrace::default());
        show(&ui, &mut trace, 7, announcement(TraceStamp::NONE.0));
        assert_eq!(ui.take(), [] as [TraceCall; 0]);
    }
}
