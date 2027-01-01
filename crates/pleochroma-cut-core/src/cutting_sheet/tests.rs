//! Tests for [`super::sheet`]'s `CuttingSheet`/`CutSheetRow` rendering,
//! [`super::build`]'s `Design` methods, and [`super::diff`]'s concave diff and position set.

use super::{
    ConcaveRowInfo, ConcaveTierDelta, CutSheetRow, CuttingSheet,
    build::{DepthPlacement, meet_instruction},
    diff_concave_tiers, format_sheet_index, format_sheet_indices, same_position_set,
};
use crate::{
    design::{
        ConcaveTool, ConstraintTier, CutMeet, CutMeetAnchor, Design, MeetPlace, ScheduleMeta,
        SolveMismatch, TierRef, ToolMotion, compute_tier_labels, cutting_order::meet_inputs,
    },
    material::MaterialSelection,
    preform::PreformSpec,
    templates::TEMPLATES,
};
use pleochroma::geometry::meet_solver::{MeetConstraint, MeetNameResolver, SolvedTier};

use crate::design::tests::fixtures::{custom_garnet, round_brilliant_design};

/// A design on a CUSTOM catalogue material prints that material's own `n_D` in the
/// "Refractive index" header line via `try_cutting_sheet_with`. The built-ins-only
/// `try_cutting_sheet` keeps the schedule's RI for the same design.
#[test]
fn cutting_sheet_with_resolves_a_custom_materials_own_refractive_index() {
    let mut design = round_brilliant_design();
    design.material = MaterialSelection {
        name: Some("My Garnet".to_string()),
        ..MaterialSelection::none()
    };
    let custom = [custom_garnet(1.9)];
    let solved = design
        .solve()
        .expect("every tier is pinned via ScaleReference");

    let with_catalogue = design
        .try_cutting_sheet_with(&solved, &custom)
        .expect("the solve has one entry per tier");
    assert!(
        with_catalogue
            .header
            .iter()
            .any(|l| l == "Refractive index: 1.900"),
        "{:?}",
        with_catalogue.header
    );

    let built_ins_only = design
        .try_cutting_sheet(&solved)
        .expect("the solve has one entry per tier");
    assert!(
        built_ins_only
            .header
            .iter()
            .any(|l| l == &format!("Refractive index: {:.3}", design.meta.refractive_index))
    );
}

/// `try_cutting_sheet` must produce one row per tier, in cutting order (the pavilion section
/// first, the table last -- the fixture is stored top-down), with the solved mast carried
/// through, the tier's code in cutting order and a non-empty meet instruction for every row
/// (this template's tiers are all `ScaleReference`).
#[test]
fn cutting_sheet_has_one_row_per_tier_in_cutting_order() {
    let design = round_brilliant_design();
    let solved = design
        .solve()
        .expect("every tier is pinned via ScaleReference");
    let sheet = design
        .try_cutting_sheet(&solved)
        .expect("the solve has one entry per tier");
    assert_eq!(sheet.rows.len(), 8);
    let order = design.cutting_order();
    assert_eq!(
        order,
        [
            TierRef::Flat(4),
            TierRef::Flat(5),
            TierRef::Flat(6),
            TierRef::Flat(7),
            TierRef::Flat(1),
            TierRef::Flat(2),
            TierRef::Flat(3),
            TierRef::Flat(0),
        ]
    );
    for (position, (row, tier_ref)) in sheet.rows.iter().zip(&order).enumerate() {
        let TierRef::Flat(i) = *tier_ref else {
            panic!("a planar design has only flat tiers");
        };
        assert_eq!(row.sequence, position + 1);
        assert_eq!(row.name, design.tiers[i].name);
        assert_eq!(row.mast, solved[i].mast.abs());
        assert_ne!(row.meet_instruction, "");
        assert_eq!(row.meets_tiers, Vec::<usize>::new()); // all ScaleReference here
    }
    let codes: Vec<&str> = sheet.rows.iter().map(|row| row.code.as_str()).collect();
    assert_eq!(
        codes,
        ["G1", "P1", "P2", "Culet", "C1", "C2", "C3", "T"],
        "numbered per letter in cutting order, the table is T"
    );
    assert!(sheet.header.iter().any(|l| l.starts_with("Index gear: 96")));
}

