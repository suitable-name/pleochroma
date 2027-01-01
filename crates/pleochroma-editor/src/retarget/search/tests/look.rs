//! Keeping the design's look: the ordering of the options, the marks, and a start that keeps
//! the look.

use super::*;

#[test]
fn no_option_lists_the_meet_accuracy_among_its_warnings() {
    let design = brilliant_at(1.72);
    let plan = plan_for(&design, &target_at(1.7681), SAPPHIRE_CROWN, &[]);
    let report = run(&design, &plan, &quick()).expect("the search runs");
    assert!(
        !report.candidates.is_empty(),
        "the sapphire case lists options"
    );
    for candidate in &report.candidates {
        assert!(
            candidate.preservation.is_some(),
            "{:?} carries its facts",
            candidate.kind
        );
        assert!(
            candidate
                .validity
                .warnings
                .iter()
                .all(|warning| !warning.contains("original meets preserved")),
            "{:?}: {:?}",
            candidate.kind,
            candidate.validity.warnings
        );
    }
}

#[test]
fn the_options_that_keep_the_look_come_first_and_a_changed_look_is_marked() {
    let design = brilliant_at(1.72);
    let plan = plan_for(&design, &target_at(1.7681), SAPPHIRE_CROWN, &[]);
    let report = run(&design, &plan, &quick()).expect("the search runs");
    assert!(report.keep_look);
    assert_ne!(report.candidates, Vec::new());
    assert!(
        report.shift_validity.look.is_some(),
        "the Shift result is valid here, so its look is read"
    );
    let keeps: Vec<Option<bool>> = report
        .candidates
        .iter()
        .map(|candidate| candidate.validity.keeps_look())
        .collect();
    assert!(
        keeps.iter().all(Option::is_some),
        "every option's look is read: {keeps:?}"
    );
    assert!(listed_in_order(&report), "{keeps:?}");
    // The start keeps the look, so the search is never left for a run without the gate, and
    // the start's own stone is offered among the options: it keeps the look and comes first.
    assert!(
        !report.look_fallback,
        "a start that keeps the look is not left for a run without the gate"
    );
    assert_eq!(keeps.first(), Some(&Some(true)), "{keeps:?}");
    let some_keep = keeps.contains(&Some(true));
    for candidate in &report.candidates {
        let changed = candidate.validity.keeps_look() == Some(false);
        let marked = candidate
            .validity
            .warnings
            .iter()
            .any(|warning| warning.starts_with("The design's look changes"));
        assert_eq!(marked, changed, "{:?}", candidate.validity.warnings);
        if changed && some_keep {
            assert_eq!(
                candidate.role, None,
                "the roles are for the options that keep the look"
            );
        }
    }
    let said = report
        .notes()
        .iter()
        .any(|note| note.contains("ran again without that limit"));
    assert_eq!(said, report.look_fallback, "{:?}", report.notes());
}

#[test]
fn a_search_that_does_not_keep_the_look_runs_once_and_still_marks_a_changed_look() {
    let design = brilliant_at(1.72);
    let plan = plan_for(&design, &target_at(1.7681), SAPPHIRE_CROWN, &[]);
    let free = SearchSettings {
        keep_look: false,
        ..quick()
    };
    let report = run(&design, &plan, &free).expect("the search runs");
    assert!(!report.keep_look && !report.look_fallback);
    for candidate in &report.candidates {
        let marked = candidate
            .validity
            .warnings
            .iter()
            .any(|warning| warning.starts_with("The design's look changes"));
        assert_eq!(
            marked,
            candidate.validity.keeps_look() == Some(false),
            "{:?}",
            candidate.validity.warnings
        );
    }
    assert!(
        report
            .candidates
            .windows(2)
            .all(|pair| pair[0].numbers.score <= pair[1].numbers.score),
        "best first, whatever the look"
    );
}

#[test]
fn the_notes_say_when_the_search_gave_the_look_up() {
    let mut report = bare_report(StartPoint::Shift, 4);
    report.keep_look = true;
    assert!(
        report
            .notes()
            .iter()
            .all(|note| !note.contains("without that limit")),
        "{:?}",
        report.notes()
    );
    report.look_fallback = true;
    assert!(
        report
            .notes()
            .iter()
            .any(|note| note.contains("ran again without that limit")),
        "{:?}",
        report.notes()
    );
}

