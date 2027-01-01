use super::*;
use crate::test_support::tier;
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::{
    PickedFacet, PreformSpec, ScheduleMeta, SurfaceFinish, SurfaceGrade, TierFrosting, TierId,
    TierMeetPick, TierSurface, TierTarget,
    design::{ConcaveTool, ToolMotion},
};

use DiffStatus::{Added, Changed, Moved, Removed, Same};

fn design(names: &[&str]) -> Design {
    let mut design = Design::new(
        PreformSpec::block(2.0, 1.0, 4.0),
        ScheduleMeta::standard_round_brilliant(),
        names
            .iter()
            .map(|name| tier(name, 35.0, MeetConstraint::ScaleReference(0.5)))
            .collect(),
    );
    design.ensure_tier_ids();
    design
}

fn concave_design() -> Design {
    let mut design = Design::concave_fixture();
    design.ensure_tier_ids();
    design
}

fn select(before: &Design, order: &[usize]) -> Design {
    let mut after = before.clone();
    after.tiers = order.iter().map(|&i| before.tiers[i].clone()).collect();
    after.tier_ids = order.iter().map(|&i| before.tier_ids[i]).collect();
    after
}

fn flat<'a>(before: &'a Design, after: &'a Design) -> Vec<Comparison<'a, ConstraintTier>> {
    compare_flat(before, None, after, None)
}

type Expected = (Option<usize>, Option<usize>, DiffStatus);

