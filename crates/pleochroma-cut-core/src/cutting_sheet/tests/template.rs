//! Tests of the printed instruction text: centerpoint cuts, depth placements and the template wording.

use super::*;
use crate::design::tests::fixtures::PENTALUME_REISSUE;
use pleochroma_vault::test_designs::{self, TestDesign};

/// A small explicit-depth stone: 8 girdle facets, 8 pavilion mains meeting in one point (no
/// culet), 8 crown mains and the table, with the girdle stored first or after the pavilion.
fn pointed_design(girdle_first: bool) -> Design {
    const MAINS: [f64; 8] = [0.0, 12.0, 24.0, 36.0, 48.0, 60.0, 72.0, 84.0];
    let tier = |name: &str, angle_deg: f64, indices: &[f64], mast: f64| ConstraintTier {
        indices: indices.to_vec(),
        ..named_tier(name, angle_deg, MeetConstraint::ScaleReference(mast))
    };
    let girdle = tier("Girdle", 90.0, &MAINS, 1.0);
    let pavilion = tier("Pavilion Main", -41.0, &MAINS, 0.67);
    let first_two = if girdle_first {
        [girdle, pavilion]
    } else {
        [pavilion, girdle]
    };
    let mut tiers = Vec::from(first_two);
    tiers.push(tier("Crown Main", 34.5, &MAINS, 0.59));
    tiers.push(tier("Table", 0.0, &[], 0.32));
    Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        tiers,
    )
}

/// Each row's code and instruction, in cutting order.
fn instructions(sheet: &CuttingSheet) -> Vec<(&str, &str)> {
    sheet
        .rows
        .iter()
        .map(|row| (row.code.as_str(), row.meet_instruction.as_str()))
        .collect()
}

/// The first tier in cutting order whose facets all end in one point on the axis (pavilion
/// mains without a culet) is cut to the centerpoint; the girdle sets the stone size, and the
/// crown mains, which reach the girdle, set the girdle width. Here the girdle is stored and
/// cut first. The only points on the stone when the table is cut are the crown's apex, on the
/// axis, and the corners the crown mains form with the girdle, so a table has no point to meet
/// and its depth sets the table size.
#[test]
fn pavilion_mains_ending_in_one_point_are_cut_to_the_centerpoint() {
    let design = pointed_design(true);
    let solved = design.solve().expect("every tier is pinned");
    let sheet = design
        .try_cutting_sheet(&solved)
        .expect("the solve has one entry per tier");
    assert_eq!(
        instructions(&sheet),
        [
            ("G1", "Set stone size."),
            ("P1", "Cut to centerpoint."),
            ("C1", "Set girdle width."),
            ("T", "Set table size."),
        ]
    );
}

/// The fantasy-cut template's convention with the pavilion cut first, as in the template
/// itself: P1 is cut to the centerpoint, the girdle after it sets the stone size, the first
/// crown tier sets the girdle width and the table the table size. The `.asc` export names the
/// same sizing tier, so a re-imported file prints the same rows.
#[test]
fn the_girdle_sets_the_stone_size_after_a_pavilion_cut_to_the_centerpoint() {
    let design = pointed_design(false);
    assert_eq!(
        design.sizing_tier(),
        Some(1),
        "the girdle, not the first tier"
    );
    let solved = design.solve().expect("every tier is pinned");
    let sheet = design
        .try_cutting_sheet(&solved)
        .expect("the solve has one entry per tier");
    assert_eq!(
        instructions(&sheet),
        [
            ("P1", "Cut to centerpoint."),
            ("G1", "Set stone size."),
            ("C1", "Set girdle width."),
            ("T", "Set table size."),
        ]
    );
    let notes: Vec<String> = design
        .to_asc_schedule_from_solved(&solved)
        .tiers
        .into_iter()
        .map(|tier| tier.notes)
        .collect();
    assert_eq!(notes, ["", "Set stone size.", "", ""]);
}

