//! A gate in front of the delivery of one Open read (`ui-harness` only).
//!
//! While a file name is held, the real reader thread of an Open of that file waits after it has
//! read the file and before it hands the result to the window, so the harness decides which of two
//! opens completes last. A one-shot fault makes the next read panic.

use super::{
    fault_guard::{ArmedFault, OneShot},
    thread_gate::ThreadGate,
};
use std::{
    path::Path,
    sync::atomic::{AtomicUsize, Ordering},
};

/// The file read waits here before sending its result to the window.
pub static OPEN_READS: ThreadGate = ThreadGate::new();
/// The workers that find and open a folder wait here.
pub static FOLDER_PROBES: ThreadGate = ThreadGate::new();

/// Called by the worker of `gui::external_links` before it looks for its folder.
pub fn wait_folder_gate() {
    FOLDER_PROBES.wait();
}

/// Read results the window has finished handling.
static DELIVERED: AtomicUsize = AtomicUsize::new(0);

/// How many Open reads the window has finished handling since the process began.
#[must_use]
pub fn open_reads_delivered() -> usize {
    DELIVERED.load(Ordering::Acquire)
}

/// Called by the real reader thread with its result in hand.
pub fn wait_open_read_gate(path: &Path) {
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
        return;
    };
    OPEN_READS.wait_as(name);
}

/// Called on the window thread after a read result was handled.
pub fn note_open_read_delivered() {
    DELIVERED.fetch_add(1, Ordering::AcqRel);
}

/// Whether the next Open read panics.
static READ_PANIC: OneShot<()> = OneShot::new();

/// Makes the reader of the next Open panic.
pub fn panic_next_open_read() -> ArmedFault {
    READ_PANIC.arm((), "the panic of the next Open read")
}

/// Consumes the fault armed by [`panic_next_open_read`].
pub fn take_open_read_panic() -> bool {
    READ_PANIC.take_if(|()| true).is_some()
}
