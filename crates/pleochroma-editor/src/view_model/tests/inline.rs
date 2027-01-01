//! Tests for the row/format, proportions, stale-row, preform and proposed-angle helpers.

use crate::{
    EditorSession,
    view_model::{
        row_format::{format_index_value, orbit_status_text},
        rows::{
            LastSolve, apply_proposed_angles, tier_items_stale, tier_items_stale_with_last_solved,
        },
        solid_status::external_proportions_note,
        yield_report::{
            girdle_and_ratio_texts, preform_mm_texts, preform_mm_texts_from_solved,
            preform_girdle_label, preform_size_label, preform_y_offset_edit,
            preform_y_offset_mm_text, proportions_texts_from_result,
        },
    },
};
use pleochroma::geometry::{meet_solver::MeetConstraint, stone_metrics::SolidMetrics};
use pleochroma_cut_core::{ConstraintTier, Design, Edit, OrbitUnit, PreformSpec};
use std::collections::BTreeSet;

fn unit(members: usize, expected_len: usize) -> OrbitUnit {
    OrbitUnit {
        members: (0..members).map(|i| i as f64).collect(),
        expected_len,
    }
}

#[test]
fn a_size_edit_blanks_only_the_rows_it_can_move() {
    let session = crate::test_support::brilliant_session();
    let mut design = session.design;
    design.girdle_diameter_mm = Some(6.5);
    let pavilion_main = design.tier_id_at(5).expect("row 5 exists");
    design
        .tier_targets
        .insert(pavilion_main, pleochroma_cut_core::TierTarget::DepthMm(2.8));
    let last = LastSolve::new(&design, design.solve().expect("the design solves"))
        .expect("one reading per tier");
    design.girdle_diameter_mm = Some(8.0);

    let moved = design.tiers_moved_by_size();
    let rows = tier_items_stale_with_last_solved(&design, 1.54, Some(&last), &moved);

    assert_eq!(rows.len(), 8);
    for (index, row) in rows.iter().enumerate() {
        if index == 5 {
            assert_eq!(row.name.as_str(), "Pavilion Main");
            assert_eq!(row.mast.as_str(), "-");
            assert_eq!(row.strategy.as_str(), "not solved");
        } else {
            assert_eq!(row.strategy.as_str(), "stale (Scale reference)", "row {index}");
            assert_ne!(row.mast.as_str(), "-", "row {index}");
        }
    }
}

/// A design that does not solve shows a dash for each proportion and girdle ratio: the
/// desktop panel writes those dashes itself instead of trying the failed solve again.
#[test]
fn the_dashes_of_a_failed_solve_are_the_shared_ones() {
    let mut design = crate::test_support::brilliant_session().design;
    for tier in &mut design.tiers {
        if matches!(tier.constraint, MeetConstraint::ScaleReference(_)) {
            tier.constraint = MeetConstraint::MeetExisting;
        }
    }
    let solved = design.solve();
    assert!(solved.is_err(), "nothing anchors the size");
    let dash = || "-".to_string();
    assert_eq!(
        proportions_texts_from_result(&design, &solved),
        (dash(), dash(), dash(), dash(), dash())
    );
    assert_eq!(
        girdle_and_ratio_texts(&design),
        (dash(), dash(), dash(), dash())
    );
}

#[test]
fn orbit_status_text_reports_a_clean_multi_unit_fold_as_complete() {
    let (text, incomplete) = orbit_status_text(&[unit(4, 4), unit(4, 4)]);
    assert_eq!(text, "2 orbits");
    assert!(!incomplete);
}

#[test]
fn orbit_status_text_counts_how_many_units_are_incomplete() {
    let (text, incomplete) = orbit_status_text(&[unit(4, 4), unit(2, 4), unit(4, 4)]);
    assert_eq!(text, "3 orbits (1 incomplete)");
    assert!(incomplete);
}

