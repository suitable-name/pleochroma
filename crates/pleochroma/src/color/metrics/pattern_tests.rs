//! Tests of the pattern stack and its figures (blueprint 7.6, "Metrics").
//!
//! The stack tests trace a few small grids of the standard round brilliant and the emerald cut;
//! the guard tests build tiny stacks by hand, so the figures are checked against numbers that
//! can be counted on one's fingers.

use std::{
    f32::consts::FRAC_PI_2,
    sync::atomic::{AtomicUsize, Ordering},
};

use glam::Vec3;

use super::{
    FinishedStone, evaluate_gem_optical_metrics_finished,
    pattern::{
        CellState, MAX_PATTERN_GRID, PatternCell, PatternPose, PatternRequest, PatternStack,
        REGION_CENTER, REGION_MID, REGION_OFF_STONE, REGION_RIM, evaluate_pattern_stack_finished,
    },
    pattern_figures::{PatternFigures, dark_pocket_pct, pattern_figures},
};
use crate::{
    geometry::{cuts::StandardGemCuts, plane::GpuFacetPlane, tool::StoneGeometry},
    optics::{
        materials::GemMaterial,
        raytracer::{EnvironmentSource, LightingPreset},
    },
};

/// How far the `Lit` share of the center rays may stand from the fan's brilliance: a start value
/// until the calibration (the two measure different samples of the face).
const LIT_BAND_PCT: f32 = 12.0;

/// How far two figures of a stone and of the same stone turned a quarter may stand apart.
const TURN_BAND_PCT: f32 = 1.5;

/// The share of on-stone cells of a symmetry check that may differ from their image by more than
/// one cell.
const SYMMETRY_SLACK: f64 = 0.03;

/// A light that is the same from every side, so a quarter turn of the stone changes nothing.
const fn round_light() -> EnvironmentSource<'static> {
    LightingPreset::IsoHemisphere.studio(1.0, 0.85, 0.95)
}

/// The key-and-ring light the other metric tests run under.
const fn ring_light() -> EnvironmentSource<'static> {
    LightingPreset::RingLights.studio(1.0, 0.85, 0.95)
}

/// A request for the table-up pose only.
const fn table_up_only(grid: u16) -> PatternRequest {
    PatternRequest {
        grid,
        rock_deg: [0.0; 3],
        rock_axes_deg: [0.0, 90.0],
        half_cell_shift: false,
    }
}

/// The stack of `planes` under `environment`; nothing cancels it.
fn stack_of(
    planes: &[GpuFacetPlane],
    material: &GemMaterial,
    environment: EnvironmentSource<'_>,
    request: &PatternRequest,
    threads: Option<usize>,
) -> PatternStack {
    evaluate_pattern_stack_finished(
        FinishedStone::polished(StoneGeometry::planes_only(planes)),
        material,
        environment,
        request,
        threads,
        &|| false,
    )
    .expect("a stack nothing cancels is complete")
}

/// The planes turned a quarter about the vertical axis.
fn turned_quarter(planes: &[GpuFacetPlane]) -> Vec<GpuFacetPlane> {
    planes
        .iter()
        .map(|plane| {
            let [x, y, z] = plane.normal;
            GpuFacetPlane::new(Vec3::new(z, y, -x), plane.d)
        })
        .collect()
}

/// The cell `(row, col)` mapped by symmetry `which` (0 to 7) of the square of side `side`.
const fn symmetric_cell(which: usize, row: usize, col: usize, side: usize) -> (usize, usize) {
    let last = side - 1;
    match which {
        0 => (row, col),
        1 => (col, last - row),
        2 => (last - row, last - col),
        3 => (last - col, row),
        4 => (row, last - col),
        5 => (last - row, col),
        6 => (col, row),
        _ => (last - col, last - row),
    }
}

/// Whether some cell within one cell of `(row, col)` has `state` in `pose`.
fn state_within_one_cell(
    pose: &PatternPose,
    side: usize,
    (row, col): (usize, usize),
    state: CellState,
) -> bool {
    (row.saturating_sub(1)..=(row + 1).min(side - 1)).any(|near_row| {
        (col.saturating_sub(1)..=(col + 1).min(side - 1))
            .any(|near_col| pose.cells[near_row * side + near_col].state == state)
    })
}

#[test]
fn the_requests_have_the_poses_the_blueprint_names() {
    assert_eq!(PatternRequest::rock().pose_count(), 13);
    assert_eq!(PatternRequest::screening().pose_count(), 5);
    assert_eq!(PatternRequest::second_grid().pose_count(), 13);
    assert_eq!(table_up_only(40).pose_count(), 1);
    assert!(PatternRequest::second_grid().half_cell_shift);
    assert!(!PatternRequest::rock().half_cell_shift);

    let planes = StandardGemCuts::standard_round_brilliant();
    let request = PatternRequest::screening();
    let stack = stack_of(
        &planes,
        &GemMaterial::diamond(),
        ring_light(),
        &request,
        Some(2),
    );
    assert_eq!(stack.grid, request.grid);
    assert_eq!(stack.poses.len(), request.pose_count());
    let cells = usize::from(request.grid) * usize::from(request.grid);
    assert_eq!(stack.region.len(), cells);
    assert!(stack.poses.iter().all(|pose| pose.cells.len() == cells));
}

