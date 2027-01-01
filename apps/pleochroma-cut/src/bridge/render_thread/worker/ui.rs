//! The render thread's hand-offs to the Slint UI, behind one object-safe trait so the loop
//! state does not carry the five callback types of [`spawn_render_thread`].
//!
//! [`spawn_render_thread`]: super::spawn_render_thread

use super::super::{
    frame_helpers::{
        FrameActivityFlags, ProgressAfterStop, push_trace_progress, push_trace_stopped,
    },
    metrics_worker::{MetricsWorker, ViewFigures, push_if_fresh},
    trace_state::TraceActivitySink,
};
use slint::{SharedString, Weak};
use std::sync::{Arc, atomic::AtomicBool};

/// What the live loop pushes to the UI. Every method queues work on the Slint event loop.
pub(super) trait ViewportUi {
    /// Queues the preparing/rendering status before material preparation or tracing can
    /// block the loop.
    fn trace_progress(&self, cancel: Arc<AtomicBool>, generation: u64, flags: FrameActivityFlags);

    /// Queues the end of the announced trace: nothing renders. Runs after everything this
    /// thread queued before.
    fn trace_stopped(&self, progress: ProgressAfterStop);

    /// Pushes the cutter-facing reason the design cannot be traced (empty when resolved).
    fn trace_refusal(&self, text: SharedString);

    /// Pushes the non-blocking trace note (empty when none).
    fn trace_note(&self, text: SharedString);

    /// Pushes the GPU status message (empty when healthy).
    fn gpu_status(&self, text: SharedString);

    /// The metrics push without a picture: only a newer evaluation, and only while no
    /// display cycle is to be waited for (`ui_idle`).
    fn metrics_if_fresh(&self, worker: &MetricsWorker, pushed_version: &mut u64, ui_idle: bool);
}

/// The UI handle and the four callbacks the loop pushes through (the image callback belongs
/// to the display thread).
pub(super) struct UiSink<T: TraceActivitySink, M, S, R, N> {
    /// The window the callbacks run on, from the event loop.
    pub(super) ui_weak: Weak<T>,
    /// Pushes the gemological metrics without an image.
    pub(super) update_metrics: M,
    /// Pushes the GPU status message.
    pub(super) update_gpu_status: S,
    /// Pushes the trace refusal.
    pub(super) update_trace_refusal: R,
    /// Pushes the trace note.
    pub(super) update_trace_note: N,
}

impl<T, M, S, R, N> ViewportUi for UiSink<T, M, S, R, N>
where
    T: TraceActivitySink + 'static,
    M: Fn(&T, ViewFigures) + Send + 'static + Clone,
    S: Fn(&T, SharedString) + Send + 'static + Clone,
    R: Fn(&T, SharedString) + Send + 'static + Clone,
    N: Fn(&T, SharedString) + Send + 'static + Clone,
{
    fn trace_progress(&self, cancel: Arc<AtomicBool>, generation: u64, flags: FrameActivityFlags) {
        push_trace_progress(&self.ui_weak, cancel, generation, flags);
    }

    fn trace_stopped(&self, progress: ProgressAfterStop) {
        push_trace_stopped(&self.ui_weak, progress);
    }

    fn trace_refusal(&self, text: SharedString) {
        let update_trace_refusal = self.update_trace_refusal.clone();
        let _ = self.ui_weak.upgrade_in_event_loop(move |ui| {
            update_trace_refusal(&ui, text);
        });
    }

    fn trace_note(&self, text: SharedString) {
        let update_trace_note = self.update_trace_note.clone();
        let _ = self.ui_weak.upgrade_in_event_loop(move |ui| {
            update_trace_note(&ui, text);
        });
    }

    fn gpu_status(&self, text: SharedString) {
        let update_gpu_status = self.update_gpu_status.clone();
        let _ = self.ui_weak.upgrade_in_event_loop(move |ui| {
            update_gpu_status(&ui, text);
        });
    }

    fn metrics_if_fresh(&self, worker: &MetricsWorker, pushed_version: &mut u64, ui_idle: bool) {
        push_if_fresh(
            worker,
            pushed_version,
            ui_idle,
            &self.ui_weak,
            &self.update_metrics,
        );
    }
}
