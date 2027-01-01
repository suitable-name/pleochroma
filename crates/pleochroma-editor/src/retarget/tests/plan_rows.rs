//! The plan's rows: the table, the angle range guards, the crown estimates, the row views,
//! the check verdict views and the rows of tiers that follow a relation.

use super::*;

/// What the older entry point answers, or `None` when its meet gate refuses the change.
///
/// `build_proposal` validates the angle-only proposal against the design's own meets. The pinned
/// RBC-445 turned from Diamond to Quartz is a change it may refuse, because turning pinned
/// facets without their masts splits the meets they take part in (the checked path carries the
/// masts). A refusal must be the gate's (`Solve`), never another error; the rows themselves are
/// then pinned through the plan, which the gate does not touch. The tests that compare the
/// older entry point with the plan also run it on the unchanged Diamond-to-Diamond retarget,
/// which the gate always lets through, so that equality is never skipped.
fn legacy_shift_proposal(
    design: &Design,
    target: &StoneMaterial,
    crown: CrownShift,
) -> Option<RetargetProposal> {
    match build_proposal(design, target, crown, RetargetMode::Shift, &[]) {
        Ok(proposal) => Some(proposal),
        Err(RetargetError::Solve(_)) => None,
        Err(other) => panic!("{crown:?}: only the meet gate may refuse a Shift: {other:?}"),
    }
}

#[test]
fn the_table_is_listed_but_no_crown_policy_ever_moves_it() {
    let Some(design) = rbc_445() else {
        return;
    };
    let target = quartz();
    for crown in crown_policies() {
        let plan = plan_for(&design, &target, crown, &[]);
        let table = plan
            .rows
            .iter()
            .find(|row| row.name == "E")
            .expect("the table is listed");
        assert!(!table.moves, "{crown:?}");
        assert!(
            table.new_angle.abs() < 1e-12 && table.new_angle.is_sign_positive(),
            "{crown:?}: table went to {}",
            table.new_angle
        );
        assert!(table.margin_deg.is_none() && table.risk.is_none());

        let proposal = plan.proposal();
        assert!(
            proposal
                .rows
                .iter()
                .all(|row| row.tier_index != table.tier_index),
            "the proposal must not carry the table"
        );
        assert!(
            plan.moving_angles()
                .iter()
                .all(|&(index, _)| index != table.tier_index)
        );
        let flat_free = |legacy: &RetargetProposal| {
            legacy
                .rows
                .iter()
                .all(|row| !is_horizontal_angle(row.old_angle))
        };
        // Quartz: when the gate lets it through, the older entry point lists the rows of the
        // Shift's own plan (the pavilion moved only as far as safety asks) and no flat tier;
        // when it refuses (`None`), the plan's rows above are the check.
        if let Some(legacy) = legacy_shift_proposal(&design, &target, crown) {
            assert!(
                flat_free(&legacy),
                "the older entry point must not list flat tiers either"
            );
            assert_eq!(
                legacy.rows,
                shift_for(&design, &target, crown, &[]).proposal().rows
            );
        }
        // Diamond to Diamond changes no angle, so the gate always passes: this comparison runs.
        let same = diamond_resolved();
        let legacy = legacy_shift_proposal(&design, &same, crown)
            .expect("an unchanged retarget keeps every meet");
        assert!(
            flat_free(&legacy),
            "the older entry point must not list flat tiers either"
        );
        assert_eq!(
            legacy.rows,
            shift_for(&design, &same, crown, &[]).proposal().rows
        );
    }
}

#[test]
fn a_culet_at_minus_zero_keeps_its_sign_and_its_value() {
    let shifted = plan::shift_angle(
        -0.0,
        Block::Pavilion,
        1.72,
        1.5791,
        CrownShift::default(),
        1.0,
    );
    assert!(shifted.angle_deg.abs() < 1e-12);
    assert!(shifted.angle_deg.is_sign_negative());
    assert_eq!(shifted.guard, AngleGuard::Within);

    let table = plan::shift_angle(0.0, Block::Crown, 1.72, 1.7681, crown_policies()[1], 1.0);
    assert!(table.angle_deg.abs() < 1e-12);
    assert!(table.angle_deg.is_sign_positive());
}

// --- A shifted angle never crosses the horizontal or leaves 1..89.5 degrees ---

