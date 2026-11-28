
#[test]
fn keep_look_off_reproduces_the_old_ranking_inputs() {
    let design = brilliant_at_172();
    let plan = build_plan(&design, &target_at(1.7681), SAPPHIRE_CROWN, &[]);
    let original = analyze(&design, false).expect("the brilliant solves");
    let on = quick();
    let off = SearchSettings {
        keep_look: false,
        ..quick()
    };
    assert!(on.keep_look, "the default keeps the look");
    let target = shape_target(&on, &original).expect("keep the look builds a target");
    assert_eq!(target.table_percent, original.table_percent);
    assert_eq!(target.crown_to_pavilion, original.crown_to_pavilion);
    assert!((target.weight - KEEP_LOOK_WEIGHT).abs() < f32::EPSILON);
    assert_eq!(shape_target(&off, &original), None);

    let options_for = |settings: &SearchSettings| {
        let inputs = SearchInputs {
            design: &design,
            plan: &plan,
            current_gem: None,
            lighting: LightingPreset::RingLights,
            settings,
        };
        search_options(
            &inputs,
            &original,
            &design,
            &[],
            &BTreeMap::new(),
            GuardFractions {
                overall: 0.5,
                thinnest: 0.5,
            },
        )
    };
    assert_eq!(options_for(&off).shape_target, None);
    assert_eq!(options_for(&on).shape_target, Some(target));
}

#[test]
fn the_notes_mention_the_penalty_only_when_the_look_was_kept() {
    let mut report = bare_report(StartPoint::Shift, 4);
    assert!(
        !report
            .notes()
            .iter()
            .any(|note| note.contains("keep the look"))
    );
    report.keep_look = true;
    assert!(
        report
            .notes()
            .iter()
            .any(|note| note.contains("keep the look"))
    );
    // Nothing was searched, so there was nothing to penalise.
    report.free_tiers = 0;
    assert!(
        !report
            .notes()
            .iter()
            .any(|note| note.contains("keep the look"))
    );
}

#[test]
fn applying_a_candidate_is_one_undo_step_and_undoes_exactly() {
    let design = brilliant_at_172();
    let plan = build_plan(&design, &target_at(1.7681), SAPPHIRE_CROWN, &[]);
    let report = run(&design, &plan, &quick()).expect("the search runs");
    assert_ne!(report.candidates, Vec::new());
    for candidate in &report.candidates {
        let proposal = plan.with_angles(&design, &candidate.angles).proposal();
        let edit = apply_with_anchors(&design, &proposal, &candidate.anchors).expect("preserved retarget");
        let mut applied = design.clone();
        let mut history = History::new();
        history
            .apply(&mut applied, edit)
            .expect("the batch applies");
        assert_eq!(applied.tiers, candidate.design.tiers);

        assert!(history.undo(&mut applied).expect("undo works"));
        assert_eq!(applied, design, "one undo restores angles and masts");
        assert!(!history.can_undo(), "the retarget was one undo step");
    }
}

#[test]
fn a_shift_that_is_not_valid_never_leaves_an_invalid_option() {
    // A crown fraction this large pushes every crown tier to the steep limit.
    let design = brilliant_at_172();
    let crown = CrownShift {
        fraction: 6.0,
        scale_by_ratio: false,
        follow_pavilion: false,
    };
    let plan = build_plan(&design, &target_at(1.544), crown, &[]);
    let settings = SearchSettings {
        evaluations: 12,
        keep: 1,
        ..SearchSettings::default()
    };
    let report = run(&design, &plan, &settings).expect("the search runs");

    if report.shift_validity.status == ValidityStatus::Invalid {
        assert_ne!(report.start, StartPoint::Shift);
        assert!(
            report
                .notes()
                .iter()
                .any(|note| note.contains("Shift alone is not valid here")),
            "{:?}",
            report.notes()
        );
    } else {
        // A valid Shift result is the start, unless it changes the look and the search left
        // it for a part that keeps it.
        assert!(
            report.start == StartPoint::Shift || report.look_start,
            "{:?}",
            report.start
        );
    }
    for candidate in &report.candidates {
        assert_eq!(candidate.validity.status, ValidityStatus::Valid);
    }
}

// --- Tiers that follow a relation ---