// --- A start that keeps the look ---

#[test]
fn the_notes_say_when_the_search_left_its_start_for_the_look() {
    // The Shift result is valid and changes the look.
    let valid_shift = RetargetValidity {
        status: ValidityStatus::Valid,
        reasons: Vec::new(),
        ..RetargetValidity::unchecked(&InvalidReason::GirdleGone)
    };
    let mut report = bare_report(StartPoint::Partial { percent: 40 }, 3);
    report.keep_look = true;
    report.look_start = true;
    report.shift_validity = valid_shift.clone();
    assert_eq!(
        report.notes()[0],
        "The Shift result changes the design's look, and a search from it found no stone that keeps it. The search started again from 40 % of the Shift change, the largest part that keeps the look."
    );
    report.start = StartPoint::Unchanged;
    assert_eq!(
        report.notes()[0],
        "The Shift result changes the design's look, and a search from it found no stone that keeps it. The search started again from the design as it is: no part of the Shift change that was tried keeps the look."
    );

    // The Shift result is not valid, and its largest valid part changes the look.
    let mut report = bare_report(StartPoint::Partial { percent: 20 }, 3);
    report.keep_look = true;
    report.look_start = true;
    assert_eq!(
        report.notes()[0],
        "Shift alone is not valid here. The girdle disappears. Its largest valid part changes the design's look, and a search from it found no stone that keeps it. The search started again from 20 % of the Shift change, the largest part that is valid and keeps the look."
    );
    report.start = StartPoint::Unchanged;
    assert_eq!(
        report.notes()[0],
        "Shift alone is not valid here. The girdle disappears. Its largest valid part changes the design's look, and a search from it found no stone that keeps it. The search started again from the design as it is: no part of the Shift change that was tried is valid and keeps the look."
    );

    // A search that started from the Shift result says nothing about its start.
    let mut report = bare_report(StartPoint::Shift, 3);
    report.keep_look = true;
    report.shift_validity = valid_shift;
    assert!(
        report
            .notes()
            .iter()
            .all(|note| !note.contains("The search started from")),
        "{:?}",
        report.notes()
    );
}

#[test]
fn the_start_note_says_what_keeping_the_look_costs() {
    let report = look_start_report(vec![
        listed_option(CandidateKind::Partial { percent: 10 }, 60.0, false),
        listed_option(CandidateKind::Shift, 47.9, true),
        listed_option(CandidateKind::Optimized, 50.0, true),
    ]);
    // The best of the options that change the look is the one the sentence quotes.
    assert_eq!(
        report.notes()[0],
        "The Shift result changes the design's look, and a search from it found no stone that keeps it. The search started again from 10 % of the Shift change, the largest part that keeps the look. The first candidate keeps the look and scores 40.0; the candidate that changes it scores 52.1."
    );
}

#[test]
fn the_start_note_has_no_cost_without_a_higher_scoring_option_that_changes_the_look() {
    let plain = "The Shift result changes the design's look, and a search from it found no stone that keeps it. The search started again from 10 % of the Shift change, the largest part that keeps the look.";
    // No listed option changes the look.
    let kept_only = look_start_report(vec![
        listed_option(CandidateKind::Partial { percent: 10 }, 60.0, false),
        listed_option(CandidateKind::Optimized, 30.0, false),
    ]);
    assert_eq!(kept_only.notes()[0], plain);
    // The option that changes the look scores lower, or the same at the printed precision.
    let lower = look_start_report(vec![
        listed_option(CandidateKind::Partial { percent: 10 }, 60.0, false),
        listed_option(CandidateKind::Shift, 70.0, true),
    ]);
    assert_eq!(lower.notes()[0], plain);
    let same = look_start_report(vec![
        listed_option(CandidateKind::Partial { percent: 10 }, 60.0, false),
        listed_option(CandidateKind::Shift, 59.98, true),
    ]);
    assert_eq!(same.notes()[0], plain);
}

