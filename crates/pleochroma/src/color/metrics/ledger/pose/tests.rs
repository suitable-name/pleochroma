//! The pose tracer against a serial walk of the same cells, and what its probe and sinks see.
//!
//! The reference is [`walk`]: it asks the frame for the ray of one cell after the other and runs
//! the chain on the calling thread, without the split, the row lists or the merge of the tracer.

use std::{
    cell::Cell,
    collections::HashSet,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Barrier,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread::ThreadId,
};

use glam::{DVec3, Vec3};
use pleochroma_vault::test_designs::TestDesign;

use super::{
    super::{
        convergence::trace_stack_shifted,
        test_stones::{designs, library},
    },
    *,
};
use crate::{
    color::metrics::view_cell_ray,
    geometry::{cuts::StandardGemCuts, plane::GpuFacetPlane, tool::StoneGeometry},
    optics::{
        absorption::{AbsorptionBand, AbsorptionTensor},
        materials::GemMaterial,
        raytracer::{Ray, camera::FACE_UP_PITCH},
    },
};

pub(in crate::color::metrics) fn prepare<'a>(
    planes: &'a [GpuFacetPlane],
    material: &GemMaterial,
) -> PreparedEval<'a> {
    PreparedEval::new(StoneGeometry::planes_only(planes), material).expect("planes")
}

/// A uniaxial pleochroic stone without birefringence, its optic axis oblique to the table.
fn pleochroic() -> GemMaterial {
    let mut material = GemMaterial::sapphire();
    material.birefringence_delta = 0.0;
    material.uniaxial_extraordinary_dispersion = None;
    material.absorption = AbsorptionTensor::uniaxial(
        vec![AbsorptionBand::new(580.0, 60.0, 0.5)],
        vec![AbsorptionBand::new(450.0, 50.0, 0.5)],
    );
    material.c_axis = Vec3::new(0.3, 1.0, 0.2).normalize();
    material
}

pub(in crate::color::metrics) fn tilted() -> f32 {
    FACE_UP_PITCH - 40.0_f32.to_radians()
}

/// The reference: the cells of a `grid` x `grid` square one after the other, `ray_of` giving
/// the ray of column `i` and row `j`.
pub(in crate::color::metrics) fn walk(
    eval: &PreparedEval<'_>,
    mut ledger: Ledger,
    ray_of: impl Fn(u16, u16) -> Option<Ray>,
) -> Ledger {
    let grid = ledger.grid;
    let mut buffers = CellBuffers::new(ledger.wants_paths());
    for j in 0..grid {
        for i in 0..grid {
            let ray = ray_of(i, j).expect("a cell of the grid");
            match trace_cell(eval, ray, &mut buffers) {
                CellOutcome::Miss => ledger.miss(i, j),
                CellOutcome::Traced { unresolved } => ledger.cell(
                    i,
                    j,
                    &buffers.leaves,
                    &buffers.paths,
                    &buffers.facets,
                    unresolved,
                ),
            }
        }
    }
    ledger
}

/// [`walk`] over the view at `yaw` and `pitch`.
fn walk_view(
    eval: &PreparedEval<'_>,
    yaw: f32,
    pitch: f32,
    grid: u16,
    keeps_paths: bool,
) -> Ledger {
    let frame = PoseFrame::of(yaw, pitch);
    let half = silhouette_half_extent(eval.outline(), frame);
    let radius = eval.outline().radius();
    let square = CellSquare {
        center: frame,
        grid,
        half,
        half_cell_shift: false,
    };
    let mut ledger = Ledger::new(square, frame, radius);
    if keeps_paths {
        ledger = ledger.with_paths();
    }
    walk(eval, ledger, |i, j| {
        view_cell_ray(frame, half, radius, grid, i, j, false)
    })
}