fn assert_every_moving_row_is_in_range(plan: &RetargetPlan) {
    for row in plan.rows.iter().filter(|row| row.moves) {
        assert_eq!(
            row.new_angle.is_sign_negative(),
            row.old_angle.is_sign_negative(),
            "{}: {} became {}",
            row.name,
            row.old_angle,
            row.new_angle
        );
        let magnitude = row.new_angle.abs();
        assert!(
            (1.0 - 1e-9..=89.5 + 1e-9).contains(&magnitude),
            "{}: {} became {}",
            row.name,
            row.old_angle,
            row.new_angle
        );
    }
}

#[test]
fn no_policy_in_either_direction_crosses_zero_or_leaves_the_range() {
    let (Some(rbc), Some(on_quartz)) = (rbc_445(), quartz_design()) else {
        return;
    };
    for crown in crown_policies() {
        let down = plan_for(&rbc, &quartz(), crown, &[]);
        assert_every_moving_row_is_in_range(&down);
        let up = plan_for(&on_quartz, &diamond_resolved(), crown, &[]);
        assert_every_moving_row_is_in_range(&up);
    }
}

#[test]
fn a_crown_pushed_past_the_horizontal_is_held_and_says_so() {
    // Diamond to quartz moves the critical angle by about +16 degrees; minus five times
    // that on a 20-31 degree crown would land far below zero.
    let crown = CrownShift {
        fraction: -5.0,
        ..CrownShift::fixed()
    };
    let Some(rbc) = rbc_445() else {
        return;
    };
    let plan = plan_for(&rbc, &quartz(), crown, &[]);
    assert_every_moving_row_is_in_range(&plan);
    let crown_rows: Vec<&PlanRow> = plan
        .rows
        .iter()
        .filter(|row| row.block == Block::Crown && row.moves)
        .collect();
    assert_ne!(crown_rows, Vec::<&PlanRow>::new());
    for row in &crown_rows {
        assert_eq!(row.guard, AngleGuard::HeldAtMinimum, "{}", row.name);
        assert!((row.new_angle - 1.0).abs() < 1e-9, "{}", row.name);
        let view = plan_row_view(row);
        assert!(view.new_angle.ends_with("(held)"), "{}", view.new_angle);
    }
    assert!(
        plan.notes
            .iter()
            .any(|note| note.contains("past the horizontal")),
        "{:?}",
        plan.notes
    );
}

#[test]
fn a_crown_pushed_past_the_steep_limit_is_held_at_the_maximum() {
    let crown = CrownShift {
        fraction: 6.0,
        ..CrownShift::fixed()
    };
    let Some(rbc) = rbc_445() else {
        return;
    };
    let plan = plan_for(&rbc, &quartz(), crown, &[]);
    assert_every_moving_row_is_in_range(&plan);
    assert!(
        plan.rows
            .iter()
            .filter(|row| row.block == Block::Crown && row.moves)
            .all(
                |row| row.guard == AngleGuard::HeldAtMaximum && (row.new_angle - 89.5).abs() < 1e-9
            )
    );
    assert!(
        plan.notes.iter().any(|note| note.contains("steeper than")),
        "{:?}",
        plan.notes
    );
}

// --- Risk: the crown rows read the crown estimate, not the pavilion formula ---

#[test]
fn crown_rows_read_the_crown_window_estimate_against_the_candidate_pavilion() {
    let Some(design) = rbc_445() else {
        return;
    };
    let plan = plan_for(&design, &quartz(), crown_policies()[1], &[]);

    let mut candidate = design;
    for (index, angle) in plan.moving_angles() {
        candidate.tiers[index].angle_deg = angle;
    }
    let partner = representative_crown_and_pavilion_angles_deg(&candidate)
        .1
        .expect("the fixture has a pavilion");

    let crown_rows: Vec<&PlanRow> = plan
        .rows
        .iter()
        .filter(|row| row.block == Block::Crown && row.moves)
        .collect();
    assert_ne!(crown_rows, Vec::<&PlanRow>::new());
    for row in crown_rows {
        let expected = crown_window_margin_deg(partner, row.new_angle, plan.n_to);
        let margin = row.margin_deg.expect("a crown row carries an estimate");
        assert!((margin - expected).abs() < 1e-9, "{}", row.name);
        assert!(row.margin_is_estimate, "{}", row.name);
        assert!(
            (margin - tier_margin_deg(row.new_angle, plan.n_to)).abs() > 1.0,
            "{}: the pavilion formula must not be what a crown row shows",
            row.name
        );
        let view = plan_row_view(row);
        assert!(view.margin.ends_with(" est."), "{}", view.margin);
    }

    for row in plan
        .rows
        .iter()
        .filter(|row| row.block == Block::Pavilion && row.moves)
    {
        assert!(!row.margin_is_estimate, "{}", row.name);
        let margin = row.margin_deg.expect("a pavilion row has a margin");
        assert!((margin - tier_margin_deg(row.new_angle, plan.n_to)).abs() < 1e-9);
    }
}