#[test]
fn the_largest_part_of_the_shift_change_stays_under_its_ceiling_and_is_one_that_was_accepted() {
    let design = brilliant_at(1.72);
    let plan = plan_for(&design, &target_at(1.7681), SAPPHIRE_CROWN, &[]);
    let settings = quick();
    let inputs = inputs(&design, &plan, &settings);
    let original = analyze(&design, true).expect("the design solves and closes");
    let part = |upper: f64, accepts: &dyn Fn(&Attempt) -> bool| {
        largest_part(&inputs, &original, upper, accepts, &|| false)
            .expect("not stopped")
            .map(|(fraction, _)| fraction)
    };

    let any = part(1.0, &|_| true).expect("a part of this small change is valid");
    assert!(any > 0.0 && any < 1.0, "{any}");
    let half = part(0.5, &|_| true).expect("a part under the ceiling is valid");
    assert!(half > 0.0 && half < 0.5, "{half}");
    assert_eq!(part(1.0, &|_| false), None, "nothing was accepted");

    // Only the parts that turn the pavilion main by at most six tenths of its whole turn: the
    // request of an attempt carries the angles it was asked for.
    let main = tier_named(&design, "Pavilion Main");
    let from = design.tiers[main].angle_deg;
    let to = plan
        .moving_angles()
        .into_iter()
        .find(|&(index, _)| index == main)
        .expect("the pavilion main moves")
        .1;
    let near = |attempt: &Attempt| {
        (attempt.requested.tiers[main].angle_deg - from).abs() <= 0.6 * (to - from).abs()
    };
    let bounded = part(1.0, &near).expect("a part within the bound");
    assert!(bounded > 0.0 && bounded <= 0.6, "{bounded}");
    assert!(bounded <= any, "{bounded} against {any}");
}

#[test]
fn a_start_is_left_only_when_it_changes_the_look() {
    let design = brilliant_at(1.72);
    let plan = plan_for(&design, &target_at(1.7681), SAPPHIRE_CROWN, &[]);
    let settings = quick();
    let inputs = inputs(&design, &plan, &settings);
    let original = analyze(&design, true).expect("the design solves and closes");
    let (start, _) = choose_start(&inputs, &original, &|| false).expect("not stopped");
    assert_eq!(
        start.point,
        StartPoint::Shift,
        "the known-good sapphire case"
    );

    // The design's own look: a change this small keeps it, so the start stays.
    let own = look_baseline(&original).expect("the brilliant has a look");
    assert_eq!(start.keeps_look(&own), Some(true));
    assert!(
        look_keeping_start(&inputs, &original, &own, &start, &|| false)
            .expect("not stopped")
            .is_none(),
        "a start that keeps the look is the start"
    );

    // The look of another stone (the same tiers, the stars nine degrees steeper): the Shift
    // result does not keep it and neither does any part of the Shift change, the design as it
    // is included, so the search is sent back to the design as it is.
    let mut steeper = design.clone();
    let star_tier = tier_named(&steeper, "Star");
    steeper.tiers[star_tier].angle_deg = 24.0;
    let steeper = analyze(&steeper, false).expect("the other stone solves and closes");
    let foreign = look_baseline(&steeper).expect("the other stone has a look");
    assert_eq!(start.keeps_look(&foreign), Some(false));
    let left = look_keeping_start(&inputs, &original, &foreign, &start, &|| false)
        .expect("not stopped")
        .expect("a start that changes the look is left");
    assert_eq!(left.point, StartPoint::Unchanged);
    assert!(left.fraction <= 0.0, "{}", left.fraction);
}

/// The report of a search that ran with "Keep the design's look": every option is valid and
/// the options are listed in the promised order.
fn assert_kept_options(report: &SearchReport) {
    assert!(report.keep_look);
    assert!(listed_in_order(report));
    for candidate in &report.candidates {
        assert_eq!(candidate.validity.status, ValidityStatus::Valid);
    }
}

#[test]
fn the_sapphire_search_keeps_the_look_from_its_first_run() {
    let design = brilliant_at(1.72);
    let plan = plan_for(&design, &target_at(1.7681), SAPPHIRE_CROWN, &[]);
    let report = run(&design, &plan, &quick()).expect("the search runs");
    assert_kept_options(&report);
    assert!(
        !report.look_start,
        "the Shift keeps the look: no second start"
    );
    assert!(!report.look_fallback, "no run without the gate is needed");
    assert_eq!(report.start, StartPoint::Shift);
    assert_eq!(
        report.best().and_then(|best| best.validity.keeps_look()),
        Some(true),
        "the first option keeps the look"
    );
    assert!(
        report
            .notes()
            .iter()
            .all(|note| !note.contains("The search started again from")
                && !note.contains("ran again without that limit")),
        "{:?}",
        report.notes()
    );
}

