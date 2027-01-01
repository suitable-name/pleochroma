//! Cooperative interruption of an active pass, as when another design is selected.

use crate::{
    bridge::render_thread::context::wake::LoopWake,
    gui::thread_start::start_scoped,
};
use std::{
    io,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{RecvTimeoutError, channel},
    },
    thread,
    time::{Duration, Instant},
};

/// Requests cancellation after the deadline, wakes `wake` so a waiting pass sees it, then
/// measures time until work returns.
/// This does not impose a hard timeout on shader compilation or a GPU wait. A fast
/// operation wakes the timer immediately rather than waiting out the deadline.
///
/// # Errors
///
/// If the timer cannot start, the work is dropped unrun.
pub(super) fn with_deadline<T>(
    cancel: &AtomicBool,
    wake: &LoopWake,
    after_ms: Option<u64>,
    work: impl FnOnce() -> T,
) -> io::Result<(T, Option<f64>)> {
    let Some(after_ms) = after_ms else {
        return Ok((work(), None));
    };
    thread::scope(|scope| {
        let (done_tx, done_rx) = channel();
        let timer = start_scoped("bench-deadline", scope, move || {
            match done_rx.recv_timeout(Duration::from_millis(after_ms)) {
                Err(RecvTimeoutError::Timeout) => {
                    let requested = Instant::now();
                    cancel.store(true, Ordering::Release);
                    wake.notify();
                    tracing::info!(
                        target: "pleochroma_cut::render_bench",
                        after_ms,
                        "benchmark cancellation requested"
                    );
                    Some(requested)
                }
                Ok(()) | Err(RecvTimeoutError::Disconnected) => None,
            }
        })?;
        let result = work();
        let returned = Instant::now();
        let _ = done_tx.send(());
        let requested = match timer.join() {
            Ok(requested) => requested,
            Err(payload) => std::panic::resume_unwind(payload),
        };
        let latency_ms = requested
            .map(|instant| returned.saturating_duration_since(instant).as_secs_f64() * 1000.0);
        Ok((result, latency_ms))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness_support::refuse_next_thread;
    use std::cell::Cell;

    #[test]
    fn a_refused_deadline_is_an_error_and_the_work_does_not_run() {
        let cancel = AtomicBool::new(false);
        let wake = LoopWake::default();
        let ran = Cell::new(false);
        let fault = refuse_next_thread("bench-deadline");
        let error = with_deadline(&cancel, &wake, Some(5), || ran.set(true))
            .expect_err("the timer was refused");
        assert_eq!(error.to_string(), "refused by the UI harness");
        assert!(fault.reached());
        assert!(!ran.get());
        assert!(!cancel.load(Ordering::Acquire));

        assert_eq!(with_deadline(&cancel, &wake, None, || 7).expect("no timer"), (7, None));
        assert_eq!(
            with_deadline(&cancel, &wake, Some(60_000), || 7).expect("the timer starts"),
            (7, None),
        );
        assert!(!cancel.load(Ordering::Acquire));
    }
}