/// A tier with a recorded `Design::cheater_offset_deg` must carry it
/// through to its own `CutSheetRow` and appear in `CuttingSheet::to_text`;
/// every other row's `cheater_offset_deg` must stay `None` and print
/// nothing extra.
#[test]
fn cutting_sheet_carries_the_cheater_offset_into_its_own_row_and_text() {
    let mut design = round_brilliant_design();
    // Tier 1 is the star, cut fifth (after the four pavilion-section tiers).
    design.cheater_offsets_deg.insert(1, -0.75);
    let solved = design
        .solve()
        .expect("every tier is pinned via ScaleReference");
    let sheet = design
        .try_cutting_sheet(&solved)
        .expect("the solve has one entry per tier");
    assert_eq!(sheet.rows[0].cheater_offset_deg, None);
    assert_eq!(sheet.rows[4].name, "Star");
    assert_eq!(sheet.rows[4].cheater_offset_deg, Some(-0.75));

    let text = sheet.to_text();
    let lines: Vec<&str> = text.lines().collect();
    let star_line = lines
        .iter()
        .find(|l| l.trim_start().starts_with("5."))
        .expect("row 5 must be printed");
    assert!(star_line.contains("cheater: -0.75 deg"), "{star_line}");
    let first_line = lines
        .iter()
        .find(|l| l.trim_start().starts_with("1."))
        .expect("row 1 must be printed");
    assert!(!first_line.contains("cheater"), "{first_line}");
}

/// Every row's `angle_deg` is the unsigned magnitude of its tier's own (signed) angle, and
/// the fixture does hold a pavilion tier stored with a negative sign.
#[test]
fn a_rows_angle_is_the_unsigned_angle_of_its_tier() {
    let design = round_brilliant_design();
    assert!(design.tiers.iter().any(|tier| tier.angle_deg < 0.0));
    let solved = design
        .solve()
        .expect("every tier is pinned via ScaleReference");
    let sheet = design
        .try_cutting_sheet(&solved)
        .expect("the solve has one entry per tier");
    for (row, tier_ref) in sheet.rows.iter().zip(design.cutting_order()) {
        let TierRef::Flat(i) = tier_ref else {
            panic!("a planar design has only flat tiers");
        };
        assert_eq!(row.angle_deg, design.tiers[i].angle_deg.abs());
        assert!(row.angle_deg >= 0.0);
    }
}

/// `depth_mm` is `None` for every row until `girdle_diameter_mm` is set,
/// and `Some` (mast times `mm_per_unit`) once it is.
#[test]
fn depth_mm_is_populated_only_once_a_girdle_diameter_anchors_a_real_scale() {
    let mut design = round_brilliant_design();
    let solved = design
        .solve()
        .expect("every tier is pinned via ScaleReference");
    let unanchored = design
        .try_cutting_sheet(&solved)
        .expect("the solve has one entry per tier");
    assert!(unanchored.rows.iter().all(|r| r.depth_mm.is_none()));

    design.girdle_diameter_mm = Some(6.5);
    let anchored = design
        .try_cutting_sheet(&solved)
        .expect("the solve has one entry per tier");
    let scale = design
        .yield_report(&solved)
        .mm_per_unit
        .expect("a closed design with a girdle width set must measure a scale");
    // The rows follow the cutting order, the masts the stored one: each row carries its own
    // tier's mast (see `cutting_sheet_has_one_row_per_tier_in_cutting_order`).
    for row in &anchored.rows {
        let expected = row.mast * scale;
        assert!((row.depth_mm.expect("mm scale resolved") - expected).abs() < 1e-9);
    }
}