#[test]
fn the_emerald_search_keeps_the_look() {
    let design = brilliant_at(1.72);
    let plan = plan_for(&design, &target_at(1.5791), EMERALD_CROWN, &[]);
    let report = run(&design, &plan, &quick()).expect("the search runs");
    assert_kept_options(&report);
    assert!(
        !report.look_start,
        "the Shift keeps the look: no second start"
    );
    assert!(!report.look_fallback, "no run without the gate is needed");
    assert_eq!(report.start, StartPoint::Shift);
    assert_eq!(
        report.best().and_then(|best| best.validity.keeps_look()),
        Some(true),
        "the first option keeps the look"
    );
    assert!(
        report
            .notes()
            .iter()
            .all(|note| !note.contains("The search started again from")
                && !note.contains("ran again without that limit")),
        "{:?}",
        report.notes()
    );
}

#[test]
fn a_move_to_a_high_index_keeps_the_look() {
    let design = brilliant_at(1.72);
    let plan = plan_for(&design, &target_at(2.2), SAPPHIRE_CROWN, &[]);
    let report = run(&design, &plan, &quick()).expect("the search runs");
    assert_kept_options(&report);
    assert!(
        !report.look_start,
        "the Shift keeps the look: no second start"
    );
    assert!(!report.look_fallback, "no run without the gate is needed");
    assert_eq!(report.start, StartPoint::Shift);
    assert_eq!(
        report.best().and_then(|best| best.validity.keeps_look()),
        Some(true),
        "the first option keeps the look"
    );
    assert!(
        report
            .notes()
            .iter()
            .all(|note| !note.contains("The search started again from")
                && !note.contains("ran again without that limit")),
        "{:?}",
        report.notes()
    );
}

#[test]
fn a_start_that_keeps_the_look_is_not_left_for_a_run_without_the_gate() {
    let design = brilliant_at(1.72);
    let plan = plan_for(&design, &target_at(1.7681), SAPPHIRE_CROWN, &[]);
    let settings = quick();
    let inputs = inputs(&design, &plan, &settings);
    let original = analyze(&design, true).expect("the design solves and closes");
    let (start, _) = choose_start(&inputs, &original, &|| false).expect("not stopped");
    let look = std::sync::Arc::new(look_baseline(&original).expect("the brilliant has a look"));
    assert_eq!(
        start.keeps_look(&look),
        Some(true),
        "the start is a stone that keeps the look"
    );

    // The first run finds no option that keeps the look.
    let runs = std::cell::Cell::new(0_usize);
    let requested = std::cell::RefCell::new(Vec::new());
    let mut canned_run = |start: &Start,
                          _: Option<&std::sync::Arc<pleochroma_cut_core::LookBaseline>>,
                          _: Option<&Start>|
     -> Result<Ran, SearchError> {
        runs.set(runs.get() + 1);
        requested.borrow_mut().push(start.point);
        Ok(ran_with(&[(50.0, true)]))
    };
    let live = RatedStone::new(&design, &original, &inputs).expect("a measurable stone");
    let counter = RunCounter::new(&|_, _| {});
    let stage = first_stage(
        &inputs,
        &live,
        &start,
        Some(&look),
        &AtomicBool::new(false),
        &counter,
        &mut canned_run,
    )
    .expect("the stage works");
    assert!(!stage.look_fallback, "no run without the gate is made");
    assert!(!stage.look_started);
    assert_eq!(runs.get(), 1, "exactly one run was requested");
    assert_eq!(requested.into_inner(), vec![StartPoint::Shift]);
    assert_eq!(
        stage.ran.candidates.len(),
        1,
        "the first run's options stand"
    );
}

