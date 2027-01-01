//! Tests for [`super`]: the cut-so-far meets of two real designs and the two teaching templates,
//! the cutting sheet's text for them, and the snap.
//!
//! The expected figures come from an independent reference check and a port of this module's
//! rules (the same `f32` facet planes, preform and mesh tolerances), which agree with each
//! other to well under 1 %.

use crate::{
    cutting_sheet::CuttingSheet,
    design::{CutMeet, CutMeetAnchor, DEFAULT_SNAP_MAX_MOVE_FRACTION, Design},
    native::{DesignExtras, design_from_str, design_to_string},
    preform::PreformSpec,
    templates::TEMPLATES,
};
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_vault::test_designs::{self, TestDesign};

/// PC 45.140, Cam's Portuguese, by Greg Ninedorf (2014), assigned to the public domain by its
/// own header: a true meet-point design, cut girdle first. Read from the design library
/// (`pleochroma_vault::test_designs`); `None` when it is missing, and the test skips itself.
pub(super) fn cams_portuguese() -> Option<String> {
    test_designs::asc(TestDesign::CamsPortuguese)
}

/// An earlier Pentalume Sapphire design, whose depths an optimizer set freely, so a cutter
/// finds some of its tiers float. It is not the published
/// `designs/Pentalume_Sapphire/Pentalume_Sapphire.asc`, which holds the meet-point re-issue
/// (see `place_tests`). The text lives once, in `design::tests::fixtures`.
pub(super) const PENTALUME_FREED: &str = crate::design::tests::fixtures::PENTALUME_FREED;

/// Pentalume's tiers, stored in the order they are cut.
const P1: usize = 0;
const P2: usize = 1;
const P3: usize = 2;
const G1: usize = 3;
const G2: usize = 4;
const C1: usize = 5;
const C2: usize = 6;
const C3: usize = 7;
const TABLE: usize = 8;

/// Pentalume's girdle width in design units: the 10 mm the reference figures are given at.
const PENTALUME_WIDTH: f64 = 2.1029;

/// `mm` on Pentalume at a 10 mm width, in design units.
pub(super) const fn units(mm: f64) -> f64 {
    mm / 10.0 * PENTALUME_WIDTH
}

/// A design read from `.asc` text the way the app opens a bare `.asc` file
/// (`pleochroma_editor::loading::design_from_asc_text`): `parse_asc`, the default preform the
/// editor builds for it (`default_preform_for_schedule`: a round cylinder with one side per
/// gear tooth, half-width 3 and depth 3), and [`Design::from_asc_schedule`], which pins every
/// tier to its recorded mast as an explicit depth (`MeetConstraint::ScaleReference`) and keeps
/// the recorded notes.
pub(super) fn design_from_asc(text: &str) -> Design {
    let schedule = pleochroma_formats::asc::parse_asc(text).expect("the fixture parses");
    let preform = PreformSpec::cylinder_for_schedule(&schedule, 3.0, 1.0, 3.0);
    Design::from_asc_schedule(preform, &schedule)
}

/// The built-in template called `name` on its own rough, as the New Design dialog creates it
/// (its masts as the template stores them).
fn template_design(name: &str) -> Design {
    let spec = TEMPLATES
        .iter()
        .find(|spec| spec.name == name)
        .unwrap_or_else(|| panic!("no template {name:?}"));
    Design::new(spec.preform.clone(), spec.schedule_meta(), spec.tiers())
}

/// Each row's code and the instruction the sheet prints for it, in cutting order.
fn instructions(sheet: &CuttingSheet) -> Vec<(&str, &str)> {
    sheet
        .rows
        .iter()
        .map(|row| (row.code.as_str(), row.meet_instruction.as_str()))
        .collect()
}

/// The instruction the sheet prints for the row coded `code`, and that row's depth in
/// millimetres.
fn row_text(sheet: &CuttingSheet, code: &str) -> (String, Option<f64>) {
    let row = sheet
        .rows
        .iter()
        .find(|row| row.code == code)
        .unwrap_or_else(|| panic!("no row {code}"));
    (row.meet_instruction.clone(), row.depth_mm)
}

