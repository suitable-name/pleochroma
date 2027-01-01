//! The lanes of the search when the system refuses their helpers.

use super::run_indexed;
use pleochroma::share_out::refuse_helpers;
use std::{
    collections::HashSet,
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, ThreadId},
};

#[test]
fn a_refused_lane_changes_no_result() {
    for (after, stop_at_nine) in [
        (None, false),
        (Some(1), false),
        (Some(0), false),
        (Some(0), true),
    ] {
        let raised = AtomicBool::new(false);
        let stop = || raised.load(Ordering::Relaxed);
        let threads: Mutex<HashSet<ThreadId>> = Mutex::new(HashSet::new());
        let work = |i: usize| {
            threads
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(thread::current().id());
            if stop_at_nine && i == 9 {
                raised.store(true, Ordering::Relaxed);
            }
            i * i
        };
        let refused = after.map(refuse_helpers);
        let results = run_indexed(50, 4, &stop, &work);
        let row = (after, stop_at_nine);
        let done = if stop_at_nine { 10 } else { 50 };
        let expected: Vec<Option<usize>> = (0..50).map(|i| (i < done).then_some(i * i)).collect();
        assert_eq!(results, expected, "{row:?}");
        if let Some(refused) = &refused {
            assert_eq!(refused.refused(), 1, "{row:?}");
        }
        if row == (Some(0), false) {
            let threads = threads.lock().unwrap_or_else(PoisonError::into_inner);
            assert_eq!(*threads, HashSet::from([thread::current().id()]));
        }
    }
}