/// Every number of a ledger as bits, so that two ledgers compare bit for bit.
pub(in crate::color::metrics) fn bits(ledger: &Ledger) -> Vec<u32> {
    let mut out = vec![u32::from(ledger.grid)];
    out.extend([ledger.half, ledger.radius].map(f32::to_bits));
    out.extend(ledger.eye.to_array().map(f32::to_bits));
    let lengths = [ledger.cells.len(), ledger.leaves.len(), ledger.facets.len()];
    out.extend(lengths.map(|length| u32::try_from(length).expect("small")));
    for cell in &ledger.cells {
        out.extend([
            cell.first_leaf,
            u32::from(cell.leaf_count),
            cell.unresolved.to_bits(),
            cell.first_facet,
            u32::from(cell.facet_count),
            u32::from(cell.on_stone),
        ]);
    }
    for leaf in &ledger.leaves {
        out.extend(leaf.dir.to_array().map(f32::to_bits));
        out.extend([leaf.weight, leaf.exit_cos, leaf.len].map(f32::to_bits));
        out.extend([leaf.exit_facet, leaf.path_start, leaf.path_len].map(u32::from));
        out.extend([leaf.reflections, leaf.ray].map(u32::from));
        let glare = leaf.kind == crate::color::metrics::LeafKind::Glare;
        out.extend([glare, leaf.down_facing, leaf.guest].map(u32::from));
    }
    out.extend(ledger.facets.iter().copied().map(u32::from));
    for record in &ledger.paths {
        out.extend(record.principal.map(f32::to_bits));
        out.extend(record.zones.iter().flatten().copied().map(f32::to_bits));
    }
    out
}

#[track_caller]
pub(in crate::color::metrics) fn assert_same_bits(ledger: &Ledger, reference: &Ledger, what: &str) {
    assert!(
        bits(ledger) == bits(reference),
        "{what}: the ledgers differ"
    );
}

/// Fails when the split or the merge of 3, 5 or 16 threads loses, repeats, reorders or changes
/// a cell of the serial walk.
///
/// 3 and 5 do not divide the 48 rows.
#[test]
fn one_thread_and_sixteen_threads_give_the_same_bits() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let eval = prepare(&planes, &GemMaterial::diamond());
    let reference = walk_view(&eval, 0.3, tilted(), 48, false);
    assert!(reference.cells.iter().filter(|cell| cell.on_stone).count() > 500);
    for threads in [1, 3, 5, 16] {
        let traced = trace_pose_ledger(&eval, 0.3, tilted(), 48, Some(threads), false)
            .expect("a solid on a valid grid");
        assert_same_bits(&traced, &reference, &format!("{threads} threads"));
    }
}

/// Fails when a second trace of one pose on one evaluation reads something the first left.
#[test]
fn the_same_pose_twice_gives_the_same_bits() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let eval = prepare(&planes, &pleochroic());
    let trace = || {
        trace_pose_ledger(&eval, 0.3, tilted(), 24, Some(4), true).expect("a solid on a valid grid")
    };
    let (first, second) = (trace(), trace());
    assert!(!first.leaves.is_empty() && !first.paths.is_empty());
    assert_same_bits(&second, &first, "the second trace");
}

/// Fails when the comparison of two ledgers is blind to the order of their leaves: two leaves of
/// one cell swapped keep every total and give other bits.
#[test]
fn two_swapped_leaves_of_a_cell_are_another_ledger() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let eval = prepare(&planes, &pleochroic());
    let ledger = trace_pose_ledger(&eval, 0.3, FACE_UP_PITCH, 48, Some(1), true)
        .expect("a solid on a valid grid");
    let at = ledger
        .cells
        .iter()
        .find_map(|cell| {
            let first = usize::try_from(cell.first_leaf).expect("small");
            let two = cell.leaf_count > 1
                && ledger.leaves[first].exit_facet != ledger.leaves[first + 1].exit_facet;
            two.then_some(first)
        })
        .expect("a cell with two leaves");
    let mut swapped = ledger.clone();
    swapped.leaves.swap(at, at + 1);
    assert_ne!(bits(&swapped), bits(&ledger));
}