#[test]
fn the_run_without_the_gate_can_be_the_third() {
    let design = brilliant_at(1.72);
    let plan = plan_for(&design, &target_at(1.7681), SAPPHIRE_CROWN, &[]);
    let settings = quick();
    let inputs = inputs(&design, &plan, &settings);
    let original = analyze(&design, true).expect("the design solves and closes");
    let (start, _) = choose_start(&inputs, &original, &|| false).expect("not stopped");
    // The look of another stone: the Shift result changes it and no part of the Shift change
    // keeps it.
    let mut steeper = design.clone();
    let star = tier_named(&steeper, "Star");
    steeper.tiers[star].angle_deg = 24.0;
    let steeper = analyze(&steeper, false).expect("the other stone solves and closes");
    let look = std::sync::Arc::new(look_baseline(&steeper).expect("the other stone has a look"));
    assert_eq!(
        start.keeps_look(&look),
        Some(false),
        "the Shift result changes this look"
    );

    let runs = std::cell::Cell::new(0_usize);
    let ungated = std::cell::Cell::new(0_usize);
    let requested = std::cell::RefCell::new(Vec::new());
    let mut canned_run = |start: &Start,
                          look: Option<&std::sync::Arc<pleochroma_cut_core::LookBaseline>>,
                          _: Option<&Start>|
     -> Result<Ran, SearchError> {
        runs.set(runs.get() + 1);
        requested.borrow_mut().push(start.point);
        if look.is_none() {
            ungated.set(ungated.get() + 1);
        }
        Ok(ran_with(&[(50.0, true)]))
    };
    let live = RatedStone::new(&design, &original, &inputs).expect("a measurable stone");
    let counter = RunCounter::new(&|_, _| {});
    let stage = first_stage(
        &inputs,
        &live,
        &start,
        Some(&look),
        &AtomicBool::new(false),
        &counter,
        &mut canned_run,
    )
    .expect("the stage works");
    assert!(
        stage.look_fallback,
        "the search fell back to a run without the gate"
    );
    assert!(
        !stage.look_started,
        "the run for the look found no stone that keeps it"
    );
    assert_eq!(
        runs.get(),
        3,
        "the first run, the run for the look, the run without the gate"
    );
    assert_eq!(ungated.get(), 1, "only the last run had no look gate");
    assert_eq!(
        requested.into_inner(),
        vec![StartPoint::Shift, StartPoint::Unchanged, StartPoint::Shift],
        "the first start, the look start, and the first start without the gate"
    );
}

#[test]
fn dropped_lists_the_refusals_of_the_reported_run_only() {
    let design = brilliant_at(1.72);
    let plan = plan_for(&design, &target_at(1.7681), SAPPHIRE_CROWN, &[]);
    let settings = quick();
    let inputs = inputs(&design, &plan, &settings);
    let original = analyze(&design, true).expect("the design solves and closes");
    let (start, _) = choose_start(&inputs, &original, &|| false).expect("not stopped");
    let mut steeper = design.clone();
    let star = tier_named(&steeper, "Star");
    steeper.tiers[star].angle_deg = 24.0;
    let steeper = analyze(&steeper, false).expect("the other stone solves and closes");
    let look = std::sync::Arc::new(look_baseline(&steeper).expect("the other stone has a look"));

    let calls = std::cell::Cell::new(0_usize);
    let requested = std::cell::RefCell::new(Vec::new());
    let mut canned_run = |start: &Start,
                          _: Option<&std::sync::Arc<pleochroma_cut_core::LookBaseline>>,
                          _: Option<&Start>|
     -> Result<Ran, SearchError> {
        calls.set(calls.get() + 1);
        requested.borrow_mut().push(start.point);
        let first = calls.get() == 1;
        Ok(Ran {
            candidates: vec![listed_option(CandidateKind::Optimized, 50.0, first)],
            dropped: if first {
                vec![
                    vec![InvalidReason::GirdleGone],
                    vec![InvalidReason::TierLost {
                        tier_index: star,
                        tier_id: Some(design.tier_ids[star]),
                        name: "Star".to_string(),
                    }],
                ]
            } else {
                vec![vec![InvalidReason::GirdleGone]]
            },
            removed: Removed::default(),
            evaluations: 10,
            free_tiers: 3,
        })
    };
    let live = RatedStone::new(&design, &original, &inputs).expect("a measurable stone");
    let counter = RunCounter::new(&|_, _| {});
    let stage = first_stage(
        &inputs,
        &live,
        &start,
        Some(&look),
        &AtomicBool::new(false),
        &counter,
        &mut canned_run,
    )
    .expect("the stage works");
    assert!(
        stage.look_started,
        "the run from the look start is reported"
    );
    assert_eq!(
        stage.ran.dropped,
        vec![vec![InvalidReason::GirdleGone]],
        "only the reported run's refusals are listed"
    );
    assert_eq!(
        requested.into_inner(),
        vec![StartPoint::Shift, StartPoint::Unchanged],
        "the first start and the look start"
    );
}