/// The header names the girdle width only when it is set.
#[test]
fn the_sheet_names_the_girdle_width_only_when_it_is_set() {
    let mut design = round_brilliant_design();
    let solved = design
        .solve()
        .expect("every tier is pinned via ScaleReference");
    let girdle_lines = |design: &Design| -> Vec<String> {
        design
            .try_cutting_sheet(&solved)
            .expect("the solve has one entry per tier")
            .header
            .into_iter()
            .filter(|line| line.starts_with("Girdle"))
            .collect()
    };
    design.girdle_diameter_mm = Some(8.0);
    assert_eq!(girdle_lines(&design), ["Girdle width: 8.000 mm"]);
    design.girdle_diameter_mm = None;
    assert_eq!(girdle_lines(&design), Vec::<String>::new());
}

/// The header must carry a "Carat weight" line once a girdle width
/// anchors a real scale, and must not otherwise.
#[test]
fn header_carries_a_carat_weight_line_only_once_anchored() {
    let mut design = round_brilliant_design();
    let solved = design
        .solve()
        .expect("every tier is pinned via ScaleReference");
    let unanchored = design
        .try_cutting_sheet(&solved)
        .expect("the solve has one entry per tier");
    assert!(
        !unanchored
            .header
            .iter()
            .any(|l| l.starts_with("Carat weight"))
    );

    design.girdle_diameter_mm = Some(6.5);
    design.material = MaterialSelection {
        name: Some("Diamond".to_string()),
        ..MaterialSelection::none()
    };
    let anchored = design
        .try_cutting_sheet(&solved)
        .expect("the solve has one entry per tier");
    assert!(
        anchored
            .header
            .iter()
            .any(|l| l.starts_with("Carat weight (estimate):")),
        "{:?}",
        anchored.header
    );
}

/// `facet_meets` must resolve a `MeetNamed` reference through the real
/// solver-grade resolver (here: an exact name match), return empty for
/// `MeetExisting`/`ScaleReference`, and error on an out-of-range index.
#[test]
fn facet_meets_resolves_named_references() {
    let tiers = vec![
        ConstraintTier {
            angle_deg: 34.5,
            name: "Crown Main".to_string(),
            indices: vec![0.0],
            constraint: MeetConstraint::ScaleReference(0.5),
            imported_meet: None,
            original_notes: None,
            detached: Vec::new(),
        },
        ConstraintTier {
            angle_deg: 41.0,
            name: "Star".to_string(),
            indices: vec![0.0],
            constraint: MeetConstraint::MeetNamed(vec!["Crown Main".to_string()]),
            imported_meet: None,
            original_notes: None,
            detached: Vec::new(),
        },
    ];
    let design = Design::new(
        PreformSpec::block(1.0, 1.0, 1.0),
        ScheduleMeta::standard_round_brilliant(),
        tiers,
    );
    assert_eq!(design.facet_meets(1).unwrap(), vec![0]);
    assert_eq!(design.facet_meets(0).unwrap(), Vec::<usize>::new());
    assert!(design.facet_meets(2).is_err());
}

/// `to_text` must render a header block followed by one line per row, in cutting order,
/// each with the tier's code, its dash-separated indices and its instruction.
#[test]
fn to_text_renders_header_and_rows() {
    let design = round_brilliant_design();
    let solved = design
        .solve()
        .expect("every tier is pinned via ScaleReference");
    let text = design
        .try_cutting_sheet(&solved)
        .expect("the solve has one entry per tier")
        .to_text();
    assert!(text.contains("Material: (unset)"));
    assert!(text.contains("mast"));
    // 3 header lines + 1 blank separator + 8 rows.
    assert_eq!(text.lines().count(), 3 + 1 + 8);

    let lines: Vec<&str> = text.lines().collect();
    // The girdle is the first tier cut: label G1, its own name in front of the instruction,
    // and as the first tier placed by an explicit depth it sets the stone size.
    let girdle = lines[4];
    assert!(girdle.starts_with("  1. G1 "), "{girdle}");
    assert!(
        girdle.contains("indices [00-06-12-18-24-30-36-42-48-54-60-66-72-78-84-90]"),
        "{girdle}"
    );
    assert!(
        girdle.ends_with("meet: Girdle: Set stone size."),
        "{girdle}"
    );
    // The culet is named like its code, so its instruction carries no name. The template's
    // masts are round figures, so it passes through no point the pavilion left (see
    // `depth_placed_rows_follow_the_stone_cut_so_far`).
    let culet = lines[7];
    assert!(culet.starts_with("  4. Culet "), "{culet}");
    assert!(culet.contains("indices [-]"), "{culet}");
    assert!(culet.ends_with("meet: Set to mast depth 0.8800"), "{culet}");
    // The table is cut last, its code is T, and it misses the crown's points too.
    let table = lines[11];
    assert!(table.starts_with("  8. T "), "{table}");
    assert!(
        table.ends_with("meet: Table: Set to mast depth 0.3200"),
        "{table}"
    );
}

