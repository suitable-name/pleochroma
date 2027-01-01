//! Tests of the columns a census row carries about its Shift (the probe, the gate, the
//! pavilion) and of the radius and part switches.

use super::{blank, brilliant_census, collected};
use crate::{
    args::{CensusArgs, MaterialArg},
    commands::census::{
        measure::{set_misses, set_objection},
        rows::Row,
    },
    testing,
};
use pleochroma_cut_core::meet_preservation::{
    GateCheck, GateObjection, MeetMisses, PreservationPolicy,
};
use std::path::PathBuf;

/// The probe columns carry the misses in millionths of the stone, and stay empty without any.
#[test]
fn the_probe_columns_carry_the_misses_of_a_refused_shift() {
    let mut row = Row::new();
    set_misses(&mut row, None);
    assert_eq!(row.num("probe_miss_ppm"), None);
    assert_eq!(row.num("probe_meets_missed"), None);
    set_misses(
        &mut row,
        Some(MeetMisses {
            open: 2.5e-4,
            cut_away: 0.0,
            meets_missed: 3,
            meets: 40,
        }),
    );
    let miss = row.num("probe_miss_ppm").expect("a miss");
    assert!((miss - 250.0).abs() < 1e-6, "{miss}");
    assert_eq!(row.num("probe_cut_ppm"), Some(0.0));
    assert_eq!(row.num("probe_meets_missed"), Some(3.0));
}

/// The gate columns name the check and carry its distances in millionths of the stone; a
/// figure that does not apply to the check stays empty.
#[test]
fn the_gate_columns_name_the_check_a_refused_shift_fails() {
    let mut row = Row::new();
    set_objection(&mut row, None);
    assert_eq!(row.text("probe_gate"), "");
    set_objection(
        &mut row,
        Some(GateObjection {
            junction_excess: Some(4.0e-6),
            junction_cut: Some(-1.0e-6),
            junction_slack: Some(2.0e-5),
            junction_planes: Some(4),
            junction_extra_planes: Some(1),
            junction_basis_gap: Some(3.0e-5),
            junction_row: Some(1.0e-6),
            ..GateObjection::of(GateCheck::JunctionUnmatched, 3.0e-4)
        }),
    );
    assert_eq!(row.text("probe_gate"), "junction_unmatched");
    let near = |name: &str, wanted: f64| {
        let value = row.num(name).unwrap_or_else(|| panic!("{name} is empty"));
        assert!((value - wanted).abs() < 1e-6, "{name}: {value}");
    };
    near("probe_gate_excess_ppm", 4.0);
    near("probe_gate_cut_ppm", -1.0);
    near("probe_gate_slack_ppm", 20.0);
    near("probe_gate_gap_ppm", 30.0);
    near("probe_gate_row_ppm", 1.0);
    near("probe_min_edge_ppm", 300.0);
    assert_eq!(row.num("probe_gate_planes"), Some(4.0));
    assert_eq!(row.num("probe_gate_extra_planes"), Some(1.0));
    assert_eq!(row.num("probe_facet_corners"), None);

    let mut gone = Row::new();
    set_objection(
        &mut gone,
        Some(GateObjection {
            facet_corners: Some(2),
            ..GateObjection::of(GateCheck::FacetGone, f64::INFINITY)
        }),
    );
    assert_eq!(gone.text("probe_gate"), "facet_gone");
    assert_eq!(gone.num("probe_facet_corners"), Some(2.0));
    assert_eq!(gone.num("probe_gate_excess_ppm"), None);
    assert_eq!(gone.num("probe_gate_planes"), None);
    assert_eq!(gone.num("probe_gate_gap_ppm"), None);
    assert_eq!(gone.num("probe_min_edge_ppm"), None, "no edge, no figure");
}