/// Each placement prints as the cutting-instructions template writes it: full stops on
/// "Set stone size." and "Cut to centerpoint.", none on a meet list, the depth in millimetres
/// when known, else the mast; a tier with no meet point prints its depth alone, the same way.
#[test]
fn depth_placements_print_like_the_template() {
    let tiers = vec![
        named_tier("1", -41.0, MeetConstraint::ScaleReference(0.5)),
        named_tier("G", 90.0, MeetConstraint::ScaleReference(1.0)),
        named_tier("A", 35.0, MeetConstraint::ScaleReference(0.6)),
    ];
    let codes = compute_tier_labels(&tiers);
    assert_eq!(DepthPlacement::SetStoneSize.text(&codes), "Set stone size.");
    assert_eq!(
        DepthPlacement::CutToCenterpoint.text(&codes),
        "Cut to centerpoint."
    );
    assert_eq!(
        DepthPlacement::SetGirdleWidth.text(&codes),
        "Set girdle width."
    );
    assert_eq!(
        DepthPlacement::SetGirdleLine.text(&codes),
        "Set girdle line."
    );
    assert_eq!(DepthPlacement::SetTableSize.text(&codes), "Set table size.");
    assert_eq!(
        DepthPlacement::Meets(vec![0, 1, 2]).text(&codes),
        "Meet P1, G1, C1"
    );
    assert_eq!(
        DepthPlacement::NoMeetPoint {
            mast: 0.5,
            depth_mm: Some(2.5)
        }
        .text(&codes),
        "Cut to depth 2.50 mm."
    );
    assert_eq!(
        DepthPlacement::NoMeetPoint {
            mast: 0.67,
            depth_mm: None
        }
        .text(&codes),
        "Set to mast depth 0.6700"
    );
    assert_eq!(
        DepthPlacement::Depth {
            mast: 0.5,
            depth_mm: Some(2.5)
        }
        .text(&codes),
        "Cut to depth 2.50 mm."
    );
    assert_eq!(
        DepthPlacement::Depth {
            mast: 0.5,
            depth_mm: None
        }
        .text(&codes),
        "Set to mast depth 0.5000"
    );
}

/// The two forms the cutter asked for: a meet at the centerpoint names its tiers and says so,
/// without a full stop like every list of meets; the level girdle is a sentence and has one.
#[test]
fn the_centerpoint_and_level_girdle_forms_print_like_the_template() {
    let tiers = vec![
        named_tier("1", -41.0, MeetConstraint::ScaleReference(0.5)),
        named_tier("G", 90.0, MeetConstraint::ScaleReference(1.0)),
    ];
    let codes = compute_tier_labels(&tiers);
    assert_eq!(
        DepthPlacement::MeetsAtCenterpoint(vec![0]).text(&codes),
        "Meet P1 at centerpoint"
    );
    assert_eq!(
        DepthPlacement::MeetsAtCenterpoint(vec![0, 1]).text(&codes),
        "Meet P1, G1 at centerpoint"
    );
    assert_eq!(
        DepthPlacement::CutToLevelGirdle.text(&codes),
        "Cut to level girdle."
    );
    // `of` words a meet by where its points lie; every other meet keeps its list.
    let meets = CutMeet::Meets(vec![0, 1]);
    for (place, expected) in [
        (
            Some(MeetPlace::Centerpoint),
            DepthPlacement::MeetsAtCenterpoint(vec![0, 1]),
        ),
        (
            Some(MeetPlace::GirdleLine),
            DepthPlacement::CutToLevelGirdle,
        ),
        (Some(MeetPlace::Other), DepthPlacement::Meets(vec![0, 1])),
        (None, DepthPlacement::Meets(vec![0, 1])),
    ] {
        assert_eq!(
            DepthPlacement::of(Some(&meets), place, 0.5, None),
            expected,
            "{place:?}"
        );
    }
    // An anchor or a floating tier is worded as before, whatever the place says.
    assert_eq!(
        DepthPlacement::of(
            Some(&CutMeet::Anchor(CutMeetAnchor::CutToCenterpoint)),
            Some(MeetPlace::Centerpoint),
            0.5,
            None
        ),
        DepthPlacement::CutToCenterpoint
    );
}