/// An explicit-depth design gets an instruction on every row, worked out from the stone as it is
/// when each tier is cut ([`Design::cut_meets`]). The girdle, cut first here, sets the stone size.
/// The pavilion mains, cut while the girdle's vertical facets form no point yet, print their depth
/// ("Cut to depth .. mm." once a girdle width gives millimetres, else their mast). Later tiers
/// pass through none of the points left by earlier ones, so they print their depth alone. The
/// lower girdles cut away the mains' corners, so the mains never "Set girdle line."; the stars do
/// not reach the girdle, so no row says "Set girdle width."; and the culet keeps the mains from
/// ending in one point, so none says "Cut to centerpoint.".
#[test]
fn depth_placed_rows_follow_the_stone_cut_so_far() {
    let mut design = round_brilliant_design();
    let solved = design
        .solve()
        .expect("every tier is pinned via ScaleReference");
    let meets = design.cut_meets(&solved).expect("the stone closes");
    // Stored order: table, star, crown main, upper girdle, girdle, pavilion main, lower
    // girdle, culet.
    assert_eq!(meets.tiers[4], CutMeet::Anchor(CutMeetAnchor::SetStoneSize));
    assert_eq!(
        meets.tiers[5],
        CutMeet::Anchor(CutMeetAnchor::NothingToMeet)
    );
    let floating: Vec<usize> = meets
        .floating(&design)
        .into_iter()
        .map(|(tier, _)| tier)
        .collect();
    assert_eq!(floating, [6, 7, 1, 2, 3, 0], "in cutting order");

    let unanchored = design
        .try_cutting_sheet(&solved)
        .expect("the solve has one entry per tier");
    assert_eq!(unanchored.rows[1].code, "P1");
    assert_eq!(
        unanchored.rows[1].meet_instruction,
        "Set to mast depth 0.6700"
    );
    assert_eq!(unanchored.rows[2].code, "P2");
    assert_eq!(
        unanchored.rows[2].meet_instruction,
        "Set to mast depth 0.6800"
    );

    design.girdle_diameter_mm = Some(6.5);
    let sheet = design
        .try_cutting_sheet(&solved)
        .expect("the solve has one entry per tier");
    let codes: Vec<&str> = sheet.rows.iter().map(|row| row.code.as_str()).collect();
    assert_eq!(codes, ["G1", "P1", "P2", "Culet", "C1", "C2", "C3", "T"]);
    for row in &sheet.rows {
        assert!(row.concave.is_none(), "a planar design");
        let mm = row.depth_mm.expect("a girdle width gives millimeters");
        let expected = match row.code.as_str() {
            "G1" => "Set stone size.".to_string(),
            _ => format!("Cut to depth {mm:.2} mm."),
        };
        assert_eq!(row.meet_instruction, expected, "{}", row.code);
    }
    // Computed meets are text only: `meets_tiers` stays the named meets, empty here.
    assert!(sheet.rows.iter().all(|row| row.meets_tiers.is_empty()));
}

