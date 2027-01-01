//! Explicit source indices must be checked before computing rows or formatting notes.

use super::*;

const SOURCE: f64 = 1.72;
const TARGET: f64 = 1.544;
const INVALID: [f64; 7] = [
    f64::NAN,
    f64::INFINITY,
    f64::NEG_INFINITY,
    0.0,
    1.0,
    1.0 + f64::EPSILON,
    f64::MAX,
];

fn assert_safe_text(text: &str) {
    assert_ne!(text, "");
    assert!(!text.contains("NaN") && !text.contains("inf"), "{text}");
}

fn assert_invalid(problem: &MaterialProblem, index: f64) {
    let MaterialProblem::InvalidRefractiveIndex(actual) = problem else {
        panic!("expected an invalid index, got {problem:?}");
    };
    assert_eq!(actual.to_bits(), index.to_bits());
    assert_safe_text(&problem.sentence());
}

fn assert_material_error(error: &RetargetError, index: f64) {
    let RetargetError::Material(problem) = error else {
        panic!("expected a material error, got {error:?}");
    };
    assert_invalid(problem, index);
}

#[test]
fn explicit_invalid_sources_cannot_produce_a_plan_or_fall_back_to_the_design() {
    let design = brilliant_at(1.90);
    let target = target_at(TARGET);
    let crown = CrownShift::default();
    for index in INVALID {
        let whole = plan::build_plan_from(&design, index, &target, crown);
        let shift = plan::build_shift_plan_from(&design, index, &target, crown);
        let partial = plan::build_plan_at(&design, index, &target, crown, 0.5);
        assert_invalid(&whole.unwrap_err(), index);
        assert_invalid(&shift.unwrap_err(), index);
        assert_material_error(&partial.unwrap_err(), index);

        let geometry = PlanTarget::template_index(TARGET).unwrap();
        let template = plan::shift_for_target(&design, index, geometry, crown);
        assert_invalid(&template.unwrap_err(), index);
    }
}

#[test]
fn invalid_source_overrides_are_refused_before_any_plan_or_proposal() {
    let target = target_at(TARGET);
    let crown = CrownShift::default();
    for index in INVALID {
        let mut design = brilliant_at(index);
        design.meta.refractive_index = SOURCE;
        // The plan every dialog shows: no plan, so no rows, notes or edits.
        assert_invalid(
            &build_shift_plan(&design, &target, crown, &[]).unwrap_err(),
            index,
        );
        for mode in [
            RetargetMode::Shift,
            RetargetMode::Optimize(OptimizeConfig::default()),
        ] {
            let error = build_proposal(&design, &target, crown, mode, &[]).unwrap_err();
            assert_material_error(&error, index);
            assert_safe_text(&error.to_string());
        }
    }
}

#[test]
fn notes_seed_and_rows_refuse_unusable_indices_before_computing_angles() {
    let mut design = brilliant_at(SOURCE);
    let main = tier_named(&design, "Pavilion Main");
    design.tiers[main].constraint = MeetConstraint::MeetExisting;
    let (_, blocks) = retarget_scope(&design);
    let crown = CrownShift::default();
    for index in INVALID {
        for (from, to) in [(index, TARGET), (SOURCE, index)] {
            let notes = build_notes(RetargetMode::Shift, from, to, crown, 1.0);
            let seed = seed_shift_design(&design, &[main], &blocks, from, to, crown);
            assert_material_error(&notes.unwrap_err(), index);
            assert_material_error(&seed.unwrap_err(), index);
        }
        let rows = rows_from_outcome(&design, &design, &[main], &blocks, index, &[]);
        assert_material_error(&rows.unwrap_err(), index);
        assert_eq!(
            plan::margin_and_risk(Block::Pavilion, -42.0, index, None),
            None
        );
        assert_eq!(
            plan::margin_and_risk(Block::Crown, 35.0, index, Some(42.0)),
            None
        );
    }
    let seed = seed_shift_design(&design, &[main], &blocks, SOURCE, TARGET, crown).unwrap();
    let rows = rows_from_outcome(&design, &seed, &[main], &blocks, TARGET, &[]).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].tier_index, main);
    assert!(rows[0].new_angle < design.tiers[main].angle_deg);
}

#[test]
fn nonfinite_part_or_stretch_cannot_reach_the_notes() {
    let design = brilliant_at(SOURCE);
    let target = target_at(TARGET);
    let crown = CrownShift::default();
    for invalid in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let plan = plan::build_plan_at(&design, SOURCE, &target, crown, invalid);
        let notes = build_notes(RetargetMode::Shift, SOURCE, TARGET, crown, invalid);
        for error in [plan.unwrap_err(), notes.unwrap_err()] {
            let RetargetError::Optics(message) = error else {
                panic!("unexpected refusal: {error:?}");
            };
            assert_safe_text(&message);
        }
    }
}

#[test]
fn the_explicit_source_drives_the_angles_margins_and_notes() {
    // A different, usable selection makes any silent substitution observable.
    let design = brilliant_at(1.90);
    let target = target_at(TARGET);
    let crown = CrownShift::fixed();
    let main = tier_named(&design, "Pavilion Main");
    let old = design.tiers[main].angle_deg;
    let from = (1.0 / SOURCE).asin().to_degrees();
    let to = (1.0 / TARGET).asin().to_degrees();
    let delta = to - from;
    let whole = plan::build_plan_from(&design, SOURCE, &target, crown).unwrap();
    let half = plan::build_plan_at(&design, SOURCE, &target, crown, 0.5).unwrap();
    let shift = plan::build_shift_plan_from(&design, SOURCE, &target, crown).unwrap();
    assert!(shift.part > 0.0 && shift.part <= 1.0);
    let notes = build_notes(RetargetMode::Shift, SOURCE, TARGET, crown, 1.0).unwrap();
    assert!(notes[0].contains("n_D 1.7200 to n_D 1.5440"));
    assert!(notes[0].contains(&format!("{delta:+.3} deg")));
    for (plan, part) in [(&whole, 1.0), (&half, 0.5), (&shift, shift.part)] {
        let proposal = plan.proposal();
        assert_eq!(proposal.target.material(), Some(&target));
        assert_eq!(proposal.notes[0], notes[0]);
        for note in &proposal.notes {
            assert_safe_text(note);
        }
        let row = proposal
            .rows
            .iter()
            .find(|row| row.tier_index == main)
            .expect("pavilion edit");
        let expected = f64::mul_add(part, -delta, old);
        assert!((row.new_angle - expected).abs() < 1e-10);
        assert!((row.margin_deg - (expected.abs() - to)).abs() < 1e-10);
    }

    let (margin, _, estimate) = plan::margin_and_risk(Block::Pavilion, old, SOURCE, None).unwrap();
    assert!(!estimate);
    assert!((margin - (old.abs() - from)).abs() < 1e-10);

    let geometry = PlanTarget::template_index(TARGET).unwrap();
    let template = plan::shift_for_target(&design, SOURCE, geometry, crown).unwrap();
    assert!(template.target.material().is_none());
    assert_eq!(template.moving_angles(), shift.moving_angles());
}