/// Fails when a pose is traced in another frame than that of its angles: another eye direction,
/// another square or other rays.
///
/// The eye direction of `(yaw, pitch)` is `(cos p sin y, sin p, cos p cos y)`, and at the
/// rating's own pose it is `+y` with positive zeros.
#[test]
fn a_pose_is_traced_in_the_frame_of_its_angles() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let eval = prepare(&planes, &GemMaterial::diamond());
    let poses = [
        (0.0, FACE_UP_PITCH),
        (0.7, FACE_UP_PITCH),
        (0.0, 0.0),
        (0.6, 0.45),
        (1.1, 0.9),
        (-0.8, -0.3),
        (3.0, 1.2),
        (4.5, 0.2),
        (2.0, -1.4),
        (0.3, tilted()),
    ];
    for (yaw, pitch) in poses {
        let ledger = trace_pose_ledger(&eval, yaw, pitch, 12, Some(3), false).expect("a solid");
        let (sin_y, cos_y) = f64::from(yaw).sin_cos();
        let (sin_p, cos_p) = f64::from(pitch).sin_cos();
        let eye = DVec3::new(cos_p * sin_y, sin_p, cos_p * cos_y).as_vec3();
        assert!(
            ledger.eye.distance(eye) < 1.0e-6,
            "{yaw}, {pitch}: {} against {eye}",
            ledger.eye
        );
        let reference = walk_view(&eval, yaw, pitch, 12, false);
        assert_same_bits(&ledger, &reference, &format!("{yaw}, {pitch}"));
    }
    let rating = trace_pose_ledger(&eval, 0.0, FACE_UP_PITCH, 12, Some(3), false).expect("a solid");
    assert_eq!(
        rating.eye.to_array().map(f32::to_bits),
        Vec3::Y.to_array().map(f32::to_bits)
    );
}

/// Fails when the anchored trace of the central pose is not the view trace bit for bit, or
/// when a turned pose takes its cells from its own frame or its rays from the central one.
#[test]
fn the_anchored_trace_of_the_central_pose_is_the_view_trace() {
    let material = GemMaterial::diamond();
    for (name, planes) in designs() {
        let eval = prepare(&planes, &material);
        let radius = eval.outline().radius();
        for pitch in [FACE_UP_PITCH, tilted()] {
            let center = PoseFrame::of(0.0, pitch);
            let view = walk_view(&eval, 0.0, pitch, 48, false);
            let half = view.half;
            let anchored = trace_anchored_ledger(&eval, center, center, 48, half, Some(4), false)
                .expect("a solid");
            assert_same_bits(&anchored, &view, &format!("{name} at {pitch}"));
            let traced = trace_pose_ledger(&eval, 0.0, pitch, 48, Some(4), false).expect("a solid");
            assert_same_bits(&traced, &view, &format!("{name} at {pitch}, the view"));

            let turned = PoseFrame::of(0.0, pitch - 3.0_f32.to_radians());
            let square = CellSquare {
                center,
                grid: 48,
                half,
                half_cell_shift: false,
            };
            let empty = Ledger::new(square, turned, radius);
            let reference = walk(&eval, empty, |i, j| {
                anchored_cell_ray(square, radius, i, j, turned.forward)
            });
            let rocked = trace_anchored_ledger(&eval, center, turned, 48, half, Some(4), false)
                .expect("a solid");
            assert_same_bits(&rocked, &reference, &format!("{name} at {pitch}, turned"));
            assert!(
                rocked.leaves != anchored.leaves,
                "{name}: the turn changes no leaf"
            );
        }
    }
}

/// Fails when the side records of a pleochroic stone differ between 1 and 16 threads, or are
/// not those of the serial walk.
#[test]
fn the_side_records_do_not_depend_on_the_threads() {
    let mut designs = vec![(
        "standard round brilliant",
        StandardGemCuts::standard_round_brilliant(),
    )];
    designs.extend(library(TestDesign::ForFun).map(|planes| ("forfun", planes)));
    for (name, planes) in designs {
        let eval = prepare(&planes, &pleochroic());
        let reference = walk_view(&eval, 0.0, FACE_UP_PITCH, 48, true);
        assert_eq!(reference.paths.len(), reference.leaves.len(), "{name}");
        assert!(
            reference
                .paths
                .iter()
                .any(|record| *record != LeafPaths::NONE),
            "{name}: every record is empty"
        );
        for threads in [1, 16] {
            let traced = trace_pose_ledger(&eval, 0.0, FACE_UP_PITCH, 48, Some(threads), true)
                .expect("a solid");
            assert_same_bits(&traced, &reference, &format!("{name}, {threads} threads"));
        }
    }
}

/// A sink that notes what it is asked and handed.
#[derive(Default)]
struct Calls {
    asks_paths: bool,
    queries: Cell<usize>,
    /// Column, row and whether the ray met the stone, in the order of the calls.
    cells: Vec<(u16, u16, bool)>,
    leaves: usize,
    paths: usize,
}