#[test]
fn orbit_status_text_reports_a_mixed_fold_with_no_complete_unit_as_not_symmetric() {
    // `orbit::mod`'s own corpus doc comment's `mixed_fold` example: several
    // units, but every one of them short a member -- genuine incoherence,
    // not a single benign partial occurrence.
    let (text, incomplete) = orbit_status_text(&[unit(2, 4), unit(4, 8)]);
    assert_eq!(text, "not symmetric");
    assert!(incomplete);
}

#[test]
fn an_index_next_to_a_whole_tooth_prints_the_tooth_from_either_side() {
    assert_eq!(format_index_value(24.000_000_000_1), "24");
    assert_eq!(format_index_value(23.999_999_999_9), "24");
    assert_eq!(format_index_value(95.999_999_999_9), "96");
    assert_eq!(format_index_value(-1e-12), "0");
    assert_eq!(format_index_value(12.5), "12.50");
}

fn metrics(
    width_axis: f64,
    length_axis: f64,
    total_height: f64,
    crown_height: Option<f64>,
    pavilion_depth: Option<f64>,
) -> SolidMetrics {
    SolidMetrics {
        volume: 1.0,
        width_axis,
        length_axis,
        width_caliper: width_axis,
        length_caliper: length_axis,
        total_height,
        crown_height,
        pavilion_depth,
        girdle_thickness: None,
        vertex_count: 8,
    }
}

#[test]
fn external_proportions_note_reports_lw_hw_cw_pw_when_a_girdle_is_present() {
    let m = metrics(2.0, 2.0, 1.2, Some(0.4), Some(0.6));
    let note = external_proportions_note(&m, None);
    assert!(note.contains("L/W 1.000"));
    assert!(note.contains("H/W 0.600"));
    assert!(note.contains("C/W 0.200"));
    assert!(note.contains("P/W 0.300"));
}

#[test]
fn external_proportions_note_omits_cw_pw_without_a_live_girdle_facet() {
    let m = metrics(2.0, 2.0, 1.2, None, None);
    let note = external_proportions_note(&m, None);
    assert!(note.contains("L/W"));
    assert!(note.contains("H/W"));
    assert!(!note.contains("C/W"));
    assert!(!note.contains("P/W"));
}

#[test]
fn external_proportions_note_is_empty_for_a_zero_width_solid() {
    let m = metrics(0.0, 2.0, 1.2, None, None);
    assert_eq!(external_proportions_note(&m, None).len(), 0);
}

#[test]
fn external_proportions_note_appends_absolute_mm_when_a_scale_is_known() {
    // With a known scale the banner adds the absolute size to the dimensionless ratios.
    let m = metrics(2.0, 2.0, 1.2, None, None);
    let note = external_proportions_note(&m, Some(2.5));
    assert!(note.contains("5.00 x 3.00 mm"), "note was: {note}");
}

#[test]
fn external_proportions_note_omits_mm_clause_without_a_known_scale() {
    let m = metrics(2.0, 2.0, 1.2, None, None);
    let note = external_proportions_note(&m, None);
    assert!(!note.contains("mm"));
}

// --- girdle_and_ratio_texts ---

fn fixture_design() -> Design {
    Design::fresh(PreformSpec::cylinder(96, 1.5, 1.0, 1.5), 96, 8, 1.54)
}

#[test]
fn girdle_and_ratio_texts_dashes_out_a_design_with_no_tiers() {
    // A design with no tiers still solves (an empty mast list is closed), so only the explicit
    // `tiers.is_empty()` guard stops `stone_proportions` measuring the bare preform. Every figure
    // reads "-", as in `proportions_texts`.
    let design = fixture_design();
    assert_eq!(
        girdle_and_ratio_texts(&design),
        (
            "-".to_string(),
            "-".to_string(),
            "-".to_string(),
            "-".to_string()
        )
    );
}

// --- tier_items_stale_with_last_solved ---

#[test]
fn tier_items_stale_with_last_solved_falls_back_to_dashes_with_no_cached_solve() {
    let session = session_with_two_scale_tiers();
    let design = session.design;
    let rows = tier_items_stale_with_last_solved(&design, 1.54, None, &BTreeSet::new());
    assert_eq!(rows.len(), 2);
    for row in &rows {
        assert_eq!(row.mast, "-");
        assert_eq!(row.strategy, "not solved");
        assert!(row.strategy_is_uncertain);
    }
    assert_eq!(rows, tier_items_stale(&design, 1.54));
}

