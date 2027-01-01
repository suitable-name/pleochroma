//! What the report says: the score, where the search started, what was dropped, and a Shift
//! that changes no angle.

use super::*;

#[test]
fn the_displayed_score_is_one_hundred_minus_the_loss_the_search_ranks_by() {
    let numbers = numbers();
    assert!(
        (numbers.score - 10.0).abs() < 1e-6,
        "the field stays the loss"
    );
    assert!((numbers.display_score() - 90.0).abs() < 1e-6);
    let penalised = CandidateNumbers {
        score: 120.0,
        ..numbers
    };
    assert!(
        penalised.display_score().abs() < 1e-6,
        "a look penalty clamps to 0"
    );
}

#[test]
fn the_notes_say_where_a_search_started_when_shift_alone_is_not_valid() {
    let partial = bare_report(StartPoint::Partial { percent: 40 }, 3).notes();
    assert_eq!(
        partial[0],
        "Shift alone is not valid here. The girdle disappears. The search started from 40 % of the Shift change."
    );
    let unchanged = bare_report(StartPoint::Unchanged, 3).notes();
    assert_eq!(
        unchanged[0],
        "Shift alone is not valid here. The girdle disappears. The search started from the design as it is."
    );
    assert!(
        bare_report(StartPoint::Shift, 3)
            .notes()
            .iter()
            .all(|note| !note.contains("Shift alone"))
    );
}

#[test]
fn the_notes_count_what_was_dropped_and_why() {
    let mut report = bare_report(StartPoint::Shift, 3);
    report.dropped = vec![vec![InvalidReason::GirdleGone]];
    let one = report.notes();
    assert!(
        one.iter().any(|note| note
            == "1 result of the search was dropped because it is not valid: The girdle disappears."),
        "{one:?}"
    );

    let star = tier_named(report.baseline.original(), "Star");
    report.dropped = vec![
        vec![InvalidReason::GirdleGone],
        vec![
            InvalidReason::GirdleGone,
            InvalidReason::TierLost {
                tier_index: star,
                tier_id: Some(report.baseline.original().tier_ids[star]),
                name: "Star".to_string(),
            },
        ],
    ];
    let two = report.notes();
    assert!(
        two.iter().any(|note| note
            == "2 results of the search were dropped because they are not valid: The girdle disappears. Star: all its facets disappear."),
        "{two:?}"
    );
}

#[test]
fn the_notes_say_what_to_try_when_nothing_better_was_found() {
    let nothing = bare_report(StartPoint::Unchanged, 3).notes();
    assert!(
        nothing
            .iter()
            .any(|note| note.contains("no valid candidate"))
    );
    assert!(nothing.iter().any(|note| note.contains("wider range")));

    let no_free = bare_report(StartPoint::Unchanged, 0).notes();
    assert!(
        no_free
            .iter()
            .any(|note| note.contains("nothing to search"))
    );
    assert!(
        no_free
            .iter()
            .all(|note| !note.contains("no valid candidate"))
    );
}

#[test]
fn the_notes_of_a_search_speak_of_candidates() {
    let mut reports = Vec::new();
    // All kept, all changed, both.
    for changes in [[false, false], [true, true], [false, true]] {
        let mut report = bare_report(StartPoint::Shift, 3);
        report.keep_look = true;
        report.candidates = changes
            .map(|changed| listed_option(CandidateKind::Optimized, 30.0, changed))
            .to_vec();
        reports.push(report);
    }
    let mut fallback = bare_report(StartPoint::Shift, 3);
    fallback.keep_look = true;
    fallback.look_fallback = true;
    reports.push(fallback);
    // A second start at the whole change, with a Shift that is not valid and a valid one.
    reports.push(bare_report(StartPoint::Whole, 3));
    let mut whole = bare_report(StartPoint::Whole, 3);
    whole.shift_validity.status = ValidityStatus::Valid;
    whole.shift_validity.reasons.clear();
    reports.push(whole);
    let cost = look_start_report(vec![
        listed_option(CandidateKind::Partial { percent: 10 }, 60.0, false),
        listed_option(CandidateKind::Shift, 47.9, true),
    ]);
    let cost_notes = cost.notes();
    assert!(
        cost_notes[0].ends_with(
            "The first candidate keeps the look and scores 40.0; the candidate that changes it scores 52.1."
        ),
        "{cost_notes:?}"
    );
    reports.push(cost);
    let empty = bare_report(StartPoint::Shift, 3);
    assert!(
        empty.notes().iter().any(|note| note
            == "The search found no valid candidate. Try a wider range, another objective or more steps."),
        "{:?}",
        empty.notes()
    );
    reports.push(empty);

    for note in reports.iter().flat_map(SearchReport::notes) {
        let lower = note.to_lowercase();
        assert!(
            lower
                .split(|c: char| !c.is_alphabetic())
                .all(|word| word != "option" && word != "options"),
            "{note}"
        );
    }
}

