//! The guards of the pattern figures, on stacks built by hand.

use super::{super::pattern_figures::dark_pocket_pct, *};

/// A cell with the given state, path and (for a cell with an upward exit) a straight-up exit.
fn hand_cell(state: CellState, path: u32) -> PatternCell {
    let upward = matches!(
        state,
        CellState::Lit | CellState::Observer | CellState::Unlit
    );
    PatternCell {
        state,
        zone: if upward { [0.0, 0.0, 1.0] } else { [0.0; 3] },
        exit: upward.then_some([0.0, 1.0, 0.0]),
        path: upward.then_some(path),
    }
}

/// A 4 x 4 stack, every cell center, one pose per state map (`state(row, col)` and the path).
fn hand_stack(poses: &[&dyn Fn(usize, usize) -> (CellState, u32)]) -> PatternStack {
    PatternStack {
        grid: 4,
        region: vec![REGION_CENTER; 16],
        poses: poses
            .iter()
            .map(|pose| PatternPose {
                cells: (0..16)
                    .map(|index| {
                        let (state, path) = pose(index / 4, index % 4);
                        hand_cell(state, path)
                    })
                    .collect(),
            })
            .collect(),
    }
}

/// Fails when a dark cell without a light path through the stone counts as a virtual facet
/// or enters the zone means.
#[test]
fn a_cell_without_a_main_leaf_is_no_virtual_facet() {
    let observer = |_: usize, _: usize| (CellState::Observer, 1);
    let mut stack = hand_stack(&[&observer]);
    let with_exit = pattern_figures(&stack).face;
    assert_eq!(with_exit.virtual_facets, 1);
    assert_eq!(with_exit.zone_pct, [0.0, 0.0, 100.0]);

    for cell in &mut stack.poses[0].cells {
        (cell.zone, cell.exit, cell.path) = ([0.0; 3], None, None);
    }
    let without = pattern_figures(&stack).face;
    assert_eq!(without.observer_pct, 100.0);
    assert_eq!(without.virtual_facets, 0);
    assert_eq!(without.grain_pct, 0.0);
    assert_eq!(without.zone_pct, [0.0; 3]);
}

#[test]
fn a_leak_cell_is_neither_a_flash_nor_an_edge() {
    let lit = |_: usize, _: usize| (CellState::Lit, 1);
    let leak = |_: usize, _: usize| (CellState::Leak, 2);
    let unlit = |_: usize, _: usize| (CellState::Unlit, 2);
    let checker_leak = |row: usize, col: usize| {
        if (row + col).is_multiple_of(2) {
            (CellState::Lit, 1)
        } else {
            (CellState::Leak, 2)
        }
    };
    let checker_unlit = |row: usize, col: usize| {
        if (row + col).is_multiple_of(2) {
            (CellState::Lit, 1)
        } else {
            (CellState::Unlit, 2)
        }
    };

    let into_leak = pattern_figures(&hand_stack(&[&lit, &leak])).face;
    assert_eq!(into_leak.flip_pct, 0.0);
    assert_eq!(into_leak.edge_pct, 0.0);

    let into_unlit = pattern_figures(&hand_stack(&[&lit, &unlit])).face;
    assert_eq!(into_unlit.flip_pct, 100.0);

    let leak_checker = pattern_figures(&hand_stack(&[&lit, &checker_leak])).face;
    assert_eq!(leak_checker.edge_pct, 0.0);
    assert_eq!(leak_checker.flip_pct, 0.0);

    // Table-up all lit has no edge, the checker of lit and unlit has an edge on every pair.
    let unlit_checker = pattern_figures(&hand_stack(&[&lit, &checker_unlit])).face;
    assert_eq!(unlit_checker.edge_pct, 50.0);
    assert_eq!(unlit_checker.flip_pct, 50.0);
}

#[test]
fn the_static_share_counts_cells_that_never_change() {
    let lit = |_: usize, _: usize| (CellState::Lit, 1);
    let half_dark = |_: usize, col: usize| {
        if col < 2 {
            (CellState::Lit, 1)
        } else {
            (CellState::Unlit, 1)
        }
    };
    assert_eq!(
        pattern_figures(&hand_stack(&[&lit, &lit])).face.static_pct,
        100.0
    );
    let mixed = pattern_figures(&hand_stack(&[&lit, &half_dark])).face;
    assert_eq!(mixed.static_pct, 50.0);
    assert_eq!(mixed.flip_pct, 50.0);
}

#[test]
fn virtual_facets_are_the_connected_same_path_groups() {
    let two_paths = |_: usize, col: usize| (CellState::Lit, if col < 2 { 7 } else { 9 });
    let figures = pattern_figures(&hand_stack(&[&two_paths])).face;
    assert_eq!(figures.virtual_facets, 2);
    // Two groups of eight cells over a face of sixteen: each is half of the face.
    assert_eq!(figures.grain_pct, 50.0);
    assert_eq!(figures.direction_spread_deg, 0.0);
    assert_eq!(figures.lit_pct, 100.0);
    assert_eq!(figures.overhead_contrast, 0.0);
}

/// An unknown region code makes the stack inconsistent: all-zero figures, no pocket. A request
/// for a pocket in at least 0 poses counts as 1, so an all-lit stack has none.
#[test]
fn an_unknown_region_code_and_a_zero_pose_count_are_guarded() {
    let lit = |_: usize, _: usize| (CellState::Lit, 1);
    let mut stack = hand_stack(&[&lit, &lit]);
    assert_eq!(dark_pocket_pct(&stack, 0), 0.0);
    stack.region[3] = REGION_RIM + 1;
    assert_eq!(pattern_figures(&stack), PatternFigures::default());
    assert_eq!(dark_pocket_pct(&stack, 1), 0.0);
}

#[test]
fn a_dark_pocket_is_the_largest_group_dark_in_enough_poses() {
    let pocket = |row: usize, col: usize| {
        if row < 2 && col < 2 {
            (CellState::Unlit, 1)
        } else {
            (CellState::Lit, 1)
        }
    };
    let window = |row: usize, col: usize| {
        if row < 2 && col < 2 {
            (CellState::Leak, 1)
        } else {
            (CellState::Lit, 1)
        }
    };
    let stack = hand_stack(&[&pocket, &pocket]);
    assert_eq!(dark_pocket_pct(&stack, 2), 25.0);
    assert_eq!(dark_pocket_pct(&stack, 3), 0.0);
    assert_eq!(dark_pocket_pct(&hand_stack(&[&window, &window]), 2), 0.0);
}