impl LedgerSink for Calls {
    fn wants_paths(&self) -> bool {
        self.queries.set(self.queries.get() + 1);
        self.asks_paths
    }

    fn cell(
        &mut self,
        i: u16,
        j: u16,
        leaves: &[Leaf],
        paths: &[LeafPaths],
        _facets: &[u16],
        _unresolved: f32,
    ) {
        self.cells.push((i, j, true));
        self.leaves += leaves.len();
        self.paths += paths.len();
    }

    fn miss(&mut self, i: u16, j: u16) {
        self.cells.push((i, j, false));
    }
}

/// A8/01: fails when a pose asks for the side records more or less than once, hands the cells
/// out of row order, leaves out a miss, or gives the workers another answer than the sink's.
#[test]
fn a_pose_asks_once_and_delivers_in_row_order() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let eval = prepare(&planes, &pleochroic());
    let order: Vec<(u16, u16)> = (0..7).flat_map(|j| (0..7).map(move |i| (i, j))).collect();
    for (asks_paths, threads) in [(false, 1), (false, 3), (true, 1), (true, 3)] {
        let mut calls = Calls {
            asks_paths,
            ..Calls::default()
        };
        trace_pose(&eval, 0.0, FACE_UP_PITCH, 7, Some(threads), &mut calls).expect("a solid");
        assert_eq!(calls.queries.get(), 1, "{threads} threads");
        let visited: Vec<(u16, u16)> = calls.cells.iter().map(|&(i, j, _)| (i, j)).collect();
        assert_eq!(visited, order, "{threads} threads");
        // The corner of the square lies outside a round stone, its middle cell inside.
        assert!(!calls.cells[0].2 && calls.cells[24].2, "{threads} threads");
        assert!(calls.leaves > 0);
        assert_eq!(calls.paths, if asks_paths { calls.leaves } else { 0 });
    }
}

/// The threads that traced each row of a 48 x 48 pose, after checking that every cell was
/// traced once and delivered once, by the calling thread.
fn row_threads(eval: &PreparedEval<'_>) -> Vec<ThreadId> {
    let events = eval.pose_probe().events();
    let cells: Vec<(u16, u16)> = (0..48)
        .flat_map(|row| (0..48).map(move |column| (row, column)))
        .collect();
    for phase in [PosePhase::Traced, PosePhase::Delivered] {
        let seen: Vec<(u16, u16)> = events
            .iter()
            .filter(|event| event.phase == phase)
            .map(|event| (event.row, event.column))
            .collect();
        assert_eq!(seen, cells, "{phase:?}");
    }
    let caller = std::thread::current().id();
    assert!(
        events
            .iter()
            .filter(|event| event.phase == PosePhase::Delivered)
            .all(|event| event.thread == caller)
    );
    let traced: Vec<_> = events
        .iter()
        .filter(|event| event.phase == PosePhase::Traced)
        .collect();
    traced
        .as_chunks::<48>()
        .0
        .iter()
        .map(|row| {
            assert!(row.iter().all(|event| event.thread == row[0].thread));
            row[0].thread
        })
        .collect()
}

/// A8/02: fails when a cell, a miss included, is traced or delivered twice or not at all, when
/// one worker runs serially on another thread, or when 16 asked workers are not 16 that each
/// take the rows `t, t + 16, t + 32`.
#[test]
fn serial_and_parallel_visit_the_same_cells_once() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let caller = std::thread::current().id();
    let mut results = Vec::new();
    for threads in [1, 16] {
        let eval = prepare(&planes, &material);
        let mut calls = Calls::default();
        trace_pose(&eval, 0.0, FACE_UP_PITCH, 48, Some(threads), &mut calls).expect("a solid");
        assert_eq!(
            eval.pose_probe().requests(),
            [PoseFrame::of(0.0, FACE_UP_PITCH)]
        );
        let rows = row_threads(&eval);
        assert_eq!(rows.len(), 48);
        let distinct: HashSet<ThreadId> = rows.iter().copied().collect();
        assert_eq!(distinct.len(), threads);
        assert_eq!(distinct.contains(&caller), threads == 1);
        for (row, thread) in rows.iter().enumerate() {
            assert_eq!(*thread, rows[row % threads], "row {row}");
        }
        assert!(calls.cells.iter().any(|&(_, _, on_stone)| !on_stone));
        results.push(calls.cells);
    }
    assert_eq!(results[0], results[1]);
}