#[test]
fn a_plan_that_shows_crown_estimates_says_plainly_what_the_estimate_looks_at() {
    let Some(design) = rbc_445() else {
        return;
    };
    for crown in [crown_policies()[0], crown_policies()[1]] {
        let plan = plan_for(&design, &quartz(), crown, &[]);
        assert!(plan.rows.iter().any(|row| row.margin_is_estimate));
        let note = plan
            .notes
            .iter()
            .find(|note| note.contains("rough estimates"))
            .unwrap_or_else(|| panic!("no crown-estimate note in {:?}", plan.notes));
        assert!(note.contains("same side"), "{note}");
        assert!(note.contains("not a measurement"), "{note}");

        // A result that came from somewhere else (an Optimize option) says it too.
        let angles = plan.moving_angles();
        let rebuilt = plan.with_angles(&design, &angles);
        assert!(
            rebuilt
                .notes
                .iter()
                .any(|note| note.contains("rough estimates")),
            "{:?}",
            rebuilt.notes
        );
    }
}

#[test]
fn a_design_with_no_pavilion_gives_its_crown_rows_no_risk() {
    let tier = |angle_deg: f64, name: &str| ConstraintTier {
        angle_deg,
        name: name.to_string(),
        indices: vec![],
        constraint: MeetConstraint::ScaleReference(1.0),
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    };
    let tiers = vec![tier(30.0, "Crown"), tier(0.0, "Table")];
    let design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta {
            gear_teeth: 96,
            symmetry_order: 8,
            mirror: false,
            refractive_index: 1.54,
            ..ScheduleMeta::default()
        },
        tiers,
    );
    let plan = plan_for(&design, &quartz(), CrownShift::default(), &[]);
    let row = &plan.rows[0];
    assert_eq!(row.block, Block::Crown);
    assert!(row.margin_deg.is_none() && row.risk.is_none());
    let view = plan_row_view(row);
    assert_eq!(view.margin, NO_VALUE);
    assert_eq!(view.risk, RowRisk::NoMeasure);
    assert!(view.changed);
    let table = plan
        .rows
        .iter()
        .find(|row| row.tier_index == 1)
        .expect("the flat tier is listed");
    assert_eq!(plan_row_view(table).risk, RowRisk::NotChanged);
}

// --- Row views ---

#[test]
fn a_flat_row_reads_not_changed_and_has_no_margin() {
    let Some(rbc) = rbc_445() else {
        return;
    };
    let plan = plan_for(&rbc, &quartz(), CrownShift::default(), &[]);
    let table = plan
        .rows
        .iter()
        .find(|row| row.name == "E")
        .expect("the table is listed");
    let view = plan_row_view(table);
    assert!(!view.changed);
    assert_eq!(view.risk, RowRisk::NotChanged);
    assert_eq!(view.margin, NO_VALUE);
    assert_eq!(view.old_angle, view.new_angle);
    assert!(plan.notes.iter().any(|note| note.contains("Flat facets")));
}

#[test]
fn a_moving_row_view_carries_a_risk_label_and_a_signed_margin() {
    let Some(rbc) = rbc_445() else {
        return;
    };
    let plan = plan_for(&rbc, &quartz(), CrownShift::default(), &[]);
    for row in plan.rows.iter().filter(|row| row.moves) {
        let view = plan_row_view(row);
        assert!(view.changed);
        assert!(matches!(view.risk, RowRisk::Rated(_)), "{:?}", view.risk);
        assert!(
            view.margin.starts_with('+') || view.margin.starts_with('-'),
            "{}",
            view.margin
        );
    }
}

