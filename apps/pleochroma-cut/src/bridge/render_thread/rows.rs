//! The one row loop of the processor's tracers.

use crate::gui::background::run_parts;
use std::sync::{Mutex, PoisonError};

/// Hands every row to exactly one of `threads` threads, the calling one among them, and returns
/// what each thread collected. `trace` gets the row and the thread's own record; `false` ends
/// that thread. Which thread draws a row never changes the row.
///
/// Rows through the stone cost far more than background rows, so each thread takes the next row
/// instead of a fixed band.
pub(super) fn trace_rows<R: Send, T: Send + Default>(
    threads: usize,
    rows: Vec<R>,
    trace: impl Fn(R, &mut T) -> bool + Sync,
) -> Vec<T> {
    let rows = Mutex::new(rows.into_iter());
    run_parts("live-rows", threads.max(1), |_| {
        let mut mine = T::default();
        loop {
            // A statement of its own: the lock is free while the row is drawn.
            let next = rows.lock().unwrap_or_else(PoisonError::into_inner).next();
            let Some(row) = next else {
                break;
            };
            if !trace(row, &mut mine) {
                break;
            }
        }
        mine
    })
    // The guard of the render loop reports it.
    .unwrap_or_else(|text| std::panic::resume_unwind(Box::new(text)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness_support::refuse_next_thread;
    use std::panic::AssertUnwindSafe;

    /// The visits of every row and the sum of the threads' records.
    fn drawn(threads: usize, rows: usize) -> (Vec<usize>, usize) {
        let mut visits = vec![0_usize; rows];
        let records = trace_rows(
            threads,
            visits.iter_mut().collect(),
            |row, mine: &mut usize| {
                *row += 1;
                *mine += 1;
                true
            },
        );
        (visits, records.into_iter().sum())
    }

    #[test]
    fn every_row_is_drawn_once_also_when_every_helper_is_refused() {
        let once = (vec![1; 9], 9);
        assert_eq!(drawn(4, 9), once);
        let fault = refuse_next_thread("live-rows");
        assert_eq!(drawn(4, 9), once, "helpers refused");
        assert!(fault.reached());
        assert_eq!(drawn(1, 9), once);
        assert_eq!(drawn(0, 9), once);
        assert_eq!(drawn(4, 0), (Vec::new(), 0));
    }

    #[test]
    fn a_row_that_ends_its_thread_leaves_the_rest_undrawn() {
        let records = trace_rows(
            1,
            (0..5_usize).collect(),
            |row, mine: &mut Vec<usize>| {
                mine.push(row);
                row != 2
            },
        );
        assert_eq!(records, [vec![0, 1, 2]]);
    }

    #[test]
    fn a_panic_in_a_row_reaches_the_caller_with_its_text() {
        let payload = std::panic::catch_unwind(AssertUnwindSafe(|| {
            trace_rows(3, vec![0, 1, 2], |row, (): &mut ()| {
                assert!(row != 1, "row one");
                true
            })
        }))
        .expect_err("the panic reaches the caller");
        assert_eq!(crate::gui::background::panic_text(&*payload), "row one");
    }
}