/// The printed index lists are dash-separated, whole indices zero-padded to two digits,
/// fractional positions keep two decimals with the whole part padded, and an empty list is
/// a dash.
#[test]
fn sheet_indices_are_dashed_and_zero_padded() {
    assert_eq!(format_sheet_indices(&[]), "-");
    assert_eq!(format_sheet_indices(&[96.0, 8.0, 16.0]), "96-08-16");
    assert_eq!(format_sheet_indices(&[12.0, 24.0]), "12-24");
    assert_eq!(format_sheet_indices(&[0.0, 4.0]), "00-04");
    assert_eq!(format_sheet_indices(&[3.5]), "03.50");
    assert_eq!(format_sheet_indices(&[11.5, 2.0]), "11.50-02");
    assert_eq!(
        format_sheet_index(120.0),
        "120",
        "three digits stay as they are"
    );
    assert_eq!(
        format_sheet_index(-0.0),
        "00",
        "a negative zero is a plain zero"
    );
    assert_eq!(
        format_sheet_index(95.999_999_999_9),
        "96",
        "a position within rounding of a whole tooth is that tooth"
    );
}

/// On a gear the template writes index 0 as the tooth count (`96-24-48-72`); every other
/// position keeps its two-digit form, a gear of zero teeth keeps `00`, and the text line of a
/// row prints the same list.
#[test]
fn sheet_indices_on_a_gear_print_index_zero_as_the_tooth_count() {
    use super::{format_sheet_index_on_gear, format_sheet_indices_on_gear};
    assert_eq!(
        format_sheet_indices_on_gear(&[0.0, 24.0, 48.0, 72.0], 96),
        "96-24-48-72"
    );
    assert_eq!(format_sheet_indices_on_gear(&[0.0, 8.0], 80), "80-08");
    assert_eq!(format_sheet_indices_on_gear(&[], 96), "-");
    assert_eq!(format_sheet_index_on_gear(-0.0, 96), "96");
    assert_eq!(format_sheet_index_on_gear(3.5, 96), "03.50");
    assert_eq!(format_sheet_index_on_gear(0.0, 0), "00");
    let row = CutSheetRow {
        indices: vec![0.0, 24.0, 48.0, 72.0],
        ..flat_row(1)
    };
    let mut on_gear = String::new();
    row.write_text_on_gear(&mut on_gear, 96);
    assert!(on_gear.contains("indices [96-24-48-72]"), "{on_gear}");
    let mut plain = String::new();
    row.write_text(&mut plain);
    assert!(plain.contains("indices [00-24-48-72]"), "{plain}");
}

/// A name that is the tier's own descriptive name moves in front of the instruction; an
/// empty name, an old-style one and one equal to the code do not.
#[test]
fn the_descriptive_name_leads_the_instruction_text() {
    let row = |code: &str, name: &str| CutSheetRow {
        code: code.to_string(),
        name: name.to_string(),
        meet_instruction: "Meet P1".to_string(),
        ..flat_row(1)
    };
    let named = row("C2", "Crown Main");
    assert_eq!(named.descriptive_name(), Some("Crown Main"));
    assert_eq!(named.instruction(), "Crown Main: Meet P1");
    assert_eq!(named.label(), "C2");

    for (code, name) in [
        ("C2", ""),
        ("C2", "  "),
        ("C2", "B"),
        ("C2", "2"),
        ("C2", "c2"),
    ] {
        let plain = row(code, name);
        assert_eq!(plain.descriptive_name(), None, "name {name:?}");
        assert_eq!(plain.instruction(), "Meet P1", "name {name:?}");
    }
    assert_eq!(row("Culet", "Culet").instruction(), "Meet P1");

    // A name that starts with the code and a space prints without it, since the code is printed
    // beside it; a longer code that merely starts the same (`P10`) is part of the name.
    let coded = row("P1", "P1 Five broad mains");
    assert_eq!(coded.descriptive_name(), Some("Five broad mains"));
    assert_eq!(coded.instruction(), "Five broad mains: Meet P1");
    assert_eq!(row("P1", "p1  Mains").descriptive_name(), Some("Mains"));
    assert_eq!(row("P1", "P10 Mains").descriptive_name(), Some("P10 Mains"));
    assert_eq!(row("P1", "P1_Mains").descriptive_name(), Some("P1_Mains"));
    assert_eq!(row("P1", "P1 A").descriptive_name(), None);

    // A row built by hand without a code labels itself by its name, then "(unnamed)".
    assert_eq!(row("", "Hand made").label(), "Hand made");
    assert_eq!(row("", "").label(), "(unnamed)");
}

