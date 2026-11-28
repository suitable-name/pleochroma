// --- A Shift that changes no angle ---

#[test]
fn a_search_from_a_shift_that_moves_nothing_starts_from_the_design_as_it_is() {
    // 1.72 to 1.7681: the critical angle gets smaller, so the Shift (which moves the pavilion
    // only as far as safety asks) changes no angle and is valid as the design is.
    let design = brilliant_at_172();
    let plan = build_shift_plan(&design, &target_at(1.7681), CrownShift::default(), &[]);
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
    for candidate in &report.candidates {
        assert_eq!(candidate.kind, CandidateKind::Optimized);
        assert_eq!(candidate.validity.status, ValidityStatus::Valid);
        let changes = candidate.angles.len() + candidate.anchors.len();
        assert!(changes > 0, "an option changes something");
        assert!(
            candidate.numbers.score < report.start_numbers.score,
            "{} against the design as it is, {}",
            candidate.numbers.score,
            report.start_numbers.score
        );
    }
    if report.candidates.is_empty() {
        assert!(
            report.notes().iter().any(|note| note
                == "The search found nothing better than the design as it is. Try a wider range, another objective or more steps."),
            "{:?}",
            report.notes()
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