#[test]
fn a_follower_row_shows_its_relation_and_stays_out_of_the_proposal() {
    let (design, main, lower) = brilliant_with_a_follower();
    let plan = build_plan(&design, &target_at(1.7681), SAPPHIRE_CROWN, &[]);
    let row = plan
        .rows
        .iter()
        .find(|row| row.tier_index == lower)
        .expect("the follower is listed");
    let main_row = plan
        .rows
        .iter()
        .find(|row| row.tier_index == main)
        .expect("the main is listed");

    assert!(row.follows.is_some());
    assert!(!row.moves);
    assert!(row.new_angle.is_sign_negative());
    assert!(
        (row.new_angle.abs() - (main_row.new_angle.abs() + 1.5)).abs() < 1e-9,
        "{} against {}",
        row.new_angle,
        main_row.new_angle
    );
    assert_ne!(
        row.new_angle, row.old_angle,
        "the follower moves with the main"
    );
    assert!(
        plan.proposal()
            .rows
            .iter()
            .all(|proposed| proposed.tier_index != lower)
    );
    assert!(
        plan.moving_angles()
            .iter()
            .all(|&(index, _)| index != lower)
    );
    assert_eq!(plan.relation_error, None);
    assert!(plan.notes.iter().any(|note| note.contains("follows")));

    let view = plan_row_view(row);
    assert_eq!(view.risk_label, FOLLOWS_LABEL);
    assert!(view.margin.starts_with("= "), "{}", view.margin);
    assert!(view.changed);
}

#[test]
fn shift_keeps_the_relation_and_stays_valid() {
    let (design, main, lower) = brilliant_with_a_follower();
    let plan = build_plan(&design, &target_at(1.7681), SAPPHIRE_CROWN, &[]);
    let original = analyze(&design, true).expect("the design solves and closes");
    let attempt = best_attempt(&design, &plan.moving_angles(), &original, None, &|| false)
        .expect("the relation can be followed")
        .expect("not stopped");

    assert_eq!(
        attempt.reasons,
        Vec::new(),
        "the Shift change must be valid"
    );
    let main_angle = attempt.design.tiers[main].angle_deg;
    let lower_angle = attempt.design.tiers[lower].angle_deg;
    assert!(
        (lower_angle.abs() - (main_angle.abs() + 1.5)).abs() < 1e-9,
        "{lower_angle} against {main_angle}"
    );
    assert!(
        attempt
            .anchors
            .iter()
            .any(|anchor| anchor.tier_index == lower),
        "the follower is re-anchored like any other facet that turns"
    );
}

#[test]
fn applying_through_the_session_makes_the_follower_follow_in_the_same_undo_step() {
    let (design, _, _) = brilliant_with_a_follower();
    let plan = build_plan(&design, &target_at(1.7681), SAPPHIRE_CROWN, &[]);
    let original = analyze(&design, true).expect("the design solves and closes");
    let attempt = best_attempt(&design, &plan.moving_angles(), &original, None, &|| false)
        .expect("the relation can be followed")
        .expect("not stopped");

    let mut session = EditorSession::with_history(design.clone(), History::new());
    // The projection may turn a moving tier by a little more or less than the plan asked for,
    // so what is applied is the state that was validated: the attempt's own angles and masts,
    // never the plan's angles combined with the attempt's masts.
    let proposal = plan
        .with_angles(&design, &angle_differences(&design, &attempt.design))
        .proposal();
    let edit = apply_with_anchors(&design, &proposal, &attempt.anchors).expect("preserved retarget");
    // The checked edit carries the follower's settled angle. The conversion leaves that angle
    // to the session's relation fold, so the edit does not read as a direct change of a driven
    // tier.
    let edit = crate::optimize_view::edits_for_relation_session(&design, edit);
    session.apply(edit).expect("the retarget applies");
    assert_eq!(session.design.tiers, attempt.design.tiers);

    assert!(session.undo().expect("undo works").is_some());
    assert_eq!(session.design, design);
    assert!(!session.history.can_undo(), "one undo step");
}

