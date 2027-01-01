//! Tests of the pattern stack and its figures.
//!
//! The stack tests trace a few small grids of the standard round brilliant and of the two exact
//! stones of the ledger tests, the Plate and the Roof, whose light is followed by hand; the
//! guard tests (`guards`) build tiny stacks by hand, so the figures are checked against numbers
//! that can be counted on one's fingers.

use std::sync::atomic::{AtomicUsize, Ordering};

use glam::Vec3;
use pleochroma_vault::test_designs::TestDesign;

use super::{
    FinishedStone, STANDARD_HEAD_DEG,
    ledger::{
        AppearanceSink, CellRecord, FACET_PASSES, Head, Leaf, LeafKind, Ledger, LedgerSink,
        PoseFrame, Sky, facet_entry, path_events,
        test_stones::{library, plate, roof},
        trace_anchored_ledger, trace_pose_ledger,
    },
    pattern::{
        CellState, MAX_PATTERN_GRID, PATTERN_MODEL_VERSION, PatternCell, PatternPose,
        PatternRequest, PatternStack, REGION_CENTER, REGION_MID, REGION_OFF_STONE, REGION_RIM,
        evaluate_pattern_stack_finished, path_signature,
    },
    pattern_figures::{PatternFigures, pattern_figures},
    prepared::PreparedEval,
};
use crate::{
    geometry::{cuts::StandardGemCuts, plane::GpuFacetPlane, tool::StoneGeometry},
    optics::{materials::GemMaterial, raytracer::camera::FACE_UP_PITCH},
};

mod guards;

/// How far two figures of a stone and of the same stone turned a quarter may stand apart.
const TURN_BAND_PCT: f32 = 1.5;

/// The share of on-stone cells of a symmetry check that may differ from their image by more than
/// one cell.
const SYMMETRY_SLACK: f64 = 0.03;

/// A request for the table-up pose only.
const fn table_up_only(grid: u16) -> PatternRequest {
    PatternRequest {
        grid,
        rock_deg: [0.0; 3],
        rock_axes_deg: [0.0, 90.0],
        half_cell_shift: false,
    }
}

/// The stack of `planes`; nothing cancels it.
fn stack_of(
    planes: &[GpuFacetPlane],
    material: &GemMaterial,
    request: &PatternRequest,
    threads: Option<usize>,
) -> PatternStack {
    evaluate_pattern_stack_finished(
        FinishedStone::polished(StoneGeometry::planes_only(planes)),
        material,
        request,
        threads,
        &|| false,
    )
    .expect("a stack nothing cancels is complete")
}

fn prepared<'a>(planes: &'a [GpuFacetPlane], material: &GemMaterial) -> PreparedEval<'a> {
    PreparedEval::new(StoneGeometry::planes_only(planes), material).expect("the stone has planes")
}

/// The ledger of the table-up pose on the pattern grid of 40 cells.
fn table_up_ledger_of(planes: &[GpuFacetPlane], material: &GemMaterial) -> Ledger {
    trace_pose_ledger(
        &prepared(planes, material),
        0.0,
        FACE_UP_PITCH,
        40,
        Some(1),
        false,
    )
    .expect("traced")
}

/// Quartz with its optic axis along `c_axis`.
fn quartz(c_axis: Vec3) -> GemMaterial {
    let mut material = GemMaterial::by_name("Quartz").expect("a built-in material");
    material.c_axis = c_axis;
    material
}

fn sapphire(c_axis: Vec3) -> GemMaterial {
    let mut material = GemMaterial::sapphire();
    material.c_axis = c_axis;
    material
}

/// An axis 30 degrees from the view of a stone seen table-up.
fn tilted_axis() -> Vec3 {
    let (sin, cos) = 30.0_f32.to_radians().sin_cos();
    Vec3::new(sin, cos, 0.0)
}