/// The radius switch is an experiment of the census: the capture identifies meets at the
/// radius it is given, at the product's 300 millionths without it, and the switch ends with the
/// census that asked for it.
#[test]
fn the_radius_switch_captures_at_the_radius_it_is_given() {
    let radius = |args: &CensusArgs| {
        let (rows, _) = collected(args);
        rows.first()
            .and_then(|row| row.num("identify_ppm"))
            .expect("a captured row says its radius")
    };
    let plain = brilliant_census("census-radius-plain.psdd");
    assert!((radius(&plain) - 300.0).abs() < 1e-6);
    let wide = CensusArgs {
        identify_ppm: Some(1000.0),
        ..brilliant_census("census-radius-wide.psdd")
    };
    assert!((radius(&wide) - 1000.0).abs() < 1e-6);
    assert!((radius(&plain) - 300.0).abs() < 1e-6);
}

/// The Shift moves the pavilion only as far as safety asks: for the 1.72 brilliant to 1.7681 (a
/// smaller critical angle) that is no angle at all, and the row says a part of 0. The part
/// switch is an experiment of the census: it moves the pavilion by the part it is given of the
/// whole change of the critical angle (1 is all of it), so the plan's pavilion lies that part of
/// the way from the design's angle to the whole change's, and the row says which part it ran.
#[test]
fn the_part_switch_moves_the_pavilion_by_that_part_of_the_whole_change() {
    let figures = |args: &CensusArgs| {
        let (rows, _) = collected(args);
        let row = rows.first().expect("a row");
        let number = |name: &str| {
            row.num(name)
                .unwrap_or_else(|| panic!("the row has no {name}"))
        };
        (
            number("shift_part"),
            number("pavilion_deg"),
            number("pavilion_plan_deg"),
        )
    };
    let (own_part, design_deg, own_deg) = figures(&brilliant_census("census-part-own.psdd"));
    assert!(own_part.abs() < 1e-9, "{own_part}");
    assert!(
        (own_deg - design_deg).abs() < 1e-9,
        "the Shift's own plan moves nothing here ({design_deg} to {own_deg})"
    );
    let whole = CensusArgs {
        shift_part: Some(1.0),
        ..brilliant_census("census-part-whole.psdd")
    };
    let (whole_part, _, whole_deg) = figures(&whole);
    assert!((whole_part - 1.0).abs() < 1e-9, "{whole_part}");
    assert!(
        (whole_deg - design_deg).abs() > 0.5,
        "the case this test stands on: the whole change moves the pavilion ({design_deg} to {whole_deg})"
    );
    let half = CensusArgs {
        shift_part: Some(0.5),
        ..brilliant_census("census-part-half.psdd")
    };
    let (half_part, same_design_deg, half_deg) = figures(&half);
    assert!((half_part - 0.5).abs() < 1e-9, "{half_part}");
    assert!((same_design_deg - design_deg).abs() < 1e-9);
    // Each figure is rounded to six decimals when it is stored.
    assert!(
        (half_deg - f64::midpoint(design_deg, whole_deg)).abs() < 2e-6,
        "half of the change: {design_deg} to {half_deg}, the whole to {whole_deg}"
    );
}

/// Every row of a target says where the design and the plan have the pavilion; only a Valid row
/// says where its result has it, because without one there is no stone to read.
#[test]
fn only_a_valid_row_says_where_its_result_has_the_pavilion() {
    // The whole change of the critical angle, so that a target far away is refused.
    let wanted = CensusArgs {
        targets: vec![MaterialArg::Ri(1.7681), MaterialArg::Ri(2.2)],
        shift_part: Some(1.0),
        ..brilliant_census("census-pavilion-after.psdd")
    };
    let (rows, _) = collected(&wanted);
    let mut valid = 0;
    for row in &rows {
        assert!(
            row.num("pavilion_deg").is_some(),
            "the design has a pavilion"
        );
        assert!(row.num("pavilion_plan_deg").is_some());
        if row.text("status") == "valid" {
            valid += 1;
            assert!(row.num("pavilion_after_deg").is_some_and(|deg| deg > 0.0));
        } else {
            assert_eq!(
                row.num("pavilion_after_deg"),
                None,
                "{}",
                row.text("status")
            );
        }
    }
    assert!(valid > 0, "the known-good sapphire case is valid");
}