/// Fails when the phase of the grid does not reach a ray of the view or of a turned pose
/// of its stack, when a shifted cell is not half a cell from its unshifted one, when the
/// shifted stack depends on the threads, or when a production trace after it differs from the
/// one before.
///
/// A half side of 3 makes the cells exact: 0.25 at 24 and 0.125 at 48. Column 5 and row 17 are
/// centered at `-3 + 5.5` and `-3 + 17.5` cells, half a cell further with the shift. With a
/// radius of 4 the table-up ray starts at height 8; the ray of a pose 3 degrees from table-up
/// through the same point `(a, 0, b)` starts at `(a, 8 sin 87, b + 8 cos 87)`.
#[test]
fn shifted_and_unshifted_rays_match_coordinates() {
    let center = PoseFrame::of(0.0, FACE_UP_PITCH);
    let pitch = FACE_UP_PITCH - 3.0_f32.to_radians();
    let turned = PoseFrame::of(0.0, pitch);
    let (sin, cos) = 87.0_f32.to_radians().sin_cos();
    for (grid, shifted, a, b) in [
        (24, false, -1.625, 1.375),
        (24, true, -1.5, 1.5),
        (48, false, -2.3125, -0.8125),
        (48, true, -2.25, -0.75),
    ] {
        let ray = view_cell_ray(center, 3.0, 4.0, grid, 5, 17, shifted).expect("a cell");
        assert_eq!(ray.origin, Vec3::new(a, 8.0, b), "{grid}, {shifted}");
        assert_eq!(ray.dir, Vec3::NEG_Y);
        let square = CellSquare {
            center,
            grid,
            half: 3.0,
            half_cell_shift: shifted,
        };
        let ray = anchored_cell_ray(square, 4.0, 5, 17, turned.forward).expect("a cell");
        let origin = Vec3::new(a, 8.0 * sin, 8.0f32.mul_add(cos, b));
        assert!(
            ray.origin.distance(origin) < 1.0e-5,
            "{grid}, {shifted}: {} against {origin}",
            ray.origin
        );
    }

    let planes = StandardGemCuts::standard_round_brilliant();
    let eval = prepare(&planes, &GemMaterial::diamond());
    let production =
        || trace_pose_ledger(&eval, 0.0, FACE_UP_PITCH, 24, Some(5), false).expect("a solid");
    let before = production();
    let turns = [(0.0, pitch), (1.0, pitch), (2.0, pitch), (3.0, pitch)]
        .map(|(yaw, pitch)| PoseFrame::of(yaw, pitch));
    let stack = |threads| {
        trace_stack_shifted(&eval, center, &turns, 24, Some(threads), false).expect("a solid")
    };
    let (serial, parallel) = (stack(1), stack(16));
    for (one, many) in serial.iter().zip(&parallel) {
        assert_same_bits(many, one, "the shifted stack on 16 threads");
    }
    assert_same_bits(&production(), &before, "production after validation");
}

/// A sink of one request that waits for the other request at its first cell, and then asks
/// its own request to stop.
struct Meeting<'a> {
    barrier: &'a Barrier,
    cancel: Option<&'a AtomicBool>,
    cells: usize,
}

impl Meeting<'_> {
    fn arrive(&mut self) {
        if self.cells == 0 {
            self.barrier.wait();
            if let Some(cancel) = self.cancel {
                cancel.store(true, Ordering::SeqCst);
            }
        }
        self.cells += 1;
    }
}

impl LedgerSink for Meeting<'_> {
    fn cell(&mut self, _: u16, _: u16, _: &[Leaf], _: &[LeafPaths], _: &[u16], _: f32) {
        self.arrive();
    }

    fn miss(&mut self, _: u16, _: u16) {
        self.arrive();
    }
}

