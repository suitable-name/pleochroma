//! Unit tests of [`super`]: old layouts and old saved plans never stand for a new one.

use super::{
    ActionWrite, DeepSolveEnd, DeepSolveState, PlanEnd, PlanReceipt, PlanReceipts, PlanRecord,
    PlanState, SaveState, deep_solve_failure, deep_solve_settled, library_listed, plan_failure,
    plan_settled, plan_succeeded, save_failure, save_settled, saved_row_problem, write_of_save,
};

/// Fails when a write of another press, a press without a write or a write that changed nothing
/// stands for the save asked for.
#[test]
fn only_the_write_of_the_press_that_asked_counts() {
    let record = |payload| PlanRecord {
        name: "Pebble",
        revision: 20,
        payload,
    };
    let write = |action, payload| ActionWrite {
        action,
        record: record(payload),
    };
    let before = Some(record("a"));
    // A late write of the earlier press, with the same name and time.
    let late = [write(1, "a")];
    assert!(write_of_save(2, "Pebble", before, &late).is_err());
    // A cancelled or refused press, and an unrelated completion.
    assert!(write_of_save(2, "Pebble", before, &[]).is_err());
    let other = [ActionWrite {
        action: 2,
        record: PlanRecord {
            name: "Other",
            ..record("b")
        },
    }];
    assert!(write_of_save(2, "Pebble", before, &other).is_err());
    // A write that left the document as it was.
    let unchanged = [write(2, "a")];
    assert!(
        write_of_save(2, "Pebble", before, &unchanged)
            .is_err_and(|why| why.contains("changed nothing"))
    );
    // Control: the press's own write, at the same time as the one before it.
    let own = [write(1, "a"), write(2, "b")];
    assert_eq!(write_of_save(2, "Pebble", before, &own), Ok(record("b")));
    assert_eq!(write_of_save(1, "Pebble", None, &own), Ok(record("a")));
    for duplicate in [write(2, "b"), write(2, "c")] {
        assert!(
            write_of_save(2, "Pebble", before, &[own[0], own[1], duplicate])
                .is_err_and(|why| why.contains("reported multiple writes"))
        );
    }
}

#[test]
fn a_new_timestamp_does_not_make_an_unchanged_document_a_replacement() {
    let before = PlanRecord {
        name: "Pebble",
        revision: 20,
        payload: "created_at = 20\nwidth = 40",
    };
    let unchanged = ActionWrite {
        action: 2,
        record: PlanRecord {
            revision: 21,
            payload: "created_at = 21\nwidth = 40",
            ..before
        },
    };
    assert_eq!(
        write_of_save(2, "Pebble", Some(before), &[unchanged]),
        Err("the replacement changed nothing".to_owned())
    );
    let replacement = ActionWrite {
        record: PlanRecord {
            payload: "created_at = 20\nwidth = 42",
            ..before
        },
        ..unchanged
    };
    assert_eq!(
        write_of_save(2, "Pebble", Some(before), &[replacement]),
        Ok(replacement.record)
    );
    let backdated = ActionWrite {
        record: PlanRecord {
            revision: 19,
            payload: "created_at = 19\nwidth = 42",
            ..before
        },
        ..unchanged
    };
    assert_eq!(
        write_of_save(2, "Pebble", Some(before), &[backdated]),
        Err("the replacement is older than its previous revision".to_owned())
    );
}

/// The designs are listed only with a design, the loaded status and enough rows.
#[test]
fn a_relaunch_without_a_design_is_never_listed() {
    let cases = [
        ("Library loaded: 0 designs.", 0, 0, false),
        ("Library loaded: 5 designs.", 5, 0, false),
        ("Library loaded: 2 designs.", 2, 2, true),
        ("Library loaded: 3 designs.", 3, 2, true),
        ("Library loaded: 1 design.", 1, 2, false),
        ("Loading...", 2, 2, false),
        ("", 0, 2, false),
    ];
    for (status, rows, wanted, listed) in cases {
        assert_eq!(
            library_listed(status, rows, wanted),
            listed,
            "{status:?} {rows} {wanted}"
        );
    }
}

fn plan(ended: Option<PlanEnd>, layouts: usize, error: &str) -> PlanState<'_> {
    PlanState {
        ended,
        running: false,
        layouts,
        error,
    }
}