#[test]
fn a_search_keeps_the_relation_in_every_option() {
    let (design, main, lower) = brilliant_with_a_follower();
    let plan = build_plan(&design, &target_at(1.7681), SAPPHIRE_CROWN, &[]);
    let report = run(&design, &plan, &quick()).expect("the search runs");
    assert_ne!(report.candidates, Vec::new());
    for candidate in &report.candidates {
        let main_angle = candidate.design.tiers[main].angle_deg;
        let lower_angle = candidate.design.tiers[lower].angle_deg;
        assert!(
            (lower_angle.abs() - (main_angle.abs() + 1.5)).abs() < 1e-9,
            "{lower_angle} against {main_angle}"
        );
        assert!(
            candidate.angles.iter().all(|&(index, _)| index != lower),
            "the follower never travels in the proposal"
        );
        assert_eq!(candidate.validity.status, ValidityStatus::Valid);
    }
}

#[test]
fn a_moved_follower_is_reanchored_and_the_delivered_stone_is_what_gets_scored() {
    let (design, main, lower) = brilliant_with_a_follower();
    let plan = build_plan(&design, &target_at(1.7681), SAPPHIRE_CROWN, &[]);
    let settings = quick();
    let inputs = SearchInputs {
        design: &design,
        plan: &plan,
        current_gem: None,
        lighting: LightingPreset::RingLights,
        settings: &settings,
    };
    let original = analyze(&design, true).expect("the design solves and closes");
    let hinges = tier_hinges(&design, &original.solved);

    // The stone as the optimizer scores it: the main is steeper and the lower girdle follows it
    // with the mast it started with.
    let mut as_scored = design.clone();
    as_scored.tiers[main].angle_deg = -43.0;
    fold_relations(&mut as_scored).expect("the relation can be followed");
    assert!((as_scored.tiers[lower].angle_deg + 44.5).abs() < 1e-9);

    // The stone that is delivered: the follower turns about its girdle edge like any facet.
    let mut delivered = as_scored.clone();
    assert!(
        reanchor_followers(&mut delivered, &design, &hinges),
        "the follower moved, so its mast moves"
    );
    assert_ne!(
        delivered.tiers[lower].constraint, as_scored.tiers[lower].constraint,
        "the follower is on a new mast"
    );
    // A second pass finds nothing left to do.
    assert!(!reanchor_followers(&mut delivered, &design, &hinges));

    let scored_stone = analyze(&as_scored, false).expect("closes");
    let delivered_stone = analyze(&delivered, false).expect("closes");
    let on_scored = delivered_numbers(&inputs, &original, &as_scored, &scored_stone);
    let on_delivered = delivered_numbers(&inputs, &original, &delivered, &delivered_stone);
    assert_ne!(
        on_delivered, on_scored,
        "the two stones differ, so their scores do"
    );
}

#[test]
fn every_option_carries_the_numbers_of_the_stone_that_is_delivered() {
    // With a relation in the design the optimizer's own score is of a stone with the follower
    // on its start mast. The report's score, ranking and figures describe the delivered stone,
    // which is the design in the option, so scoring that design again must give them back.
    let (design, _, _) = brilliant_with_a_follower();
    let plan = build_plan(&design, &target_at(1.7681), SAPPHIRE_CROWN, &[]);
    let settings = quick();
    let report = run(&design, &plan, &settings).expect("the search runs");
    assert_ne!(report.candidates, Vec::new());
    let inputs = SearchInputs {
        design: &design,
        plan: &plan,
        current_gem: None,
        lighting: LightingPreset::RingLights,
        settings: &settings,
    };
    let original = analyze(&design, true).expect("the design solves and closes");
    for candidate in &report.candidates {
        let stone = analyze(&candidate.design, false).expect("an option closes");
        let again = delivered_numbers(&inputs, &original, &candidate.design, &stone);
        assert_eq!(
            candidate.numbers, again,
            "{:?}: the option's figures are not those of its own design",
            candidate.kind
        );
    }
    assert!(
        listed_in_order(&report),
        "the options that keep the look first, each group best first by the delivered stone's score"
    );
}