/// `MeetNamed` targets print as their tiers' codes, even when the stored names are old-style
/// (`1`, `A`), a compound vertex spec maps component by component, words that name no tier
/// stay as written, and an imported note prints verbatim. A tier placed by an explicit depth
/// (`ScaleReference` without notes, `MeetExisting`) prints the placement the sheet worked out
/// for it.
#[test]
fn meet_text_names_tiers_by_their_codes() {
    let meets = |name: &str, angle_deg: f64, targets: &[&str]| {
        named_tier(
            name,
            angle_deg,
            MeetConstraint::MeetNamed(targets.iter().map(|t| (*t).to_string()).collect()),
        )
    };
    let mut noted = named_tier("E", 15.0, MeetConstraint::ScaleReference(0.4));
    noted.original_notes = Some("Meet 1, 2 and G at index 96".to_string());
    let tiers = vec![
        named_tier("1", -41.0, MeetConstraint::ScaleReference(0.5)),
        meets("2", -42.0, &["1"]),
        named_tier("G", 90.0, MeetConstraint::ScaleReference(1.0)),
        named_tier("A", 35.0, MeetConstraint::ScaleReference(0.6)),
        meets("B", 30.0, &["A", "G"]),
        meets("C", 25.0, &["1-2-G"]),
        meets("D", 20.0, &["PCP", "Nonexistent", "B"]),
        noted,
        named_tier("F", 10.0, MeetConstraint::MeetExisting),
    ];
    let codes = compute_tier_labels(&tiers);
    let wanted_codes: Vec<&str> = codes.iter().map(|label| label.code.as_str()).collect();
    assert_eq!(
        wanted_codes,
        ["P1", "P2", "G1", "C1", "C2", "C3", "C4", "C5", "C6"]
    );

    let inputs = meet_inputs(&tiers);
    let resolver = MeetNameResolver::new(&inputs);
    let computed = DepthPlacement::Meets(vec![2, 0]);
    let text = |i: usize| meet_instruction(&tiers[i], &tiers, &resolver, &codes, &computed);
    assert_eq!(text(0), "Meet G1, P1");
    assert_eq!(text(1), "Meet P1");
    assert_eq!(text(4), "Meet C1, G1");
    assert_eq!(text(5), "Meet P1-P2-G1");
    assert_eq!(text(6), "Meet PCP, Nonexistent, C2");
    assert_eq!(text(7), "Meet 1, 2 and G at index 96");
    assert_eq!(text(8), "Meet G1, P1");
    // A blank recorded note is no note: the placement prints.
    let mut blank = tiers[7].clone();
    blank.original_notes = Some("  ".to_string());
    assert_eq!(
        meet_instruction(
            &blank,
            &tiers,
            &resolver,
            &codes,
            &DepthPlacement::SetStoneSize
        ),
        "Set stone size."
    );
}

fn named_tier(name: &str, angle_deg: f64, constraint: MeetConstraint) -> ConstraintTier {
    ConstraintTier {
        angle_deg,
        name: name.to_string(),
        indices: Vec::new(),
        constraint,
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    }
}