/// A8/02: fails when two requests that run at the same time see each other's cells, or when a
/// request stopped between two poses publishes part of a pose.
///
/// The tracer has no cancel input: as in the tilt sweeps, the caller stops between poses, so
/// the pose that runs when the stop is asked for is completed.
#[test]
fn two_overlapping_requests_keep_their_own_probes() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let (first, second) = (prepare(&planes, &material), prepare(&planes, &material));
    let barrier = Barrier::new(2);
    let cancel = AtomicBool::new(false);
    let run = |eval: &PreparedEval<'_>, yaw: f32, stops: Option<&AtomicBool>| {
        let mut sink = Meeting {
            barrier: &barrier,
            cancel: stops,
            cells: 0,
        };
        for turn in [0.0, 0.1, 0.2] {
            if stops.is_some_and(|flag| flag.load(Ordering::SeqCst)) {
                break;
            }
            trace_pose(eval, yaw + turn, tilted(), 12, Some(4), &mut sink).expect("a solid");
        }
        sink.cells
    };
    let (kept, stopped) = std::thread::scope(|scope| {
        let kept = scope.spawn(|| run(&first, 0.0, None));
        let stopped = scope.spawn(|| run(&second, 1.0, Some(&cancel)));
        (
            kept.join().expect("the first request"),
            stopped.join().expect("the second request"),
        )
    });
    assert_eq!((kept, stopped), (3 * 144, 144));
    for (eval, yaw, turns) in [
        (&first, 0.0_f32, &[0.0, 0.1, 0.2][..]),
        (&second, 1.0, &[0.0]),
    ] {
        let poses: Vec<PoseFrame> = turns
            .iter()
            .map(|turn| PoseFrame::of(yaw + turn, tilted()))
            .collect();
        assert_eq!(eval.pose_probe().requests(), poses);
        let events = eval.pose_probe().events();
        assert_eq!(events.len(), 2 * 144 * poses.len());
        let unique: HashSet<(usize, bool, u16, u16)> = events
            .iter()
            .map(|event| {
                let pose = poses
                    .iter()
                    .position(|pose| *pose == event.pose)
                    .expect("a pose of this request");
                let delivered = event.phase == PosePhase::Delivered;
                (pose, delivered, event.row, event.column)
            })
            .collect();
        assert_eq!(unique.len(), events.len());
    }
}

/// The box of half side 1 without its bottom: planes that close no solid.
fn open_box() -> Vec<GpuFacetPlane> {
    [Vec3::X, Vec3::NEG_X, Vec3::Y, Vec3::Z, Vec3::NEG_Z]
        .into_iter()
        .map(|normal| GpuFacetPlane::new(normal, -1.0))
        .collect()
}

/// A8/01: fails when a grid without rays, or a stone without a solid, is traced, asks the sink
/// or is counted as a request.
///
/// The grids the tracer refuses are those [`view_cell_ray`] has no ray for.
#[test]
fn an_invalid_grid_or_a_stone_without_a_solid_is_refused() {
    let material = GemMaterial::diamond();
    let planes = StandardGemCuts::standard_round_brilliant();
    let open = open_box();
    let (solid, hollow) = (prepare(&planes, &material), prepare(&open, &material));
    let frame = PoseFrame::of(0.0, FACE_UP_PITCH);
    let too_fine = MAX_PATTERN_GRID + 1;
    for (eval, grid, refusal) in [
        (&solid, 0, PoseTraceError::Grid(0)),
        (&solid, too_fine, PoseTraceError::Grid(too_fine)),
        (&hollow, 12, PoseTraceError::NoSolid),
    ] {
        let mut calls = Calls::default();
        let outcome = trace_pose(eval, 0.0, FACE_UP_PITCH, grid, Some(4), &mut calls);
        assert_eq!(outcome, Err(refusal));
        assert_eq!(calls.queries.get(), 0);
        assert_eq!(calls.cells.len(), 0);
        assert_eq!(eval.pose_probe().requests().len(), 0);
        let ledger = trace_pose_ledger(eval, 0.0, FACE_UP_PITCH, grid, Some(4), false);
        assert_eq!(ledger, Err(refusal));
    }
    for grid in [0, too_fine] {
        assert!(view_cell_ray(frame, 1.0, 1.0, grid, 0, 0, false).is_none());
    }
    // The control: the smallest grid has one cell, on the stone's middle.
    let mut calls = Calls::default();
    trace_pose(&solid, 0.0, FACE_UP_PITCH, 1, Some(4), &mut calls).expect("one cell");
    assert_eq!(calls.cells, [(0, 0, true)]);
}

