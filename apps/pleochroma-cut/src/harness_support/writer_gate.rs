//! Gates in front of worker threads (`ui-harness` only): the native save writer, the background
//! auto-solve worker, the Deep Solve worker, the write-time solve worker, the Color Pattern
//! color solver, the library search, the script export, the opening of the library and the
//! Rough Planner's plan worker.
//!
//! While a gate is blocked, a real worker that reaches it waits, after its preparation and before
//! its effect, so the harness can edit, cancel or replace the design in that window and then
//! check what the released worker's answer does. The order is fixed, not timed.

use super::thread_gate::ThreadGate;
use std::sync::atomic::{AtomicUsize, Ordering};

/// The native save writer.
pub static NATIVE_WRITERS: ThreadGate = ThreadGate::new();

/// The real Re-score Trials worker, before its first item.
pub static TRIAL_SCORE_WORKERS: ThreadGate = ThreadGate::new();

static FINISHED_HELD_TRIAL_SCORES: AtomicUsize = AtomicUsize::new(0);

/// Finishes the work of a trial score that was held at its worker gate.
pub fn note_held_trial_score_finished() {
    FINISHED_HELD_TRIAL_SCORES.fetch_add(1, Ordering::Release);
}

/// The count of held trial score workers that returned after their scoring loop.
#[must_use]
pub fn finished_held_trial_scores() -> usize {
    FINISHED_HELD_TRIAL_SCORES.load(Ordering::Acquire)
}

/// The One Tier and Two Tiers sweep workers, before they can finish any angle.
pub static ANGLE_SWEEPS: ThreadGate = ThreadGate::new();

/// The background auto-solve worker: waits after its dispatch and before it solves.
pub static AUTO_SOLVE_WORKERS: ThreadGate = ThreadGate::new();

/// The worker of the library's local searches: waits after it took a request and before it
/// opens the library.
pub static LIBRARY_SEARCHES: ThreadGate = ThreadGate::new();

/// The first opening of the design library: waits before the file is opened.
pub static LIBRARY_OPENINGS: ThreadGate = ThreadGate::new();

/// The look at the HDR map files of an export: waits before the disk is asked.
pub static EXPORT_MAP_CHECKS: ThreadGate = ThreadGate::new();

/// The Deep Solve worker: waits after its dispatch and before it solves. A worker that waited
/// reports one progress tick when it goes on.
pub static DEEP_SOLVE_WORKERS: ThreadGate = ThreadGate::new();

/// The Rough Planner's plan worker: waits after its start and before it reads the library.
pub static PLAN_WORKERS: ThreadGate = ThreadGate::new();

/// The finished search, after reporting Preparing and before formatting its layouts.
pub static PLAN_FORMAT_WORKERS: ThreadGate = ThreadGate::new();

/// The script export: waits before it reads the queue.
pub static SCRIPT_WRITES: ThreadGate = ThreadGate::new();
/// A video copy that has been admitted and prepared, just before measuring its curves.
pub static VIDEO_COPY_MEASURES: ThreadGate = ThreadGate::new();

/// The HDR worker: waits before it runs a request.
pub static HDR_WORK: ThreadGate = ThreadGate::new();

/// Called by the HDR worker before it runs a request: returns at once while the gate is open.
pub fn wait_hdr_work_gate() {
    HDR_WORK.wait();
}

/// The looks for a design to offer at the start: each worker waits before it answers.
pub static STARTUP_SCANS: ThreadGate = ThreadGate::new();

/// The write-time solve worker: a full solve for a save, an export or a comparison waits here
/// before it solves.
pub static WRITE_SOLVE_WORKERS: ThreadGate = ThreadGate::new();

/// The color solver of the Color Pattern window: waits before it solves one color.
pub static COLOR_SOLVES: ThreadGate = ThreadGate::new();

/// Called by the color solver before it solves: returns at once while the gate is open.
pub fn wait_color_solve_gate() {
    COLOR_SOLVES.wait();
}

/// Called by the real writer thread before it writes: returns at once while the gate is open.
pub fn wait_native_writer_gate() {
    NATIVE_WRITERS.wait();
}