/// Fails when old rows with an idle planner count as a planned block.
#[test]
fn old_layouts_never_stand_for_a_new_plan() {
    // A refused request keeps the earlier rows.
    let refused = plan(None, 3, "Width must be a number");
    assert!(plan_settled(refused));
    assert!(plan_failure(refused).is_some_and(|why| why.contains("Width must be a number")));
    // A request that did nothing at all.
    let ignored = plan(None, 3, "");
    assert!(!plan_settled(ignored));
    assert_eq!(
        plan_failure(ignored).as_deref(),
        Some("the block planned no layout: no run of this request ended")
    );
    // Cancel and failure restore the earlier rows.
    assert!(plan_failure(plan(Some(PlanEnd::Cancelled), 3, "")).is_some());
    assert!(plan_failure(plan(Some(PlanEnd::Failed), 3, "")).is_some());
    assert!(plan_failure(plan(Some(PlanEnd::Finished), 0, "")).is_some());
    assert!(
        plan_failure(plan(
            Some(PlanEnd::Finished),
            3,
            "Could not show the layouts."
        ))
        .is_some()
    );
    let running = PlanState {
        running: true,
        ..plan(Some(PlanEnd::Finished), 3, "")
    };
    assert!(!plan_settled(running));
    assert!(plan_failure(running).is_some());
    // Control: this request's run finished, with the same number of rows as before.
    let done = plan(Some(PlanEnd::Finished), 3, "");
    assert!(plan_settled(done));
    assert_eq!(plan_failure(done), None);
}

#[test]
fn only_a_press_that_dispatches_one_plan_gets_a_receipt_key() {
    let receipts = PlanReceipts::new();
    let (own, captured) = receipts.capture(|| receipts.dispatch());
    assert_eq!(captured, Some(own));
    assert_eq!(receipts.capture(|| "refused"), ("refused", None));
    let ((first, second), ambiguous) =
        receipts.capture(|| (receipts.dispatch(), receipts.dispatch()));
    assert!(own < first && first < second);
    assert_eq!(ambiguous, None);
}

#[test]
fn a_plan_completion_cannot_settle_another_dispatch() {
    let receipts = PlanReceipts::new();
    let (earlier, _) = receipts.capture(|| receipts.dispatch());
    let (wanted, action) = receipts.capture(|| receipts.dispatch());
    let (other, _) = receipts.capture(|| receipts.dispatch());
    let finished = PlanReceipt {
        end: PlanEnd::Finished,
        result_identity: Some(4),
    };
    receipts.record(earlier, finished);
    receipts.record(other, finished);

    // Both an older late result and a newer completion arrived after the wanted press.
    assert_eq!(receipts.completion(wanted), None);
    let waiting = receipts.state(action, false, "", || (Some(4), 2));
    assert_eq!(waiting.ended, None);
    assert_eq!(waiting.layouts, 0);
    assert!(!plan_settled(waiting));

    let cancelled = PlanReceipt {
        end: PlanEnd::Cancelled,
        result_identity: None,
    };
    receipts.record(wanted, cancelled);
    let settled = receipts.state(action, false, "", || (Some(4), 2));
    assert_eq!(settled.ended, Some(PlanEnd::Cancelled));
    assert_eq!(settled.layouts, 0);
    assert!(plan_settled(settled));
    assert!(!plan_succeeded(settled));
    assert_eq!(receipts.completion(earlier), Some(finished));
    assert_eq!(receipts.completion(other), Some(finished));
}

#[test]
fn a_plan_receipt_counts_only_its_own_result_list() {
    let receipts = PlanReceipts::new();
    let (action, captured) = receipts.capture(|| receipts.dispatch());
    receipts.record(
        action,
        PlanReceipt {
            end: PlanEnd::Finished,
            result_identity: Some(4),
        },
    );
    // Earlier, cleared and superseding result lists all have the same supplied row count.
    for (identity, count) in [(Some(3), 0), (Some(4), 2), (Some(5), 0), (None, 0)] {
        let state = receipts.state(captured, false, "", || (identity, 2));
        assert_eq!(state.ended, Some(PlanEnd::Finished));
        assert_eq!(state.layouts, count);
        assert!(plan_settled(state));
        assert_eq!(plan_succeeded(state), count > 0);
    }
    let no_dispatch = receipts.state(None, false, "", || (Some(4), 2));
    assert!(!plan_settled(no_dispatch));
    assert!(!plan_succeeded(no_dispatch));
}

