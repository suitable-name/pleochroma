use super::*;
use crate::{
    EditorSession,
    test_support::{fresh_spec, tier},
};
use pleochroma::geometry::meet_solver::{MeetConstraint, SolveStrategy};
use pleochroma_cut_core::{Edit, design::ConcaveTool};

use DiffStatus::{Added, Changed, Moved, Removed, Same};

fn snapshot(design: &Design, solved: Option<Vec<SolvedTier>>) -> DesignSnapshot {
    DesignSnapshot {
        design: design.clone(),
        solved,
        label: "before".to_owned(),
        origin: SnapshotOrigin::Taken,
    }
}

fn session(names: &[&str]) -> EditorSession {
    let mut session = EditorSession::fresh();
    for (index, name) in names.iter().enumerate() {
        let tier = tier(name, -39.0, MeetConstraint::ScaleReference(0.5));
        assert!(session.apply(Edit::AddTier { index, tier }).is_ok());
    }
    session.design.ensure_tier_ids();
    session
}

fn solved(values: &[f64]) -> Vec<SolvedTier> {
    values
        .iter()
        .map(|&mast| SolvedTier {
            mast,
            strategy: SolveStrategy::DependencyOrder,
            detail: String::new(),
        })
        .collect()
}

fn check_badge(row: &DiffRowView, expected: DiffStatus) {
    let label = match expected {
        Added => "Added",
        Removed => "Removed",
        Changed => "Changed",
        Moved => "Moved",
        Same => "Same",
    };
    assert_eq!(row.status, expected);
    assert_eq!(row.status.label(), label);
}

type Expected<'a> = (&'a str, Option<usize>, Option<usize>, DiffStatus);

