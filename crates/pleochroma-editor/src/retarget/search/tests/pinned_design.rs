//! The search on a fully pinned design: the owner's sapphire and emerald cases, the girdle
//! allowance, what stays fixed and the angle floors.

use super::*;
use pleochroma_cut_core::meet_preservation::PreservationPolicy;

#[test]
fn the_owners_sapphire_case_gives_valid_options_no_worse_than_the_start() {
    let design = brilliant_at(1.72);
    let plan = plan_for(&design, &target_at(1.7681), SAPPHIRE_CROWN, &[]);
    let settings = quick();
    let report = run(&design, &plan, &settings).expect("the search runs");
    let start_numbers = start_numbers(&design, &plan, &settings);

    // A change this small is valid by Shift alone (the same case `check.rs` pins), so the search
    // starts from the Shift result. Asserted unconditionally: a Shift that turned invalid must
    // fail here, not slip into a branch that checks nothing.
    assert_eq!(
        report.shift_validity.status,
        ValidityStatus::Valid,
        "{:?}",
        report.shift_validity.reasons
    );
    // A change this small keeps the design's look too, so the search has no reason to leave the
    // Shift result for a part of it.
    assert_eq!(report.start, StartPoint::Shift);
    assert!(!report.look_start);
    assert!(
        report.free_tiers > 0,
        "every pinned facet must be searchable"
    );
    assert_ne!(report.candidates, Vec::new(), "{:?}", report.shift_validity);
    for candidate in &report.candidates {
        assert_eq!(
            candidate.validity.status,
            ValidityStatus::Valid,
            "{:?}",
            candidate.validity
        );
        assert!(
            candidate.numbers.score <= start_numbers.score + 1e-3,
            "{} against the start {}",
            candidate.numbers.score,
            start_numbers.score
        );
    }
    let best = report.best().expect("a best option");
    assert!(best.numbers.score <= start_numbers.score + 1e-3);
    assert!(
        report
            .baseline
            .validate(&best.design, PreservationPolicy::RETARGET)
            .is_ok(),
        "the report carries the meet network the options were validated against"
    );
    assert!(
        listed_in_order(&report),
        "the options that keep the look first, each group best first"
    );
}

#[test]
fn the_owners_emerald_case_ends_valid_in_one_way_or_another() {
    let design = brilliant_at(1.72);
    let plan = plan_for(&design, &target_at(1.5791), EMERALD_CROWN, &[]);
    let report = run(&design, &plan, &quick()).expect("the search runs");
    assert_ne!(
        report.candidates,
        Vec::new(),
        "{:?} / {:?}",
        report.shift_validity,
        report.notes()
    );
    for candidate in &report.candidates {
        assert_eq!(candidate.validity.status, ValidityStatus::Valid);
        // No option leaves the girdle thinner than half at its corners, or a knife edge there:
        // the overall girdle figure cannot show it, so the options' figures are read directly.
        let (was, now) = (
            candidate.validity.figures.thinnest_was,
            candidate.validity.figures.thinnest_now,
        );
        if let (Some(was), Some(now)) = (was, now) {
            assert!(
                now > KNIFE_EDGE_PERCENT && now >= MIN_GIRDLE_FRACTION * was,
                "{:?}: thinnest point {was} % became {now} %",
                candidate.kind
            );
        }
    }
}