#[test]
fn a_plan_says_when_a_relation_cannot_be_followed() {
    // Lower Girdle = Pavilion Main + 47: 88 degrees at the start, but the shift to a lower
    // index makes the pavilion main steeper than 43 degrees, so the sum passes 90 degrees.
    let mut design = brilliant_at_172();
    let lower = tier_named(&design, "Lower Girdle");
    design.tiers[lower].angle_deg = -88.0;
    follow(&mut design, lower, "[Pavilion Main] + 47");
    let plan = build_plan(&design, &target_at(1.544), CrownShift::default(), &[]);
    assert!(plan.relation_error.is_some(), "{:?}", plan.notes);
    assert!(
        plan.notes
            .iter()
            .any(|note| note.contains("cannot follow it after this change")),
        "{:?}",
        plan.notes
    );
}

#[test]
fn an_attempt_whose_relation_cannot_be_followed_is_an_error_not_a_result() {
    let (design, main, _) = brilliant_with_a_follower();
    let original = analyze(&design, true).expect("the design solves and closes");
    // 89 degrees plus 1.5 is past the 90 degree limit.
    let outcome = best_attempt(&design, &[(main, -89.0)], &original, None, &|| false);
    assert!(outcome.is_err());
}

// --- The notes ---

fn bare_report(start: StartPoint, free_tiers: usize) -> SearchReport {
    SearchReport {
        start,
        shift_validity: RetargetValidity::unchecked(&InvalidReason::GirdleGone),
        start_numbers: CandidateNumbers {
            score: 10.0,
            windowing_pct: 5.0,
            brilliance_pct: 80.0,
            extinction_pct: 3.0,
            yield_loss_pct: 40.0,
        },
        candidates: Vec::new(),
        dropped: Vec::new(),
        evaluations: 0,
        free_tiers,
        keep_look: false,
        look_fallback: false,
        look_start: false,
        baseline: None,
    }
}