/// The end the app noted decides, never the words of the status.
#[test]
fn only_a_finished_deep_solve_is_a_result() {
    let still_running = "Deep Solve was still running when the wait expired: \"3.0s\"";
    let cases = [
        (
            Some(DeepSolveEnd::Finished),
            false,
            "Deep Solve cancelled.",
            true,
            None,
        ),
        (Some(DeepSolveEnd::Finished), false, "", true, None),
        (
            Some(DeepSolveEnd::Cancelled),
            false,
            "Deep Solve was cancelled.",
            true,
            Some("Deep Solve was cancelled: \"Deep Solve was cancelled.\""),
        ),
        (
            Some(DeepSolveEnd::Failed),
            false,
            "no mast",
            true,
            Some("Deep Solve could not run: \"no mast\""),
        ),
        (None, false, "", false, Some("no Deep Solve ended: \"\"")),
        (None, true, "3.0s", false, Some(still_running)),
        (
            Some(DeepSolveEnd::Finished),
            true,
            "3.0s",
            false,
            Some(still_running),
        ),
    ];
    for (ended, running, status, settled, failure) in cases {
        let state = DeepSolveState {
            ended,
            running,
            status,
        };
        assert_eq!(deep_solve_settled(state), settled, "{state:?}");
        assert_eq!(
            deep_solve_failure(state).as_deref(),
            failure,
            "{state:?}"
        );
    }
}

/// A save request for "Pebble" with both questions closed and no error.
const fn state(written: &[String]) -> SaveState<'_> {
    SaveState {
        written,
        wanted: "Pebble",
        saving: false,
        overwrite_open: false,
        name_open: false,
        error: "",
    }
}

/// Fails when closed questions and an older saved plan count as a save.
#[test]
fn a_closed_question_without_a_write_is_not_a_save() {
    let none: [String; 0] = [];
    let other = ["Delayed other plan".to_owned()];
    let mine = ["Pebble".to_owned()];
    assert!(!save_settled(state(&none)));
    assert!(save_failure(state(&none)).is_some());
    // An unrelated completion that arrives late.
    assert!(!save_settled(state(&other)));
    assert!(save_failure(state(&other)).is_some());
    let conflict = SaveState {
        error: "The saved plans with this name changed.",
        ..state(&none)
    };
    assert!(save_settled(conflict));
    assert!(save_failure(conflict).is_some_and(|why| why.contains("changed")));
    let asking = SaveState {
        overwrite_open: true,
        name_open: true,
        ..state(&mine)
    };
    assert!(!save_settled(asking));
    assert!(save_failure(asking).is_some_and(|why| why.contains("replace question")));
    assert!(
        save_failure(SaveState {
            name_open: true,
            ..state(&mine)
        })
        .is_some()
    );
    let still_saving = SaveState {
        saving: true,
        ..state(&mine)
    };
    assert!(!save_settled(still_saving));
    assert!(save_failure(still_saving).is_some_and(|why| why.contains("still saving")));
    let receipt_with_error = SaveState { written: &mine, ..conflict };
    assert!(save_failure(receipt_with_error).is_some_and(|why| why.contains("changed")));
    // Control.
    assert!(save_settled(state(&mine)));
    assert_eq!(save_failure(state(&mine)), None);
}

/// Fails when the row read back is not compared with what was written.
#[test]
fn the_row_read_back_must_be_the_one_written() {
    let written = PlanRecord {
        name: "Pebble",
        revision: 20,
        payload: "new",
    };
    assert!(saved_row_problem("Pebble", written, None).is_some());
    for stored in [
        PlanRecord {
            name: "Other",
            ..written
        },
        PlanRecord {
            revision: 19,
            ..written
        },
        PlanRecord {
            payload: "old",
            ..written
        },
    ] {
        assert!(saved_row_problem("Pebble", written, Some(stored)).is_some());
    }
    assert_eq!(saved_row_problem("Pebble", written, Some(written)), None);
}