// --- A Shift that changes no angle ---

#[test]
fn a_search_from_a_shift_that_moves_nothing_starts_from_the_design_as_it_is() {
    // Equal indices leave both the safety Shift and the whole change stationary.
    let design = brilliant_at(1.72);
    let plan = build_shift_plan(&design, &target_at(1.72), CrownShift::default(), &[])
        .expect("valid Shift plan");
    assert!(plan.changes_nothing());
    let report = run(&design, &plan, &quick()).expect("the search runs");

    assert_eq!(
        report.shift_validity.status,
        ValidityStatus::Valid,
        "{:?}",
        report.shift_validity.reasons
    );
    assert_eq!(report.start, StartPoint::Unchanged);
    assert!(!report.look_start);
    assert!(report.shift_changes_nothing());
    assert!(report.free_tiers > 0, "the angles are still searched");
    assert_eq!(
        report.notes().first().map(String::as_str),
        Some("The Shift changes no angle here, so the search started from the design as it is.")
    );
    // The start is the design itself, so no option stands for it: every option is a result of
    // the search that changes the stone and scores better than it.
    let settings = quick();
    let inputs = inputs(&design, &plan, &settings);
    let original = analyze(&design, true).expect("the design solves and closes");
    let live = RatedStone::new(&design, &original, &inputs).expect("a measurable stone");
    let start_score = delivered_numbers(&inputs, &live, &live).score;
    assert!(
        !report.candidates.is_empty(),
        "the search finds better angles for the design as it is: {:?}",
        report.notes()
    );
    // The pavilion can flatten only with the culet following it: the whole stone squeezed by
    // 7 % rates 29.8 against 33.2 for the design.
    let best = report.candidates[0].numbers.score;
    assert!(best < 31.0, "the best option rates {best}");
    for candidate in &report.candidates {
        assert_eq!(candidate.kind, CandidateKind::Optimized);
        assert_eq!(candidate.validity.status, ValidityStatus::Valid);
        let changes = candidate.angles.len() + candidate.anchors.len();
        assert!(changes > 0, "an option changes something");
        assert!(
            candidate.numbers.score < start_score,
            "{} against the design as it is, {start_score}",
            candidate.numbers.score
        );
    }
    assert!(
        report
            .notes()
            .iter()
            .all(|note| !note.contains("found nothing better")),
        "{:?}",
        report.notes()
    );
}

/// At a higher index the safety Shift is stationary, but the whole
/// change is distinct and can win. Check the original start independently
/// of the report, which names the winning run.
#[test]
fn a_stationary_shift_starts_unchanged_before_the_whole_change_wins() {
    let design = brilliant_at(1.72);
    // At 1.85 the Shift is still stationary and the whole change wins on the merits.
    let plan = build_shift_plan(&design, &target_at(1.85), CrownShift::default(), &[])
        .expect("valid Shift plan");
    assert!(plan.changes_nothing());
    let settings = quick();
    let inputs = inputs(&design, &plan, &settings);
    let original = analyze(&design, true).expect("the design solves and closes");
    let (start, validity) = choose_start(&inputs, &original, &|| false).unwrap();
    assert_eq!(validity.status, ValidityStatus::Valid);
    assert_eq!(start.point, StartPoint::Unchanged);
    assert_eq!(start.attempt.design, design);
    let report = run(&design, &plan, &settings).expect("both starts run");
    assert_eq!(report.start, StartPoint::Whole);
    assert!(!report.look_start);
    assert!(
        !report.look_fallback,
        "the unchanged start is the design itself and keeps the look, so no run without the gate is made"
    );
    assert_eq!(report.shift_validity, validity);
    assert!(report.notes()[0].contains("whole change of the critical angle"));
    let look = look_baseline(&original).map(std::sync::Arc::new);
    // The search did not run without the gate, so both replayed runs use the look gate.
    let gate = look.as_ref();
    let live = RatedStone::new(&design, &original, &inputs).expect("a measurable stone");
    let start_score = delivered_numbers(&inputs, &live, &live).score;
    let ranking = ranking_for(&inputs, &live);
    let primary = search_from(
        &inputs,
        &live,
        &start,
        gate,
        None,
        RunContext {
            ranking: &ranking,
            cancel: &AtomicBool::new(false),
        },
        &|_, _| {},
    )
    .expect("the unchanged start can be searched");
    assert!(primary.free_tiers > 0);
    let best = report.best().expect("the whole change produced an option");
    assert_eq!(best.validity.status, ValidityStatus::Valid);
    for candidate in &primary.candidates {
        assert_eq!(candidate.kind, CandidateKind::Optimized);
        assert_eq!(candidate.validity.status, ValidityStatus::Valid);
        assert!(!candidate.angles.is_empty() || !candidate.anchors.is_empty());
        assert!(candidate.numbers.score < start_score);
    }
    if let Some(first) = primary.candidates.first() {
        assert!(
            best.numbers.score < first.numbers.score,
            "a tie keeps the first run"
        );
    }
}

