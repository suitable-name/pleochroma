//! Timing run of a full-size convex shaped plan and of both partial-piece solvers. It is
//! ignored by default; run it with
//!
//! ```text
//! cargo test -p pleochroma-cut-core --lib -- --ignored plain_cylinder_and_pebble_plan_timings --nocapture
//! ```
//!
//! The default suite plans no full-size convex rough, and the long tests run on a small
//! table. This run measures the default grid of a plain 20 mm cylinder and a plain 20 mm
//! pebble. Per rough it prints one block whose lines start with the rough's name:
//!
//! - `table`: the grid cells, the piece-table entries, the number of non-box planes and
//!   whether the rough has a mesh (a plain rough has none).
//! - `size table`: the time of the size-only table.
//! - `clipped table`: the serial build in seconds, the class counts (interior, exterior,
//!   partial), the microseconds per entry and per partial entry. While it builds, a heartbeat
//!   line goes to stderr at most every 20 seconds.
//! - `solvers`: the LPs of a deterministic sample of the table's PARTIAL entries (at most
//!   [`SAMPLE_PIECES`] pieces, every design and assignment of the front), solved once by
//!   `PartialSolver::solve` (the tableau) and once by `PartialSolver::max_k` (the dual): the
//!   LP count, the mean rows per LP (the six box rows plus the violated planes), the
//!   microseconds per LP of each solver and their ratio. The scales of the two solvers are
//!   compared and the test fails when they differ.
//! - `plan` (the pebble only): the seconds of one whole `plan` call and the layout count.
//!   It has the same heartbeat: the seconds since the start and the progress value.

use std::{
    io::Write,
    time::{Duration, Instant},
};

use super::{
    clip::{BuildClipParams, CLASS_PARTIAL, ClippedTable, build_clipped_table, classify_box_into},
    ctx::ShapedCtx,
    grid::{ShapedGrid, piece_count},
    rows::{ClipRegion, PartialSolver, caliper_extents},
    tests_common::{class_counts, timed, two_designs as designs, two_hulls as hulls},
};
use crate::rough_plan::{
    Axis, CandidateDesign, PlanInput, PlanSettings, RoughModel, pareto::sanitize, pareto_front,
    piece::Norm, plan, shape::RoughBase, tests::settings_with,
};

/// The most PARTIAL pieces whose regions the solver comparison solves.
const SAMPLE_PIECES: usize = 4_000;
/// The tableau scale above which the dual must agree with it.
const SCALE_FLOOR: f64 = 1e-6;
/// The relative tolerance of the dual scale against the tableau scale.
const SCALE_TOLERANCE: f64 = 1e-7;
/// The number of (design, assignment) pairs per design: the six assignments.
const ASSIGNMENT_COUNT: usize = 6;