fn scale_reference_tier(name: &str) -> pleochroma_cut_core::ConstraintTier {
    pleochroma_cut_core::ConstraintTier {
        angle_deg: 40.0,
        name: name.to_string(),
        indices: Vec::new(),
        constraint: pleochroma::geometry::meet_solver::MeetConstraint::ScaleReference(1.0),
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    }
}

fn solved_tier(mast: f64) -> pleochroma::geometry::meet_solver::SolvedTier {
    pleochroma::geometry::meet_solver::SolvedTier {
        mast,
        strategy: pleochroma::geometry::meet_solver::SolveStrategy::ScaleReference,
        detail: "given (scale reference)".to_string(),
    }
}

/// A fresh session with the two scale-reference tiers `Table` (mast 1.0) and `P1` (mast
/// 0.75), added through `Edit::AddTier` so each carries a stable tier id.
fn session_with_two_scale_tiers() -> EditorSession {
    let mut session = EditorSession::fresh();
    for (index, (name, angle_deg, mast)) in [("Table", 0.0, 1.0), ("P1", -41.0, 0.75)]
        .into_iter()
        .enumerate()
    {
        session
            .apply(Edit::AddTier {
                index,
                tier: ConstraintTier {
                    angle_deg,
                    name: name.to_string(),
                    indices: Vec::new(),
                    constraint: MeetConstraint::ScaleReference(mast),
                    imported_meet: None,
                    original_notes: None,
                    detached: Vec::new(),
                },
            })
            .unwrap();
    }
    session
}

fn extra_scale_tier() -> ConstraintTier {
    ConstraintTier {
        angle_deg: -40.0,
        name: "P2".to_string(),
        indices: vec![12.0, 36.0, 60.0, 84.0],
        constraint: MeetConstraint::ScaleReference(0.6),
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    }
}

/// A tier the edit itself touched (in `dirty`) must fall back to `"-"`/"not
/// solved" -- no previous mast can be trusted for it. A tier the edit left
/// alone must keep its previous mast, tagged "stale" rather than shown as a
/// fresh solve.
#[test]
fn tier_items_stale_with_last_solved_blanks_only_the_dirty_rows() {
    let session = session_with_two_scale_tiers();
    let design = session.design;
    let solved = design.solve().expect("both tiers are pinned");
    let last = LastSolve::new(&design, solved).expect("one reading per tier");
    let dirty = BTreeSet::from([0]);

    let rows = tier_items_stale_with_last_solved(&design, 1.54, Some(&last), &dirty);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].name, "Table");
    assert_eq!(rows[0].mast.as_str(), "-");
    assert_eq!(rows[0].strategy.as_str(), "not solved");
    assert_eq!(rows[1].name, "P1");
    assert_eq!(rows[1].mast.as_str(), "0.7500");
    assert_eq!(rows[1].strategy.as_str(), "stale (Scale reference)");
}

/// After `Edit::MoveTier` the cached solve's masts follow their own tier ids: row 0 now
/// stands for `P1`, so it shows `P1`'s 0.75 and not the `Table` mast that once sat at
/// position 0.
#[test]
fn stale_rows_follow_their_tier_after_a_move() {
    let mut session = session_with_two_scale_tiers();
    let design = session.design.clone();
    let solved = design.solve().expect("both tiers are pinned");
    let last = LastSolve::new(&design, solved).expect("one reading per tier");
    session
        .apply(Edit::MoveTier { from: 0, to: 1 })
        .expect("the move is in range");
    let moved = &session.design;
    let rows = tier_items_stale_with_last_solved(moved, 1.54, Some(&last), &BTreeSet::new());
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].name, "P1");
    assert_eq!(rows[1].name, "Table");
    assert_eq!(rows[0].mast, "0.7500");
    assert_eq!(rows[1].mast, "1.0000");
    assert_eq!(rows[0].strategy, "stale (Scale reference)");
    assert_eq!(rows[1].strategy, "stale (Scale reference)");
}