/// The table-up map of the standard round brilliant is symmetric under the eight turns and
/// mirrors of the grid, within one cell.
#[test]
fn the_table_up_map_has_eight_fold_symmetry() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let request = table_up_only(64);
    let stack = stack_of(
        &planes,
        &GemMaterial::diamond(),
        round_light(),
        &request,
        None,
    );
    let side = usize::from(stack.grid);
    let pose = &stack.poses[0];
    let on_stone = stack
        .region
        .iter()
        .filter(|&&region| region != REGION_OFF_STONE)
        .count();
    assert!(on_stone > 0);
    for which in 0..8 {
        let mut apart = 0_usize;
        for row in 0..side {
            for col in 0..side {
                let cell = &pose.cells[row * side + col];
                if cell.state == CellState::Miss {
                    continue;
                }
                let image = symmetric_cell(which, row, col, side);
                if !state_within_one_cell(pose, side, image, cell.state) {
                    apart += 1;
                }
            }
        }
        assert!(
            (apart as f64) <= SYMMETRY_SLACK * on_stone as f64,
            "symmetry {which}: {apart} of {on_stone} cells differ from their image"
        );
    }
}

/// Every on-stone cell is in exactly one of the three regions, the regions grow outward, and the
/// off-stone cells are exactly the misses of table-up.
#[test]
fn the_regions_partition_the_on_stone_cells() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let stack = stack_of(
        &planes,
        &GemMaterial::diamond(),
        ring_light(),
        &table_up_only(40),
        None,
    );
    let mut counts = [0_usize; 4];
    for (&region, cell) in stack.region.iter().zip(&stack.poses[0].cells) {
        assert!(region <= REGION_RIM);
        counts[usize::from(region)] += 1;
        assert_eq!(region == REGION_OFF_STONE, cell.state == CellState::Miss);
    }
    let [off, center, mid, rim] = counts;
    assert_eq!(
        off + center + mid + rim,
        stack.region.len(),
        "every cell has a region"
    );
    assert!(center > 0 && center < mid && mid < rim, "{counts:?}");
    assert_eq!(REGION_CENTER, 1);
    assert_eq!(REGION_MID, 2);
}

/// The Lit, Observer and Dark shares of every region and of the face add up to 100.
#[test]
fn the_state_shares_add_up_to_one_hundred() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let stack = stack_of(
        &planes,
        &GemMaterial::diamond(),
        ring_light(),
        &PatternRequest::screening(),
        None,
    );
    let figures = pattern_figures(&stack);
    for (name, region) in [
        ("center", figures.center),
        ("mid", figures.mid),
        ("rim", figures.rim),
        ("face", figures.face),
    ] {
        let sum = region.lit_pct + region.observer_pct + region.dark_pct;
        assert!((sum - 100.0).abs() < 1e-3, "{name}: {sum}");
        assert!((0.0..=100.0).contains(&region.static_pct), "{name}");
        assert!((0.0..=100.0).contains(&region.flip_pct), "{name}");
        assert!((0.0..=100.0).contains(&region.edge_pct), "{name}");
        assert!((0.0..=1.0).contains(&region.zone_evenness), "{name}");
    }
}

/// The `Lit` share of table-up on grid 64 stays within a band of the fan's brilliance on five
/// stones (two cuts, three materials).
#[test]
fn the_lit_share_agrees_with_the_brilliance_within_a_band() {
    let round = StandardGemCuts::standard_round_brilliant();
    let emerald = StandardGemCuts::emerald_cut();
    let stones = [
        (&round, GemMaterial::diamond()),
        (&round, GemMaterial::sapphire()),
        (&round, GemMaterial::emerald()),
        (&emerald, GemMaterial::diamond()),
        (&emerald, GemMaterial::ruby()),
    ];
    for (planes, material) in stones {
        let stone = FinishedStone::polished(StoneGeometry::planes_only(planes));
        let brilliance =
            evaluate_gem_optical_metrics_finished(stone, &material, 0.0, FRAC_PI_2, ring_light())
                .brilliance_pct;
        let stack = stack_of(planes, &material, ring_light(), &table_up_only(64), None);
        let lit = pattern_figures(&stack).face.lit_pct;
        assert!(
            (lit - brilliance).abs() <= LIT_BAND_PCT,
            "{}: lit {lit}, brilliance {brilliance}",
            material.name
        );
    }
}

