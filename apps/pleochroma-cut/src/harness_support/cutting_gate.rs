//! A gate in front of cutting mode's read of the marks (`ui-harness` only).
//!
//! While the gate is blocked, the library worker waits with a queued read of the marks, so the
//! harness can replace or edit the design in that window. The count of delivered answers tells
//! it when the window has received the read, without advancing the clock of the window.

use super::{
    holds::{Switch, SwitchHold},
    thread_gate::ThreadGate,
};
use std::sync::atomic::{AtomicUsize, Ordering};

/// Whether the delivery check is told that the editor state is in use.
static DESIGN_BUSY: Switch = Switch::new();

/// Makes cutting mode's delivery check see the editor state as in use until the guard is dropped.
pub fn hold_cutting_design_busy() -> SwitchHold {
    DESIGN_BUSY.hold()
}

/// Whether the delivery check must see the editor state as in use.
#[must_use]
pub fn cutting_design_busy() -> bool {
    DESIGN_BUSY.is_on()
}

/// Ends the library worker, so that the next job has to start a new thread.
pub fn end_cutting_worker() {
    crate::gui::harness_end_cutting_worker();
}

/// The library worker waits here before reading the marks.
pub static CUTTING_LOADS: ThreadGate = ThreadGate::new();
/// Answers the window has received.
static DELIVERED: AtomicUsize = AtomicUsize::new(0);
/// Pictures of a step that cutting mode asked for.
static PICTURES: AtomicUsize = AtomicUsize::new(0);

/// How many pictures cutting mode asked for since the process started.
#[must_use]
pub fn cutting_pictures() -> usize {
    PICTURES.load(Ordering::Acquire)
}

/// Called by cutting mode when it asks for a picture.
pub fn note_cutting_picture() {
    PICTURES.fetch_add(1, Ordering::AcqRel);
}

/// How many answers to a read the window has received since the process started.
#[must_use]
pub fn cutting_loads_delivered() -> usize {
    DELIVERED.load(Ordering::Acquire)
}

/// Called by the window when an answer arrives.
pub fn note_cutting_load_delivered() {
    DELIVERED.fetch_add(1, Ordering::AcqRel);
}

/// Called by the library worker before it reads: returns at once while the gate is open.
pub fn wait_cutting_load_gate() {
    CUTTING_LOADS.wait();
}