#[test]
fn the_displayed_score_is_one_hundred_minus_the_loss_the_search_ranks_by() {
    let numbers = bare_report(StartPoint::Shift, 3).start_numbers;
    assert!((numbers.score - 10.0).abs() < 1e-6, "the field stays the loss");
    assert!((numbers.display_score() - 90.0).abs() < 1e-6);
    let penalised = CandidateNumbers {
        score: 120.0,
        ..numbers
    };
    assert!(penalised.display_score().abs() < 1e-6, "a look penalty clamps to 0");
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

    report.dropped = vec![
        vec![InvalidReason::GirdleGone],
        vec![
            InvalidReason::GirdleGone,
            InvalidReason::TierLost {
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
    assert!(nothing.iter().any(|note| note.contains("no valid option")));
    assert!(nothing.iter().any(|note| note.contains("wider range")));

    let no_free = bare_report(StartPoint::Unchanged, 0).notes();
    assert!(
        no_free
            .iter()
            .any(|note| note.contains("nothing to search"))
    );
    assert!(no_free.iter().all(|note| !note.contains("no valid option")));
}
// --- The look ---

/// Whether the options are listed the way a search with "Keep the design's look" promises:
/// those that keep the look before the others, and each of the two groups best score first.
fn listed_in_order(report: &SearchReport) -> bool {
    let changes = |candidate: &SearchCandidate| candidate.validity.keeps_look() != Some(true);
    report.candidates.windows(2).all(|pair| {
        let (first, second) = (changes(&pair[0]), changes(&pair[1]));
        (!first && second)
            || (first == second && pair[0].numbers.score <= pair[1].numbers.score)
    })
}

#[test]
fn the_options_that_keep_the_look_come_first_and_a_changed_look_is_marked() {
    let design = brilliant_at_172();
    let plan = build_plan(&design, &target_at(1.7681), SAPPHIRE_CROWN, &[]);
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
    // The search gives the look up only when no option keeps it.
    if !report.look_fallback {
        assert_eq!(keeps.first(), Some(&Some(true)), "{keeps:?}");
    }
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
    let design = brilliant_at_172();
    let plan = build_plan(&design, &target_at(1.7681), SAPPHIRE_CROWN, &[]);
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

/// A listed option with the given loss (the displayed score is `100 - loss`) that keeps the
/// design's look or changes it.
fn listed_option(kind: CandidateKind, loss: f32, changes_look: bool) -> SearchCandidate {
    let swaps = if changes_look {
        vec![pleochroma_cut_core::OrderSwap {
            steeper: 0,
            shallower: 1,
            inversion_deg: 0.4,
        }]
    } else {
        Vec::new()
    };
    let look = pleochroma_cut_core::LookReport {
        kept: !changes_look,
        largest_share_change: None,
        order_swaps: swaps,
        shape_limit: None,
    };
    SearchCandidate {
        preservation: None,
        kind,
        role: None,
        angles: Vec::new(),
        anchors: Vec::new(),
        validity: RetargetValidity {
            status: ValidityStatus::Valid,
            reasons: Vec::new(),
            look: Some(look),
            ..RetargetValidity::unchecked(&InvalidReason::GirdleGone)
        },
        metrics: crate::retarget::metrics::RetargetMetrics::default(),
        numbers: CandidateNumbers {
            score: loss,
            ..bare_report(StartPoint::Shift, 3).start_numbers
        },
        design: brilliant_at_172(),
    }
}

/// A report whose search started again for the look and lists `candidates`.
fn look_start_report(candidates: Vec<SearchCandidate>) -> SearchReport {
    let mut report = bare_report(StartPoint::Partial { percent: 10 }, 3);
    report.keep_look = true;
    report.look_start = true;
    report.shift_validity = RetargetValidity {
        status: ValidityStatus::Valid,
        reasons: Vec::new(),
        ..RetargetValidity::unchecked(&InvalidReason::GirdleGone)
    };
    report.candidates = candidates;
    report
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
        "The Shift result changes the design's look, and a search from it found no stone that keeps it. The search started again from 10 % of the Shift change, the largest part that keeps the look. The first option keeps the look and scores 40.0; the option that changes it scores 52.1."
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
    let design = brilliant_at_172();
    let plan = build_plan(&design, &target_at(1.7681), SAPPHIRE_CROWN, &[]);
    let settings = quick();
    let inputs = SearchInputs {
        design: &design,
        plan: &plan,
        current_gem: None,
        lighting: LightingPreset::RingLights,
        settings: &settings,
    };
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
    let design = brilliant_at_172();
    let plan = build_plan(&design, &target_at(1.7681), SAPPHIRE_CROWN, &[]);
    let settings = quick();
    let inputs = SearchInputs {
        design: &design,
        plan: &plan,
        current_gem: None,
        lighting: LightingPreset::RingLights,
        settings: &settings,
    };
    let original = analyze(&design, true).expect("the design solves and closes");
    let (start, _) = choose_start(&inputs, &original, &|| false).expect("not stopped");
    assert_eq!(start.point, StartPoint::Shift, "the known-good sapphire case");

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

#[test]
fn a_search_that_keeps_the_look_ends_with_an_option_that_keeps_it_or_says_that_none_does() {
    // Whatever the case turns out to be, the report is consistent: the first option keeps the
    // look (found from the first start, or from the part of the Shift change the search started
    // again from), or the search ran without the look and says so.
    let design = brilliant_at_172();
    let cases = [
        (1.7681, SAPPHIRE_CROWN),
        (1.5791, EMERALD_CROWN),
        (2.2, SAPPHIRE_CROWN),
    ];
    for (index, crown) in cases {
        let plan = build_plan(&design, &target_at(index), crown, &[]);
        let report = run(&design, &plan, &quick()).expect("the search runs");
        assert!(report.keep_look);
        assert!(
            !(report.look_start && report.look_fallback),
            "{index}: a report of the run without the look starts where such a search starts"
        );
        if report.look_start {
            assert_ne!(report.start, StartPoint::Shift, "{index}");
            assert_eq!(
                report.best().and_then(|best| best.validity.keeps_look()),
                Some(true),
                "{index}: the first option keeps the look"
            );
            assert!(
                report
                    .notes()
                    .iter()
                    .any(|note| note.contains("The search started again from")),
                "{index}: {:?}",
                report.notes()
            );
        } else if !report.look_fallback && report.free_tiers > 0 {
            // The first run found it.
            assert_ne!(
                report.best().and_then(|best| best.validity.keeps_look()),
                Some(false),
                "{index}: the first option changes the look and no note says why"
            );
        }
        assert!(listed_in_order(&report), "{index}");
        for candidate in &report.candidates {
            assert_eq!(candidate.validity.status, ValidityStatus::Valid, "{index}");
        }
    }
}
