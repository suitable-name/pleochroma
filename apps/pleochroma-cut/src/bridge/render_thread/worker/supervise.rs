//! Keeps the thread "render" alive across a panic.
//!
//! Each iteration runs guarded. After a panic nothing the loop holds can be trusted, so a new
//! loop takes its place with fresh caches, buffers, engines, workers and display thread; only
//! what the window was told, and a retired graphics card, are carried over. The new loop stays
//! out of the input that panicked until an edit replaces it.

use super::{
    super::{display_thread::DisplayHandle, frame_helpers::ProgressAfterStop},
    state::LiveLoop,
};
use crate::gui::background::guarded;
use std::{
    rc::Rc,
    sync::{Arc, atomic::AtomicBool},
};

/// The refusal line's text after a panic of one iteration.
pub(super) const PANIC_REFUSAL: &str =
    "The live render hit an internal error. Turn the view or change the design to try again.";

/// The last word of the thread when even a new loop panics.
pub(super) const GAVE_UP_REFUSAL: &str =
    "The live render stopped because of an internal error. Restart the program to try again.";

impl LiveLoop {
    /// Whether `cancel` belongs to the input that panicked. Any other input clears the record.
    pub(super) fn halted_by(&mut self, cancel: &Arc<AtomicBool>) -> bool {
        if self
            .halted
            .as_ref()
            .is_some_and(|halted| Arc::ptr_eq(halted, cancel))
        {
            return true;
        }
        self.halted = None;
        false
    }

    /// Runs the test's `probe` on the inputs of this iteration.
    #[cfg(test)]
    pub(super) fn run_probe(&self, inp: &super::super::context::FrameInputs) {
        if let Some(probe) = &self.probe {
            probe(inp);
        }
    }
}

/// Puts a new loop in the place of one that panicked.
pub(super) fn restart(live: &mut LiveLoop, spawn_display: &dyn Fn() -> DisplayHandle) {
    let mut fresh = LiveLoop::new(
        Arc::clone(&live.ctx),
        Rc::clone(&live.reports.ui),
        spawn_display,
    );
    fresh.reports.last_gpu_status = live.reports.last_gpu_status.take();
    fresh.reports.last_trace_refusal = live.reports.last_trace_refusal.take();
    fresh.reports.last_trace_note = live.reports.last_trace_note.take();
    fresh.reports.trace_running = live.reports.trace_running;
    fresh.tracer.retreat.resume_from(&live.tracer.retreat);
    fresh.halted = live.in_hand.take();
    #[cfg(test)]
    {
        fresh.probe = live.probe.take();
    }
    if live.tracer.gpu_backend.retired() {
        fresh.tracer.gpu_backend.retire();
    }
    if live.tracer.engine_cache.gpu_retired() {
        fresh.tracer.engine_cache.retire_gpu();
    }
    *live = fresh;
}

/// One guarded iteration; `false` once the loop is told to stop.
pub(super) fn step(live: &mut LiveLoop, spawn_display: &dyn Fn() -> DisplayHandle) -> bool {
    let Ok(go_on) = guarded("The live render", || live.step_once()) else {
        restart(live, spawn_display);
        live.reports.refusal(Some(PANIC_REFUSAL));
        // The announced trace was carried over; nothing renders until the next edit.
        live.reports.trace_stopped(ProgressAfterStop::Clear);
        live.tracer.retreat.wait();
        return true;
    };
    go_on
}

/// Runs the loop that `first` builds until it is told to stop. `give_up` gets the last word
/// when even a restart panics.
pub(super) fn run(
    first: impl FnOnce() -> LiveLoop,
    spawn_display: &dyn Fn() -> DisplayHandle,
    give_up: impl FnOnce(&'static str),
) {
    let supervised = guarded("The live render thread", || {
        let mut live = first();
        while step(&mut live, spawn_display) {}
    });
    if supervised.is_err() {
        give_up(GAVE_UP_REFUSAL);
    }
}