/// Cam's Portuguese (PC 45.140, by Greg Ninedorf, public domain by its own header), a true
/// meet-point design that records its own notes. Read from the design library
/// (`pleochroma_vault::test_designs`); `None` when it is missing, and the test skips itself.
fn cams_portuguese() -> Option<String> {
    test_designs::asc(TestDesign::CamsPortuguese)
}

/// A design read from `.asc` text the way the app opens a bare `.asc` file: every tier pinned to
/// its recorded depth, the recorded notes kept.
fn design_from_asc(text: &str) -> Design {
    let schedule = pleochroma_formats::asc::parse_asc(text).expect("the fixture parses");
    let preform = PreformSpec::cylinder_for_schedule(&schedule, 3.0, 1.0, 3.0);
    Design::from_asc_schedule(preform, &schedule)
}

/// The instruction printed on the row coded `code`.
fn printed(sheet: &CuttingSheet, code: &str) -> String {
    sheet
        .rows
        .iter()
        .find(|row| row.code == code)
        .unwrap_or_else(|| panic!("no row {code}"))
        .meet_instruction
        .clone()
}

/// The Pentalume re-issue's sheet, row by row: P2 meets P1 at the centerpoint, and P3, C2 and C3
/// are cut to the level girdle. The anchors, the girdle tier G2 and the table keep their text.
#[test]
fn pentalume_prints_the_cutters_wording() {
    let design = design_from_asc(PENTALUME_REISSUE);
    let solved = design.solve().expect("every tier is pinned");
    let sheet = design
        .try_cutting_sheet(&solved)
        .expect("the solve has one entry per tier");
    for (code, expected) in [
        ("P1", "Cut to centerpoint."),
        ("G1", "Set stone size."),
        ("P2", "Meet P1 at centerpoint"),
        ("G2", "Meet P1, G1, P2"),
        ("P3", "Cut to level girdle."),
        ("C1", "Set girdle width."),
        ("C2", "Cut to level girdle."),
        ("C3", "Cut to level girdle."),
        ("T", "Meet C1, C3"),
    ] {
        assert_eq!(printed(&sheet, code), expected, "{code}");
    }
}

/// Cam's Portuguese records its own notes. A note that names no tier, or names words that are
/// no tier's file name, prints verbatim; a note whose names are the file's own tier names
/// (`Meet 2`) prints the codes the sheet gives those tiers, so no row names another row's code.
#[test]
fn cams_portuguese_keeps_its_own_words() {
    let Some(text) = cams_portuguese() else {
        return;
    };
    let design = design_from_asc(&text);
    let solved = design.solve().expect("every imported tier is pinned");
    let sheet = design
        .try_cutting_sheet(&solved)
        .expect("the solve has one entry per tier");
    let notes: Vec<&str> = sheet
        .rows
        .iter()
        .map(|row| row.meet_instruction.as_str())
        .collect();
    assert_eq!(
        notes,
        [
            "Set the size and shape",
            "Set the girdle line",
            "Meet the girdle line",
            "Meet P1",
            "Meet P2",
            "Set the girdle width",
            "Meet the girdle",
            "Meet C1",
            "Meet C2",
        ]
    );
    // The file's tier `4` is row P3 and its note `Meet 2` names the file's tier `2`, row P1.
    assert_eq!(printed(&sheet, "P3"), "Meet P1");
}

/// Library-free: a recorded note that names tiers by their file names (`Meet 2`) prints
/// the row code of the tier it names, because the sheet relabels the rows. The note of the
/// file's tier `3` names the file's tier `2`, so it prints that tier's code and never the
/// number, which is another row's code.
#[test]
fn a_recorded_note_naming_file_tier_names_prints_the_row_codes() {
    const MAINS: [f64; 8] = [0.0, 12.0, 24.0, 36.0, 48.0, 60.0, 72.0, 84.0];
    let tier = |name: &str, angle_deg: f64, mast: f64| ConstraintTier {
        indices: MAINS.to_vec(),
        ..named_tier(name, angle_deg, MeetConstraint::ScaleReference(mast))
    };
    let mut noted = tier("3", -45.0, 0.6);
    noted.imported_meet = Some(MeetConstraint::MeetNamed(vec!["2".to_owned()]));
    noted.original_notes = Some("Meet 2".to_owned());
    let design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        vec![tier("1", 90.0, 1.0), tier("2", -41.0, 0.67), noted],
    );
    let solved = design.solve().expect("every tier is pinned");
    let sheet = design
        .try_cutting_sheet(&solved)
        .expect("the solve has one entry per tier");
    let codes = design.tier_codes();
    assert_eq!(
        printed(&sheet, &codes.flat[2].code),
        format!("Meet {}", codes.flat[1].code)
    );
}