/// A tier added after the cached solve reads `"-"`/"not solved", while the tiers the solve
/// already knew keep their stale masts. The stone of another layout supplies no millimetre
/// scale to this one.
#[test]
fn a_cached_solve_of_another_tier_count_still_serves_the_tiers_it_knows() {
    let mut session = session_with_two_scale_tiers();
    session.design.girdle_diameter_mm = Some(6.5);
    let design = session.design.clone();
    let solved = design.solve().expect("both tiers are pinned");
    let last = LastSolve::new(&design, solved).expect("one reading per tier");
    let before = tier_items_stale_with_last_solved(&design, 1.54, Some(&last), &BTreeSet::new());
    assert_ne!(before[0].mast_mm, "", "the same layout gives the mm scale");
    assert_ne!(before[1].mast_mm, "");

    session
        .apply(Edit::AddTier {
            index: 2,
            tier: extra_scale_tier(),
        })
        .expect("the third tier is added");
    let grown = &session.design;
    let rows = tier_items_stale_with_last_solved(grown, 1.54, Some(&last), &BTreeSet::new());
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0].name, "Table");
    assert_eq!(rows[0].mast, "1.0000");
    assert_eq!(rows[0].strategy, "stale (Scale reference)");
    assert_eq!(rows[1].name, "P1");
    assert_eq!(rows[1].mast, "0.7500");
    assert_eq!(rows[1].strategy, "stale (Scale reference)");
    assert_eq!(rows[2].name, "P2");
    assert_eq!(rows[2].mast, "-");
    assert_eq!(rows[2].strategy, "not solved");
    assert!(
        rows.iter().all(|row| row.mast_mm.is_empty()),
        "another layout's stone gives no millimetre scale"
    );
}

/// `LastSolve::new` refuses a list that cannot be paired with the design's tiers: another
/// length, or a design whose tiers carry no ids.
#[test]
fn last_solve_refuses_a_list_of_another_length() {
    let session = session_with_two_scale_tiers();
    let design = session.design;
    let solved = design.solve().expect("both tiers are pinned");
    assert!(LastSolve::new(&design, solved).is_some());
    let mut shorter = design.solve().expect("both tiers are pinned");
    shorter.pop();
    assert!(LastSolve::new(&design, shorter).is_none());

    // Seeded directly so the design holds a tier with no tier id: `LastSolve::new` refuses to
    // pair a solve with a design whose ids do not cover its tiers.
    let mut bare = fixture_design();
    bare.tiers = vec![scale_reference_tier("Table")];
    assert!(LastSolve::new(&bare, vec![solved_tier(1.0)]).is_none());
}

// --- preform_y_offset_mm_text ---

#[test]
fn preform_y_offset_mm_text_is_empty_with_no_scale() {
    assert_eq!(preform_y_offset_mm_text(0.3, None), "");
}

#[test]
fn preform_y_offset_mm_text_converts_through_mm_per_unit() {
    assert_eq!(preform_y_offset_mm_text(0.3, Some(4.0)), "1.2");
}

#[test]
fn preform_y_offset_mm_text_reads_like_the_girdle_width() {
    let rows = [
        (0.1, 3.0, "0.3"),
        (0.123_456_7, 1.0, "0.1235"),
        (0.0731, 6.37, "0.4656"),
        (-0.0, 4.0, "0"),
        (-1e-10, 4.0, "0"),
        (0.000_01, 1.0, "0"),
        (-0.000_25, 4.0, "-0.001"),
        (-0.125, 3.3, "-0.4125"),
        (0.5, 4.0, "2"),
        (25.0, 4.0, "100"),
    ];
    for (offset, scale, expected) in rows {
        assert_eq!(
            preform_y_offset_mm_text(offset, Some(scale)),
            expected,
            "{offset} at {scale}"
        );
    }
}

