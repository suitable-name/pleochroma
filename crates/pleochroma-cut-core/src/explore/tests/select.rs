//! Tests of the selection: admission, identical stones, dominance, the greedy pick, the caps and the
//! order shown. The selection is a pure function of figures, so none of these traces or searches.

use super::utility::healthy_inputs;
use crate::explore::{
    select::{
        BLOCK_SLOTS, Contender, DELTA_COUNT, DESCRIPTOR_LEN, MAX_PER_FAMILY, SelectionRules,
        admitted, cosine, descriptor, figure_deltas, select_paths,
    },
    types::{GuardedFigure, MoveFamily, WeaknessKind},
};

/// A contender with a flat descriptor of its family: crown block, no facet change.
fn contender(
    family: MoveFamily,
    target: WeaknessKind,
    utility: f32,
    planes_hash: u64,
) -> Contender {
    Contender {
        family,
        target,
        utility,
        gain: utility.max(0.0),
        guards: vec![(GuardedFigure::TableUpBrilliance, 0.0)],
        descriptor: descriptor(family, [false, true, false], 0, [0.0; DELTA_COUNT]),
        planes_hash,
    }
}

/// The rules for `max_paths` with the weaknesses of a base that fired S1 then S3.
fn rules(max_paths: usize, order: &[WeaknessKind]) -> SelectionRules<'_> {
    SelectionRules {
        max_paths,
        nothing_fired: false,
        weakness_order: order,
    }
}

const ORDER: [WeaknessKind; 2] = [WeaknessKind::ViewerReflection, WeaknessKind::Static];

#[test]
fn admission_wants_a_positive_utility() {
    let set = [
        contender(MoveFamily::Culet, WeaknessKind::ViewerReflection, 0.4, 1),
        contender(MoveFamily::Table, WeaknessKind::ViewerReflection, 0.0, 2),
        contender(MoveFamily::Split, WeaknessKind::ViewerReflection, -0.3, 3),
    ];
    assert_eq!(admitted(&set, false), vec![0]);
}

#[test]
fn a_control_is_admitted_alone_when_nothing_else_is_positive() {
    let set = [
        contender(MoveFamily::Culet, WeaknessKind::ViewerReflection, -0.2, 1),
        contender(MoveFamily::Pavilion, WeaknessKind::ViewerReflection, 0.0, 2),
        contender(MoveFamily::Crown, WeaknessKind::ViewerReflection, -0.1, 3),
        contender(MoveFamily::Pair, WeaknessKind::ViewerReflection, 0.0, 4),
    ];
    // The best control, the first of equals; neither the worse controls nor the other families.
    assert_eq!(admitted(&set, false), vec![1]);

    let none = [
        contender(
            MoveFamily::Pavilion,
            WeaknessKind::ViewerReflection,
            -0.1,
            1,
        ),
        contender(MoveFamily::Culet, WeaknessKind::ViewerReflection, -0.1, 2),
    ];
    assert_eq!(
        admitted(&none, false),
        [] as [usize; 0],
        "a control that made the design worse is not shown"
    );
}

#[test]
fn a_control_does_not_displace_a_positive_path() {
    let set = [
        contender(MoveFamily::Pavilion, WeaknessKind::ViewerReflection, 0.3, 1),
        contender(MoveFamily::Culet, WeaknessKind::ViewerReflection, 0.1, 2),
    ];
    assert_eq!(admitted(&set, false), vec![0, 1]);
}

#[test]
fn a_run_where_nothing_fired_admits_what_is_not_worse() {
    let set = [
        contender(MoveFamily::Culet, WeaknessKind::ViewerReflection, 0.0, 1),
        contender(MoveFamily::Table, WeaknessKind::ViewerReflection, -0.2, 2),
    ];
    assert_eq!(admitted(&set, true), vec![0]);
    assert!(admitted(&set, false).iter().all(|&at| at != 1));
}

#[test]
fn two_finalists_with_one_stone_show_once_the_better() {
    let set = [
        contender(MoveFamily::Culet, WeaknessKind::ViewerReflection, 0.3, 9),
        contender(MoveFamily::Table, WeaknessKind::ViewerReflection, 0.5, 9),
        contender(MoveFamily::Split, WeaknessKind::ViewerReflection, 0.2, 5),
    ];
    let mut picked = select_paths(&set, &rules(8, &ORDER));
    picked.sort_unstable();
    assert_eq!(picked, vec![1, 2]);
}