#[test]
fn the_owners_emerald_shift_with_the_girdle_allowance_never_loses_its_corners_silently() {
    // With the allowance on (the dialog's default) the Shift result is valid at rung 0: the
    // girdle outline hinge keeps the corners, so nothing is thickened.
    let design = brilliant_at(1.72);
    let plan = plan_for(&design, &target_at(1.5791), EMERALD_CROWN, &[]);
    let settings = SearchSettings {
        girdle: Some(GirdleAllowance::standard()),
        ..quick()
    };
    let report = run(&design, &plan, &settings).expect("the search runs");
    assert_eq!(
        report.shift_validity.status,
        ValidityStatus::Valid,
        "{:?}",
        report.shift_validity.reasons
    );
    let figures = report.shift_validity.figures;
    assert_eq!(
        figures.girdle_thickened_percent, None,
        "the Shift is valid at rung 0"
    );
    // The start, unless the Shift result changes the look and the search left it for a part
    // that keeps it.
    assert!(
        report.start == StartPoint::Shift || report.look_start,
        "{:?}",
        report.start
    );
    // The corners keep their thickness: the outline hinge holds them.
    if let (Some(was), Some(now)) = (figures.thinnest_was, figures.thinnest_now) {
        assert!(
            now > KNIFE_EDGE_PERCENT && now >= MIN_GIRDLE_FRACTION * was,
            "thinnest point {was} % became {now} %"
        );
    }
}

#[test]
fn the_owners_emerald_shift_keeps_its_corners_and_the_search_starts_from_it_when_it_is_valid() {
    // The Shift turns both break facets steeper about their girdle outline corners, which keep
    // their thickness, so the Shift is valid and the search starts from it.
    let design = brilliant_at(1.72);
    let plan = plan_for(&design, &target_at(1.5791), EMERALD_CROWN, &[]);
    let settings = SearchSettings {
        keep_look: false,
        ..quick()
    };
    let report = run(&design, &plan, &settings).expect("the search runs");
    assert_eq!(
        report.shift_validity.status,
        ValidityStatus::Valid,
        "{:?}",
        report.shift_validity.reasons
    );
    assert!(
        !report
            .shift_validity
            .reasons
            .iter()
            .any(|reason| matches!(reason, InvalidReason::GirdleThinAtCorners { .. })),
        "the outline hinge keeps the corners: {:?}",
        report.shift_validity.reasons
    );
    assert_eq!(report.start, StartPoint::Shift);
    assert!(!report.look_start);
    assert!(!report.look_fallback);
}

#[test]
fn the_same_inputs_give_the_same_candidates() {
    let design = brilliant_at(1.72);
    let plan = plan_for(&design, &target_at(1.7681), SAPPHIRE_CROWN, &[]);
    let first = run(&design, &plan, &quick()).expect("the search runs");
    let second = run(&design, &plan, &quick()).expect("the search runs");
    assert_eq!(first, second);
}

#[test]
fn table_culet_and_girdle_keep_their_angle_and_the_girdle_keeps_its_mast() {
    let design = brilliant_at(1.72);
    let plan = plan_for(&design, &target_at(1.7681), SAPPHIRE_CROWN, &[]);
    let report = run(&design, &plan, &quick()).expect("the search runs");
    assert_ne!(report.candidates, Vec::new());
    for candidate in &report.candidates {
        for name in ["Table", "Culet", "Girdle"] {
            let index = tier_named(&design, name);
            assert_eq!(
                candidate.design.tiers[index].angle_deg.to_bits(),
                design.tiers[index].angle_deg.to_bits(),
                "{name}"
            );
            assert!(
                candidate
                    .angles
                    .iter()
                    .all(|&(changed, _)| changed != index),
                "{name} must stay out of the proposal"
            );
        }
        let girdle = tier_named(&design, "Girdle");
        assert_eq!(candidate.design.tiers[girdle], design.tiers[girdle]);
    }
}