fn entry(surface: usize, passes: bool) -> u16 {
    facet_entry(surface, passes).expect("a surface an entry can name")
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
fn the_requests_have_the_poses_of_the_grid() {
    assert_eq!(PatternRequest::rock().pose_count(), 13);
    assert_eq!(PatternRequest::screening().pose_count(), 5);
    assert_eq!(PatternRequest::second_grid().pose_count(), 13);
    assert_eq!(table_up_only(40).pose_count(), 1);
    assert!(PatternRequest::second_grid().half_cell_shift);
    assert!(!PatternRequest::rock().half_cell_shift);

    let planes = StandardGemCuts::standard_round_brilliant();
    let request = PatternRequest::screening();
    let stack = stack_of(&planes, &GemMaterial::diamond(), &request, Some(2));
    assert_eq!(stack.grid, request.grid);
    assert_eq!(stack.poses.len(), request.pose_count());
    let cells = usize::from(request.grid) * usize::from(request.grid);
    assert_eq!(stack.region.len(), cells);
    assert!(stack.poses.iter().all(|pose| pose.cells.len() == cells));
}

/// Fails when the version stays, or the module still says that only one of the two rays of
/// a birefringent stone is followed.
#[test]
fn the_pattern_model_is_version_two() {
    assert_eq!(PATTERN_MODEL_VERSION, 2);
    let source = include_str!("pattern.rs");
    assert!(!source.contains(concat!("ordinary ", "mode")));
}

/// The table-up map of the standard round brilliant is symmetric under the eight turns and
/// mirrors of the grid, within one cell.
#[test]
fn the_table_up_map_has_eight_fold_symmetry() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let request = table_up_only(64);
    let stack = stack_of(&planes, &GemMaterial::diamond(), &request, None);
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
    let stack = stack_of(&planes, &GemMaterial::diamond(), &table_up_only(40), None);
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

/// Fails when a window has a zone or a class other than `Leak`, when the viewer's own
/// reflection is not `Observer`, or when the path does not name the surfaces the light met.
///
/// The Plate of index 1.54 reflects `R = (0.54 / 2.54)^2 = 0.045` at each face, so
/// `(1 - R) / (1 + R) = 0.91` of the light leaves through its back. In the Roof the light is
/// reflected totally at both slopes (45 degrees, critical angle 40.5 degrees) and comes back
/// up into the eye, where the head is. Its grid reaches 1.01 x 2 along the ridge, so the cells
/// are 0.101 wide and 20 of the 40 columns lie on the table, which is 2 wide.
#[test]
fn the_plate_is_all_leak_and_the_roof_all_observer() {
    let slab = plate(1.54);
    let stack = stack_of(
        &slab.planes,
        &slab.material,
        &PatternRequest::screening(),
        None,
    );
    let through = path_signature(&[entry(0, true), entry(1, false)]);
    for (number, pose) in stack.poses.iter().enumerate() {
        let on_stone: Vec<&PatternCell> = pose
            .cells
            .iter()
            .filter(|cell| cell.state != CellState::Miss)
            .collect();
        assert_eq!(on_stone.len(), 1600, "pose {number}");
        for cell in on_stone {
            assert_eq!(cell.state, CellState::Leak, "pose {number}");
            assert_eq!(cell.zone, [0.0; 3], "pose {number}");
            assert!(cell.exit.expect("an exit")[1] < -0.99, "pose {number}");
            if number == 0 {
                assert_eq!(cell.path, through);
            }
        }
    }

    let wedge = roof(1.54);
    let stack = stack_of(&wedge.planes, &wedge.material, &table_up_only(40), None);
    // A ray left of the ridge meets the slope on the -x side first (surface 1).
    let left = path_signature(&[
        entry(0, true),
        entry(1, false),
        entry(2, false),
        entry(0, false),
    ]);
    let right = path_signature(&[
        entry(0, true),
        entry(2, false),
        entry(1, false),
        entry(0, false),
    ]);
    assert_ne!(left, right);
    let mut seen = 0;
    for (at, cell) in stack.poses[0].cells.iter().enumerate() {
        if cell.state == CellState::Miss {
            continue;
        }
        seen += 1;
        assert_eq!(cell.state, CellState::Observer, "cell {at}");
        assert!(cell.exit.expect("an exit")[1] > 0.999, "cell {at}");
        assert!(cell.zone[2] > 0.999, "straight up is the overhead zone");
        assert_eq!(
            cell.path,
            if at % 40 < 20 { left } else { right },
            "cell {at}"
        );
    }
    assert_eq!(seen, 800);
    let face = pattern_figures(&stack).face;
    assert_eq!(face.observer_pct, 100.0);
    assert_eq!(face.virtual_facets, 2);
}

/// The state the pose figures give the cell: their class, with both dark causes that are not
/// the head as `Unlit`.
fn figure_state(ledger: &Ledger, cell: &CellRecord, i: u16, j: u16) -> CellState {
    if !cell.on_stone {
        return CellState::Miss;
    }
    let mut sink = AppearanceSink::new(ledger.eye, Sky::standard(), Head::soft(STANDARD_HEAD_DEG));
    sink.cell(i, j, ledger.leaves_of(cell), &[], &[], cell.unresolved);
    let counts = sink.finish().counts;
    if counts.window == 1 {
        CellState::Leak
    } else if counts.lit == 1 {
        CellState::Lit
    } else if counts.extinct_by_head == 1 {
        CellState::Observer
    } else {
        CellState::Unlit
    }
}

/// The cells of `pose` that do not show what the pose `ledger` holds, among those of `region`
/// on the stone; a cell outside it must be a miss.
fn differing_cells(pose: &PatternPose, region: &[u8], ledger: &Ledger) -> Vec<usize> {
    let side = usize::from(ledger.grid);
    assert_eq!(pose.cells.len(), ledger.cells.len());
    let mut differing = Vec::new();
    for (at, (record, cell)) in ledger.cells.iter().zip(&pose.cells).enumerate() {
        if region[at] == REGION_OFF_STONE {
            if cell.state != CellState::Miss {
                differing.push(at);
            }
            continue;
        }
        let i = u16::try_from(at % side).expect("a column");
        let j = u16::try_from(at / side).expect("a row");
        let shown = match cell.state {
            CellState::Lost => CellState::Unlit,
            state => state,
        };
        let main = ledger.main_leaf(record).filter(|_| record.on_stone);
        let exit = main.map(|leaf| leaf.dir.to_array());
        let path = main.and_then(|leaf| path_signature(ledger.path(record, leaf)));
        if shown != figure_state(ledger, record, i, j) || cell.exit != exit || cell.path != path {
            differing.push(at);
        }
    }
    differing
}

/// Fails when a cell of the stack is not the pose's cell: another class, exit or
/// path, at table-up or with the camera rocked over the same cells.
#[test]
fn a_cell_state_agrees_with_the_pose_class() {
    let planes = StandardGemCuts::standard_round_brilliant();
    for material in [GemMaterial::diamond(), sapphire(tilted_axis())] {
        let request = PatternRequest::screening();
        let stack = stack_of(&planes, &material, &request, None);
        let eval = prepared(&planes, &material);
        let table_up = table_up_ledger_of(&planes, &material);
        assert_eq!(
            differing_cells(&stack.poses[0], &stack.region, &table_up),
            [] as [usize; 0]
        );
        // Pose 1 is the camera rocked 4 degrees toward the azimuth 0, over the same cells.
        let rocked = trace_anchored_ledger(
            &eval,
            PoseFrame::of(0.0, FACE_UP_PITCH),
            PoseFrame::of(0.0, (90.0_f32 - 4.0).to_radians()),
            40,
            eval.outline().grid_reach().expect("the brilliant measures"),
            Some(1),
            false,
        )
        .expect("traced");
        assert_eq!(
            differing_cells(&stack.poses[1], &stack.region, &rocked),
            [] as [usize; 0]
        );

        // The comparison sees one changed cell.
        let mut changed = stack.poses[0].clone();
        let at = 20 * 40 + 20;
        changed.cells[at].state = if changed.cells[at].state == CellState::Leak {
            CellState::Lit
        } else {
            CellState::Leak
        };
        assert_eq!(differing_cells(&changed, &stack.region, &table_up), [at]);
    }
}

/// Whether the cell holds a leaf of the ray `ray` that left through the back.
fn leaves_the_back(leaves: &[Leaf], ray: u8) -> bool {
    leaves
        .iter()
        .any(|leaf| leaf.kind == LeafKind::Refracted && leaf.down_facing && leaf.ray == ray)
}

/// Fails when a birefringent stone is followed on one ray, loses light, or does not move
/// with its optic axis.
#[test]
fn a_birefringent_stone_is_traced_with_all_its_rays() {
    let mut stones = vec![StandardGemCuts::standard_round_brilliant()];
    stones.extend(library(TestDesign::ForFun));
    for planes in &stones {
        for axis in [tilted_axis(), Vec3::Y] {
            let ledger = table_up_ledger_of(planes, &sapphire(axis));
            let (mut second, mut apart) = (0, 0);
            for cell in ledger.cells.iter().filter(|cell| cell.on_stone) {
                let leaves = ledger.leaves_of(cell);
                let total: f64 = leaves
                    .iter()
                    .map(|leaf| f64::from(leaf.weight))
                    .sum::<f64>()
                    + f64::from(cell.unresolved);
                assert!((total - 1.0).abs() < 1e-3, "a cell budget of {total}");
                second += usize::from(leaves.iter().any(|leaf| leaf.ray == 1));
                for first in leaves.iter().filter(|leaf| leaf.ray == 0) {
                    for other in leaves.iter().filter(|leaf| leaf.ray == 1) {
                        let (a, b) = (ledger.path(cell, first), ledger.path(cell, other));
                        if !path_events(a).eq(path_events(b)) {
                            assert_ne!(path_signature(a), path_signature(b));
                            apart += 1;
                        }
                    }
                }
            }
            assert!(second > 0, "no cell holds a second ray for {axis}");
            assert!(apart > 0, "no two rays part for {axis}");
        }
        let request = table_up_only(40);
        assert_ne!(
            stack_of(planes, &sapphire(Vec3::Y), &request, None),
            stack_of(planes, &sapphire(tilted_axis()), &request, None),
        );
    }

    // A known split: through the Plate with a tilted axis both rays leave through the back.
    let slab = plate(1.54);
    let split = table_up_ledger_of(&slab.planes, &quartz(tilted_axis()));
    let mut cells = 0;
    for cell in split.cells.iter().filter(|cell| cell.on_stone) {
        let leaves = split.leaves_of(cell);
        assert!(leaves_the_back(leaves, 0) && leaves_the_back(leaves, 1));
        cells += 1;
    }
    assert_eq!(cells, 1600);
    // With the axis along the view the light stays coherent: one ray.
    let coherent = table_up_ledger_of(&slab.planes, &quartz(Vec3::Y));
    assert!(coherent.leaves.iter().all(|leaf| leaf.ray == 0));
}

/// A leaf of one cell along `dir` with the path `start .. start + len` of its facet entries.
fn hand_leaf(dir: Vec3, weight: f32, kind: LeafKind, start: u16, len: u16) -> Leaf {
    Leaf {
        dir,
        weight,
        exit_cos: 1.0,
        len: 1.0,
        exit_facet: 0,
        reflections: 0,
        kind,
        down_facing: false,
        ray: 0,
        guest: false,
        unsplit: false,
        path_start: start,
        path_len: len,
    }
}

/// Fails when an unfollowed cell reads as a return of nothing, a cell without a light path
/// through the stone gets an exit or a signature, or a tie takes the later leaf.
#[test]
fn coherent_split_and_unresolved_cells_are_distinct() {
    let facets = [
        entry(0, true),
        entry(2, false),
        entry(0, false),
        entry(0, true),
        entry(1, false),
        entry(0, false),
    ];
    let cell = |leaves: &[Leaf], unresolved: f32| {
        PatternCell::of_leaves(
            leaves,
            &facets,
            unresolved,
            Vec3::Y,
            Head::soft(STANDARD_HEAD_DEG),
        )
    };
    // 30 degrees above the horizon (green) and 60 degrees (red), both far outside the head.
    let low = Vec3::new(0.75_f32.sqrt(), 0.5, 0.0);
    let high = Vec3::new(0.5, 0.75_f32.sqrt(), 0.0);
    let (first, second) = (path_signature(&facets[..3]), path_signature(&facets[3..]));
    assert_ne!(first, second);

    let coherent = cell(&[hand_leaf(low, 0.9, LeafKind::Refracted, 0, 3)], 0.1);
    assert_eq!(coherent.state, CellState::Lit);
    assert_eq!(coherent.exit, Some(low.to_array()));
    assert_eq!(coherent.path, first);
    assert!(coherent.zone[1] > 0.999, "{:?}", coherent.zone);

    let low_first = [
        hand_leaf(low, 0.4, LeafKind::Refracted, 0, 3),
        hand_leaf(high, 0.4, LeafKind::Refracted, 3, 3),
    ];
    let tied = cell(&low_first, 0.2);
    assert_eq!((tied.exit, tied.path), (Some(low.to_array()), first));
    let tied = cell(&[low_first[1], low_first[0]], 0.2);
    assert_eq!((tied.exit, tied.path), (Some(high.to_array()), second));
    assert!(tied.zone[0] > 0.999, "{:?}", tied.zone);

    // Trapped light: nothing but the glare, into the head, and the rest not followed.
    let glare = |weight: f32| hand_leaf(Vec3::Y, weight, LeafKind::Glare, 0, 1);
    let trapped = cell(&[glare(0.2)], 0.8);
    assert_eq!(trapped.state, CellState::Lost);
    assert_eq!((trapped.exit, trapped.path), (None, None));
    assert_eq!(trapped.zone, [0.0; 3]);

    // A weak path that did leave: still unresolved, and the path is named.
    let down = |weight: f32| hand_leaf(Vec3::NEG_Y, weight, LeafKind::Refracted, 0, 3);
    let weak = cell(&[down(0.1)], 0.9);
    assert_eq!(weak.state, CellState::Lost);
    assert_eq!((weak.exit, weak.path), (Some([0.0, -1.0, 0.0]), first));

    // All the light followed, and none of it comes from the sky: a return of zero.
    let dark = cell(&[down(0.9)], 0.1);
    assert_eq!(dark.state, CellState::Unlit);
    assert_eq!((dark.exit, dark.path), (Some([0.0, -1.0, 0.0]), first));

    // The head takes the glare: the class is kept without an exit.
    let mirrored = cell(&[glare(0.9)], 0.1);
    assert_eq!(mirrored.state, CellState::Observer);
    assert_eq!((mirrored.exit, mirrored.path), (None, None));

    let pathless = cell(&[hand_leaf(low, 0.9, LeafKind::Refracted, 0, 0)], 0.1);
    assert_eq!((pathless.exit, pathless.path), (Some(low.to_array()), None));

    let broken = cell(&[hand_leaf(low, f32::NAN, LeafKind::Refracted, 0, 3)], 0.1);
    assert_eq!(broken.state, CellState::Lost);
    assert_eq!((broken.exit, broken.path), (None, None));
}

/// Fails when the signature reads only the two end surfaces and the number of reflections,
/// or does not read whether the light passed a surface.
#[test]
fn a_path_signature_names_every_surface_and_event() {
    let path = [
        entry(0, true),
        entry(2, false),
        entry(1, false),
        entry(0, false),
    ];
    let other_middle = [path[0], entry(3, false), path[2], path[3]];
    let passing = [path[0], entry(2, true), path[2], path[3]];
    // The last entry takes its event from the side the light arrives on, not from its flag.
    let flagged = [path[0], path[1], path[2], path[3] | FACET_PASSES];
    let signature = path_signature(&path);
    assert!(signature.is_some());
    assert_ne!(signature, path_signature(&other_middle));
    assert_ne!(signature, path_signature(&passing));
    assert_eq!(signature, path_signature(&flagged));
    assert_eq!(path_signature(&[]), None);
}

/// A stone turned a quarter about its axis gives the same figures, within a small band.
#[test]
fn a_quarter_turn_of_the_stone_leaves_the_figures_alone() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let turned = turned_quarter(&planes);
    let material = GemMaterial::diamond();
    let request = PatternRequest::screening();
    let figures = |planes: &[GpuFacetPlane]| -> PatternFigures {
        pattern_figures(&stack_of(planes, &material, &request, None))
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
    let run = |threads: Option<usize>| stack_of(&planes, &material, &request, threads);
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
    let at_once = evaluate_pattern_stack_finished(stone, &material, &request, Some(2), &|| true);
    assert!(at_once.is_none());

    // One question before the first pose, then one for each of its 40 rows: the hundredth
    // falls in the third pose.
    let asked = AtomicUsize::new(0);
    let later = evaluate_pattern_stack_finished(stone, &material, &request, Some(1), &|| {
        asked.fetch_add(1, Ordering::SeqCst) >= 100
    });
    assert!(later.is_none());
    assert_eq!(
        asked.load(Ordering::SeqCst),
        101,
        "the hook is not asked again once it has stopped the stack"
    );
}

/// A stone with no planes gives a stack of misses rather than a cancel.
#[test]
fn a_stone_without_planes_gives_misses() {
    let request = PatternRequest::screening();
    let stack = stack_of(&[], &GemMaterial::diamond(), &request, None);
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

    let huge = stack_of(&[], &GemMaterial::diamond(), &table_up_only(u16::MAX), None);
    assert_eq!(huge.grid, MAX_PATTERN_GRID);
    let cells = usize::from(MAX_PATTERN_GRID) * usize::from(MAX_PATTERN_GRID);
    assert_eq!(huge.region.len(), cells);
    assert!(huge.poses.iter().all(|pose| pose.cells.len() == cells));

    let planes = StandardGemCuts::standard_round_brilliant();
    let zero = stack_of(&planes, &GemMaterial::diamond(), &table_up_only(0), None);
    assert_eq!(zero.grid, 1);
    assert_eq!(zero.region.len(), 1);
    assert_eq!(zero.poses[0].cells.len(), 1);
}
