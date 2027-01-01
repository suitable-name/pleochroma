//! Unit tests of [`super`]: the coverage ledger, the row rule and the export check.

use super::{Ledger, Outcome, RowEnd, must_run, row_end, rows_to_even};

#[test]
fn a_row_ends_as_verified_reached_or_failed() {
    assert_eq!(row_end(true, true), RowEnd::Verified);
    assert_eq!(row_end(false, true), RowEnd::Reached);
    assert_eq!(row_end(true, false), RowEnd::Failed);
    assert_eq!(row_end(false, false), RowEnd::Failed);
}

#[test]
fn an_action_nobody_checked_is_one_finding_of_its_scenario() {
    use Outcome::{Activated, Failure, Synthetic, Unverified, Verified};
    let cases: &[(u32, &[Outcome], &[&str])] = &[
        (1, &[Activated, Verified], &[]),
        (1, &[Synthetic, Verified], &[]),
        (1, &[], &[]),
        (1, &[Activated], &[]),
        (1, &[Activated, Unverified], &["the effect of \"C\" in scenario \"s\" attempt 1 was never checked"]),
        (1, &[Activated, Failure], &["C after an activation of the control in scenario \"s\" (attempt 1)"]),
        (1, &[Failure], &["C in scenario \"s\" (attempt 1)"]),
        (1, &[Synthetic, Activated], &["a synthetic action of \"C\" in scenario \"s\" attempt 1 cannot record an activation"]),
        (1, &[Verified], &["a verified effect of \"C\" in scenario \"s\" attempt 1 without an action"]),
        (2, &[Activated], &["activated \"C\" in scenario \"s\" attempt 2 without a discovered control"]),
    ];
    for &(number, outcomes, findings) in cases {
        let mut ledger = Ledger::new();
        assert_eq!(ledger.begin("C", "s"), 1);
        for &outcome in outcomes {
            ledger.mark("C", "s", number, outcome);
        }
        assert_eq!(ledger.take_findings(), findings);
        assert_eq!(ledger.take_findings(), [] as [String; 0]);
        assert_eq!(ledger.begin("C", "s"), 2);
        assert_eq!(ledger.begin("C", "t"), 1);
    }

    let mut ledger = Ledger::new();
    let number = ledger.begin("C", "s");
    ledger.mark("C", "s", number, Unverified);
    assert_eq!(ledger.take_findings(), ["the effect of \"C\" in scenario \"s\" attempt 1 was never checked"]);
    ledger.mark("C", "s", number, Failure);
    assert_eq!(ledger.take_findings(), ["C in scenario \"s\" (attempt 1)"]);
    assert_eq!(ledger.take_findings(), [] as [String; 0]);
}

#[test]
fn a_failure_does_not_hide_a_later_problem() {
    let mut ledger = Ledger::new();
    let one = ledger.begin("Button.a", "one");
    ledger.mark("Button.a", "one", one, Outcome::Failure);
    assert_eq!(ledger.take_findings(), ["Button.a in scenario \"one\" (attempt 1)"]);

    let two = ledger.begin("Button.b", "two");
    ledger.mark("Button.b", "two", two, Outcome::Verified);
    let later = ledger.take_findings();
    assert!(
        matches!(
            later.as_slice(),
            [only] if only.contains("Button.b")
                && only.contains("\"two\"")
                && only.contains("without an action")
        ),
        "{later:?}"
    );
}

#[test]
fn a_problem_is_told_once_and_only_by_its_own_scenario() {
    let mut ledger = Ledger::new();
    let three = ledger.begin("Button.c", "three");
    ledger.mark("Button.c", "three", three, Outcome::Verified);
    let told = ledger.take_findings();
    assert!(matches!(told.as_slice(), [only] if only.contains("\"three\"")), "{told:?}");

    let four = ledger.begin("Button.d", "four");
    ledger.mark("Button.d", "four", four, Outcome::Activated);
    ledger.mark("Button.d", "four", four, Outcome::Verified);
    assert_eq!(ledger.take_findings(), [] as [String; 0]);
    assert_eq!(ledger.take_findings(), [] as [String; 0]);
}

#[test]
fn a_recorded_failure_is_reported_once() {
    let mut ledger = Ledger::new();
    let key = "EditorModel.commit_preform";
    let scenario = "coverage_invoke:editor:0";
    let attempt = ledger.begin(key, scenario);
    ledger.mark(key, scenario, attempt, Outcome::Synthetic);
    assert_eq!(ledger.take_findings(), [] as [String; 0]);
    ledger.mark(key, scenario, attempt, Outcome::Failure);
    assert_eq!(ledger.take_findings(), ["EditorModel.commit_preform in scenario \"coverage_invoke:editor:0\" (attempt 1)"]);
    assert_eq!(ledger.take_findings(), [] as [String; 0]);
}