/// Fails when a worker runs further ahead of the calling thread than its bound, or when the
/// results arrive out of job order.
///
/// Each of 4 workers holds 1 waiting result and 1 it is handing over; when the first result
/// is merged, the worker it came from has moved up by one: 4 x 2 + 1 = 9 jobs are done.
#[test]
fn a_worker_holds_a_bounded_number_of_results() {
    let evaluated = AtomicUsize::new(0);
    let mut merged = Vec::new();
    run_interleaved(
        64,
        4,
        1,
        &|job| {
            evaluated.fetch_add(1, Ordering::SeqCst);
            3 * job
        },
        &mut |job, value| {
            if job == 0 {
                while evaluated.load(Ordering::SeqCst) < 9 {
                    std::thread::yield_now();
                }
                // Room for a worker without a bound to run on.
                for _ in 0..10_000 {
                    std::thread::yield_now();
                }
            }
            let done = evaluated.load(Ordering::SeqCst);
            assert!(done <= job + 1 + 8, "job {job}: {done} done");
            merged.push((job, value));
        },
    );
    let expected: Vec<(usize, usize)> = (0..64).map(|job| (job, 3 * job)).collect();
    assert_eq!(merged, expected);
}

/// Fails when the jobs of a worker that did not start are lost, or are not evaluated by the
/// calling thread in their turn.
#[test]
fn a_pose_sweep_without_some_of_its_workers_merges_in_order() {
    let expected: Vec<(usize, usize)> = (0..64).map(|job| (job, 3 * job)).collect();
    for after in [Some(0), Some(2), None] {
        let _refused = after.map(crate::share_out::refuse_helpers);
        let evaluations = std::sync::Mutex::new(Vec::new());
        let mut merged = Vec::new();
        run_interleaved(
            64,
            4,
            1,
            &|job| {
                evaluations
                    .lock()
                    .expect("not poisoned")
                    .push((job, std::thread::current().id()));
                3 * job
            },
            &mut |job, value| merged.push((job, value)),
        );
        assert_eq!(merged, expected, "{after:?}");
        if after == Some(2) {
            let caller = std::thread::current().id();
            for &(job, thread) in evaluations.lock().expect("not poisoned").iter() {
                assert_eq!(thread == caller, job % 4 >= 2, "job {job}");
            }
        }
    }
}

/// Fails when a panic in a worker is swallowed or replaced, or the jobs before it are lost.
#[test]
fn a_panic_in_a_worker_reaches_the_caller() {
    let mut merged = Vec::new();
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        run_interleaved(
            40,
            4,
            1,
            &|job| {
                assert!(job != 9, "job nine");
                job
            },
            &mut |_, value| merged.push(value),
        );
    }));
    let payload = outcome.expect_err("the panic of job 9");
    assert_eq!(payload.downcast_ref::<&str>(), Some(&"job nine"));
    assert_eq!(merged, (0..9).collect::<Vec<_>>());
}

/// A sink that panics at its fifth cell.
#[derive(Default)]
struct Failing {
    calls: usize,
}

impl Failing {
    fn count(&mut self) {
        self.calls += 1;
        assert!(self.calls < 5, "the sink fails");
    }
}

impl LedgerSink for Failing {
    fn cell(&mut self, _: u16, _: u16, _: &[Leaf], _: &[LeafPaths], _: &[u16], _: f32) {
        self.count();
    }

    fn miss(&mut self, _: u16, _: u16) {
        self.count();
    }
}

/// Fails when a panic of the sink leaves a worker waiting for the calling thread (the trace
/// then never returns) or does not reach the caller.
#[test]
fn a_panic_in_the_sink_ends_the_workers() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let eval = prepare(&planes, &GemMaterial::diamond());
    let mut sink = Failing::default();
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        trace_pose(&eval, 0.0, FACE_UP_PITCH, 48, Some(16), &mut sink)
    }));
    let payload = outcome.expect_err("the panic of the sink");
    assert_eq!(payload.downcast_ref::<&str>(), Some(&"the sink fails"));
    assert_eq!(sink.calls, 5);
}