/// Cam's Portuguese is a true meet-point design: on the stone cut so far every tier but its
/// three anchors meets the points the tiers before it left, as its recorded notes say. Tier 1
/// (the girdle) sets the stone size; tier 2 sets the girdle line, since the girdle's vertical
/// facets form no point yet; tier a sets the girdle width. The twelve mains of tier 5 end in the
/// culet point, but they meet tiers 3 and 4 ("Meet 3"), so they are not "cut to centerpoint".
/// The sheet prints the recorded notes, with the tiers a note names by their file names written
/// as the codes of the rows ("Meet 2" is "Meet P1"); a note that names no tier stays verbatim.
#[test]
fn cams_portuguese_meets_on_the_stone_cut_so_far() {
    let Some(text) = cams_portuguese() else {
        return;
    };
    let design = design_from_asc(&text);
    let solved = design.solve().expect("every imported tier is pinned");
    let meets = design.cut_meets(&solved).expect("the stone closes");
    assert_eq!(
        meets.tiers,
        [
            CutMeet::Anchor(CutMeetAnchor::SetStoneSize),
            CutMeet::Anchor(CutMeetAnchor::SetGirdleLine),
            CutMeet::Meets(vec![0, 1]),
            CutMeet::Meets(vec![1, 2]),
            CutMeet::Meets(vec![2, 3]),
            CutMeet::Anchor(CutMeetAnchor::SetGirdleWidth),
            CutMeet::Meets(vec![0, 5]),
            CutMeet::Meets(vec![5, 6]),
            CutMeet::Meets(vec![6, 7]),
        ]
    );
    assert_eq!(meets.floating(&design), [] as [(usize, f64); 0]);
    // The largest extent is the width across the twelve girdle flats.
    assert!((meets.size - 2.1465).abs() < 1e-3, "{}", meets.size);

    let sheet = design
        .try_cutting_sheet(&solved)
        .expect("the solve has one entry per tier");
    let printed: Vec<&str> = sheet
        .rows
        .iter()
        .map(|row| row.meet_instruction.as_str())
        .collect();
    assert_eq!(
        printed,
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
}

/// Without its notes, Cam's Portuguese gets them back from the stone cut so far: the sheet's
/// computed instructions say what the designer wrote, by code (tier 1 is G1, tiers 2 to 5 are
/// P1 to P4, tiers a to c are C1 to C3, t is T). P2 and C2 meet where the girdle tier G1 meets the
/// tier before them, on the girdle line, so they print "Cut to level girdle."; the other meets
/// print their codes.
#[test]
fn cams_portuguese_without_notes_prints_its_computed_meets() {
    let Some(text) = cams_portuguese() else {
        return;
    };
    let mut design = design_from_asc(&text);
    for tier in &mut design.tiers {
        tier.original_notes = None;
    }
    let solved = design.solve().expect("every imported tier is pinned");
    let sheet = design
        .try_cutting_sheet(&solved)
        .expect("the solve has one entry per tier");
    let printed: Vec<(&str, &str)> = sheet
        .rows
        .iter()
        .map(|row| (row.code.as_str(), row.meet_instruction.as_str()))
        .collect();
    assert_eq!(
        printed,
        [
            ("G1", "Set stone size."),
            ("P1", "Set girdle line."),
            ("P2", "Cut to level girdle."),
            ("P3", "Meet P1, P2"),
            ("P4", "Meet P2, P3"),
            ("C1", "Set girdle width."),
            ("C2", "Cut to level girdle."),
            ("C3", "Meet C1, C2"),
            ("T", "Meet C2, C3"),
        ]
    );
}

/// The Simple Teaching Design (pavilion mains, girdle, table) is a meet-point design: the mains
/// end in one point, the girdle sets the stone size, and with no other flat crown tier the
/// table, which reaches the girdle, sets the girdle width.
#[test]
fn the_simple_teaching_design_sets_the_girdle_width_with_its_table() {
    let design = template_design("Simple Teaching Design");
    let solved = design.solve().expect("every template tier is pinned");
    let meets = design.cut_meets(&solved).expect("the stone closes");
    assert_eq!(
        meets.tiers,
        [
            CutMeet::Anchor(CutMeetAnchor::CutToCenterpoint),
            CutMeet::Anchor(CutMeetAnchor::SetStoneSize),
            CutMeet::Anchor(CutMeetAnchor::SetGirdleWidth),
        ]
    );
    let sheet = design
        .try_cutting_sheet(&solved)
        .expect("the solve has one entry per tier");
    assert_eq!(
        instructions(&sheet),
        [
            ("P1", "Cut to centerpoint."),
            ("G1", "Set stone size."),
            ("T", "Set girdle width."),
        ]
    );
}

/// The Rich Teaching Design (pavilion mains, girdle, crown mains, table) is a meet-point design
/// too: the crown mains set the girdle width, and they meet only in their apex, on the axis, and
/// on the girdle, so the stone has no point a table could meet and the table sets the table
/// size.
#[test]
fn the_rich_teaching_design_sets_the_table_size_with_its_table() {
    let design = template_design("Rich Teaching Design");
    let solved = design.solve().expect("every template tier is pinned");
    let meets = design.cut_meets(&solved).expect("the stone closes");
    assert_eq!(
        meets.tiers,
        [
            CutMeet::Anchor(CutMeetAnchor::CutToCenterpoint),
            CutMeet::Anchor(CutMeetAnchor::SetStoneSize),
            CutMeet::Anchor(CutMeetAnchor::SetGirdleWidth),
            CutMeet::Anchor(CutMeetAnchor::SetTableSize),
        ]
    );
    assert_eq!(meets.floating(&design), [] as [(usize, f64); 0]);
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
}

/// Pentalume, cut in sheet order: P1, G1 and C1 are the anchors, C2 meets the
/// G1-G2-C1 corners, and P2, P3, G2, C3 and the table float by the misses the reference check
/// measured at a 10 mm width (0.118, 0.264, 0.169, 0.052 and 0.828 mm), each nearest a vertex of
/// the tiers listed.
#[test]
fn pentalume_floats_where_the_cutter_found_no_meet_point() {
    let design = design_from_asc(PENTALUME_FREED);
    let solved = design.solve().expect("every imported tier is pinned");
    let meets = design.cut_meets(&solved).expect("the stone closes");
    assert_eq!(meets.tiers.len(), 9);
    assert_eq!(
        meets.tiers[P1],
        CutMeet::Anchor(CutMeetAnchor::CutToCenterpoint)
    );
    assert_eq!(
        meets.tiers[G1],
        CutMeet::Anchor(CutMeetAnchor::SetStoneSize)
    );
    assert_eq!(
        meets.tiers[C1],
        CutMeet::Anchor(CutMeetAnchor::SetGirdleWidth)
    );
    assert_eq!(meets.tiers[C2], CutMeet::Meets(vec![G1, G2, C1]));
    for (tier, miss_mm, nearest) in [
        // Only the culet is on the stone when P2 is cut.
        (P2, 0.118, vec![P1]),
        (P3, 0.264, vec![P1, P2]),
        (G2, 0.169, vec![P1, P3, G1]),
        (C3, 0.052, vec![G1, G2, C1, C2]),
        // Not "Set table size.": the crown's C1-C2-C3 corners lie off the axis, above the
        // girdle, so the table has a point it could meet, and misses it.
        (TABLE, 0.828, vec![C1, C2, C3]),
    ] {
        let CutMeet::Floats {
            miss,
            nearest: found,
        } = &meets.tiers[tier]
        else {
            panic!("tier {tier} should float: {:?}", meets.tiers[tier]);
        };
        let expected = units(miss_mm);
        assert!(
            (miss - expected).abs() <= 0.02 * expected,
            "tier {tier}: miss {miss}, expected {expected}"
        );
        assert_eq!(found, &nearest, "tier {tier}");
    }
    let floating: Vec<usize> = meets
        .floating(&design)
        .into_iter()
        .map(|(tier, _)| tier)
        .collect();
    assert_eq!(floating, [P2, P3, G2, C3, TABLE]);
    assert!((meets.size - 2.2396).abs() < 1e-3, "{}", meets.size);
}

/// The sheet prints a floating tier's depth alone, in millimetres once a girdle width gives
/// them, else as a mast; the editor's Checks, not the sheet, name the tiers with no meet point.
/// The anchors print their computed instructions, C2, which is cut to the level girdle, prints
/// that; G1 prints its recorded note.
#[test]
fn pentalume_sheet_gives_the_floating_tiers_their_depth() {
    let mut design = design_from_asc(PENTALUME_FREED);
    let solved = design.solve().expect("every imported tier is pinned");
    let unanchored = design
        .try_cutting_sheet(&solved)
        .expect("the solve has one entry per tier");
    assert_eq!(row_text(&unanchored, "P2").0, "Set to mast depth 0.7662");
    assert_eq!(row_text(&unanchored, "T").0, "Set to mast depth 0.3500");

    design.girdle_diameter_mm = Some(10.0);
    let sheet = design
        .try_cutting_sheet(&solved)
        .expect("the solve has one entry per tier");
    for code in ["P2", "P3", "G2", "C3", "T"] {
        let (text, depth_mm) = row_text(&sheet, code);
        let mm = depth_mm.expect("a girdle width gives millimeters");
        assert_eq!(text, format!("Cut to depth {mm:.2} mm."), "{code}");
    }
    assert_eq!(row_text(&sheet, "P1").0, "Cut to centerpoint.");
    assert_eq!(row_text(&sheet, "G1").0, "Set stone size.");
    assert_eq!(row_text(&sheet, "C1").0, "Set girdle width.");
    assert_eq!(row_text(&sheet, "C2").0, "Cut to level girdle.");
}

/// Snapping Pentalume with a 0.3 mm limit, in cutting order:
/// - P2 moves 0.12 mm deeper, through the culet, the one point on the stone when it is cut;
/// - that leaves P3 the culet alone to meet, 0.45 mm away, beyond the limit;
/// - G2 moves 0.18 mm in to the P1-P2-G1 corners, which moves C2 off its meet, so C2 moves
///   0.09 mm onto the new G1-G2-C1 corners;
/// - C3 then meets without moving;
/// - the table still floats, by more than the limit.
///
/// After a re-solve the walk agrees, and a second snap at the default limit moves nothing.
#[test]
fn snapping_pentalume_moves_the_tiers_a_point_is_within_reach_of() {
    let mut design = design_from_asc(PENTALUME_FREED);
    let solved = design.solve().expect("every imported tier is pinned");
    let max_move = units(0.3);
    let report = design
        .snap_depths_to_meets(&solved, max_move)
        .expect("the stone closes");
    let moved: Vec<usize> = report.moved.iter().map(|snap| snap.tier).collect();
    assert_eq!(moved, [P2, G2, C2]);
    assert_eq!(report.still_floating, [P3, TABLE]);
    let expected = [
        (P2, 0.741_407_27, vec![P1]),
        (G2, 1.091_834_99, vec![P1, P2, G1]),
        (C2, 0.582_723_53, vec![G1, G2, C1]),
    ];
    for (snap, (tier, new_mast, meets)) in report.moved.iter().zip(expected) {
        assert_eq!(snap.tier, tier);
        assert_eq!(snap.old_mast, solved[tier].mast, "tier {tier}");
        assert!(
            (snap.new_mast - new_mast).abs() < 1e-5,
            "tier {tier}: {} against {new_mast}",
            snap.new_mast
        );
        assert!(snap.new_mast < snap.old_mast, "tier {tier} is cut deeper");
        assert!((snap.new_mast - snap.old_mast).abs() <= max_move);
        assert_eq!(snap.meets, meets, "tier {tier}");
        assert_eq!(
            design.tiers[tier].constraint,
            MeetConstraint::ScaleReference(snap.new_mast)
        );
    }
    for tier in [P1, P3, G1, C1, C3, TABLE] {
        assert_eq!(
            design.tiers[tier].constraint,
            MeetConstraint::ScaleReference(solved[tier].mast),
            "tier {tier} keeps its depth"
        );
    }
    // The moved depths are saved to the design file and read back bit for bit.
    let text = design_to_string(&design, None, &DesignExtras::default()).expect("the design saves");
    let reopened = design_from_str(&text).expect("the design opens").design;
    let constraints = |design: &Design| -> Vec<MeetConstraint> {
        design
            .tiers
            .iter()
            .map(|tier| tier.constraint.clone())
            .collect()
    };
    assert_eq!(constraints(&reopened), constraints(&design));

    let resolved = design.solve().expect("still pinned");
    let after = design.cut_meets(&resolved).expect("the stone closes");
    for tier in [P2, G2, C2, C3] {
        assert!(
            matches!(after.tiers[tier], CutMeet::Meets(_)),
            "tier {tier}: {:?}",
            after.tiers[tier]
        );
    }
    let floating = after.floating(&design);
    let tiers: Vec<usize> = floating.iter().map(|&(tier, _)| tier).collect();
    assert_eq!(tiers, [P3, TABLE]);
    // After the snap, P3's only point is the culet.
    assert!((floating[0].1 - 0.094_14).abs() < 1e-3, "{floating:?}");
    assert!(floating.iter().all(|&(_, miss)| miss > max_move));

    let again = design
        .snap_depths_to_meets(&resolved, DEFAULT_SNAP_MAX_MOVE_FRACTION * after.size)
        .expect("the stone closes");
    assert!(again.moved.is_empty(), "{again:?}");
    assert_eq!(again.still_floating, [P3, TABLE]);
}

/// A tier whose depth is derived follows the tiers the snap moves: with C2 cut to the corners of
/// G1, G2 and C1, moving G2 moves C2's corners with it, so C2 does not float afterwards and is
/// not left in the report as floating against its old depth.
#[test]
fn snapping_follows_a_tier_whose_depth_is_derived() {
    let mut design = design_from_asc(PENTALUME_FREED);
    let names: Vec<String> = [G1, G2, C1]
        .iter()
        .map(|&tier| design.tiers[tier].name.clone())
        .collect();
    design.tiers[C2].constraint = MeetConstraint::MeetNamed(names);
    let solved = design.solve().expect("the named meet solves");
    let max_move = units(0.3);
    let report = design
        .snap_depths_to_meets(&solved, max_move)
        .expect("the stone closes");
    assert!(
        !report.still_floating.contains(&C2),
        "C2 follows G2: {report:?}"
    );
    assert!(
        report.moved.iter().any(|snap| snap.tier == G2),
        "the snap moves G2, or the test reaches nothing: {report:?}"
    );
    assert!(!report.moved.iter().any(|snap| snap.tier == C2));

    let resolved = design.solve().expect("the snapped design solves");
    let after = design.cut_meets(&resolved).expect("the stone closes");
    assert!(
        after
            .floating(&design)
            .iter()
            .all(|&(tier, miss)| tier != C2 && miss > max_move),
        "{:?}",
        after.floating(&design)
    );
}

/// With every tier pinned, no depth follows from another tier, so the snap does not solve the
/// design again after a move: it solves nothing, and its report and the tiers' depths equal those
/// of the full path (which solves after every move and every put-back), bit for bit.
#[test]
fn skipping_the_solve_gives_the_report_of_the_full_path() {
    let design = design_from_asc(PENTALUME_FREED);
    let solved = design.solve().expect("every imported tier is pinned");
    assert!(design.depths_are_all_explicit(&solved));
    let max_move = units(0.3);

    let mut skipped = design.clone();
    let before = Design::solve_call_count();
    let skipped_report = skipped
        .snap_depths_to_meets(&solved, max_move)
        .expect("the stone closes");
    assert_eq!(
        Design::solve_call_count(),
        before,
        "the snap solved nothing"
    );

    let mut full = design;
    let before = Design::solve_call_count();
    let full_report = full
        .snap_depths_resolving(&solved, max_move, true)
        .expect("the stone closes");
    assert!(
        Design::solve_call_count() > before,
        "the full path solves after each move"
    );

    assert!(!skipped_report.moved.is_empty(), "the snap moves a tier");
    assert_eq!(skipped_report, full_report);
    assert_eq!(skipped.tiers, full.tiers);
    let masts = |design: &Design| -> Vec<u64> {
        design
            .tiers
            .iter()
            .map(|tier| match tier.constraint {
                MeetConstraint::ScaleReference(mast) => mast.to_bits(),
                _ => panic!("every tier stays pinned"),
            })
            .collect()
    };
    assert_eq!(masts(&skipped), masts(&full));
    for snap in &skipped_report.moved {
        assert_eq!(
            full_report
                .moved
                .iter()
                .find(|other| other.tier == snap.tier)
                .map(|other| other.new_mast.to_bits()),
            Some(snap.new_mast.to_bits())
        );
    }
}

/// A design with a derived tier, or a mast list that is not the design's own, keeps the solve
/// (the derived tier's own test is `snapping_follows_a_tier_whose_depth_is_derived`, which runs
/// the full path and checks the derived tier follows the move).
#[test]
fn the_solve_is_kept_unless_every_depth_is_explicit() {
    let mut design = design_from_asc(PENTALUME_FREED);
    let solved = design.solve().expect("every imported tier is pinned");
    assert!(design.depths_are_all_explicit(&solved));
    assert!(!design.depths_are_all_explicit(&solved[..3]));

    let mut stale = solved.clone();
    stale[P2].mast *= 0.5;
    assert!(!design.depths_are_all_explicit(&stale));

    let names: Vec<String> = [G1, G2, C1]
        .iter()
        .map(|&tier| design.tiers[tier].name.clone())
        .collect();
    design.tiers[C2].constraint = MeetConstraint::MeetNamed(names);
    let derived = design.solve().expect("the named meet solves");
    assert!(!design.depths_are_all_explicit(&derived));

    let mut negative = design_from_asc(PENTALUME_FREED);
    negative.tiers[P2].constraint = MeetConstraint::ScaleReference(-solved[P2].mast);
    let signed = negative.solve().expect("a negative mast solves");
    assert!(!negative.depths_are_all_explicit(&signed));
}

/// A mast list that does not belong to the design gives no answer, and the snap moves nothing.
#[test]
fn a_misaligned_solve_gives_no_answer() {
    let mut design = design_from_asc(PENTALUME_FREED);
    let solved = design.solve().expect("every imported tier is pinned");
    assert_eq!(design.cut_meets(&solved[..3]), None);
    assert_eq!(design.snap_depths_to_meets(&solved[..3], 1.0), None);
    assert_eq!(design.tiers, design_from_asc(PENTALUME_FREED).tiers);
}

/// `resolve_working` says whether it solved. It returns `false` and
/// leaves the masts as they were when the solve fails (a non-finite mast) or does not align
/// with them (a different count), and `true` after it replaced them.
#[test]
fn resolve_working_reports_a_failed_or_misaligned_solve() {
    let design = design_from_asc(PENTALUME_FREED);
    let solved = design.solve().expect("every imported tier is pinned");
    let mut stale = solved.clone();
    stale[P2].mast *= 0.5;
    assert!(design.resolve_working(&mut stale));
    assert_eq!(
        format!("{stale:?}"),
        format!("{solved:?}"),
        "the solve replaced the masts"
    );

    let mut broken = design.clone();
    broken.tiers[P2].constraint = MeetConstraint::ScaleReference(f64::NAN);
    assert!(broken.solve().is_err(), "a non-finite mast fails the solve");
    let mut kept = solved.clone();
    assert!(!broken.resolve_working(&mut kept));
    assert_eq!(format!("{kept:?}"), format!("{solved:?}"));

    let mut short = solved[..3].to_vec();
    assert!(!design.resolve_working(&mut short));
    assert_eq!(format!("{short:?}"), format!("{:?}", &solved[..3]));
}

/// When the solve after a move fails, the snap does not make the move:
/// the design's masts stay as they were and the report lists no move. With a solvable design the
/// same snap moves tiers, so the test reaches the move.
#[test]
fn a_failed_solve_after_a_move_refuses_the_move() {
    let design = design_from_asc(PENTALUME_FREED);
    let solved = design.solve().expect("every imported tier is pinned");
    let max_move = units(0.3);

    let mut good = design.clone();
    let report = good
        .snap_depths_resolving(&solved, max_move, true)
        .expect("the stone closes");
    assert!(!report.moved.is_empty(), "the snap moves a tier");

    let mut broken = design;
    // P1 is cut first, so it has no target to float from and is never moved.
    broken.tiers[P1].constraint = MeetConstraint::ScaleReference(f64::NAN);
    let before = broken.tiers.clone();
    let report = broken
        .snap_depths_resolving(&solved, max_move, true)
        .expect("the stone closes");
    assert!(report.moved.is_empty(), "{report:?}");
    assert_eq!(
        format!("{:?}", broken.tiers),
        format!("{before:?}"),
        "no tier changed"
    );
}
