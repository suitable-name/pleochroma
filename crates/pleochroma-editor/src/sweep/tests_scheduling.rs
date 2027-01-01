//! Sweep scheduling as observed through the progress callbacks: the calling thread is
//! always one worker and the extra workers are scoped threads.

use super::{
    plan_sweep, sweep_tier_angle, sweep_two_tier_angles,
    test_support::{PAVILION_MAIN, diamond, options, range, rbc},
    tests_two_tier::plan_of,
};
use std::{
    fmt::Debug,
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
    thread,
};

fn check_worker_counts<T: Debug + PartialEq>(
    requested: usize,
    run: impl Fn(usize, &(dyn Fn(usize, usize) + Sync)) -> T,
) -> T {
    let caller = thread::current().id();
    let run_on = |workers| {
        let finished = AtomicUsize::new(0);
        let inline = workers <= 1 || cfg!(target_arch = "wasm32");
        let outcome = run(workers, &|done, total| {
            assert_eq!(total, requested);
            assert!((1..=requested).contains(&done), "{done} of {total}");
            if inline {
                assert_eq!(
                    thread::current().id(),
                    caller,
                    "{workers} requested workers run on the calling thread",
                );
            }
            finished.fetch_add(1, Ordering::Relaxed);
        });
        assert_eq!(finished.into_inner(), requested);
        outcome
    };
    let inline = run_on(0);
    assert_eq!(run_on(1), inline);
    assert_eq!(run_on(2), inline);
    inline
}

#[test]
fn one_tier_sweep_runs_inline_or_on_native_workers() {
    let design = rbc();
    let plan = plan_sweep(&design, PAVILION_MAIN, range(40.5, 41.0, 0.5)).expect("a valid plan");
    let material = diamond();
    let cancel = AtomicBool::new(false);
    let outcome = check_worker_counts(plan.angles.len(), |workers, progress| {
        sweep_tier_angle(
            &design,
            &plan,
            &material,
            &options(workers, false),
            &cancel,
            progress,
        )
    });

    assert!(!outcome.cancelled);
    assert_eq!(outcome.rows.len(), plan.angles.len());
    for (row, angle) in outcome.rows.iter().zip(&plan.angles) {
        assert_eq!(row.angle_deg.to_bits(), angle.to_bits());
    }
    let current = outcome.current_row().expect("the current row finished");
    assert!(current.is_valid(), "{:?}", current.notes);
}

#[test]
fn two_tier_sweep_runs_inline_or_on_native_workers() {
    let design = rbc();
    let plan = plan_of(&design, range(34.0, 34.5, 0.5), range(40.5, 41.0, 0.5));
    let material = diamond();
    let cancel = AtomicBool::new(false);
    let outcome = check_worker_counts(plan.len(), |workers, progress| {
        sweep_two_tier_angles(
            &design,
            &plan,
            &material,
            &options(workers, false),
            &cancel,
            progress,
        )
    });

    assert!(!outcome.cancelled);
    assert_eq!(outcome.cells.len(), plan.len());
    for (index, cell) in outcome.cells.iter().enumerate() {
        assert_eq!(
            (cell.col, cell.row),
            (index % plan.columns(), index / plan.columns())
        );
    }
    let current = outcome.current_cell().expect("the current cell finished");
    assert!(current.is_valid(), "{:?}", current.notes);
}