#[test]
fn the_drawing_labels_are_short() {
    let sizes = [
        (1.2, "1.2"),
        (1.523_456, "1.52"),
        (1.0, "1"),
        (1.009, "1.01"),
        (10.0, "10"),
        (0.0, "0"),
        (-0.001, "0"),
        (-2.0, "-2"),
    ];
    for (value, expected) in sizes {
        assert_eq!(preform_size_label(value), expected, "{value}");
    }
    let offsets = [
        (0.1, Some(3.0), "0.3 mm"),
        (-0.001, Some(1.0), "0 mm"),
        (-0.5, Some(4.0), "-2 mm"),
        (0.0, Some(6.5), "0 mm"),
        (0.3, None, "not known"),
    ];
    for (offset, scale, expected) in offsets {
        assert_eq!(
            preform_girdle_label(offset, scale),
            expected,
            "{offset} at {scale:?}"
        );
    }
}

#[test]
fn the_browser_sends_no_offset_that_was_only_shown() {
    let mut design = Design::concave_fixture();
    design.preform_y_offset = 0.123_456_789;
    let scale = Some(3.7);
    let shown = preform_y_offset_mm_text(design.preform_y_offset, scale);
    for typed in [shown.clone(), format!("  {shown} "), String::new()] {
        assert_eq!(
            preform_y_offset_edit(&design, scale, &typed),
            Ok(None),
            "{typed:?}"
        );
    }
    assert_eq!(
        preform_y_offset_edit(&design, scale, "0.5"),
        Ok(Some(Edit::SetPreformYOffset {
            y_offset: 0.5 / 3.7
        }))
    );
    let refusals = [
        (scale, "abc", "Y-offset 'abc' is not a number."),
        (scale, "inf", "Y-offset 'inf' is not a number."),
        (
            None,
            "0.5",
            "Set a girdle width and let the design solve before setting a Y-offset in millimeters.",
        ),
    ];
    for (scale, typed, sentence) in refusals {
        assert_eq!(
            preform_y_offset_edit(&design, scale, typed),
            Err(sentence.to_owned()),
            "{typed}"
        );
    }
}

/// The solving preform readout is the same as the `_from_solved` one for a design with a girdle
/// width set through [`Edit::SetGirdleDiameterMm`].
#[test]
fn preform_mm_texts_equals_its_from_solved_form() {
    let mut session = EditorSession::with_history(
        Design::concave_fixture(),
        pleochroma_cut_core::History::default(),
    );
    session
        .apply(Edit::SetGirdleDiameterMm {
            girdle_diameter_mm: Some(8.0),
        })
        .expect("a girdle width applies");
    let design = &session.design;
    let solved = design.solve().expect("the fixture pins every mast");
    assert_eq!(
        preform_mm_texts(design),
        preform_mm_texts_from_solved(design, &solved)
    );
    assert_ne!(
        preform_mm_texts(design).0,
        "",
        "an anchored design shows mm"
    );
}

// --- apply_proposed_angles ---

#[test]
fn apply_proposed_angles_patches_only_the_named_rows() {
    let session = session_with_two_scale_tiers();
    let mut rows = tier_items_stale(&session.design, 1.54);
    let changes = vec![pleochroma_cut_core::AngleChange {
        index: 1,
        from_deg: 40.0,
        to_deg: 41.25,
    }];
    apply_proposed_angles(&mut rows, &changes);
    assert_eq!(rows[0].proposed_angle.as_str(), "");
    assert_eq!(rows[1].proposed_angle.as_str(), "41.25");
}

#[test]
fn apply_proposed_angles_ignores_an_out_of_range_index() {
    let design = fixture_design();
    let mut rows = tier_items_stale(&design, 1.54);
    let changes = vec![pleochroma_cut_core::AngleChange {
        index: 5,
        from_deg: 0.0,
        to_deg: 12.0,
    }];
    // A tierless design's row list is empty -- this must not panic.
    apply_proposed_angles(&mut rows, &changes);
    assert_eq!(rows.len(), 0);
}
