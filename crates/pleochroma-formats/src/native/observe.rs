//! Test-only observation of the codec and digest work done on attachment payloads, recorded
//! per thread so tests that run side by side do not see each other.

use std::cell::RefCell;

/// The operation that ran.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Work {
    /// Base64 encoding; the input is the payload.
    Encode,
    /// Base64 decoding; the input is the base64 text.
    Decode,
    /// SHA-256; the input is the payload.
    Digest,
}

thread_local! {
    static WORK: RefCell<Vec<(Work, Vec<u8>)>> = const { RefCell::new(Vec::new()) };
}

/// Notes that `work` ran on `input`.
pub(super) fn record(work: Work, input: &[u8]) {
    WORK.with_borrow_mut(|log| log.push((work, input.to_vec())));
}

/// Everything recorded on this thread since the last call, sorted, so a test compares what was
/// done and how often without depending on the order.
pub(super) fn take() -> Vec<(Work, Vec<u8>)> {
    let mut log = WORK.with_borrow_mut(std::mem::take);
    log.sort();
    log
}
