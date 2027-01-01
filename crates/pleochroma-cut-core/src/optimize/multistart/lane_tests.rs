//! The tasks of a lane the system refused a thread for.

use super::{DriverHooks, SearchStage, run_tasks};
use pleochroma::share_out::refuse_helpers;
use std::{
    cell::RefCell,
    thread::{self, ThreadId},
};

#[test]
fn the_tasks_of_a_refused_lane_run_on_the_calling_thread() {
    let caller = thread::current().id();
    for after in [None, Some(1), Some(0)] {
        let refused = after.map(refuse_helpers);
        let reports = RefCell::new(Vec::new());
        let started = RefCell::new(Vec::new());
        let report = |evaluations: usize, _: SearchStage| reports.borrow_mut().push(evaluations);
        let results: Vec<(usize, ThreadId)> = run_tasks(
            10,
            4,
            100,
            &DriverHooks {
                report: Some(&report),
                on_start: None,
            },
            &|index| started.borrow_mut().push(index),
            |index, progress| {
                progress(3, SearchStage::Coordinate);
                (index, thread::current().id())
            },
        );
        let indices: Vec<usize> = results.iter().map(|&(index, _)| index).collect();
        assert_eq!(indices, (0..10).collect::<Vec<_>>(), "{after:?}");
        if let Some(refused) = &refused {
            assert_eq!(refused.refused(), 1, "{after:?}");
        }
        match after {
            Some(0) => {
                assert!(results.iter().all(|&(_, thread)| thread == caller));
                assert_eq!(*started.borrow(), [0, 4, 8, 1, 5, 9, 2, 6, 3, 7]);
                let expected: Vec<usize> = (1..=10).map(|task| 100 + 3 * task).collect();
                assert_eq!(*reports.borrow(), expected);
            }
            Some(_) => {
                for &(index, thread) in &results {
                    assert_eq!(thread == caller, index % 4 != 1, "task {index}");
                }
                assert_eq!(*started.borrow(), [0, 4, 8, 2, 6, 3, 7]);
            }
            None => {}
        }
    }
}
