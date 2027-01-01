//! The crown follows the pavilion's stretch.

use super::*;

#[test]
fn follow_pavilion_scales_every_crown_tangent_by_the_pavilion_stretch() {
    let design = brilliant_at(1.72);
    let plan = plan_for(&design, &target_at(1.7681), CrownShift::default(), &[]);
    assert!(plan.stretch < 1.0, "stretch {}", plan.stretch);

    let crown_rows: Vec<&PlanRow> = plan
        .rows
        .iter()
        .filter(|row| row.block == Block::Crown && row.moves)
        .collect();
    assert_ne!(crown_rows, Vec::<&PlanRow>::new());
    for row in crown_rows {
        let ratio = row.new_angle.abs().to_radians().tan() / row.old_angle.abs().to_radians().tan();
        assert!(
            (ratio - plan.stretch).abs() < 1e-9,
            "{}: tan ratio {ratio} against stretch {}",
            row.name,
            plan.stretch
        );
        assert_eq!(
            row.new_angle.is_sign_negative(),
            row.old_angle.is_sign_negative()
        );
    }

    let main = plan
        .rows
        .iter()
        .find(|row| row.name == "Pavilion Main")
        .expect("the pavilion main is listed");
    let from_row =
        main.new_angle.abs().to_radians().tan() / main.old_angle.abs().to_radians().tan();
    assert!(
        (from_row - plan.stretch).abs() < 1e-9,
        "{from_row} against {}",
        plan.stretch
    );
    assert_eq!(
        plan.stretch.to_bits(),
        plan::pavilion_stretch(&design, plan.n_from, plan.n_to).to_bits()
    );
}

#[test]
fn follow_pavilion_is_the_default_and_fraction_zero_no_longer_is() {
    assert!(CrownShift::default().follow_pavilion);
    assert!(!CrownShift::fixed().follow_pavilion);
    assert_eq!(CrownShift::fixed().fraction.to_bits(), 0.0_f64.to_bits());
    assert!(!CrownShift::fixed().scale_by_ratio);

    let design = brilliant_at(1.72);
    let target = target_at(1.7681);
    let fixed = plan_for(&design, &target, CrownShift::fixed(), &[]);
    let crown_rows: Vec<&PlanRow> = fixed
        .rows
        .iter()
        .filter(|row| row.block == Block::Crown && row.moves)
        .collect();
    assert_ne!(crown_rows, Vec::<&PlanRow>::new());
    for row in crown_rows {
        assert_eq!(
            row.new_angle.to_bits(),
            row.old_angle.to_bits(),
            "{}",
            row.name
        );
    }

    let followed = plan_for(&design, &target, CrownShift::default(), &[]);
    assert!(
        followed
            .rows
            .iter()
            .filter(|row| row.block == Block::Crown && row.moves)
            .all(|row| (row.new_angle - row.old_angle).abs() > 0.1),
        "the default crown must move with the pavilion"
    );
}

#[test]
fn a_fraction_next_to_follow_pavilion_behaves_as_follow() {
    let design = brilliant_at(1.72);
    let target = target_at(1.7681);
    let plain = plan_for(&design, &target, CrownShift::default(), &[]);
    let with_fraction = plan_for(
        &design,
        &target,
        CrownShift {
            fraction: 0.33,
            follow_pavilion: true,
            ..CrownShift::fixed()
        },
        &[],
    );
    let angles = |plan: &RetargetPlan| -> Vec<u64> {
        plan.rows
            .iter()
            .map(|row| row.new_angle.to_bits())
            .collect()
    };
    assert_eq!(angles(&plain), angles(&with_fraction));
}

#[test]
fn scale_by_ratio_wins_over_follow_pavilion() {
    let Some(design) = rbc_445() else {
        return;
    };
    let target = quartz();
    let ratio =
        critical_angle_deg(target.n_d()) / critical_angle_deg(design.effective_refractive_index());
    let crown = CrownShift {
        fraction: 0.4,
        scale_by_ratio: true,
        follow_pavilion: true,
    };
    // The arithmetic of the plan; the pinned RBC-445 is refused by the legacy entry point's gate.
    let proposal = whole_change_rows(&design, &target, crown, &[]);
    let crown_rows: Vec<&RetargetRow> = proposal
        .rows
        .iter()
        .filter(|row| row.block == Block::Crown)
        .collect();
    assert_ne!(crown_rows, Vec::<&RetargetRow>::new());
    for row in crown_rows {
        let expected = (row.old_angle * ratio).clamp(-89.5, 89.5);
        assert!(
            (row.new_angle - expected).abs() < 1e-9,
            "tier {}",
            row.tier_index
        );
    }
}

#[test]
fn a_design_without_a_pavilion_has_a_stretch_of_one() {
    let tiers = vec![ConstraintTier {
        angle_deg: 34.0,
        name: "Crown Main".to_string(),
        indices: vec![],
        constraint: MeetConstraint::ScaleReference(1.0),
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    }];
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
    assert_eq!(
        plan::pavilion_stretch(&design, 1.54, 1.77).to_bits(),
        1.0_f64.to_bits()
    );
    let plan = plan_for(&design, &quartz(), CrownShift::default(), &[]);
    assert_eq!(plan.stretch.to_bits(), 1.0_f64.to_bits());
    assert_eq!(
        plan.rows[0].new_angle.to_bits(),
        plan.rows[0].old_angle.to_bits()
    );
    assert!(
        !plan
            .notes
            .iter()
            .any(|note| note.contains("Crown tiers follow the pavilion")),
        "{:?}",
        plan.notes
    );
}

#[test]
fn a_same_material_retarget_has_a_stretch_of_one() {
    let design = brilliant_at(1.72);
    let plan = plan_for(&design, &target_at(1.72), CrownShift::default(), &[]);
    assert_eq!(plan.stretch.to_bits(), 1.0_f64.to_bits());
    for row in plan.rows.iter().filter(|row| row.block == Block::Crown) {
        assert_eq!(
            row.new_angle.to_bits(),
            row.old_angle.to_bits(),
            "{}",
            row.name
        );
    }
}

#[test]
fn the_follow_note_names_the_stretch() {
    let design = brilliant_at(1.72);
    let target = target_at(1.7681);
    let plan = plan_for(&design, &target, CrownShift::default(), &[]);
    let note = plan
        .notes
        .iter()
        .find(|note| note.contains("Crown tiers follow the pavilion"))
        .unwrap_or_else(|| panic!("no follow note in {:?}", plan.notes));
    assert!(note.contains(&format!("{:.3}", plan.stretch)), "{note}");
    assert!(note.contains("silhouette"), "{note}");

    // The older rules say nothing of the kind.
    for crown in [
        CrownShift::fixed(),
        crown_policies()[1],
        crown_policies()[3],
    ] {
        let other = plan_for(&design, &target, crown, &[]);
        assert!(
            !other
                .notes
                .iter()
                .any(|note| note.contains("Crown tiers follow the pavilion")),
            "{crown:?}: {:?}",
            other.notes
        );
    }
}

#[test]
fn the_stretch_grows_with_a_lower_index_target_and_shrinks_with_a_higher_one() {
    let design = brilliant_at(1.72);
    assert!(plan::pavilion_stretch(&design, 1.72, 1.55) > 1.0);
    assert!(plan::pavilion_stretch(&design, 1.72, 1.9) < 1.0);
}