/// The two plain roughs, each in a 20 mm cube.
fn roughs() -> [(&'static str, RoughModel); 2] {
    [
        (
            "cylinder",
            RoughModel::new(
                RoughBase::Cylinder {
                    diameter_mm: 20.0,
                    length_mm: 20.0,
                    axis: Axis::Z,
                },
                Vec::new(),
            ),
        ),
        (
            "pebble",
            RoughModel::new(
                RoughBase::Pebble {
                    x_mm: 20.0,
                    y_mm: 20.0,
                    z_mm: 20.0,
                },
                Vec::new(),
            ),
        ),
    ]
}

/// Writes one progress line to stderr at most every 20 seconds, straight to the handle so the
/// test harness does not hold it back until the test ends.
struct Heartbeat {
    label: &'static str,
    start: Instant,
    last: Instant,
}

impl Heartbeat {
    /// A heartbeat for `label`, counting from now.
    fn new(label: &'static str) -> Self {
        let now = Instant::now();
        Self {
            label,
            start: now,
            last: now,
        }
    }

    /// Prints the label, the seconds since the start and `progress` when 20 seconds have passed
    /// since the last line.
    fn beat(&mut self, progress: &impl std::fmt::Debug) {
        if self.last.elapsed() < Duration::from_secs(20) {
            return;
        }
        self.last = Instant::now();
        let _ = writeln!(
            std::io::stderr().lock(),
            "{}: {} s, {progress:?}",
            self.label,
            self.start.elapsed().as_secs()
        );
    }
}

/// The stone box of a sampled PARTIAL piece and the planes it crosses.
struct SampledRegion {
    /// Minimum corner of the stone box, in mm.
    min: [f64; 3],
    /// Maximum corner of the stone box, in mm.
    max: [f64; 3],
    /// Indices into the context's non-box planes.
    violated: Vec<usize>,
}

/// Calls `visit(entry, ranges)` for every entry of the full table of `cells`, in the order
/// `build_clipped_table` fills them: `a0`, `a1`, `b0`, `b1`, `c0`, `c1`.
fn for_each_entry(cells: [usize; 3], mut visit: impl FnMut(usize, [(usize, usize); 3])) {
    let mut entry = 0;
    for a0 in 0..cells[0] {
        for a1 in (a0 + 1)..=cells[0] {
            for b0 in 0..cells[1] {
                for b1 in (b0 + 1)..=cells[1] {
                    for c0 in 0..cells[2] {
                        for c1 in (c0 + 1)..=cells[2] {
                            visit(entry, [(a0, a1), (b0, b1), (c0, c1)]);
                            entry += 1;
                        }
                    }
                }
            }
        }
    }
}

/// Prints the grid and the size table's time; returns the grid and the size table.
fn print_size_block(
    name: &str,
    ctx: &ShapedCtx,
    settings: &PlanSettings,
    front: &[CandidateDesign],
) -> (ShapedGrid, crate::rough_plan::PieceTable) {
    let grid = ctx.choose_grid(settings);
    println!(
        "{name}: table {:?} cells, {} entries, {} non-box planes, mesh {}",
        grid.cells,
        piece_count(grid.cells),
        ctx.non_box.len(),
        if ctx.mesh.is_some() { "yes" } else { "none" }
    );
    let (size_table, t_size) = timed(|| grid.size_table(settings, front, &mut |_| true));
    let size_table = size_table.expect("size table");
    println!("{name}: size table {t_size:?}");
    (grid, size_table)
}

/// Builds the clipped table serially, prints its time and class counts, and returns it.
/// While it builds, a heartbeat line goes to stderr at most every 20 seconds.
fn build_and_print_table(
    name: &'static str,
    ctx: &ShapedCtx,
    settings: &PlanSettings,
    front: &[CandidateDesign],
    (grid, size_table): (&ShapedGrid, &crate::rough_plan::PieceTable),
) -> ClippedTable {
    let params = BuildClipParams {
        grid,
        front,
        non_box_planes: &ctx.non_box,
        mesh: ctx.mesh.as_deref(),
        size_table,
        settings,
        slice: 0..grid.cells[0],
        cached_classes: None,
    };
    let mut heartbeat = Heartbeat::new(name);
    let (table, t_table) = timed(|| {
        build_clipped_table(&params, &mut |progress| {
            heartbeat.beat(&progress);
            true
        })
    });
    let table = table.expect("clipped table");
    let (interior, exterior, partial) = class_counts(&table.classes);
    let entries = table.classes.len();
    let micros = t_table.as_secs_f64() * 1e6;
    println!(
        "{name}: clipped table {:.2} s serial, {interior} interior, {exterior} exterior, \
         {partial} partial, {:.2} us per entry, {:.2} us per partial entry",
        t_table.as_secs_f64(),
        micros / entries.max(1) as f64,
        micros / partial.max(1) as f64
    );
    table
}

/// The stone box and violated planes of every `step`-th PARTIAL entry of `table`, with `step`
/// chosen so that at most [`SAMPLE_PIECES`] are kept.
fn sample_partial_regions(
    ctx: &ShapedCtx,
    grid: &ShapedGrid,
    settings: &PlanSettings,
    table: &ClippedTable,
) -> Vec<SampledRegion> {
    let partial = class_counts(&table.classes).2;
    let step = partial.div_ceil(SAMPLE_PIECES).max(1);
    let mut seen_partial = 0_usize;
    let mut regions = Vec::new();
    let mut violated = Vec::new();
    for_each_entry(grid.cells, |entry, ranges| {
        if table.classes[entry] != CLASS_PARTIAL {
            return;
        }
        let keep = seen_partial.is_multiple_of(step);
        seen_partial += 1;
        if !keep {
            return;
        }
        let (origin, size) = grid.piece_box(ranges);
        let (b_min, b_max) = ShapedGrid::stone_box(origin, size, settings.allowance_mm);
        let class = classify_box_into(b_min, b_max, &ctx.non_box, &mut violated);
        // The table classifies with the mesh too where the rough has one; a plain rough has none.
        assert!(
            ctx.mesh.is_some() || class == CLASS_PARTIAL,
            "the sampled entry {entry} must classify PARTIAL"
        );
        regions.push(SampledRegion {
            min: b_min,
            max: b_max,
            violated: violated.clone(),
        });
    });
    regions
}

/// The caliper extents of every (design, assignment) pair of `front`.
fn pair_extents(front: &[CandidateDesign]) -> Vec<[f64; 3]> {
    let mut extents = Vec::new();
    for design in front {
        let norm = Norm::of(design);
        for orient in 0..ASSIGNMENT_COUNT {
            extents.push(caliper_extents(&norm, orient));
        }
    }
    extents
}

/// The scale `solve_one` gives every sampled region under every pair of `extents`, region by
/// region, and the time of the whole loop.
fn solve_all(
    ctx: &ShapedCtx,
    regions: &[SampledRegion],
    extents: &[[f64; 3]],
    mut solve_one: impl FnMut(&ClipRegion<'_>, [f64; 3]) -> Option<f64>,
) -> (Vec<Option<f64>>, Duration) {
    timed(|| {
        let mut out = Vec::with_capacity(regions.len() * extents.len());
        for sampled in regions {
            let region = ClipRegion {
                min: sampled.min,
                max: sampled.max,
                planes: &ctx.non_box,
                violated: &sampled.violated,
            };
            for &pair in extents {
                out.push(solve_one(&region, pair));
            }
        }
        out
    })
}

/// Asserts that the dual scales agree with the tableau scales, region by region.
fn assert_solvers_agree(name: &str, tableau: &[Option<f64>], dual: &[Option<f64>]) {
    assert_eq!(tableau.len(), dual.len(), "{name}: one result per LP");
    for (at, (&t, &d)) in tableau.iter().zip(dual).enumerate() {
        match t {
            Some(scale) if scale > SCALE_FLOOR => {
                let got =
                    d.unwrap_or_else(|| panic!("{name}: LP {at}: tableau {scale}, dual None"));
                assert!(
                    (got - scale).abs() <= SCALE_TOLERANCE * (1.0 + scale),
                    "{name}: LP {at}: tableau {scale}, dual {got}"
                );
            }
            _ => assert!(
                d.is_none_or(|got| got <= SCALE_FLOOR),
                "{name}: LP {at}: tableau {t:?}, dual {d:?}"
            ),
        }
    }
}

/// Times both solvers on the sampled regions and checks that their scales agree.
///
/// Every region is solved under every (design, assignment) pair, first by the tableau in one
/// loop, then by the dual in a second one. Prints the LP count, the rows per LP and the times.
fn compare_solvers(
    name: &str,
    ctx: &ShapedCtx,
    regions: &[SampledRegion],
    front: &[CandidateDesign],
) {
    let extents = pair_extents(front);
    let lps = regions.len() * extents.len();
    let rows: usize = regions.iter().map(|r| 6 + r.violated.len()).sum::<usize>() * extents.len();

    let mut tableau_solver = PartialSolver::new();
    let (tableau, t_tableau) = solve_all(ctx, regions, &extents, |region, pair| {
        tableau_solver.solve(region, pair).map(|(k, _)| k)
    });
    let mut dual_solver = PartialSolver::new();
    let (dual, t_dual) = solve_all(ctx, regions, &extents, |region, pair| {
        dual_solver.max_k(region, pair)
    });
    assert_solvers_agree(name, &tableau, &dual);

    let per_lp = |t: Duration| t.as_secs_f64() * 1e6 / lps.max(1) as f64;
    println!(
        "{name}: solvers {lps} LPs from {} sampled partial pieces, {:.1} rows per LP, tableau \
         {:.2} us per LP, dual {:.2} us per LP, ratio {:.2}",
        regions.len(),
        rows as f64 / lps.max(1) as f64,
        per_lp(t_tableau),
        per_lp(t_dual),
        t_tableau.as_secs_f64() / t_dual.as_secs_f64().max(f64::MIN_POSITIVE)
    );
}

/// Plans `model` once with a heartbeat and prints the time and the layout count.
fn print_plan_block(name: &'static str, model: &RoughModel, settings: &PlanSettings) {
    let designs = designs();
    let hulls = hulls();
    let input = PlanInput {
        model,
        settings,
        designs: &designs,
        hulls: &hulls,
    };
    let mut heartbeat = Heartbeat::new(name);
    let (layouts, t_plan) = timed(|| {
        plan(&input, &mut |progress| {
            heartbeat.beat(&progress);
            true
        })
    });
    let layouts = layouts.expect("not cancelled");
    println!(
        "{name}: plan {:.2} s, {} layouts",
        t_plan.as_secs_f64(),
        layouts.len()
    );
}

/// The piece-table entries of the small table the default-suite comparison builds.
const SMALL_TABLE_PIECES: usize = 3_000;

/// The same comparison as the timing run, on a table small enough for the default suite: the
/// LPs of the sampled partial pieces of a plain cylinder and pebble, solved by the tableau and
/// by the dual, must agree in scale. It asserts no time.
#[test]
fn the_dual_and_tableau_scales_agree_on_the_partial_pieces_of_a_small_table() {
    let settings = settings_with(3, 0.3, 0.2, 1.0);
    let front = pareto_front(&sanitize(&designs()));
    for (name, model) in roughs() {
        let mut ctx = ShapedCtx::new(&model, &settings).expect("ctx");
        ctx.piece_cap = Some(SMALL_TABLE_PIECES);
        let grid = ctx.choose_grid(&settings);
        assert!(piece_count(grid.cells) <= SMALL_TABLE_PIECES, "{name}");
        let size_table = grid
            .size_table(&settings, &front, &mut |_| true)
            .expect("size table");
        let params = BuildClipParams {
            grid: &grid,
            front: &front,
            non_box_planes: &ctx.non_box,
            mesh: ctx.mesh.as_deref(),
            size_table: &size_table,
            settings: &settings,
            slice: 0..grid.cells[0],
            cached_classes: None,
        };
        let table = build_clipped_table(&params, &mut |_| true).expect("clipped table");
        let regions = sample_partial_regions(&ctx, &grid, &settings, &table);
        assert!(
            regions.len() >= 50,
            "{name}: only {} partial pieces to compare",
            regions.len()
        );
        compare_solvers(name, &ctx, &regions, &front);
    }
}

#[test]
#[ignore = "owner timing run: prints the time of a full-size plain cylinder and pebble plan"]
fn plain_cylinder_and_pebble_plan_timings() {
    let settings = settings_with(3, 0.3, 0.2, 1.0);
    let front = pareto_front(&sanitize(&designs()));
    for (name, model) in roughs() {
        let ctx = ShapedCtx::new(&model, &settings).expect("ctx");
        let (grid, size_table) = print_size_block(name, &ctx, &settings, &front);
        let table = build_and_print_table(name, &ctx, &settings, &front, (&grid, &size_table));
        let regions = sample_partial_regions(&ctx, &grid, &settings, &table);
        compare_solvers(name, &ctx, &regions, &front);
        if name == "pebble" {
            print_plan_block(name, &model, &settings);
        }
    }
}