/// A shift row has the probe columns exactly when it was refused and its projection reached
/// a state: a valid row has none, and a miss never counts more meets than the design has.
#[test]
fn only_a_refused_shift_has_probe_columns() {
    // The whole change of the critical angle, so that a target far away is refused.
    let wanted = CensusArgs {
        targets: vec![
            MaterialArg::Ri(1.7681),
            MaterialArg::Ri(2.2),
            MaterialArg::Ri(1.35),
        ],
        shift_part: Some(1.0),
        ..brilliant_census("census-probe.psdd")
    };
    let (rows, _) = collected(&wanted);
    assert_ne!(rows.len(), 0);
    for row in &rows {
        let missed = row.num("probe_meets_missed");
        if row.text("status") == "valid" {
            assert_eq!(
                row.num("probe_miss_ppm"),
                None,
                "a valid row was not refused"
            );
            assert_eq!(missed, None);
            assert_eq!(row.text("probe_gate"), "", "a valid row passed the gate");
        } else if let Some(missed) = missed {
            let meets = row.num("junctions").expect("a refused row was captured");
            assert!(missed <= meets, "{missed} of {meets} meets");
            let miss = row
                .num("probe_miss_ppm")
                .expect("the miss comes with the count");
            let cut = row
                .num("probe_cut_ppm")
                .expect("the cut comes with the count");
            assert!(miss >= 0.0 && cut >= 0.0, "{miss} {cut}");
            // The same state was put to the gate's checks.
            assert_ne!(row.text("probe_gate"), "", "{miss}");
        }
        // Every captured design has its shortest edge, refused or not.
        if row.text("capture") == "ok" {
            let edge = row
                .num("min_edge_ppm")
                .expect("a captured design has edges");
            assert!(edge > 0.0, "{edge}");
        }
    }
}

/// A row without a Valid result has no look: there is nothing a cutter could apply.
#[test]
fn a_row_without_a_valid_result_has_no_look() {
    let wanted = CensusArgs {
        targets: vec![MaterialArg::Ri(1.7681), MaterialArg::Ri(2.2)],
        shift_part: Some(1.0),
        ..brilliant_census("census-no-look.psdd")
    };
    let (rows, _) = collected(&wanted);
    for row in rows.iter().filter(|row| row.text("status") != "valid") {
        assert_eq!(row.text("look_status"), "", "{}", row.text("status"));
        assert_eq!(row.num("look_share_ratio"), None);
    }
}

/// The diamond-to-sapphire brilliant with the pavilion moved by the whole change of the
/// critical angle (the census's switch; the Shift's own plan leaves this pavilion where it is,
/// 4 degrees over the floor): a ten-degree pavilion shift that deepens the stone past the
/// Retarget constant, which only the turn's travel can admit.
#[test]
fn the_diamond_to_sapphire_brilliant_is_measured_under_the_census_policy() {
    let path = testing::write_design("census-sapphire.psdd", &testing::template());
    let wanted = CensusArgs {
        files: vec![PathBuf::from(path)],
        targets: vec![MaterialArg::Named("Sapphire".to_string())],
        shift_part: Some(1.0),
        ..blank()
    };
    let (rows, _) = collected(&wanted);
    assert_eq!(rows.len(), 1);
    let row = &rows[0];
    assert_eq!(row.text("mode"), "shift");
    assert!(!row.text("census_status").is_empty(), "the row is measured");
    if row.text("status") == "valid" {
        assert_eq!(row.text("census_status"), "valid");
        let deepening = row.num("d_pavilion").map_or(0.0, f64::abs);
        assert!(
            deepening > PreservationPolicy::RETARGET.max_depth_change,
            "the pavilion moves by more than the constant: {deepening}"
        );
        assert!(
            row.num("travel_width").unwrap_or(0.0) > 0.0,
            "and the turn's travel is what admits it"
        );
    }
}