#[test]
fn retarget_rows_show_positive_angles_and_standard_tier_codes() {
    // RBC-445 names its tiers in the old-style scheme ("1".."7" on the pavilion, "A".."E"
    // above), and
    // stores the pavilion angles as negative numbers.
    let Some(design) = rbc_445() else {
        return;
    };
    let plan = plan_for(&design, &quartz(), CrownShift::default(), &[]);
    let view = super::super::view::plan_view(&plan).with_tier_names(&design);
    let labels = pleochroma_cut_core::compute_tier_labels(&design.tiers);
    assert!(!view.rows.is_empty());
    for row in &view.rows {
        assert_eq!(
            row.name, labels[row.tier_index].code,
            "an old-style name reads as the standard code"
        );
        assert!(
            !row.old_angle.starts_with('-') && !row.new_angle.starts_with('-'),
            "{} reads {} -> {}",
            row.name,
            row.old_angle,
            row.new_angle
        );
    }
    // Tier 0 is stored as -50.4 degrees; it reads 50.40 degrees, on the pavilion side.
    let first = view
        .rows
        .iter()
        .find(|row| row.tier_index == 0)
        .expect("the first pavilion tier moves");
    assert_eq!(first.block, "Pavilion");
    assert_eq!(first.old_angle, "50.40\u{b0}");
    // A margin is a difference, so it keeps an explicit sign.
    assert!(first.margin.starts_with('+') || first.margin.starts_with('-'));
}

/// Every tier a note of a checked Shift names has a row in the table the dialogs
/// show, the follower and the flat table included, though the proposal lists neither. Fails
/// when a dialog builds its table from the proposal's rows.
#[test]
fn every_tier_a_note_names_has_a_row_in_the_dialogs_table() {
    let (design, main, lower) = brilliant_with_a_follower();
    let plan = shift_for(&design, &target_at(1.544), CrownShift::default(), &[]);
    let proposal = plan.proposal();
    let table = tier_named(&design, "Table");
    assert!(
        proposal
            .rows
            .iter()
            .all(|row| row.tier_index != lower && row.tier_index != table)
    );
    let angles: Vec<(usize, f64)> = proposal
        .rows
        .iter()
        .map(|row| (row.tier_index, row.new_angle))
        .collect();
    let shown = plan.with_delivered_angles(&design, &angles);
    let view = super::super::view::plan_view(&shown).with_tier_names(&design);

    let names = crate::retarget::plan::tier_display_names(&design);
    let follows = format!("{} follows", names[lower]);
    assert!(
        view.notes.iter().any(|note| note.starts_with(&follows)),
        "{:?}",
        view.notes
    );
    assert!(
        view.notes
            .iter()
            .any(|note| note.starts_with("Flat facets"))
    );
    for index in [main, lower, table] {
        assert!(
            view.rows.iter().any(|row| row.tier_index == index),
            "{} has no row",
            names[index]
        );
    }
    // The follower reads 1.5 degrees over the main it follows, as Apply leaves it.
    let (_, main_angle) = angles
        .iter()
        .find(|&&(index, _)| index == main)
        .expect("the main moves");
    let follower = view
        .rows
        .iter()
        .find(|row| row.tier_index == lower)
        .expect("the follower is listed");
    assert_eq!(
        follower.new_angle,
        format!("{:.2}\u{b0}", main_angle.abs() + 1.5)
    );
}

#[test]
fn a_held_row_note_names_the_tier_by_code_and_the_held_angle_as_a_magnitude() {
    let crown = CrownShift {
        fraction: -5.0,
        ..CrownShift::fixed()
    };
    let Some(design) = rbc_445() else {
        return;
    };
    let plan = plan_for(&design, &quartz(), crown, &[]);
    let labels = pleochroma_cut_core::compute_tier_labels(&design.tiers);
    let held_crown: Vec<&PlanRow> = plan
        .rows
        .iter()
        .filter(|row| row.block == Block::Crown && row.moves)
        .collect();
    assert_ne!(held_crown, Vec::<&PlanRow>::new());
    for row in held_crown {
        let code = &labels[row.tier_index].code;
        let note = format!(
            "{code}: the shift would tilt it past the horizontal, so it is held at 1.00\u{b0}."
        );
        assert!(plan.notes.contains(&note), "{note} not in {:?}", plan.notes);
    }
}

#[test]
fn the_older_proposal_is_the_plans_moving_rows() {
    let Some(design) = rbc_445() else {
        return;
    };
    let target = quartz();
    let same = diamond_resolved();
    for crown in crown_policies() {
        // The older entry point is the Shift: its plan moves the pavilion only as far as safety
        // asks (`build_shift_plan`), not by the whole change of the critical angle.
        let plan = shift_for(&design, &target, crown, &[]);
        // Quartz: equal when the meet gate lets the change through; a refusal is the gate's.
        if let Some(proposal) = legacy_shift_proposal(&design, &target, crown) {
            assert_eq!(proposal, plan.proposal(), "{crown:?}");
        }
        // Diamond to Diamond changes no angle, so the gate always passes: this one always runs.
        let plan = shift_for(&design, &same, crown, &[]);
        let proposal = legacy_shift_proposal(&design, &same, crown)
            .expect("an unchanged retarget keeps every meet");
        assert_eq!(proposal, plan.proposal(), "{crown:?}");
    }
}

