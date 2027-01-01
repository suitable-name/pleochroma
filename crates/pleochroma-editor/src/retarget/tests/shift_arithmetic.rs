//! The Shift arithmetic: which tier moves by how much under each crown rule, and hand-computed
//! literals for one material pair per rule.

use super::*;

#[test]
fn the_whole_change_moves_every_true_pavilion_tier_by_the_change_of_the_critical_angle() {
    let Some(design) = rbc_445() else {
        return;
    };
    let pavilion_indices = true_pavilion_indices(&design);
    assert_eq!(
        pavilion_indices,
        vec![0, 1, 4, 5, 6],
        "RBC-445's own -90 degree tiers (indices 2, 3) must classify as Girdle, not Pavilion"
    );

    let target = quartz();
    let n_from = design.effective_refractive_index();
    assert!((n_from - diamond_n_d()).abs() < 1e-9);
    let n_to = target.n_d();

    let proposal = whole_change_rows(&design, &target, CrownShift::default(), &[]);

    for &index in &pavilion_indices {
        let row = proposal
            .rows
            .iter()
            .find(|r| r.tier_index == index)
            .unwrap_or_else(|| panic!("tier {index} must be in the proposal"));
        assert_eq!(row.block, Block::Pavilion);
        let old_angle = design.tiers[index].angle_deg;
        let expected = retarget_angle_deg(old_angle, n_from, n_to).clamp(-89.5, 89.5);
        assert!(
            (row.new_angle - expected).abs() < 1e-9,
            "tier {index}: old={old_angle} new={} expected={expected}",
            row.new_angle
        );
        // The margin-preserving formula must actually hold for every
        // tier that was not clamped.
        if expected.abs() < 89.5 - 1e-9 {
            let margin_before = tier_margin_deg(old_angle, n_from);
            let margin_after = tier_margin_deg(row.new_angle, n_to);
            assert!(
                (margin_after - margin_before).abs() < 1e-9,
                "tier {index}: margin drifted, before={margin_before} after={margin_after}"
            );
        }
    }

    // Girdle tiers (the two -90 degree ones) are never listed at all.
    assert!(
        !proposal
            .rows
            .iter()
            .any(|r| r.tier_index == 2 || r.tier_index == 3)
    );

    // The pavilion rows above do not depend on the crown policy; under the fixed policy
    // every crown tier's angle is unchanged.
    let fixed = whole_change_rows(&design, &target, CrownShift::fixed(), &[]);
    for row in fixed.rows.iter().filter(|r| r.block == Block::Crown) {
        assert!(
            (row.new_angle - row.old_angle).abs() < 1e-12,
            "tier {}: crown must stay put with CrownShift::fixed()",
            row.tier_index
        );
    }
}

#[test]
fn the_whole_change_moves_the_crown_by_its_fraction_of_the_change() {
    let Some(design) = rbc_445() else {
        return;
    };
    let target = quartz();
    let n_from = design.effective_refractive_index();
    let n_to = target.n_d();
    let delta = critical_angle_deg(n_to) - critical_angle_deg(n_from);

    let crown = CrownShift {
        fraction: 0.5,
        ..CrownShift::fixed()
    };
    let proposal = whole_change_rows(&design, &target, crown, &[]);

    for row in proposal.rows.iter().filter(|r| r.block == Block::Crown) {
        let expected = 0.5f64.mul_add(delta, row.old_angle).clamp(-89.5, 89.5);
        assert!(
            (row.new_angle - expected).abs() < 1e-9,
            "tier {}",
            row.tier_index
        );
    }
}

#[test]
fn the_whole_change_scales_the_crown_by_the_critical_angle_ratio() {
    let Some(design) = rbc_445() else {
        return;
    };
    let target = quartz();
    let n_from = design.effective_refractive_index();
    let n_to = target.n_d();
    let ratio = critical_angle_deg(n_to) / critical_angle_deg(n_from);

    let crown = CrownShift {
        scale_by_ratio: true,
        ..CrownShift::fixed()
    };
    let proposal = whole_change_rows(&design, &target, crown, &[]);

    for row in proposal.rows.iter().filter(|r| r.block == Block::Crown) {
        let expected = (row.old_angle * ratio).clamp(-89.5, 89.5);
        assert!(
            (row.new_angle - expected).abs() < 1e-9,
            "tier {}",
            row.tier_index
        );
    }
}