#[test]
fn an_attempt_keeps_one_state_however_often_it_is_pressed() {
    let mut ledger = Ledger::new();
    let number = ledger.begin("C", "s");
    for _ in 0..1000 {
        ledger.mark("C", "s", number, Outcome::Activated);
    }
    ledger.mark("C", "s", number, Outcome::Verified);
    assert_eq!(ledger.actions.len(), 1);
    assert_eq!(ledger.counts(), (1, 1000, 1, 0, 0));
    assert_eq!(ledger.take_findings(), [] as [String; 0]);
    assert_eq!(ledger.begin("C", "s"), 2);
    assert_eq!(ledger.begin("C", "t"), 1);
    assert_eq!(ledger.begin("D", "s"), 1);
}

#[test]
fn the_summary_says_whose_actions_it_counts() {
    let mut ledger = Ledger::new();
    let number = ledger.begin("C", "s");
    ledger.mark("C", "s", number, Outcome::Activated);
    ledger.mark("C", "s", number, Outcome::Verified);
    assert_eq!(
        ledger.summary(),
        "presses and calls of the scenarios: discovered 1, activated 1, verified 1, synthetic 0, failures 0, unchecked 0"
    );
    assert_eq!(
        Ledger::new().summary(),
        "presses and calls of the scenarios: discovered 0, activated 0, verified 0, synthetic 0, failures 0, unchecked 0"
    );
}

#[test]
fn the_outcomes_of_an_attempt_are_counted_and_judged() {
    let mut ledger = Ledger::new();
    let scenario = "coverage_invoke:editor:0";
    assert_eq!(ledger.begin("Button.never-pressed", "overlay:app:start"), 1);
    for (control, outcomes) in [
        ("EditorModel.commit_preform", &[Outcome::Activated][..]),
        ("EditorModel.apply_symmetry", &[Outcome::Activated, Outcome::Verified][..]),
        ("EditorModel.facet_remove", &[Outcome::Synthetic][..]),
    ] {
        let attempt = ledger.begin(control, scenario);
        assert_eq!(attempt, 1);
        for &outcome in outcomes {
            ledger.mark(control, scenario, attempt, outcome);
        }
    }
    assert_eq!(ledger.counts(), (4, 2, 1, 1, 0));
    assert_eq!(
        ledger.summary(),
        "presses and calls of the scenarios: discovered 4, activated 2, verified 1, synthetic 1, failures 0, unchecked 0"
    );
    assert_eq!(ledger.take_findings(), [] as [String; 0]);
}

#[test]
fn synthetic_actions_never_record_activations_or_verify_alone() {
    let mut ledger = Ledger::new();
    let control = "EditorModel.commit_preform";
    let scenario = "coverage_invoke:editor:0";
    let synthetic = ledger.begin(control, scenario);
    ledger.mark(control, scenario, synthetic, Outcome::Synthetic);
    ledger.mark(control, scenario, synthetic, Outcome::Activated);
    let no_action = ledger.begin(control, scenario);
    ledger.mark(control, scenario, no_action, Outcome::Verified);
    ledger.mark(control, scenario, no_action + 1, Outcome::Activated);
    let refused = ledger.take_findings();
    assert_eq!(refused.len(), 3);
    assert!(refused[0].contains("cannot record an activation"));
    assert!(refused[1].contains("without an action"));
    assert!(refused[2].contains("without a discovered control"));
    assert_eq!(ledger.take_findings(), [] as [String; 0]);
}

#[test]
fn a_failed_check_names_the_press_it_belongs_to() {
    let mut ledger = Ledger::new();
    let control = "EditorModel.inline_set_angle";
    let scenario = "overlay:edit";
    assert_eq!(ledger.begin(control, scenario), 1);
    assert_eq!(ledger.begin(control, scenario), 2);
    ledger.mark(control, scenario, 2, Outcome::Activated);
    ledger.mark(control, scenario, 2, Outcome::Failure);
    assert_eq!(
        ledger.take_findings(),
        ["EditorModel.inline_set_angle after an activation of the control in scenario \"overlay:edit\" (attempt 2)"]
    );

    let unpressed = ledger.begin(control, scenario);
    ledger.mark(control, scenario, unpressed, Outcome::Failure);
    assert_eq!(
        ledger.take_findings(),
        ["EditorModel.inline_set_angle in scenario \"overlay:edit\" (attempt 3)"]
    );
}

/// A checked row runs even when its key was already reached, and a
/// generated row runs only when it was not.
#[test]
fn a_checked_row_runs_despite_an_earlier_hit() {
    let key = "EditorModel.commit_preform";
    assert!(must_run(true, key, |_| true));
    assert!(must_run(true, key, |_| false));
    assert!(!must_run(false, key, |_| true));
    assert!(must_run(false, key, |_| false));
}

/// The shorter list gets exactly the rows it has less, however many those are.
#[test]
fn two_lists_get_exactly_the_rows_they_miss() {
    assert_eq!(rows_to_even(3, 11), (8, 0));
    assert_eq!(rows_to_even(11, 3), (0, 8));
    assert_eq!(rows_to_even(3, 10), (7, 0));
    assert_eq!(rows_to_even(5, 5), (0, 0));
    assert_eq!(rows_to_even(0, 0), (0, 0));
    assert_eq!(rows_to_even(0, 20), (20, 0));
}