/// A solved mast is signed, and the sheet row and its depth in millimeters carry the magnitude.
#[test]
fn rows_carry_the_magnitude_of_the_mast() {
    let mut design = round_brilliant_design();
    design.girdle_diameter_mm = Some(6.0);
    let mut solved = design.solve().expect("the standard design solves");
    // A solved mast of either sign reads as its magnitude.
    for tier in &mut solved {
        tier.mast = -tier.mast.abs();
    }
    let sheet = design
        .try_cutting_sheet(&solved)
        .expect("the solve has one entry per tier");
    assert!(sheet.rows.iter().all(|row| row.mast >= 0.0));
    assert!(
        sheet
            .rows
            .iter()
            .all(|row| row.depth_mm.is_none_or(|depth| depth >= 0.0))
    );
}

/// The frosted-facet list and the Orientation line write index 0 as the tooth count, like the
/// row's own index list on the same gear.
#[test]
fn frosted_facets_print_index_zero_as_the_tooth_count_on_a_gear() {
    use crate::design::TierFrosting;
    let row = CutSheetRow {
        indices: vec![0.0, 24.0, 48.0, 72.0],
        frosting: Some(TierFrosting::Facets(vec![0.0, 24.0])),
        ..flat_row(1)
    };
    assert!(row.instruction().ends_with("(Frosted facets: 00, 24)"));
    assert!(
        row.instruction_on_gear(96)
            .ends_with("(Frosted facets: 96, 24)")
    );
    let mut text = String::new();
    row.write_text_on_gear(&mut text, 96);
    assert!(text.contains("indices [96-24-48-72]"), "{text}");
    assert!(text.contains("(Frosted facets: 96, 24)"), "{text}");
}

/// `try_cutting_sheet` returns [`crate::design::SolveMismatch`] (naming the expected and actual
/// tier counts) instead of panicking when `solved` is the wrong length.
#[test]
fn try_cutting_sheet_reports_a_mismatch_instead_of_panicking() {
    let design = round_brilliant_design();
    let bogus_solved: Vec<SolvedTier> = Vec::new();
    let err = design
        .try_cutting_sheet(&bogus_solved)
        .expect_err("empty solved list must not align with 8 tiers");
    assert_eq!(err.expected_tiers, design.tiers.len());
    assert_eq!(err.got_tiers, 0);
}

/// The catalogue-aware and the stored-default entry points report the same misalignment as
/// `try_cutting_sheet`: an `Err` with the expected and the actual tier counts.
#[test]
fn every_cutting_sheet_entry_point_reports_the_same_mismatch() {
    let design = round_brilliant_design();
    let bogus_solved: Vec<SolvedTier> = Vec::new();
    let expected = Err(SolveMismatch {
        expected_tiers: design.tiers.len(),
        got_tiers: 0,
    });
    assert_eq!(design.try_cutting_sheet(&bogus_solved), expected);
    assert_eq!(design.try_cutting_sheet_with(&bogus_solved, &[]), expected);
    assert_eq!(
        design.try_cutting_sheet_with_default(&bogus_solved, &[], None),
        expected
    );
}

/// A flat row with every optional column absent.
fn flat_row(sequence: usize) -> CutSheetRow {
    CutSheetRow {
        sequence,
        code: "P1".to_string(),
        name: "Pavilion Main".to_string(),
        angle_deg: 42.0,
        indices: vec![0.0, 4.0],
        mast: 0.6,
        meet_instruction: "Meet P1".to_string(),
        meets_tiers: Vec::new(),
        cheater_offset_deg: None,
        depth_mm: None,
        concave: None,
        frosting: None,
        note: None,
    }
}

fn cylinder_row(sequence: usize) -> CutSheetRow {
    CutSheetRow {
        code: "P2".to_string(),
        name: "Groove".to_string(),
        mast: 0.0,
        meet_instruction: "cut to depth".to_string(),
        concave: Some(ConcaveRowInfo {
            tool: ConcaveTool::Cylinder,
            tool_azimuth_deg: 90.0,
            displacement: [0.0, 0.12, 0.05],
            diameter_ratio: 0.25,
            tool_angle_deg: None,
            motion: ToolMotion::Reciprocating,
        }),
        ..flat_row(sequence)
    }
}

mod diff_concave;
mod notes;
mod prepared;
mod template;