fn check_rows(rows: &[DiffRowView], expected: &[Expected<'_>]) {
    assert_eq!(rows.len(), expected.len());
    for (row, &(name, before, after, status)) in rows.iter().zip(expected) {
        assert_eq!(row.name, name);
        assert_eq!(row.position_before, before, "{name}");
        assert_eq!(row.position_after, after, "{name}");
        check_badge(row, status);
    }
}

#[test]
fn an_untouched_design_compares_all_same_and_a_moved_angle_reads_changed() {
    let session = EditorSession::from_template(fresh_spec(), 1);
    let solved = session.design.solve().ok();
    let before = snapshot(&session.design, solved.clone());
    let same = compare_rows(&before, &session.design, solved.as_deref());
    assert_eq!(same.len(), session.design.tiers.len());
    assert!(same.iter().all(|row| row.status.label() == "Same"));
    assert!(same.iter().all(|row| row.detail.is_empty()));

    let mut moved = session.design;
    moved.tiers[0].angle_deg += 1.0;
    let rows = compare_rows(&before, &moved, None);
    check_badge(&rows[0], Changed);
    assert_eq!(rows[0].detail, "angle");
    assert_eq!(rows[0].mast_delta, "-");
    assert_eq!(compare_label("a", "b"), "\"a\" vs. current (\"b\")");
}

#[test]
fn a_renamed_tier_with_the_same_angle_and_indices_reads_changed() {
    let session = EditorSession::from_template(fresh_spec(), 1);
    let before = snapshot(&session.design, None);
    let mut renamed = session.design;
    renamed.tiers[0].name.push_str(" renamed");
    let rows = compare_rows(&before, &renamed, None);
    check_badge(&rows[0], Changed);
    assert_eq!(rows[0].name, renamed.tiers[0].name);
    assert_eq!(rows[0].detail, "name");
    assert!(rows[1..].iter().all(|row| row.status.label() == "Same"));
}

#[test]
fn removing_the_first_tier_compares_as_one_removed_row() {
    let mut session = session(&["P1", "P2", "P3"]);
    for (index, note) in ["one", "two", "three"].into_iter().enumerate() {
        session.design.tier_notes.insert(index, note.to_owned());
    }
    let before = snapshot(&session.design, Some(solved(&[1.0, 2.0, 3.0])));
    assert!(session.apply(Edit::RemoveTier { index: 0 }).is_ok());
    assert_eq!(before.design.tier_ids.len(), 3);
    assert_eq!(session.design.tier_ids, before.design.tier_ids[1..]);
    let now = solved(&[2.0, 3.0]);
    let rows = compare_rows(&before, &session.design, Some(&now));
    check_rows(
        &rows,
        &[
            ("P1", Some(0), None, Removed),
            ("P2", Some(1), Some(0), Moved),
            ("P3", Some(2), Some(1), Moved),
        ],
    );
    assert_eq!(rows[0].old_angle, "39.00\u{b0}");
    assert_eq!(rows[0].new_angle, "-");
    assert_eq!(rows[0].mast_delta, "-");
    assert_eq!(rows[1].detail, "moved from row 2 to row 1");
    assert_eq!(rows[2].detail, "moved from row 3 to row 2");
    assert!(rows[1..].iter().all(|row| row.mast_delta == "0.0000"));
    assert!(rows.iter().all(|row| row.badge.is_empty()));
}

#[test]
fn inserting_at_the_head_keeps_edits_and_masts_on_the_moved_tiers() {
    let mut session = session(&["P2", "P3"]);
    let before = snapshot(&session.design, Some(solved(&[2.0, 3.0])));
    let tier = tier("P1", -39.0, MeetConstraint::ScaleReference(0.5));
    assert!(session.apply(Edit::AddTier { index: 0, tier }).is_ok());
    session.design.tier_notes.insert(1, "polish".to_owned());
    let now = solved(&[1.0, 2.25, 3.0]);
    let rows = compare_rows(&before, &session.design, Some(&now));
    check_rows(
        &rows,
        &[
            ("P1", None, Some(0), Added),
            ("P2", Some(0), Some(1), Changed),
            ("P3", Some(1), Some(2), Moved),
        ],
    );
    assert_eq!(rows[0].mast_delta, "-");
    assert_eq!(rows[1].mast_delta, "+0.2500");
    assert_eq!(rows[1].detail, "mast, note, moved from row 1 to row 2");
    assert_eq!(rows[2].mast_delta, "0.0000");
    assert_eq!(compare_summary(&rows), "1 Changed, 1 Moved, 1 Added");
}

#[test]
fn consecutive_removals_follow_their_predecessor_in_current_order() {
    let mut session = session(&["P1", "P2", "P3", "P4"]);
    let before = snapshot(&session.design, None);
    for _ in 0..2 {
        assert!(session.apply(Edit::RemoveTier { index: 1 }).is_ok());
    }
    session.design.tiers.swap(0, 1);
    session.design.tier_ids.swap(0, 1);
    let rows = compare_rows(&before, &session.design, None);
    check_rows(
        &rows,
        &[
            ("P4", Some(3), Some(0), Moved),
            ("P1", Some(0), Some(1), Moved),
            ("P2", Some(1), None, Removed),
            ("P3", Some(2), None, Removed),
        ],
    );
}

#[test]
fn flat_rows_without_ids_use_names_then_positions() {
    let mut design = session(&["P1", "P2", "P3"]).design;
    design.tier_ids.clear();
    let before = snapshot(&design, Some(solved(&[1.0, 2.0, 3.0])));
    design.tiers.swap(0, 1);
    design.tiers[2].name = "Renamed".to_owned();
    let now = solved(&[2.0, 1.0, 3.0]);
    let rows = compare_rows(&before, &design, Some(&now));
    check_rows(
        &rows,
        &[
            ("P2", Some(1), Some(0), Moved),
            ("P1", Some(0), Some(1), Moved),
            ("Renamed", Some(2), Some(2), Changed),
        ],
    );
    assert_eq!(rows[2].detail, "name");
    assert!(rows.iter().all(|row| row.mast_delta == "0.0000"));
}

#[test]
fn a_changed_row_says_what_changed() {
    let mut design = session(&["P1"]).design;
    let before = snapshot(&design, None);
    design.cheater_offsets_deg.insert(0, 0.25);
    design.tier_notes.insert(0, "check corner".to_owned());
    let rows = compare_rows(&before, &design, None);
    check_rows(&rows, &[("P1", Some(0), Some(0), Changed)]);
    assert_eq!(rows[0].detail, "note, cheater");
}

#[test]
fn the_summary_counts_each_status() {
    let mut session = session(&["P1", "P2", "P3", "P4"]);
    let before = snapshot(&session.design, None);
    assert!(session.apply(Edit::RemoveTier { index: 2 }).is_ok());
    let rows = compare_rows(&before, &session.design, None);
    check_badge(&rows[0], Same);
    assert_eq!(compare_summary(&rows), "2 Same, 1 Moved, 1 Removed");
    assert_eq!(
        compare_header(&before.label, "now", &rows),
        "\"before\" vs. current (\"now\") — 2 Same, 1 Moved, 1 Removed"
    );
    assert_eq!(compare_summary(&[]), "");
    assert_eq!(compare_header("a", "b", &[]), compare_label("a", "b"));
}

#[test]
fn a_mast_difference_within_the_tolerance_reads_zero_beside_same() {
    let design = session(&["P1"]).design;
    let before = snapshot(&design, Some(solved(&[0.0])));
    for delta in [5e-5, -5e-5, 0.0, -0.0, 1e-4, -1e-4] {
        let now = solved(&[delta]);
        let rows = compare_rows(&before, &design, Some(&now));
        check_badge(&rows[0], Same);
        assert_eq!(rows[0].mast_delta, "0.0000", "{delta}");
        assert_eq!(rows[0].detail, "");
    }
}

#[test]
fn mast_changes_beyond_the_tolerance_keep_their_sign() {
    let design = session(&["P1"]).design;
    let before = snapshot(&design, Some(solved(&[0.0])));
    for (delta, text) in [
        (1.00001e-4, "+0.0001"),
        (-1.00001e-4, "-0.0001"),
        (-0.125, "-0.1250"),
    ] {
        let now = solved(&[delta]);
        let rows = compare_rows(&before, &design, Some(&now));
        check_badge(&rows[0], Changed);
        assert_eq!(rows[0].mast_delta, text);
        assert_eq!(rows[0].detail, "mast");
    }
}

#[test]
fn missing_and_short_solves_leave_dashes_on_either_side() {
    let design = session(&["P1", "P2"]).design;
    let good = solved(&[1.0, 2.0]);
    for missing in [None, Some(solved(&[4.0]))] {
        let left = snapshot(&design, missing.clone());
        let right = snapshot(&design, Some(good.clone()));
        for rows in [
            compare_rows(&left, &design, Some(&good)),
            compare_rows(&right, &design, missing.as_deref()),
        ] {
            assert_eq!(rows.len(), 2);
            for row in rows {
                check_badge(&row, Same);
                assert_eq!(row.mast_delta, "-");
            }
        }
    }
}

#[test]
fn compare_angles_read_as_positive_numbers_and_a_missing_side_stays_a_dash() {
    let mut session = session(&["P1", "C1"]);
    session.design.tiers[0].angle_deg = -40.3;
    session.design.tiers[1].angle_deg = 34.5;
    let before = snapshot(&session.design, None);
    session.design.tiers[0].angle_deg = -41.0;
    session.design.tiers[1].angle_deg = 35.0;
    let tier = tier("P2", -39.0, MeetConstraint::ScaleReference(0.5));
    assert!(session.apply(Edit::AddTier { index: 2, tier }).is_ok());
    let rows = compare_rows(&before, &session.design, None);
    check_rows(
        &rows,
        &[
            ("P1", Some(0), Some(0), Changed),
            ("C1", Some(1), Some(1), Changed),
            ("P2", None, Some(2), Added),
        ],
    );
    assert_eq!(rows[0].old_angle, "40.30\u{b0}");
    assert_eq!(rows[0].new_angle, "41.00\u{b0}");
    assert_eq!(rows[1].old_angle, "34.50\u{b0}");
    assert_eq!(rows[1].new_angle, "35.00\u{b0}");
    assert_eq!(rows[2].old_angle, "-");
    assert_eq!(rows[2].new_angle, "39.00\u{b0}");
}

#[test]
fn a_comparison_row_names_its_tier_by_the_number_of_the_form() {
    let mut session = session(&["A", "B", "C"]);
    let before = snapshot(&session.design, None);
    assert!(session.apply(Edit::RemoveTier { index: 1 }).is_ok());
    let rows = compare_rows(&before, &session.design, None);
    let places: Vec<(&str, String)> = rows
        .iter()
        .map(|row| (row.name.as_str(), row.place_text()))
        .collect();
    assert_eq!(
        places,
        [
            ("A", "Tier #1".to_owned()),
            ("B", "Tier #2 of the Baseline".to_owned()),
            ("C", "Tier #2".to_owned()),
        ]
    );
}

#[test]
fn a_concave_row_says_so_and_a_row_without_a_place_says_nothing() {
    let mut design = concave_design();
    let before = snapshot(&design, None);
    design.concave_tiers[0].tool = ConcaveTool::Cone;
    design.concave_tiers[0].tool_angle_deg = Some(60.0);
    design.concave_tiers.pop();
    design.concave_tier_ids.pop();
    let rows = compare_rows(&before, &design, None);
    let concave = &rows[design.tiers.len()..];
    assert_eq!(concave.len(), 2);
    assert_eq!(concave[0].place_text(), "Concave Tier #1");
    assert_eq!(concave[1].place_text(), "Concave Tier #2 of the Baseline");
    assert_eq!(rows[0].place_text(), "Tier #1");

    let mut bare = rows[0].clone();
    bare.position_before = None;
    bare.position_after = None;
    assert_eq!(bare.place_text(), "");
}

fn concave_design() -> Design {
    let mut design = Design::concave_fixture();
    design.ensure_tier_ids();
    design
}

#[test]
fn compare_rows_include_concave_deltas() {
    let mut design = concave_design();
    design.concave_tiers[0].tool_angle_deg = None;
    let solved = design.solve().ok();
    let before = snapshot(&design, solved.clone());
    let same = compare_rows(&before, &design, solved.as_deref());
    assert_eq!(same.len(), design.tiers.len(), "no concave row when equal");
    assert!(same.iter().all(|row| row.badge.is_empty()));

    let mut edited = design;
    edited.concave_tiers[0].tool = ConcaveTool::Cone;
    edited.concave_tiers[0].tool_angle_deg = Some(60.0);
    edited.concave_tiers.pop();
    edited.concave_tier_ids.pop();
    let rows = compare_rows(&before, &edited, solved.as_deref());
    let (flat, concave) = rows.split_at(edited.tiers.len());
    assert!(flat.iter().all(|row| row.badge.is_empty()));
    let removed = &before.design.concave_tiers[1].name;
    check_rows(
        concave,
        &[
            ("Groove", Some(0), Some(0), Changed),
            (removed, Some(1), None, Removed),
        ],
    );
    assert_eq!(concave[0].badge, "CYL -> CON");
    assert_eq!(concave[0].detail, "tool, tool angle");
    assert_eq!(concave[1].badge, "SPH");
    assert_eq!(concave[1].new_angle, "-");
    assert!(concave.iter().all(|row| row.mast_delta == "-"));

    let reverse = compare_rows(&snapshot(&edited, None), &before.design, None);
    let concave = &reverse[edited.tiers.len()..];
    check_rows(
        concave,
        &[
            ("Groove", Some(0), Some(0), Changed),
            (removed, None, Some(1), Added),
        ],
    );
    assert_eq!(concave[0].badge, "CON -> CYL");
    assert_eq!(concave[1].badge, "SPH");
    assert_eq!(concave[1].old_angle, "-");
}

#[test]
fn concave_swaps_follow_ids_and_fall_back_to_position_without_ids() {
    let mut design = concave_design();
    let mut before = snapshot(&design, None);
    design.concave_tiers.swap(0, 1);
    design.concave_tier_ids.swap(0, 1);
    let second = &design.concave_tiers[0].name;
    let offset = design.tiers.len();
    let rows = compare_rows(&before, &design, None);
    let concave = &rows[offset..];
    check_rows(
        concave,
        &[
            (second, Some(1), Some(0), Moved),
            ("Groove", Some(0), Some(1), Moved),
        ],
    );
    assert_eq!(concave[0].badge, "SPH");
    assert_eq!(concave[1].badge, "CYL");
    assert_eq!(concave[1].detail, "moved from row 1 to row 2");
    assert_eq!(compare_summary(concave), "2 Moved");

    before.design.concave_tier_ids.clear();
    design.concave_tier_ids.clear();
    let rows = compare_rows(&before, &design, None);
    let concave = &rows[offset..];
    check_rows(
        concave,
        &[
            (second, Some(0), Some(0), Changed),
            ("Groove", Some(1), Some(1), Changed),
        ],
    );
    assert_eq!(concave[0].badge, "CYL -> SPH");
    assert_eq!(concave[1].badge, "SPH -> CYL");
}

#[test]
fn editing_a_moved_concave_tier_shows_both_the_transition_and_the_move() {
    let mut design = concave_design();
    let before = snapshot(&design, None);
    design.concave_tiers.swap(0, 1);
    design.concave_tier_ids.swap(0, 1);
    design.concave_tiers[1].tool = ConcaveTool::Cone;
    let rows = compare_rows(&before, &design, None);
    let concave = &rows[design.tiers.len()..];
    assert_eq!(concave.len(), 2);
    check_badge(&concave[0], Moved);
    check_badge(&concave[1], Changed);
    assert_eq!(concave[1].name, "Groove");
    assert_eq!(concave[1].detail, "tool, moved from row 1 to row 2");
    assert_eq!(concave[1].badge, "CYL -> CON");
    assert_eq!(compare_summary(concave), "1 Changed, 1 Moved");
}

#[test]
fn the_snapshot_sentence_names_the_current_design_and_needs_both_to_close() {
    use pleochroma_cut_core::{ConstraintTier, PreformSpec, ScheduleMeta};

    let design = Design::new(
        PreformSpec::block(2.0, 1.0, 4.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    let solved = design.solve().expect("every tier is pinned");
    let same = snapshot_summary(&design, Some(&solved), &design, Some(&solved), &[]);
    assert_eq!(same, "No clear optical difference.");
    let missing = snapshot_summary(&design, None, &design, Some(&solved), &[]);
    assert_eq!(missing, SNAPSHOT_NO_FIGURES);
    let short = &solved[..solved.len() - 1];
    let stale = snapshot_summary(&design, Some(&solved), &design, Some(short), &[]);
    assert_eq!(
        stale, SNAPSHOT_NO_FIGURES,
        "a short mast list gives no figures"
    );
}

/// Fails when the figures of a held snapshot follow an edit of the live design, or are
/// not the face-grid rating of the captured one.
#[test]
fn a_held_snapshot_keeps_the_rating_of_the_captured_design() {
    use pleochroma::color::metrics::{
        canonical_environment, evaluate_gem_optical_metrics_finished,
    };
    let mut live = crate::sweep::test_support::rbc();
    live.material.name = Some("Diamond".to_owned());
    let masts = live.solve().expect("the template solves");
    let held = snapshot(&live, Some(masts.clone()));
    let planes = crate::solve_policy::design_to_gpu_planes_from_solved(&live, &masts);
    let finishes = live.facet_finishes_from_solved(&masts, &planes);
    let direct = OpticalFigures::from(evaluate_gem_optical_metrics_finished(
        FinishedStone::new(
            pleochroma::geometry::StoneGeometry::planes_only(&planes),
            &finishes,
        ),
        &GemMaterial::diamond(),
        0.0,
        std::f32::consts::FRAC_PI_2,
        canonical_environment(),
    ));

    live.tiers[crate::sweep::test_support::CROWN_MAIN].angle_deg = 37.0;
    let edited = live.solve().expect("the edit solves");
    let captured = table_up_figures(&held.design, held.solved.as_deref(), &[]);
    assert_eq!(captured, Some(direct));
    assert_ne!(table_up_figures(&live, Some(&edited), &[]), captured);

    // Back at the captured angle: the captured rating again, and no difference in words.
    live.tiers[crate::sweep::test_support::CROWN_MAIN].angle_deg =
        held.design.tiers[crate::sweep::test_support::CROWN_MAIN].angle_deg;
    let back = live.solve().expect("the restored design solves");
    assert_eq!(table_up_figures(&live, Some(&back), &[]), captured);
}

/// A held snapshot names its material. When that material is edited in the library, both
/// designs are rated in the edited one, as the Baseline strip does, so the sentence speaks of
/// the cut alone. Fails when the held design keeps the optics before the edit, or is rated as
/// the design on the bench.
#[test]
fn a_library_edit_moves_the_held_and_the_live_rating_together() {
    let gem = |index: f32| {
        let mut gem = GemMaterial::diamond();
        "Bench Stone".clone_into(&mut gem.name);
        gem.dispersion = pleochroma::optics::dispersion::DispersionModel::Cauchy {
            a: index,
            b: 0.0,
            c: 0.0,
        };
        gem
    };
    let (first, edited) = ([gem(1.54)], [gem(1.76)]);
    let mut captured = crate::sweep::test_support::rbc();
    captured.material.name = Some("Bench Stone".to_owned());
    let masts = captured.solve().expect("the template solves");
    let held = snapshot(&captured, Some(masts.clone()));
    let mut live = captured.clone();
    live.tiers[crate::sweep::test_support::CROWN_MAIN].angle_deg = 37.0;
    let live_masts = live.solve().expect("the edit solves");

    let rated = |custom: &[GemMaterial]| {
        let of = |design: &Design, solved: &[SolvedTier]| {
            table_up_figures(design, Some(solved), custom).expect("figures")
        };
        (of(&held.design, &masts), of(&live, &live_masts))
    };
    let (before, after) = (rated(&first), rated(&edited));
    assert_ne!(before.0, after.0, "the held design follows the edit");
    assert_ne!(before.1, after.1, "so does the live one");
    assert_ne!(after.0, after.1, "premise: the two cuts rate apart");
    let same = snapshot_summary(&held.design, Some(&masts), &captured, Some(&masts), &edited);
    assert_eq!(same, "No clear optical difference.");
}

#[test]
fn a_concave_compare_row_shows_the_facet_angle_as_a_magnitude() {
    let mut design = concave_design();
    let before = snapshot(&design, None);
    design.concave_tiers[0].angle_deg = -35.0;
    let rows = compare_rows(&before, &design, None);
    let concave = &rows[design.tiers.len()..];
    check_rows(concave, &[("Groove", Some(0), Some(0), Changed)]);
    assert_eq!(concave[0].badge, "CYL");
    assert_eq!(
        concave[0].old_angle, "42.00\u{b0}",
        "the fixture's Groove is -42"
    );
    assert_eq!(concave[0].new_angle, "35.00\u{b0}");
}

#[test]
fn a_taken_snapshot_still_compares_by_position() {
    let mut session = session(&["P1", "P2"]);
    let before = snapshot(&session.design, Some(solved(&[1.0, 2.0])));
    assert_eq!(before.origin, SnapshotOrigin::Taken);
    // A taken snapshot keeps the positional comparison: the tiers keep their identity and
    // read as moved, not re-paired by name or judged by a lesson's tolerances.
    session.design.tiers.swap(0, 1);
    session.design.tier_ids.swap(0, 1);
    let rows = compare_rows(&before, &session.design, Some(&solved(&[2.0, 1.0])));
    check_rows(
        &rows,
        &[
            ("P2", Some(1), Some(0), Moved),
            ("P1", Some(0), Some(1), Moved),
        ],
    );
    assert_eq!(rows[0].detail, "moved from row 2 to row 1");
}