// Hand-computed outside the crate with Python `math`: the critical angle is
// `degrees(asin(1 / n))`, so 1.72 gives 35.5487440028721 degrees, 1.544 gives
// 40.36603855715447 degrees, and the change is 4.81729455428237 degrees. The standard round
// brilliant's pavilion main is at 41.0 degrees and its crown main at 34.5 degrees. The literals
// below are rounded to 1e-12 degrees; the tests compare to 1e-9.

#[test]
fn the_main_pavilion_facet_moves_from_41_to_45_82_for_the_whole_change() {
    let design = brilliant_at(1.72);
    let plan = plan_for(&design, &target_at(1.544), CrownShift::fixed(), &[]);
    let main = plan
        .rows
        .iter()
        .find(|row| row.name == "Pavilion Main")
        .expect("the pavilion main is listed");
    assert_eq!(main.old_angle.abs().to_bits(), 41.0_f64.to_bits());
    // critical_angle_deg(1.544) + (41.0 - critical_angle_deg(1.72))
    let expected = 45.817_294_554_282_f64;
    assert!(
        (main.new_angle.abs() - expected).abs() < 1e-9,
        "{}",
        main.new_angle
    );
}

#[test]
fn the_shift_moves_the_main_until_it_is_two_degrees_over_quartz() {
    let design = brilliant_at(1.72);
    let target = target_at(1.544);
    let part = plan::shift_part(&design, 1.72, 1.544, CrownShift::fixed());
    // ((critical_angle_deg(1.544) + 2.0 - 41.0) + 1e-9) / 4.81729455428237
    let expected_part = 0.283_569_655_698_f64;
    assert!(
        (part - expected_part).abs() < 1e-9,
        "part {part} against {expected_part}"
    );
    let plan = shift_for(&design, &target, CrownShift::fixed(), &[]);
    let main = plan
        .rows
        .iter()
        .find(|row| row.name == "Pavilion Main")
        .expect("the pavilion main is listed");
    // critical_angle_deg(1.544) + 2.0
    let two_over_critical = 42.366_038_558_154_f64;
    assert!(
        (main.new_angle.abs() - two_over_critical).abs() < 1e-9,
        "{}",
        main.new_angle
    );
}

#[test]
fn a_half_fraction_moves_the_crown_main_by_half_the_change() {
    let design = brilliant_at(1.72);
    let crown = CrownShift {
        fraction: 0.5,
        ..CrownShift::fixed()
    };
    let plan = plan_for(&design, &target_at(1.544), crown, &[]);
    let main = plan
        .rows
        .iter()
        .find(|row| row.name == "Crown Main")
        .expect("the crown main is listed");
    // 34.5 + 0.5 * 4.81729455428237
    let expected = 36.908_647_277_141_f64;
    assert!(
        (main.new_angle - expected).abs() < 1e-9,
        "{}",
        main.new_angle
    );
}

#[test]
fn the_ratio_rule_scales_the_crown_main_by_the_critical_angle_ratio() {
    let design = brilliant_at(1.72);
    let crown = CrownShift {
        scale_by_ratio: true,
        ..CrownShift::fixed()
    };
    let plan = plan_for(&design, &target_at(1.544), crown, &[]);
    let main = plan
        .rows
        .iter()
        .find(|row| row.name == "Crown Main")
        .expect("the crown main is listed");
    // 34.5 * 40.36603855715447 / 35.5487440028721
    let expected = 39.175_176_768_814_f64;
    assert!(
        (main.new_angle - expected).abs() < 1e-9,
        "{}",
        main.new_angle
    );
}

#[test]
fn the_crown_follows_the_pavilion_stretch_by_its_tangent() {
    let design = brilliant_at(1.72);
    let plan = plan_for(&design, &target_at(1.544), CrownShift::default(), &[]);
    // tan(45.81729455428237 degrees) / tan(41.0 degrees)
    let stretch = 1.183_664_432_493_f64;
    assert!(
        (plan.stretch - stretch).abs() < 1e-9,
        "stretch {} against {stretch}",
        plan.stretch
    );
    let main = plan
        .rows
        .iter()
        .find(|row| row.name == "Crown Main")
        .expect("the crown main is listed");
    // degrees(atan(stretch * tan(34.5 degrees)))
    let expected = 39.128_699_954_802_f64;
    assert!(
        (main.new_angle - expected).abs() < 1e-9,
        "{}",
        main.new_angle
    );
}