#[test]
fn the_optimize_hint_is_added_only_to_an_invalid_verdict() {
    use super::super::view::{CheckState, CheckView, OPTIMIZE_HINT};

    assert!(OPTIMIZE_HINT.contains("Shift alone is not valid here"));
    let invalid = CheckView {
        state: CheckState::Invalid,
        headline: "Not valid: the girdle disappears.".to_string(),
        ..CheckView::default()
    };
    let hinted = invalid.with_optimize_hint();
    assert_eq!(
        hinted.details.last().map(String::as_str),
        Some(OPTIMIZE_HINT)
    );
    for state in [
        CheckState::None,
        CheckState::Checking,
        CheckState::Valid,
        CheckState::Unchecked,
    ] {
        let view = CheckView {
            state,
            ..CheckView::default()
        };
        assert_eq!(view.clone().with_optimize_hint(), view);
    }
}

#[test]
fn only_a_successful_check_enables_apply() {
    use super::super::view::CheckState;

    assert!(CheckState::Valid.allows_apply());
    for state in [
        CheckState::None,
        CheckState::Checking,
        CheckState::Invalid,
        CheckState::Unchecked,
    ] {
        assert!(!state.allows_apply(), "{state:?} must not enable Apply");
    }
}

#[test]
fn a_failed_relation_reads_as_one_plain_sentence() {
    let reason = validity::InvalidReason::RelationFails(
        "Lower Girdle comes out at 91.5 degrees.".to_string(),
    );
    assert_eq!(
        reason.message(),
        "A tier that follows a relation cannot follow it after this change (Lower Girdle comes out at 91.5 degrees)."
    );
    assert!(
        validity::RetargetStrategy::Optimized
            .label()
            .contains("searched")
    );
}

#[test]
fn a_follower_row_shows_its_margin_and_risk_next_to_the_relation() {
    let mut design = brilliant_at(1.72);
    design.ensure_tier_ids();
    let lower = design
        .tiers
        .iter()
        .position(|tier| tier.name == "Lower Girdle")
        .expect("the brilliant has a lower girdle");
    let relation = design
        .parse_relation("[Pavilion Main] - 3")
        .expect("the relation reads");
    let id = design.tier_ids[lower];
    design.tier_relations.insert(id, relation);
    let plan = shift_for(&design, &quartz(), CrownShift::default(), &[]);
    let row = plan
        .rows
        .iter()
        .find(|row| row.tier_index == lower)
        .expect("the follower is listed");
    let view = plan_row_view(row);
    let relation = row
        .follows
        .as_deref()
        .expect("the follower follows a relation");
    assert_eq!(view.margin, format!("+2.00° (= {relation})"));
    assert_eq!(view.risk, RowRisk::Rated(Risk::Safe));
    assert!(view.changed);
}

#[test]
fn a_facet_steeper_than_the_limit_is_listed_and_never_flattened() {
    let mut design = brilliant_at(1.72);
    design.tiers.push(ConstraintTier {
        angle_deg: 89.8,
        name: "Steep Crown".to_string(),
        indices: vec![0.0],
        constraint: MeetConstraint::ScaleReference(1.0),
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    });
    let steep = design.tiers.len() - 1;
    let blocks = classify_blocks(&design.meet_tier_inputs());
    assert_eq!(
        blocks[steep],
        Block::Crown,
        "89.8 degrees is still a crown tier"
    );
    let plan = build_shift_plan(&design, &target_at(1.544), CrownShift::fixed(), &[])
        .expect("valid source index");
    let row = plan
        .rows
        .iter()
        .find(|row| row.tier_index == steep)
        .expect("the steep crown tier is listed");
    assert!(!row.moves, "a tier at 89.5 degrees or steeper never moves");
    assert_eq!(row.new_angle.to_bits(), 89.8_f64.to_bits());
    assert_eq!(row.old_angle.to_bits(), 89.8_f64.to_bits());
    assert_eq!(row.guard, AngleGuard::Within);
    assert!(
        !plan
            .notes
            .iter()
            .any(|note| note.contains("steeper than 89.5")),
        "{:?}",
        plan.notes
    );
    assert!(
        plan.notes.iter().any(|note| note
            == "Facets at 89.5\u{b0} or steeper keep their angle: a retarget treats them like the girdle."),
        "{:?}",
        plan.notes
    );
    let view = plan_row_view(row);
    assert_eq!(view.risk, RowRisk::NotChanged);
    assert!(!view.changed);
}

