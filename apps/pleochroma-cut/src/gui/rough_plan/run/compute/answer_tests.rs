//! What the worker of a run hands back: the rows of a finished plan, and a cancel that comes
//! late.

use super::{
    super::{RunAnswer, answer_of, unless_cancelled},
    snapshot_tests::{cache, job, job_with_an_inclusion, library},
    *,
};
use crate::{gui::rough_plan::format::format_total_carat, harness_support::refuse_next_thread};
use slint::Weak;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

/// A reporter without a window, and its cancel flag.
fn reporter() -> (Reporter, Arc<AtomicBool>) {
    let cancel = Arc::new(AtomicBool::new(false));
    (
        Reporter::new(Weak::default(), Arc::clone(&cancel)),
        cancel,
    )
}

#[test]
fn a_finished_run_needs_no_second_thread_for_its_rows() {
    let (db, ids) = library(&["first"]);
    cache(&db, ids[0], 2.0, [0.0; 3]);
    let (reporter, _cancel) = reporter();

    let fault = refuse_next_thread("rough-plan-rows");
    let outcome = run_plan(&db, &job(false, 1, Vec::new()), &reporter);
    let answer = answer_of(&db, outcome, &reporter);
    let reached = fault.reached();
    let _ = fault.withdraw();

    let RunAnswer::Layouts {
        plan,
        rendered: Ok(rendered),
    } = answer
    else {
        panic!("a finished plan with its rows");
    };
    assert_ne!(plan.layouts, [] as [pleochroma_cut_core::rough_plan::RoughLayout; 0]);
    assert_eq!(rendered.rows.len(), plan.layouts.len());
    assert_eq!(
        rendered.rows[0].total_ct,
        format_total_carat(plan.layouts[0].total_carat)
    );
    assert!(!reached);
}

#[test]
fn each_end_of_a_run_becomes_its_own_answer() {
    let (db, _) = library(&["first"]);
    let (reporter, _cancel) = reporter();
    assert!(matches!(
        answer_of(&db, PlanOutcome::Cancelled, &reporter),
        RunAnswer::Cancelled
    ));
    let failed = PlanOutcome::Failed("The rough is too thin.".to_owned());
    assert!(matches!(
        answer_of(&db, failed, &reporter),
        RunAnswer::Failed(text) if text == "The rough is too thin."
    ));
}

/// The outcome of `job` with the clock `clock`, cancelled at the point `raise_at`, and the
/// points the run passed.
fn cancelled_at(
    db: &Mutex<Database>,
    job: &PlanJob,
    reporter: &Reporter,
    cancel: &Arc<AtomicBool>,
    raise_at: Option<ReadPoint>,
    clock: &(dyn Fn() -> Instant + Sync),
) -> (PlanOutcome, Vec<ReadPoint>) {
    let mut passed = Vec::new();
    let outcome = run_plan_observed(
        db,
        job,
        reporter,
        Watch {
            reached: &mut |point| {
                passed.push(point);
                if Some(point) == raise_at {
                    cancel.store(true, Ordering::Relaxed);
                }
            },
            clock,
        },
    );
    (outcome, passed)
}

#[test]
fn a_cancel_after_the_search_still_cancels() {
    let (db, ids) = library(&["first"]);
    cache(&db, ids[0], 2.0, [0.0; 3]);
    let plain = job(false, 1, Vec::new());
    let searched = Some(ReadPoint::Searched);

    let (first, cancel) = reporter();
    let (outcome, _) = cancelled_at(&db, &plain, &first, &cancel, searched, &Instant::now);
    assert!(matches!(outcome, PlanOutcome::Cancelled));

    let (second, cancel) = reporter();
    let limited = job_with_an_inclusion(120);
    let clock = limit_after_found(&second);
    let (outcome, _) = cancelled_at(&db, &limited, &second, &cancel, searched, &clock);
    assert!(matches!(outcome, PlanOutcome::Cancelled), "stopped, then cancelled");

    let (third, cancel) = reporter();
    let (outcome, passed) = cancelled_at(&db, &plain, &third, &cancel, None, &Instant::now);
    assert!(matches!(outcome, PlanOutcome::Done(_)));
    assert_eq!(
        passed,
        [
            ReadPoint::LockedRead,
            ReadPoint::Gathered,
            ReadPoint::Searched
        ]
    );
}

#[test]
fn a_cancel_before_the_rows_or_at_the_landing_wins() {
    let (db, ids) = library(&["first"]);
    cache(&db, ids[0], 2.0, [0.0; 3]);
    let (reporter, cancel) = reporter();
    let outcome = run_plan(&db, &job(false, 1, Vec::new()), &reporter);
    assert!(matches!(outcome, PlanOutcome::Done(_)));
    cancel.store(true, Ordering::Relaxed);
    assert!(matches!(
        answer_of(&db, outcome, &reporter),
        RunAnswer::Cancelled
    ));

    let layouts = || RunAnswer::Layouts {
        plan: Box::default(),
        rendered: Err(String::new()),
    };
    let failed = || RunAnswer::Failed("x".to_owned());
    assert!(matches!(
        unless_cancelled(layouts(), false),
        RunAnswer::Layouts { .. }
    ));
    assert!(matches!(
        unless_cancelled(failed(), false),
        RunAnswer::Failed(text) if text == "x"
    ));
    assert!(matches!(
        unless_cancelled(RunAnswer::Cancelled, false),
        RunAnswer::Cancelled
    ));
    for answer in [layouts(), failed(), RunAnswer::Cancelled] {
        assert!(matches!(
            unless_cancelled(answer, true),
            RunAnswer::Cancelled
        ));
    }
}