/// A stone turned a quarter about its axis gives the same figures, within a small band.
#[test]
fn a_quarter_turn_of_the_stone_leaves_the_figures_alone() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let turned = turned_quarter(&planes);
    let material = GemMaterial::diamond();
    let request = PatternRequest::screening();
    let figures = |planes: &[GpuFacetPlane]| -> PatternFigures {
        pattern_figures(&stack_of(planes, &material, round_light(), &request, None))
    };
    let (before, after) = (figures(planes.as_slice()), figures(turned.as_slice()));
    for (name, one, other) in [
        ("face", before.face, after.face),
        ("center", before.center, after.center),
    ] {
        for (label, left, right) in [
            ("lit", one.lit_pct, other.lit_pct),
            ("observer", one.observer_pct, other.observer_pct),
            ("dark", one.dark_pct, other.dark_pct),
            ("static", one.static_pct, other.static_pct),
            ("flip", one.flip_pct, other.flip_pct),
            ("edge", one.edge_pct, other.edge_pct),
        ] {
            assert!(
                (left - right).abs() <= TURN_BAND_PCT,
                "{name} {label}: {left} against {right}"
            );
        }
    }
}

/// The same request twice, and on one thread and on eight, gives equal stacks.
#[test]
fn the_stack_does_not_depend_on_the_run_or_the_thread_count() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::sapphire();
    let request = PatternRequest::screening();
    let run =
        |threads: Option<usize>| stack_of(&planes, &material, ring_light(), &request, threads);
    let once = run(Some(1));
    assert_eq!(once, run(Some(1)));
    assert_eq!(once, run(Some(8)));
    assert_eq!(pattern_figures(&once), pattern_figures(&run(Some(8))));
}

/// A hook that answers `true` stops the stack: at once, and in a later pose.
#[test]
fn a_cancel_returns_none() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let stone = FinishedStone::polished(StoneGeometry::planes_only(&planes));
    let request = PatternRequest::screening();
    let at_once =
        evaluate_pattern_stack_finished(stone, &material, ring_light(), &request, Some(2), &|| {
            true
        });
    assert!(at_once.is_none());

    let asked = AtomicUsize::new(0);
    let later =
        evaluate_pattern_stack_finished(stone, &material, ring_light(), &request, Some(1), &|| {
            asked.fetch_add(1, Ordering::SeqCst) >= 30
        });
    assert!(later.is_none());
    assert!(
        asked.load(Ordering::SeqCst) >= 31,
        "the hook ran before it stopped the stack"
    );
}

/// A stone with no planes gives a stack of misses rather than a cancel.
#[test]
fn a_stone_without_planes_gives_misses() {
    let request = PatternRequest::screening();
    let stack = stack_of(&[], &GemMaterial::diamond(), ring_light(), &request, None);
    assert_eq!(stack.poses.len(), request.pose_count());
    assert!(
        stack
            .region
            .iter()
            .all(|&region| region == REGION_OFF_STONE)
    );
    assert!(
        stack
            .poses
            .iter()
            .flat_map(|pose| &pose.cells)
            .all(|cell| cell.state == CellState::Miss)
    );
    assert_eq!(pattern_figures(&stack), PatternFigures::default());
}

/// The grid side is clamped to `1..=MAX_PATTERN_GRID` everywhere it is read.
#[test]
fn the_grid_side_is_clamped() {
    assert_eq!(table_up_only(0).side(), 1);
    assert_eq!(table_up_only(64).side(), 64);
    assert_eq!(table_up_only(MAX_PATTERN_GRID).side(), MAX_PATTERN_GRID);
    assert_eq!(table_up_only(u16::MAX).side(), MAX_PATTERN_GRID);

    let huge = stack_of(
        &[],
        &GemMaterial::diamond(),
        ring_light(),
        &table_up_only(u16::MAX),
        None,
    );
    assert_eq!(huge.grid, MAX_PATTERN_GRID);
    let cells = usize::from(MAX_PATTERN_GRID) * usize::from(MAX_PATTERN_GRID);
    assert_eq!(huge.region.len(), cells);
    assert!(huge.poses.iter().all(|pose| pose.cells.len() == cells));

    let planes = StandardGemCuts::standard_round_brilliant();
    let zero = stack_of(
        &planes,
        &GemMaterial::diamond(),
        ring_light(),
        &table_up_only(0),
        None,
    );
    assert_eq!(zero.grid, 1);
    assert_eq!(zero.region.len(), 1);
    assert_eq!(zero.poses[0].cells.len(), 1);
}

/// An anisotropic stone's pattern is its ordinary-mode classification: it does not depend on the
/// optic axis, which only the extraordinary mode reads.
#[test]
fn an_anisotropic_stones_pattern_is_the_ordinary_mode_alone() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let along_y = GemMaterial::sapphire();
    let mut along_x = along_y.clone();
    along_x.c_axis = Vec3::X;
    let request = PatternRequest::screening();
    let first = stack_of(&planes, &along_y, ring_light(), &request, Some(2));
    let second = stack_of(&planes, &along_x, ring_light(), &request, Some(2));
    assert_eq!(first, second);
}

// The guards below use stacks built by hand.

/// A cell with the given state, path and (for a lit cell) a straight-up exit.
fn hand_cell(state: CellState, path: u32) -> PatternCell {
    let upward = matches!(
        state,
        CellState::Lit | CellState::Observer | CellState::Unlit
    );
    PatternCell {
        state,
        zone: if upward { [0.0, 0.0, 1.0] } else { [0.0; 3] },
        exit: if upward { [0.0, 1.0, 0.0] } else { [0.0; 3] },
        path,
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