/// Assert the complete ordered result, and independently check coverage on both sides.
fn check<T>(rows: &[Comparison<'_, T>], before: &[T], after: &[T], expected: &[Expected]) {
    let actual: Vec<_> = rows
        .iter()
        .map(|r| (r.before_index, r.after_index, r.status))
        .collect();
    assert_eq!(actual, expected);
    let mut old = Vec::new();
    let mut new = Vec::new();
    for row in rows {
        if let Some(i) = row.before_index {
            old.push(i);
            assert!(
                row.before
                    .is_some_and(|t| std::ptr::eq(t, &raw const before[i]))
            );
        } else {
            assert!(row.before.is_none());
            assert!(row.mast_before.is_none());
        }
        if let Some(i) = row.after_index {
            new.push(i);
            assert!(
                row.after
                    .is_some_and(|t| std::ptr::eq(t, &raw const after[i]))
            );
        } else {
            assert!(row.after.is_none());
            assert!(row.mast_after.is_none());
        }
        if matches!(row.status, Same | Added | Removed) {
            assert_eq!(row.detail, "");
        }
    }
    old.sort_unstable();
    new.sort_unstable();
    assert_eq!(old, (0..before.len()).collect::<Vec<_>>());
    assert_eq!(new, (0..after.len()).collect::<Vec<_>>());
}

fn check_flat(before: &Design, after: &Design, expected: &[Expected]) {
    check(&flat(before, after), &before.tiers, &after.tiers, expected);
}

#[test]
fn head_insert_delete_and_middle_run_cover_both_schedules_once() {
    let all = design(&["A", "B", "C", "D"]);
    let tail = select(&all, &[1, 2, 3]);
    check_flat(
        &tail,
        &all,
        &[
            (None, Some(0), Added),
            (Some(0), Some(1), Moved),
            (Some(1), Some(2), Moved),
            (Some(2), Some(3), Moved),
        ],
    );
    check_flat(
        &all,
        &tail,
        &[
            (Some(0), None, Removed),
            (Some(1), Some(0), Moved),
            (Some(2), Some(1), Moved),
            (Some(3), Some(2), Moved),
        ],
    );
    let ends = select(&all, &[0, 3]);
    check_flat(
        &all,
        &ends,
        &[
            (Some(0), Some(0), Same),
            (Some(1), None, Removed),
            (Some(2), None, Removed),
            (Some(3), Some(1), Moved),
        ],
    );
    let empty = select(&all, &[]);
    check_flat(
        &ends,
        &empty,
        &[(Some(0), None, Removed), (Some(1), None, Removed)],
    );
    check_flat(
        &empty,
        &ends,
        &[(None, Some(0), Added), (None, Some(1), Added)],
    );
}

#[test]
fn deleted_runs_follow_their_old_predecessors_through_a_reorder() {
    let before = design(&["A", "B", "C", "D", "E", "F", "G"]);
    let after = select(&before, &[6, 1, 4]);
    check_flat(
        &before,
        &after,
        &[
            (Some(0), None, Removed),
            (Some(6), Some(0), Moved),
            (Some(1), Some(1), Same),
            (Some(2), None, Removed),
            (Some(3), None, Removed),
            (Some(4), Some(2), Moved),
            (Some(5), None, Removed),
        ],
    );
    let reordered = select(&after, &[2, 0, 1]);
    check_flat(
        &before,
        &reordered,
        &[
            (Some(0), None, Removed),
            (Some(4), Some(0), Moved),
            (Some(5), None, Removed),
            (Some(6), Some(1), Moved),
            (Some(1), Some(2), Moved),
            (Some(2), None, Removed),
            (Some(3), None, Removed),
        ],
    );
}

#[test]
fn repeated_comparisons_cover_every_row_after_each_edit() {
    let pool = design(&["A", "B", "C", "D", "X"]);
    let start = select(&pool, &[0, 1, 2, 3]);
    let mut revised = select(&pool, &[4, 2, 3, 0]);
    revised.tiers[2].name.push('2');
    let shortened = select(&revised, &[1, 3]);
    let mut edited = shortened.clone();
    edited.tiers[0].indices.push(95.0);
    for _ in 0..2 {
        check_flat(
            &start,
            &revised,
            &[
                (None, Some(0), Added),
                (Some(2), Some(1), Moved),
                (Some(3), Some(2), Changed),
                (Some(0), Some(3), Moved),
                (Some(1), None, Removed),
            ],
        );
        check_flat(
            &revised,
            &shortened,
            &[
                (Some(0), None, Removed),
                (Some(1), Some(0), Moved),
                (Some(2), None, Removed),
                (Some(3), Some(1), Moved),
            ],
        );
        check_flat(
            &shortened,
            &edited,
            &[(Some(0), Some(0), Changed), (Some(1), Some(1), Same)],
        );
    }
}

#[test]
fn later_identity_beats_earlier_name_and_position_even_after_rename() {
    let before = design(&["A", "B"]);
    let mut swapped = select(&before, &[1, 0]);
    swapped.tiers[0].name = "A".to_owned();
    check_flat(
        &before,
        &swapped,
        &[(Some(1), Some(0), Changed), (Some(0), Some(1), Moved)],
    );
    assert_eq!(
        flat(&before, &swapped)[0].detail,
        "name, moved from row 2 to row 1"
    );

    let mut after = design(&["A", "renamed", "B"]);
    after.tier_ids = vec![TierId(500), before.tier_ids[0], before.tier_ids[1]];
    check_flat(
        &before,
        &after,
        &[
            (None, Some(0), Added),
            (Some(0), Some(1), Changed),
            (Some(1), Some(2), Moved),
        ],
    );
}

#[test]
fn fallback_reserves_nonblank_names_in_order_before_using_position() {
    let mut before = design(&["A", "A", "B", "C", "  ", ""]);
    let mut after = design(&["B", "A", "A", "renamed", "", "  "]);
    before.tier_ids.clear();
    after.tier_ids.clear();
    check_flat(
        &before,
        &after,
        &[
            (Some(2), Some(0), Moved),
            (Some(0), Some(1), Moved),
            (Some(1), Some(2), Moved),
            (Some(3), Some(3), Changed),
            (Some(4), Some(4), Changed),
            (Some(5), Some(5), Changed),
        ],
    );
    let mut two = design(&["unknown", "B"]);
    let mut reversed = design(&["B", "new"]);
    two.tier_ids.clear();
    reversed.tier_ids.clear();
    check_flat(
        &two,
        &reversed,
        &[
            (Some(0), None, Removed),
            (Some(1), Some(0), Moved),
            (None, Some(1), Added),
        ],
    );
    check_flat(
        &reversed,
        &two,
        &[
            (None, Some(0), Added),
            (Some(0), Some(1), Moved),
            (Some(1), None, Removed),
        ],
    );
}

#[test]
fn duplicate_ids_and_names_do_not_reuse_an_old_row() {
    let mut before = design(&["A", "A", "A"]);
    before.tier_ids = vec![TierId(41), TierId(42), TierId(41)];
    let mut after = design(&["A", "A", "A", "A"]);
    after.tier_ids = vec![TierId(50), TierId(41), TierId(41), TierId(41)];
    check_flat(
        &before,
        &after,
        &[
            (Some(1), Some(0), Moved),
            (Some(0), Some(1), Moved),
            (Some(2), Some(2), Same),
            (None, Some(3), Added),
        ],
    );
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

#[test]
fn mast_and_note_follow_their_own_positions_across_moves_and_absent_sides() {
    let mut before = design(&["A", "B", "C"]);
    let mut after = select(&before, &[2, 0]);
    for (i, note) in ["one", "two", "three"].into_iter().enumerate() {
        before.tier_notes.insert(i, note.to_owned());
    }
    after.tier_notes.insert(0, "three".to_owned());
    after.tier_notes.insert(1, "one".to_owned());
    let was = solved(&[1.0, 2.0, 3.0]);
    let now = solved(&[3.0, 1.0]);
    let rows = compare_flat(&before, Some(&was), &after, Some(&now));
    check(
        &rows,
        &before.tiers,
        &after.tiers,
        &[
            (Some(2), Some(0), Moved),
            (Some(0), Some(1), Moved),
            (Some(1), None, Removed),
        ],
    );
    assert_eq!(rows[0].detail, "moved from row 3 to row 1");
    assert_eq!(
        (rows[0].mast_before, rows[0].mast_after),
        (Some(3.0), Some(3.0))
    );
    assert_eq!(
        (rows[1].mast_before, rows[1].mast_after),
        (Some(1.0), Some(1.0))
    );
    assert_eq!((rows[2].mast_before, rows[2].mast_after), (Some(2.0), None));
    let reverse = compare_flat(&after, Some(&now), &before, Some(&was));
    assert_eq!(reverse[1].status, Added);
    assert_eq!(
        (reverse[1].mast_before, reverse[1].mast_after),
        (None, Some(2.0))
    );
}

#[test]
fn absent_or_wrong_length_solves_are_ignored_on_either_side() {
    let d = design(&["A", "B"]);
    let good = solved(&[1.0, 2.0]);
    let wrong = solved(&[4.0, 5.0, 6.0]);
    for invalid in [None, Some(&wrong[..1]), Some(&wrong[..])] {
        let left = compare_flat(&d, invalid, &d, Some(&good));
        let right = compare_flat(&d, Some(&good), &d, invalid);
        for (i, row) in good.iter().enumerate() {
            assert_eq!(left[i].status, Same);
            assert_eq!(right[i].status, Same);
            assert_eq!(
                (left[i].mast_before, left[i].mast_after),
                (None, Some(row.mast))
            );
            assert_eq!(
                (right[i].mast_before, right[i].mast_after),
                (Some(row.mast), None)
            );
        }
    }
}

#[test]
fn failed_and_nonfinite_masts_do_not_hide_valid_neighbors() {
    let d = design(&["A", "B", "C", "D"]);
    let good = solved(&[1.0; 4]);
    let mut partial = solved(&[2.0, f64::NAN, f64::INFINITY, 4.0]);
    partial[0].strategy = SolveStrategy::Failed;
    let left = compare_flat(&d, Some(&partial), &d, Some(&good));
    let right = compare_flat(&d, Some(&good), &d, Some(&partial));
    for (a, b) in left.iter().zip(&right).take(3) {
        assert_eq!(
            (a.status, a.mast_before, a.mast_after),
            (Same, None, Some(1.0))
        );
        assert_eq!(
            (b.status, b.mast_before, b.mast_after),
            (Same, Some(1.0), None)
        );
    }
    assert_eq!((left[3].status, left[3].mast_before), (Changed, Some(4.0)));
    assert_eq!((right[3].status, right[3].mast_after), (Changed, Some(4.0)));
}

#[test]
fn angle_and_mast_tolerances_include_the_boundary_even_when_moved() {
    let mut before = design(&["A", "B"]);
    before.tiers[0].angle_deg = 0.0;
    let was = solved(&[0.0, 2.0]);
    for moved in [false, true] {
        let i = usize::from(moved);
        let mut after = select(&before, &[i, 1 - i]);
        let mut now = solved(&[2.0, 2.0]);
        now[i].mast = 9e-5;
        let small = compare_flat(&before, Some(&was), &after, Some(&now));
        assert_eq!(small[i].status, if moved { Moved } else { Same });
        now[i].mast = -1e-4;
        after.tiers[i].angle_deg = 1e-9;
        let rows = compare_flat(&before, Some(&was), &after, Some(&now));
        assert_eq!(rows[i].status, if moved { Moved } else { Same });
        assert!(!rows[i].angle_changed);
        now[i].mast = -1.00001e-4;
        let rows = compare_flat(&before, Some(&was), &after, Some(&now));
        assert_eq!(rows[i].status, Changed);
        assert_eq!(
            rows[i].detail,
            if moved {
                "mast, moved from row 1 to row 2"
            } else {
                "mast"
            }
        );
        after.tiers[i].angle_deg = 1.00001e-9;
        assert!(flat(&before, &after)[i].angle_changed);
    }
}

#[test]
fn both_families_flag_nonfinite_angle_edits_in_either_direction() {
    let mut before = concave_design();
    before.tiers[0].angle_deg = 35.0;
    before.concave_tiers[0].angle_deg = 35.0;
    for (angle, status) in [
        (35.0, Same),
        (35.0 + 1e-10, Same),
        (36.0, Changed),
        (f64::NAN, Changed),
        (f64::INFINITY, Changed),
    ] {
        let mut after = before.clone();
        after.tiers[0].angle_deg = angle;
        after.concave_tiers[0].angle_deg = angle;
        for (a, b) in [(&before, &after), (&after, &before)] {
            let flats = flat(a, b);
            let concaves = compare_concave(a, b);
            let expected = if status == Changed { "angle" } else { "" };
            assert_eq!(flats[0].status, status);
            assert_eq!(flats[0].detail, expected);
            assert_eq!(concaves[0].status, status);
            assert_eq!(concaves[0].detail, expected);
        }
    }
}

fn add_relation(d: &mut Design, i: usize) {
    let Ok(relation) = d.parse_relation("C1 + 6.5") else {
        panic!("the fixture has a C1 tier");
    };
    d.tier_relations.insert(d.tier_ids[i], relation);
}

fn add_pick(d: &mut Design, i: usize) {
    let facet = |position: usize| PickedFacet {
        tier: d.tier_ids[position],
        index: 0.0,
    };
    let pick = TierMeetPick {
        facets: [facet(0), facet(2), facet(3)],
    };
    d.tier_meet_picks.insert(d.tier_ids[i], pick);
}

type FlatEdit = (&'static str, fn(&mut Design, usize));

const FLAT_EDITS: &[FlatEdit] = &[
    ("angle", |d, i| d.tiers[i].angle_deg += 1.0),
    ("indices", |d, i| d.tiers[i].indices.push(95.0)),
    ("meets", |d, i| {
        d.tiers[i].constraint = MeetConstraint::MeetExisting;
    }),
    ("imported meet", |d, i| {
        d.tiers[i].imported_meet = Some(MeetConstraint::MeetExisting);
    }),
    ("name", |d, i| d.tiers[i].name.push('a')),
    ("note", |d, i| {
        d.tier_notes.insert(i, "check corner".to_owned());
    }),
    ("original notes", |d, i| {
        d.tiers[i].original_notes = Some("Cut to TCP".to_owned());
    }),
    ("detached facets", |d, i| d.tiers[i].detached.push(24.0)),
    ("cheater", |d, i| {
        d.cheater_offsets_deg.insert(i, 0.5);
    }),
    ("frosting", |d, i| {
        d.tier_frosting.insert(d.tier_ids[i], TierFrosting::Tier);
    }),
    ("target", |d, i| {
        d.tier_targets
            .insert(d.tier_ids[i], TierTarget::DepthMm(1.0));
    }),
    ("relation", add_relation),
    ("surface finish", |d, i| {
        let surface = TierSurface::of_tier(SurfaceFinish::of_grade(SurfaceGrade::Prepolish));
        d.tier_surfaces.insert(d.tier_ids[i], surface);
    }),
    ("meet point", add_pick),
];

#[test]
fn each_flat_field_changes_its_own_row_at_rest_and_after_a_move() {
    let before = design(&["C1", "C2", "C3", "C4", "C5"]);
    for &(label, edit) in FLAT_EDITS {
        let mut edited = before.clone();
        edit(&mut edited, 1);
        for moved in [false, true] {
            let mut after = before.clone();
            let index = if moved { 4 } else { 1 };
            after.tiers.swap(1, index);
            after.tier_ids.swap(1, index);
            edit(&mut after, index);
            let rows = flat(&before, &after);
            let row = &rows[index];
            assert_eq!(row.before_index, Some(1), "{label}");
            assert_eq!(row.status, Changed, "{label}");
            let suffix = if moved {
                ", moved from row 2 to row 5"
            } else {
                ""
            };
            assert_eq!(row.detail, format!("{label}{suffix}"));
            assert_eq!(row.angle_changed, label == "angle");
            assert_eq!(row.indices_changed, label == "indices");
            assert_eq!(rows.iter().filter(|r| r.status == Changed).count(), 1);
            // The very same edit in both positions leaves only the move.
            let shared = flat(&edited, &after);
            assert_eq!(
                shared[index].status,
                if moved { Moved } else { Same },
                "{label}"
            );
            assert!(shared.iter().all(|r| matches!(r.status, Moved | Same)));
            assert_eq!(flat(&after, &before)[1].status, Changed);
        }
    }
}

#[test]
fn id_bookkeeping_does_not_count_as_an_edit_and_details_have_a_stable_order() {
    let mut before = design(&["C1", "C2", "C3", "C4", "C5"]);
    let mut after = before.clone();
    after.tier_ids[1] = TierId(450);
    after.next_tier_id = 451;
    before
        .tier_frosting
        .insert(before.tier_ids[1], TierFrosting::Tier);
    after
        .tier_frosting
        .insert(after.tier_ids[1], TierFrosting::Tier);
    assert!(flat(&before, &after).iter().all(|row| row.status == Same));
    after.cheater_offsets_deg.insert(1, -0.5);
    after.tier_notes.insert(1, "check again".to_owned());
    assert_eq!(flat(&before, &after)[1].detail, "note, cheater");

    let mut combined = select(&before, &[0, 4, 2, 3, 1]);
    combined.tier_frosting.clear();
    for &(label, edit) in FLAT_EDITS.iter().rev() {
        if label != "frosting" {
            edit(&mut combined, 4);
        }
    }
    let old = solved(&[1.0; 5]);
    let new = solved(&[1.0, 1.0, 1.0, 1.0, 2.0]);
    let rows = compare_flat(&before, Some(&old), &combined, Some(&new));
    assert_eq!(
        rows[4].detail,
        "angle, indices, mast, meets, imported meet, name, note, original notes, detached facets, \
         cheater, frosting, target, relation, surface finish, meet point, moved from row 2 to row 5"
    );
}

#[test]
fn concave_moves_and_removals_use_ids_then_position_without_name_matching() {
    let mut before = concave_design();
    let mut extra = before.concave_tiers[0].clone();
    extra.name = "Third".to_owned();
    before.concave_tiers.push(extra);
    before.concave_tier_ids.push(TierId(500));
    let mut after = before.clone();
    after.concave_tiers.remove(1);
    after.concave_tier_ids.remove(1);
    after.concave_tiers.swap(0, 1);
    after.concave_tier_ids.swap(0, 1);
    let rows = compare_concave(&before, &after);
    check(
        &rows,
        &before.concave_tiers,
        &after.concave_tiers,
        &[
            (Some(2), Some(0), Moved),
            (Some(0), Some(1), Moved),
            (Some(1), None, Removed),
        ],
    );
    assert!(
        rows.iter()
            .all(|r| r.mast_before.is_none() && r.mast_after.is_none())
    );
    let reverse = compare_concave(&after, &before);
    check(
        &reverse,
        &after.concave_tiers,
        &before.concave_tiers,
        &[
            (Some(1), Some(0), Moved),
            (None, Some(1), Added),
            (Some(0), Some(2), Moved),
        ],
    );
    before.concave_tier_ids.clear();
    after.concave_tier_ids.clear();
    let fallback = compare_concave(&before, &after);
    check(
        &fallback,
        &before.concave_tiers,
        &after.concave_tiers,
        &[
            (Some(0), Some(0), Changed),
            (Some(1), Some(1), Changed),
            (Some(2), None, Removed),
        ],
    );
    assert_eq!(fallback[0].detail, "name");
}

type ConcaveEdit = (&'static str, fn(&mut ConcaveTier));

#[test]
fn each_concave_field_beats_moved_and_an_unchanged_pair_is_retained() {
    let mut before = concave_design();
    before.concave_tiers[0].motion = ToolMotion::Plunge;
    before.concave_tiers[0].tool_angle_deg = None;
    let edits: &[ConcaveEdit] = &[
        ("angle", |t| t.angle_deg += 1.0),
        ("indices", |t| t.indices.push(11.0)),
        ("name", |t| t.name.push('a')),
        ("instructions", |t| t.instructions.push('x')),
        ("tool", |t| t.tool = ConcaveTool::Cone),
        ("tool azimuth", |t| t.tool_azimuth_deg += 0.25),
        ("displacement", |t| t.displacement[1] += 0.01),
        ("tool diameter", |t| t.diameter_ratio += 0.05),
        ("tool angle", |t| t.tool_angle_deg = Some(60.0)),
        ("motion", |t| t.motion = ToolMotion::Reciprocating),
    ];
    for &(label, edit) in edits {
        for index in [0, 1] {
            let mut after = before.clone();
            after.concave_tiers.swap(0, index);
            after.concave_tier_ids.swap(0, index);
            edit(&mut after.concave_tiers[index]);
            let rows = compare_concave(&before, &after);
            assert_eq!(rows.len(), 2);
            assert_eq!(rows[index].status, Changed, "{label}");
            let suffix = if index == 1 {
                ", moved from row 1 to row 2"
            } else {
                ""
            };
            assert_eq!(rows[index].detail, format!("{label}{suffix}"));
            assert_eq!(
                rows[1 - index].status,
                if index == 1 { Moved } else { Same }
            );
        }
    }
}

#[test]
fn every_badge_has_its_own_word() {
    let badges = [
        (Added, "Added"),
        (Removed, "Removed"),
        (Changed, "Changed"),
        (Moved, "Moved"),
        (Same, "Same"),
    ];
    for (position, (status, label)) in badges.into_iter().enumerate() {
        assert_eq!(status.label(), label);
        assert!(
            badges[position + 1..]
                .iter()
                .all(|&(_, other)| other != label),
            "{label} is used twice"
        );
    }
}

/// The same facets in another order are no change, for the indices and the detached
/// set alike; a set that really differs still reads Changed.
#[test]
fn the_same_facets_in_another_order_read_same_and_a_different_set_reads_changed() {
    let mut before = design(&["a", "b"]);
    before.tiers[1].indices = vec![0.0, 24.0, 48.0];
    before.tiers[1].detached = vec![12.0, 36.0];
    let mut after = before.clone();
    after.tiers[1].indices = vec![48.0, 0.0, 24.0];
    after.tiers[1].detached = vec![36.0, 12.0];
    let rows = flat(&before, &after);
    assert_eq!(rows[1].status, Same);
    assert!(!rows[1].indices_changed);
    assert_eq!(rows[1].detail, "");

    after.tiers[1].indices = vec![0.0, 24.0, 47.0];
    let rows = flat(&before, &after);
    assert_eq!(rows[1].status, Changed);
    assert!(rows[1].indices_changed);
    assert_eq!(rows[1].detail, "indices");

    after.tiers[1].indices = vec![48.0, 0.0, 24.0];
    after.tiers[1].detached = vec![36.0, 13.0];
    let rows = flat(&before, &after);
    assert_eq!(rows[1].status, Changed);
    assert_eq!(rows[1].detail, "detached facets");
}