// --- The runs a stage requests, through canned runs ---

#[test]
fn a_first_run_that_keeps_the_look_is_the_only_run() {
    let design = brilliant_at(1.72);
    let plan = plan_for(&design, &target_at(1.7681), SAPPHIRE_CROWN, &[]);
    let settings = quick();
    let inputs = inputs(&design, &plan, &settings);
    let original = analyze(&design, true).expect("the design solves and closes");
    let (start, _) = choose_start(&inputs, &original, &|| false).expect("not stopped");
    let look = std::sync::Arc::new(look_baseline(&original).expect("the brilliant has a look"));

    let requested = std::cell::RefCell::new(Vec::new());
    let mut canned_run = |start: &Start,
                          _: Option<&std::sync::Arc<pleochroma_cut_core::LookBaseline>>,
                          _: Option<&Start>|
     -> Result<Ran, SearchError> {
        requested.borrow_mut().push(start.point);
        Ok(ran_with(&[(50.0, false)]))
    };
    let live = RatedStone::new(&design, &original, &inputs).expect("a measurable stone");
    let counter = RunCounter::new(&|_, _| {});
    let stage = first_stage(
        &inputs,
        &live,
        &start,
        Some(&look),
        &AtomicBool::new(false),
        &counter,
        &mut canned_run,
    )
    .expect("the stage works");
    assert!(!stage.look_started);
    assert!(!stage.look_fallback);
    assert_eq!(requested.into_inner(), vec![StartPoint::Shift]);
    assert_eq!(
        stage.ran.candidates.len(),
        1,
        "the first run's option stands"
    );
    assert_eq!(
        stage.ran.candidates[0].validity.keeps_look(),
        Some(true),
        "the canned option keeps the look"
    );
}

#[test]
fn a_first_run_without_the_look_starts_again_from_a_part_that_keeps_it() {
    let design = brilliant_at(1.72);
    let plan = plan_for(&design, &target_at(1.7681), SAPPHIRE_CROWN, &[]);
    let settings = quick();
    let inputs = inputs(&design, &plan, &settings);
    let original = analyze(&design, true).expect("the design solves and closes");
    let (start, _) = choose_start(&inputs, &original, &|| false).expect("not stopped");
    // The look of another stone (the stars nine degrees steeper): the start changes it and no
    // part of the Shift change keeps it, so the second start is the design as it is.
    let mut steeper = design.clone();
    let star = tier_named(&steeper, "Star");
    steeper.tiers[star].angle_deg = 24.0;
    let steeper = analyze(&steeper, false).expect("the other stone solves and closes");
    let look = std::sync::Arc::new(look_baseline(&steeper).expect("the other stone has a look"));
    assert_eq!(start.keeps_look(&look), Some(false));

    let requested = std::cell::RefCell::new(Vec::new());
    let calls = std::cell::Cell::new(0_usize);
    let mut canned_run = |start: &Start,
                          _: Option<&std::sync::Arc<pleochroma_cut_core::LookBaseline>>,
                          _: Option<&Start>|
     -> Result<Ran, SearchError> {
        requested.borrow_mut().push(start.point);
        let call = calls.get();
        calls.set(call + 1);
        // The first run finds no stone that keeps the look; the run from the part that keeps
        // it does.
        Ok(if call == 0 {
            ran_with(&[(50.0, true)])
        } else {
            ran_with(&[(40.0, false)])
        })
    };
    let live = RatedStone::new(&design, &original, &inputs).expect("a measurable stone");
    let counter = RunCounter::new(&|_, _| {});
    let stage = first_stage(
        &inputs,
        &live,
        &start,
        Some(&look),
        &AtomicBool::new(false),
        &counter,
        &mut canned_run,
    )
    .expect("the stage works");
    assert!(
        stage.look_started,
        "the run from the look start is reported"
    );
    assert!(!stage.look_fallback);
    let look_start = stage
        .look_start
        .as_ref()
        .expect("the search left the start for the look");
    assert_eq!(look_start.point, StartPoint::Unchanged);
    assert_eq!(
        requested.into_inner(),
        vec![StartPoint::Shift, StartPoint::Unchanged]
    );
    assert_eq!(
        stage.ran.candidates[0].numbers.score, 40.0,
        "the run from the second start is reported"
    );
}