#[test]
fn a_steep_pavilion_leaves_the_crown_stretch_at_one() {
    let design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::default(),
        vec![ConstraintTier {
            angle_deg: -89.8,
            name: "Pavilion Main".to_string(),
            indices: vec![0.0],
            constraint: MeetConstraint::ScaleReference(1.0),
            imported_meet: None,
            original_notes: None,
            detached: Vec::new(),
        }],
    );
    assert_eq!(
        plan::pavilion_stretch_at(&design, 1.72, 1.544, 0.5).to_bits(),
        1.0_f64.to_bits()
    );
    assert_eq!(
        plan::shift_part(&design, 1.72, 1.544, CrownShift::fixed()).to_bits(),
        0.0_f64.to_bits()
    );
}

#[test]
fn a_candidate_whose_relations_fail_shows_its_followers_at_their_old_angle() {
    let mut design = brilliant_at(1.72);
    design.ensure_tier_ids();
    let main = design
        .tiers
        .iter()
        .position(|tier| tier.name == "Pavilion Main")
        .expect("the brilliant has a pavilion main");
    let lower = design
        .tiers
        .iter()
        .position(|tier| tier.name == "Lower Girdle")
        .expect("the brilliant has a lower girdle");
    // Valid at the shift's pavilion main (under 43 degrees), past 90 at a main at -45.
    let relation = design
        .parse_relation("[Pavilion Main] + 47")
        .expect("the relation reads");
    let id = design.tier_ids[lower];
    design.tier_relations.insert(id, relation);
    let plan = shift_for(&design, &quartz(), CrownShift::default(), &[]);
    assert!(plan.relation_error.is_none(), "{:?}", plan.relation_error);
    let moved_follower = plan
        .rows
        .iter()
        .find(|row| row.tier_index == lower)
        .expect("the follower is listed");
    assert_ne!(
        moved_follower.new_angle.to_bits(),
        moved_follower.old_angle.to_bits(),
        "the Shift plan moves the follower"
    );
    let rebuilt = plan.with_angles(&design, &[(main, -45.0)]);
    assert!(rebuilt.relation_error.is_some());
    let shown = rebuilt
        .rows
        .iter()
        .find(|row| row.tier_index == lower)
        .expect("the follower is listed");
    assert_eq!(shown.new_angle.to_bits(), shown.old_angle.to_bits());
}

// --- Tiers that follow a relation in the plan rows ---

#[test]
fn a_follower_row_shows_its_relation_and_stays_out_of_the_proposal() {
    let (design, main, lower) = brilliant_with_a_follower();
    let crown = CrownShift {
        fraction: 0.33,
        scale_by_ratio: false,
        follow_pavilion: false,
    };
    let plan = plan_for(&design, &target_at(1.7681), crown, &[]);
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
    let margin = row.margin_deg.expect("a follower has a margin");
    let relation = row
        .follows
        .as_deref()
        .expect("the follower follows a relation");
    assert_eq!(view.margin, format!("{margin:+.2}° (= {relation})"));
    assert_eq!(
        view.risk,
        RowRisk::Rated(row.risk.expect("a follower has a risk"))
    );
    assert!(view.changed);
}

#[test]
fn a_plan_says_when_a_relation_cannot_be_followed() {
    // Lower Girdle = Pavilion Main + 47: 88 degrees at the start, but the shift to a lower
    // index makes the pavilion main steeper than 43 degrees, so the sum passes 90 degrees.
    let mut design = brilliant_at(1.72);
    let lower = tier_named(&design, "Lower Girdle");
    design.tiers[lower].angle_deg = -88.0;
    follow(&mut design, lower, "[Pavilion Main] + 47");
    let plan = plan_for(&design, &target_at(1.544), CrownShift::default(), &[]);
    assert!(plan.relation_error.is_some(), "{:?}", plan.notes);
    assert!(
        plan.notes
            .iter()
            .any(|note| note.contains("cannot follow it after this change")),
        "{:?}",
        plan.notes
    );
}