#[test]
fn a_finalist_of_the_same_family_that_is_better_everywhere_dominates() {
    let mut better = contender(MoveFamily::Culet, WeaknessKind::ViewerReflection, 0.6, 1);
    better.gain = 0.6;
    let mut worse = contender(MoveFamily::Culet, WeaknessKind::ViewerReflection, 0.4, 2);
    worse.gain = 0.4;
    worse.guards = vec![(GuardedFigure::TableUpBrilliance, 1.5)];
    let mut tradeoff = contender(MoveFamily::Culet, WeaknessKind::ViewerReflection, 0.3, 3);
    tradeoff.gain = 0.3;
    tradeoff.guards = vec![(GuardedFigure::TableUpBrilliance, -2.0)];
    let set = [better, worse, tradeoff];
    let picked = select_paths(&set, &rules(8, &ORDER));
    assert!(picked.contains(&0));
    assert!(
        !picked.contains(&1),
        "better on the gain and on every guard"
    );
    assert!(
        picked.contains(&2),
        "a path that is better on one guarded figure is not dominated"
    );
}

#[test]
fn a_better_path_of_another_family_does_not_dominate() {
    let set = [
        contender(MoveFamily::Culet, WeaknessKind::ViewerReflection, 0.6, 1),
        contender(MoveFamily::Table, WeaknessKind::ViewerReflection, 0.4, 2),
    ];
    assert_eq!(select_paths(&set, &rules(8, &ORDER)).len(), 2);
}

#[test]
fn at_most_two_paths_of_a_family() {
    let mut set = Vec::new();
    for at in 0..4_u64 {
        let mut one = contender(
            MoveFamily::Culet,
            WeaknessKind::ViewerReflection,
            0.01_f32.mul_add(-(at as f32), 0.5),
            at,
        );
        // Each one trades the two guarded figures differently, so none dominates another.
        one.guards = vec![
            (GuardedFigure::TableUpBrilliance, at as f32),
            (GuardedFigure::TableUpWindowing, 3.0 - at as f32),
        ];
        one.gain = 0.5;
        set.push(one);
    }
    let picked = select_paths(&set, &rules(8, &ORDER));
    assert_eq!(picked.len(), MAX_PER_FAMILY, "{picked:?}");
}

#[test]
fn at_most_half_the_paths_address_one_weakness() {
    let families = [
        MoveFamily::Culet,
        MoveFamily::Table,
        MoveFamily::Split,
        MoveFamily::Star,
        MoveFamily::Turn,
        MoveFamily::Merge,
    ];
    let set: Vec<Contender> = families
        .iter()
        .enumerate()
        .map(|(at, &family)| {
            contender(
                family,
                WeaknessKind::ViewerReflection,
                0.01_f32.mul_add(-(at as f32), 0.5),
                at as u64,
            )
        })
        .collect();
    let picked = select_paths(&set, &rules(4, &ORDER));
    assert_eq!(picked.len(), 2, "four paths allow two per weakness");
    let picked = select_paths(&set, &rules(1, &ORDER));
    assert_eq!(picked.len(), 1, "the cap never drops below one");
}

#[test]
fn the_greedy_pick_prefers_a_different_design_to_a_close_copy() {
    let first = contender(MoveFamily::Culet, WeaknessKind::ViewerReflection, 1.0, 1);
    let mut copy = contender(MoveFamily::Culet, WeaknessKind::ViewerReflection, 0.95, 2);
    // Better on one guarded figure, so the first does not dominate it.
    copy.guards = vec![(GuardedFigure::TableUpBrilliance, -0.5)];
    let mut other = contender(MoveFamily::Table, WeaknessKind::ViewerReflection, 0.6, 3);
    other.descriptor = descriptor(
        MoveFamily::Table,
        [true, false, false],
        1,
        [0.0; DELTA_COUNT],
    );
    let set = [first, copy, other];
    // Four paths allow two per weakness. After the first, the copy scores 0.95 - 0.5 * 1.0 = 0.45
    // (its descriptor equals the first's) and the other design 0.6 - 0.5 * 0.0 = 0.6, so the other
    // wins; the weakness cap then stops the copy.
    let picked = select_paths(&set, &rules(4, &ORDER));
    let mut sorted = picked;
    sorted.sort_unstable();
    assert_eq!(sorted, vec![0, 2], "the copy of the first is passed over");
}