#[test]
fn every_option_keeps_the_table_and_culet_size() {
    let design = brilliant_at(1.72);
    let plan = plan_for(&design, &target_at(1.7681), SAPPHIRE_CROWN, &[]);
    let report = run(&design, &plan, &quick()).expect("the search runs");
    assert_ne!(report.candidates, Vec::new());
    let original = analyze(&design, true).expect("the brilliant solves");
    assert!(
        !original.flats.is_empty(),
        "the brilliant has a table and a culet"
    );
    for candidate in &report.candidates {
        let stone = analyze(&candidate.design, false).expect("an option solves");
        for flat in &original.flats {
            let now = stone
                .flats
                .iter()
                .find(|other| other.tier_index == flat.tier_index)
                .unwrap_or_else(|| panic!("tier {} lost its facet", flat.tier_index));
            let linear = (now.area / flat.area).sqrt();
            assert!(
                (linear - 1.0).abs() < 0.025,
                "tier {}: the facet is {linear} times its original size",
                flat.tier_index
            );
        }
    }
}

#[test]
fn a_pavilion_angle_never_drops_below_its_floor() {
    let design = brilliant_at(1.72);
    let plan = plan_for(&design, &target_at(1.9), SAPPHIRE_CROWN, &[]);
    let settings = SearchSettings {
        range_deg: 15.0,
        ..quick()
    };
    let report = run(&design, &plan, &settings).expect("the search runs");
    let (_, blocks) = retarget_scope(&design);
    let moves = plan.moving_angles();
    for candidate in &report.candidates {
        for (index, block) in blocks.iter().enumerate() {
            if *block != Block::Pavilion || design.is_tier_driven(index) {
                continue;
            }
            let live = design.tiers[index].angle_deg;
            // The start stone may already sit under the floor; a bound never forces it up.
            let start = moves
                .iter()
                .find(|(tier, _)| *tier == index)
                .map_or(live, |&(_, angle)| angle);
            let floor = pavilion_floor_deg(live, plan.n_from, plan.n_to).min(start.abs());
            assert!(
                candidate.design.tiers[index].angle_deg.abs() >= floor - 1e-9,
                "tier {index}: {} is under the floor {floor}",
                candidate.design.tiers[index].angle_deg
            );
        }
    }
}

#[test]
fn pavilion_floor_is_the_smaller_of_the_original_margin_and_two_degrees() {
    let n_from = 1.72;
    let n_to = 1.9;
    let crit_from = critical_angle_deg(n_from);
    let crit_to = critical_angle_deg(n_to);
    // A margin of 4 degrees is capped at 2.
    let floor = pavilion_floor_deg(crit_from + 4.0, n_from, n_to);
    assert!((floor - (crit_to + 2.0)).abs() < 1e-12, "{floor}");
    // A margin of 1 degree is kept as it is.
    let floor = pavilion_floor_deg(crit_from + 1.0, n_from, n_to);
    assert!((floor - (crit_to + 1.0)).abs() < 1e-12, "{floor}");
    // The sign of the angle does not matter (a pavilion angle is negative).
    let floor = pavilion_floor_deg(-(crit_from + 1.0), n_from, n_to);
    assert!((floor - (crit_to + 1.0)).abs() < 1e-12, "{floor}");
    // A pavilion that was already windowing has no margin to keep.
    let floor = pavilion_floor_deg(crit_from - 1.0, n_from, n_to);
    assert!((floor - (crit_to - 1.0)).abs() < 1e-12, "{floor}");
}

#[test]
fn a_floor_never_lifts_the_bounds_above_the_start_angle() {
    // Positive and negative angles, a floor under, at and over the start.
    assert_eq!(raise_floor((35.0, 47.0), 41.0, 38.0), (38.0, 47.0));
    assert_eq!(raise_floor((35.0, 47.0), 41.0, 44.0), (41.0, 47.0));
    assert_eq!(raise_floor((-47.0, -35.0), -41.0, 38.0), (-47.0, -38.0));
    assert_eq!(raise_floor((-47.0, -35.0), -41.0, 44.0), (-47.0, -41.0));
    // A floor under the low bound, or one that is not a number, changes nothing.
    assert_eq!(raise_floor((35.0, 47.0), 41.0, 30.0), (35.0, 47.0));
    assert_eq!(raise_floor((35.0, 47.0), 41.0, f64::NAN), (35.0, 47.0));
}