/// A design without a girdle tier has no girdle line, so no row says "Cut to level girdle.".
#[test]
fn a_design_without_a_girdle_tier_gets_no_level_girdle_row() {
    let mut design = design_from_asc(PENTALUME_REISSUE);
    design.tiers.retain(|tier| !tier.is_girdle());
    let solved = design.solve().expect("every remaining tier is pinned");
    assert_eq!(design.girdle_level(&solved), None);
    let sheet = design
        .try_cutting_sheet(&solved)
        .expect("the solve has one entry per tier");
    assert!(
        sheet
            .rows
            .iter()
            .all(|row| row.meet_instruction != "Cut to level girdle."),
        "{:?}",
        instructions(&sheet)
    );
}

/// A tier that cuts into the girdle keeps its list of meets, and the Check speaks. The first
/// Pentalume's girdle is not level: P3 and C3 cut into it where G1 meets G2.
#[test]
fn a_tier_that_cuts_into_the_girdle_keeps_its_list() {
    let design = design_from_asc(include_str!("../../design/girdle_level/pentalume.asc"));
    let solved = design.solve().expect("every tier is pinned");
    let level = design.girdle_level(&solved).expect("a girdle line");
    assert!(!level.cut_in.is_empty(), "the girdle is not level");
    let sheet = design
        .try_cutting_sheet(&solved)
        .expect("the solve has one entry per tier");
    let codes = design.tier_codes();
    for &tier in &level.cut_in {
        assert_ne!(
            printed(&sheet, &codes.flat[tier].code),
            "Cut to level girdle.",
            "tier {tier}"
        );
    }
}

/// The round brilliants' break facets are judged by rule B like any other tier, and the sheet
/// words each row from the tier's place alone: whichever tiers pass, the text follows
/// [`crate::design::CutMeets::place`], and a row that is not a meet is untouched.
///
/// This compares the sheet with `cut_meets` of the same code, so it records the behaviour of the
/// wording; whether the meets themselves are right is checked against an independent brute-force
/// stone by `the_round_brilliant_meets_agree_with_a_brute_force_stone` in
/// `design/cut_meets/brute_force_tests.rs`.
#[test]
fn the_round_brilliant_rows_follow_their_place() {
    for spec in TEMPLATES
        .iter()
        .filter(|spec| spec.name.starts_with("Standard Round Brilliant"))
    {
        let design = Design::new(spec.preform.clone(), spec.schedule_meta(), spec.tiers());
        let solved = design.solve().expect("every template tier is pinned");
        let meets = design.cut_meets(&solved).expect("the stone closes");
        let sheet = design
            .try_cutting_sheet(&solved)
            .expect("the solve has one entry per tier");
        let codes = design.tier_codes();
        for (tier, meet) in meets.tiers.iter().enumerate() {
            let flat = &design.tiers[tier];
            // The designer's own words win: a named meet or a recorded note prints as written.
            if matches!(flat.constraint, MeetConstraint::MeetNamed(_))
                || flat.original_notes.is_some()
            {
                continue;
            }
            let text = printed(&sheet, &codes.flat[tier].code);
            let level_girdle = text == "Cut to level girdle.";
            assert_eq!(
                level_girdle,
                matches!(meet, CutMeet::Meets(_)) && meets.place[tier] == MeetPlace::GirdleLine,
                "{}: {text}",
                spec.name
            );
            if matches!(meet, CutMeet::Meets(_)) && meets.place[tier] == MeetPlace::Centerpoint {
                assert!(text.ends_with(" at centerpoint"), "{}: {text}", spec.name);
            }
        }
    }
}