#[test]
fn the_paths_are_shown_by_weakness_and_then_by_utility() {
    let set = [
        contender(MoveFamily::Table, WeaknessKind::Static, 0.9, 1),
        contender(MoveFamily::Culet, WeaknessKind::ViewerReflection, 0.2, 2),
        contender(MoveFamily::Split, WeaknessKind::ViewerReflection, 0.5, 3),
        contender(MoveFamily::Star, WeaknessKind::LowContrast, 0.7, 4),
    ];
    let picked = select_paths(&set, &rules(8, &ORDER));
    // S1 first (the base's most severe), best first; then S3; then a weakness the base did not fire.
    assert_eq!(picked, vec![2, 1, 0, 3]);
}

#[test]
fn never_more_than_the_paths_asked_for() {
    let families = MoveFamily::ALL;
    let set: Vec<Contender> = families
        .iter()
        .enumerate()
        .map(|(at, &family)| {
            let targets = [
                WeaknessKind::ViewerReflection,
                WeaknessKind::Static,
                WeaknessKind::OneNoteCenter,
                WeaknessKind::DarkPocket,
            ];
            contender(family, targets[at % targets.len()], 0.4, at as u64)
        })
        .collect();
    for max_paths in [1, 3, 8, 10] {
        let order = [
            WeaknessKind::ViewerReflection,
            WeaknessKind::Static,
            WeaknessKind::OneNoteCenter,
            WeaknessKind::DarkPocket,
        ];
        assert!(select_paths(&set, &rules(max_paths, &order)).len() <= max_paths);
    }
}

#[test]
fn nothing_to_select_is_an_empty_selection() {
    assert_eq!(select_paths(&[], &rules(8, &ORDER)), [] as [usize; 0]);
}

#[test]
fn the_descriptor_holds_the_family_the_blocks_the_facet_sign_and_the_deltas() {
    let deltas = [0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7, 0.8];
    let vector = descriptor(MoveFamily::Star, [true, false, true], -3, deltas);
    assert_eq!(vector.len(), DESCRIPTOR_LEN);
    let families = MoveFamily::ALL.len();
    for (at, held) in vector.iter().enumerate().take(families) {
        let expected = if at == MoveFamily::Star.index() {
            1.0
        } else {
            0.0
        };
        assert!((held - expected).abs() < f32::EPSILON);
    }
    let blocks = &vector[families..families + BLOCK_SLOTS];
    assert_eq!(blocks, &[1.0, 0.0, 1.0]);
    let signs = &vector[families + BLOCK_SLOTS..families + BLOCK_SLOTS + 3];
    assert_eq!(signs, &[1.0, 0.0, 0.0], "fewer facets");
    assert_eq!(&vector[DESCRIPTOR_LEN - DELTA_COUNT..], &deltas);
    let more = descriptor(MoveFamily::Star, [true, false, true], 12, deltas);
    assert_eq!(
        &more[families + BLOCK_SLOTS..families + BLOCK_SLOTS + 3],
        &[0.0, 0.0, 1.0]
    );
}

#[test]
fn cosine_similarity_is_one_for_a_copy_and_zero_for_nothing_shared() {
    let a = descriptor(
        MoveFamily::Culet,
        [true, false, false],
        1,
        [0.0; DELTA_COUNT],
    );
    let b = descriptor(
        MoveFamily::Table,
        [false, true, false],
        -1,
        [0.0; DELTA_COUNT],
    );
    assert!((cosine(&a, &a) - 1.0).abs() < 1e-6);
    assert!(cosine(&a, &b).abs() < 1e-6);
    let zero = [0.0_f32; DESCRIPTOR_LEN];
    assert!(cosine(&a, &zero).abs() < f32::EPSILON);
}

#[test]
fn the_figure_deltas_are_changes_over_their_scales() {
    let base = healthy_inputs().figures;
    let mut moved = base.clone();
    moved.table_up.brilliance_pct += 5.0;
    moved.table_up.windowing_pct -= 4.0;
    moved.tilt_means.brilliance += 10.0;
    moved.pattern.center.observer_pct -= 10.0;
    moved.shape.volumetric_yield = Some(0.45);
    let deltas = figure_deltas(&base, &moved);
    assert!((deltas[0] - 1.0).abs() < 1e-4, "{deltas:?}");
    assert!((deltas[1] + 1.0).abs() < 1e-4);
    assert!((deltas[2] - 2.0).abs() < 1e-4);
    assert!((deltas[3] + 1.0).abs() < 1e-4);
    assert!(
        (deltas[7] + 1.0).abs() < 1e-3,
        "a tenth of the yield is one unit"
    );
    assert!(deltas[4].abs() < 1e-6 && deltas[5].abs() < 1e-6 && deltas[6].abs() < 1e-6);
}