#[test]
fn the_notes_tell_a_shift_that_moves_nothing_from_one_that_is_not_valid() {
    let valid_shift = RetargetValidity {
        status: ValidityStatus::Valid,
        reasons: Vec::new(),
        ..RetargetValidity::unchecked(&InvalidReason::GirdleGone)
    };
    let mut report = bare_report(StartPoint::Unchanged, 3);
    report.shift_validity = valid_shift;
    assert!(report.shift_changes_nothing());
    let notes = report.notes();
    assert_eq!(
        notes[0],
        "The Shift changes no angle here, so the search started from the design as it is."
    );
    assert!(
        notes.iter().any(|note| note
            == "The search found nothing better than the design as it is. Try a wider range, another objective or more steps."),
        "{notes:?}"
    );
    assert!(
        notes.iter().all(|note| !note.contains("Shift alone")),
        "{notes:?}"
    );

    // The same start for the look's sake is another story, told by its own note.
    report.keep_look = true;
    report.look_start = true;
    assert!(!report.shift_changes_nothing());

    // A Shift that is not valid, with no valid part: the search starts from the design as it
    // is too, and says why.
    let invalid = bare_report(StartPoint::Unchanged, 3);
    assert!(!invalid.shift_changes_nothing());
    assert!(invalid.notes()[0].starts_with("Shift alone is not valid here."));

    // A search that started from a Shift that moves angles is neither.
    assert!(!bare_report(StartPoint::Shift, 3).shift_changes_nothing());
}

#[test]
fn the_notes_say_when_results_beat_the_start_but_not_the_design() {
    let mut report = bare_report(StartPoint::Shift, 3);
    report.candidates = vec![listed_option(CandidateKind::Shift, 30.0, false)];
    report.removed.not_better = 2;
    let notes = report.notes();
    assert!(
        notes.iter().any(|note| note
            == "2 results of the search were better than the Shift result but not better than the design as it is, so none is listed."),
        "{notes:?}"
    );
    assert!(
        notes
            .iter()
            .all(|note| note != "The search found nothing better than the Shift result."),
        "{notes:?}"
    );

    // One result reads in the singular; the sentence names where the search started.
    report.removed.not_better = 1;
    assert!(
        report.notes().iter().any(|note| note
            == "1 result of the search was better than the Shift result but not better than the design as it is, so it is not listed."),
        "{:?}",
        report.notes()
    );
    report.start = StartPoint::Whole;
    assert!(
        report.notes().iter().any(|note| note
            == "1 result of the search was better than the whole change of the critical angle but not better than the design as it is, so it is not listed."),
        "{:?}",
        report.notes()
    );
    report.start = StartPoint::Partial { percent: 40 };
    assert!(
        report.notes().iter().any(|note| note
            == "1 result of the search was better than the part of the Shift change it started from but not better than the design as it is, so it is not listed."),
        "{:?}",
        report.notes()
    );
}

#[test]
fn the_notes_say_when_results_could_not_be_scored() {
    let mut report = bare_report(StartPoint::Shift, 3);
    report.candidates = vec![listed_option(CandidateKind::Shift, 30.0, false)];
    report.removed.not_scored = 1;
    assert!(
        report
            .notes()
            .iter()
            .any(|note| note == "1 result of the search could not be scored and was left out."),
        "{:?}",
        report.notes()
    );
    report.removed.not_scored = 3;
    assert!(
        report
            .notes()
            .iter()
            .any(|note| note == "3 results of the search could not be scored and were left out."),
        "{:?}",
        report.notes()
    );
    report.removed.not_scored = 0;
    assert!(
        report
            .notes()
            .iter()
            .all(|note| !note.contains("could not be scored")),
        "{:?}",
        report.notes()
    );
}
