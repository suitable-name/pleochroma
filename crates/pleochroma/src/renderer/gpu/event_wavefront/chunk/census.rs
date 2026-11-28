//! Test-only census of the wavefront dispatches: how many rays each kernel dispatch of a bounce
//! round processes, and how many rays are still alive when it starts.
//!
//! While a census is recording, [`dispatch_chunk_rounds`](super::dispatch_chunk_rounds) hands the
//! chunk to [`dispatch_rounds`], which runs the same sequence as the ordinary path but submits each
//! kernel of a bounce round alone, directly over every ray slot (the reference image), and reads
//! the ray records back after it. A ray counts as processed by a dispatch when its tag differs
//! from the one it had before; every kernel of the event wavefront ends by writing a new tag for
//! each ray it takes, so the count is exact. The flag of a kernel is cleared before its pass, as
//! the ordinary path does, and a row records whether the flag was set before the dispatch: the
//! ordinary path skips exactly the dispatches whose flag is clear.

use std::{cell::RefCell, collections::BTreeMap};

use glam::Vec3;

use super::{
    ChunkRoundContext, count_u32, dispatch_pass, flag_offset, write_ew_params, write_flag_records,
};
use crate::{
    geometry::cuts::StandardGemCuts,
    optics::{
        materials::GemMaterial,
        raytracer::{Camera, Estimator, LightingPreset},
    },
    renderer::{
        buffers::{EwParams, EwRayCore},
        frame_scene::FrameScene,
        gpu::{
            GpuContext, compute,
            event_wavefront::{EventWavefrontRenderer, kernels::EwKernel},
        },
    },
};

/// The tag of a finished ray (`TAG_DONE` in `00_common.wgsl`).
const TAG_DONE: u32 = 0;

/// The index of the event tag in `EwRayCore::ray_meta`: the shader struct `EwRayCore` of
/// `00_common.wgsl` (128 bytes) keeps it in `ray_meta.z`, the third word of the record's last
/// `vec4<u32>`, which is word 30 of the record.
const TAG_LANE: usize = 2;

/// The index of the flag word in `EwRayCore::ray_meta` of a flag record: `ray_meta.x`, the
/// workgroup count of the kernel's indirect dispatch.
const FLAG_LANE: usize = 0;

/// The frame edge of the census test, in pixels.
const FRAME_SIZE: u32 = 64;

/// One kernel dispatch of one bounce round of one chunk.
#[derive(Clone, Copy, Debug)]
struct CensusRow {
    /// The bounce round.
    bounce: u32,
    /// The kernel that was dispatched.
    kernel: EwKernel,
    /// The rays whose tag the dispatch changed.
    processed: u32,
    /// The rays that were not finished before the dispatch.
    live_before: u32,
    /// Whether the flag of the kernel was set before the dispatch.
    flagged: bool,
    /// The rays of the chunk.
    rays: u32,
}

thread_local! {
    /// The rows of the census being recorded on this thread; `None` while none is.
    static ROWS: RefCell<Option<Vec<CensusRow>>> = const { RefCell::new(None) };
}

/// Whether a census is recording on this thread.
pub(super) fn recording() -> bool {
    ROWS.with(|rows| rows.borrow().is_some())
}

/// Starts recording a census on this thread, dropping any earlier one.
fn start() {
    ROWS.with(|rows| *rows.borrow_mut() = Some(Vec::new()));
}

/// Stops recording and returns the rows of the census.
fn take() -> Vec<CensusRow> {
    ROWS.with(|rows| rows.borrow_mut().take().unwrap_or_default())
}

/// Appends one row to the census being recorded.
fn push(row: CensusRow) {
    ROWS.with(|rows| {
        if let Some(rows) = rows.borrow_mut().as_mut() {
            rows.push(row);
        }
    });
}

/// Reads the ray records of the chunk and the flag records behind them back from the ray record
/// buffer.
fn read_records(context: &ChunkRoundContext<'_, '_>) -> Vec<EwRayCore> {
    compute::readback::<EwRayCore>(
        context.device,
        context.queue,
        &context.chunk_buffers.ray_core,
        context.total_rays + EwKernel::FLAG_RECORDS,
    )
}

/// The event tags of the first `rays` records.
fn tags(records: &[EwRayCore], rays: usize) -> impl Iterator<Item = u32> + '_ {
    records
        .iter()
        .take(rays)
        .map(|core| core.ray_meta[TAG_LANE])
}

/// Reads the records after the dispatch of `kernel` in round `bounce`, records its row against
/// the records `before` it, and returns the records read.
fn record(
    context: &ChunkRoundContext<'_, '_>,
    (bounce, kernel): (u32, EwKernel),
    before: &[EwRayCore],
) -> Vec<EwRayCore> {
    let after = read_records(context);
    let rays = context.total_rays;
    let kernel_tag = kernel
        .tag()
        .expect("a bounce kernel takes the rays of a tag");
    let flag_record = rays + usize::try_from(kernel_tag).expect("a tag fits usize");
    push(CensusRow {
        bounce,
        kernel,
        processed: count_u32(
            tags(before, rays)
                .zip(tags(&after, rays))
                .filter(|(old, new)| old != new)
                .count(),
        ),
        live_before: count_u32(
            tags(before, rays)
                .filter(|&event| event != TAG_DONE)
                .count(),
        ),
        flagged: before[flag_record].ray_meta[FLAG_LANE] != 0,
        rays: count_u32(rays),
    });
    after
}

/// The same sequence as `dispatch_chunk_rounds`, with each kernel of a bounce round submitted
/// alone and the tags read back after it; one [`CensusRow`] per such dispatch.
pub(super) fn dispatch_rounds(context: &ChunkRoundContext<'_, '_>) {
    let ChunkRoundContext {
        device,
        queue,
        pipelines,
        scene_buffers,
        chunk_buffers,
        scene,
        material_class,
        params,
        total_rays,
        binds,
        live_generate,
    } = *context;
    let ray_workgroups = count_u32(total_rays).div_ceil(64);
    let has_scatter = scene.material.scatters();
    let bind_of = |kernel: EwKernel| -> &wgpu::BindGroup {
        &binds
            .iter()
            .find(|(k, _)| *k == kernel)
            .expect("kernel is in the needed list")
            .1
    };
    let ew_params = |bounce: u32, finalize_all: u32| EwParams {
        chunk_rays: count_u32(total_rays),
        bounce,
        finalize_all,
        has_scatter: u32::from(has_scatter),
        pad0: 0,
        pad1: 0,
        pad2: 0,
        pad3: 0,
    };

    queue.write_buffer(&scene_buffers.params, 0, bytemuck::bytes_of(params));
    write_ew_params(queue, chunk_buffers, &ew_params(0, 0));
    write_flag_records(queue, chunk_buffers, total_rays);
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("ew_generate encoder"),
    });
    let (generate_pipeline, generate_bind) = live_generate.unwrap_or_else(|| {
        (
            pipelines.get(EwKernel::Generate, material_class),
            bind_of(EwKernel::Generate),
        )
    });
    dispatch_pass(
        &mut encoder,
        "ew_generate pass",
        generate_pipeline,
        generate_bind,
        ray_workgroups,
    );
    queue.submit(Some(encoder.finish()));

    let mut before = read_records(context);
    for bounce in 0..scene.max_bounces {
        write_ew_params(queue, chunk_buffers, &ew_params(bounce, 0));
        for (kernel, bind_group) in binds.iter().skip(1) {
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("ew census encoder"),
            });
            // The flag is cleared as in the ordinary path, but the pass runs over every slot.
            let tag = kernel
                .tag()
                .expect("a bounce kernel takes the rays of a tag");
            encoder.clear_buffer(
                &chunk_buffers.ray_core,
                flag_offset(total_rays, tag),
                Some(4),
            );
            dispatch_pass(
                &mut encoder,
                kernel.entry_point(),
                pipelines.get(*kernel, material_class),
                bind_group,
                ray_workgroups,
            );
            queue.submit(Some(encoder.finish()));
            before = record(context, (bounce, *kernel), &before);
        }
    }

    write_ew_params(queue, chunk_buffers, &ew_params(scene.max_bounces, 1));
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("ew finalize survivors encoder"),
    });
    dispatch_pass(
        &mut encoder,
        "ew finalize survivors pass",
        pipelines.get(EwKernel::Finalize, material_class),
        bind_of(EwKernel::Finalize),
        ray_workgroups,
    );
    queue.submit(Some(encoder.finish()));
}

/// The rows of one (round, kernel) pair, summed over the chunks of the frame.
#[derive(Clone, Copy, Debug, Default)]
struct Cell {
    /// The rays whose tag the dispatches changed.
    processed: u32,
    /// The rays that were not finished before the dispatches.
    live_before: u32,
    /// The dispatches (one per chunk) whose flag was set.
    flagged: u32,
    /// The rays of the chunks.
    rays: u32,
}

/// The census of one frame, ready to print.
struct Tally {
    /// The kernels of a bounce round, in dispatch order.
    kernels: Vec<EwKernel>,
    /// The number of bounce rounds.
    rounds: u32,
    /// The number of chunks the frame took.
    chunks: u32,
    /// One cell per (round, kernel).
    cells: BTreeMap<(u32, EwKernel), Cell>,
}

impl Tally {
    /// Sums `rows` into one cell per (round, kernel).
    fn new(rows: &[CensusRow]) -> Self {
        let mut kernels: Vec<EwKernel> = Vec::new();
        let mut cells: BTreeMap<(u32, EwKernel), Cell> = BTreeMap::new();
        let mut rounds = 0;
        for row in rows {
            if !kernels.contains(&row.kernel) {
                kernels.push(row.kernel);
            }
            rounds = rounds.max(row.bounce + 1);
            let cell = cells.entry((row.bounce, row.kernel)).or_default();
            cell.processed += row.processed;
            cell.live_before += row.live_before;
            cell.flagged += u32::from(row.flagged);
            cell.rays += row.rays;
        }
        let chunks = kernels.first().map_or(0, |first| {
            count_u32(
                rows.iter()
                    .filter(|row| row.bounce == 0 && row.kernel == *first)
                    .count(),
            )
        });
        Self {
            kernels,
            rounds,
            chunks,
            cells,
        }
    }

    /// The cell of `round` and `kernel`.
    fn cell(&self, round: u32, kernel: EwKernel) -> Cell {
        self.cells
            .get(&(round, kernel))
            .copied()
            .unwrap_or_default()
    }

    /// The rays of the frame (over all chunks).
    fn rays(&self) -> u32 {
        self.kernels
            .first()
            .map_or(0, |first| self.cell(0, *first).rays)
    }

    /// The rays alive when `round` starts.
    fn live(&self, round: u32) -> u32 {
        self.kernels
            .first()
            .map_or(0, |first| self.cell(round, *first).live_before)
    }
}

/// Prints the census of one stone and bounce cap.
fn print_census(stone: &str, cap: u32, tally: &Tally) {
    let sums = if tally.chunks > 1 {
        format!(" ({} chunks, counts summed over them)", tally.chunks)
    } else {
        String::new()
    };
    println!(
        "census {stone} cap {cap}: rays {}, kernels per round {}{sums}",
        tally.rays(),
        tally.kernels.len()
    );
    let width = |kernel: &EwKernel| kernel.entry_point().len().max(6);
    let names: Vec<String> = tally
        .kernels
        .iter()
        .map(|kernel| format!("{:>w$}", kernel.entry_point(), w = width(kernel)))
        .collect();
    println!("round |  live | {}", names.join(" "));
    for round in (0..tally.rounds).filter(|round| *round < 16 || round.is_multiple_of(8)) {
        let counts: Vec<String> = tally
            .kernels
            .iter()
            .map(|kernel| {
                format!(
                    "{:>w$}",
                    tally.cell(round, *kernel).processed,
                    w = width(kernel)
                )
            })
            .collect();
        println!(
            "{round:>5} | {:>5} | {}",
            tally.live(round),
            counts.join(" ")
        );
    }
    print_summary(tally);
}

/// Prints the totals of a census: dispatches, empty ones, mean fill, empty ones per kernel.
fn print_summary(tally: &Tally) {
    let dispatches = count_u32(tally.cells.len());
    let empty = count_u32(
        tally
            .cells
            .values()
            .filter(|cell| cell.processed == 0)
            .count(),
    );
    let processed: f64 = tally
        .cells
        .values()
        .map(|cell| f64::from(cell.processed))
        .sum();
    let capacity: f64 = tally.cells.values().map(|cell| f64::from(cell.rays)).sum();
    let percent = |part: f64, whole: f64| 100.0 * part / whole.max(1.0);
    println!(
        "dispatches {dispatches}, empty {empty} ({:.1} %), mean fill {:.1} % (processed / rays \
         over all dispatches)",
        percent(f64::from(empty), f64::from(dispatches)),
        percent(processed, capacity)
    );
    let per_kernel: Vec<String> = tally
        .kernels
        .iter()
        .map(|kernel| {
            let empty_rounds = (0..tally.rounds)
                .filter(|round| tally.cell(*round, *kernel).processed == 0)
                .count();
            format!(
                "{}: {empty_rounds} of {}",
                kernel.entry_point(),
                tally.rounds
            )
        })
        .collect();
    println!("empty by kernel: {}", per_kernel.join(", "));
    let skipped = count_u32(
        tally
            .cells
            .values()
            .filter(|cell| cell.flagged == 0)
            .count(),
    );
    println!("skipped by the flags {skipped} of {dispatches} dispatches");
}

/// A renderer on the default adapter, or `None` (after saying so) without one.
fn renderer_or_skip(test_name: &str) -> Option<EventWavefrontRenderer> {
    match GpuContext::acquire() {
        Ok(ctx) => Some(EventWavefrontRenderer::new(ctx)),
        Err(err) => {
            assert!(
                !std::env::var("PLEOCHROMA_REQUIRE_GPU").is_ok_and(|value| value == "1"),
                "{test_name}: PLEOCHROMA_REQUIRE_GPU=1 was set, but GPU acquisition failed: {err}"
            );
            println!("skipping {test_name}: no GPU adapter ({err})");
            None
        }
    }
}

/// Renders the standard round brilliant of `material` filling a 64x64 frame, one sample per pixel.
fn render(
    renderer: &mut EventWavefrontRenderer,
    material: &GemMaterial,
    max_bounces: u32,
) -> Vec<Vec3> {
    let camera = Camera::new(0.60, 0.45, 2.4, 42.0);
    let planes = StandardGemCuts::standard_round_brilliant();
    let scene = FrameScene {
        camera: &camera,
        width: FRAME_SIZE,
        height: FRAME_SIZE,
        planes: &planes,
        facet_finishes: &[],
        material,
        max_bounces,
        environment: LightingPreset::RingLights.studio(1.0, 0.85, 0.95),
    };
    let mut accum = vec![Vec3::ZERO; (FRAME_SIZE * FRAME_SIZE) as usize];
    pollster::block_on(renderer.accumulate(&scene, 0, 1, &mut accum))
        .expect("the census frame renders");
    accum
}

/// Counts, per stone and bounce cap, how many dispatches of each round process no ray at all and
/// how full the others are, checks that a kernel's flag is set exactly when it has rays, and that
/// the counting path (every kernel over every slot) renders the image of the ordinary path (which
/// skips the kernels whose flag is clear).
#[test]
fn the_tag_census_of_a_round_brilliant() {
    let Some(mut renderer) = renderer_or_skip("the_tag_census_of_a_round_brilliant") else {
        return;
    };
    renderer.set_estimator(Some(Estimator::Branching));
    let stones = [
        ("Diamond", GemMaterial::diamond()),
        ("Sapphire", GemMaterial::sapphire()),
        (
            "Ruby with haze",
            GemMaterial::ruby().with_scattering(1.2, 0.4),
        ),
    ];
    for (stone, material) in &stones {
        for cap in [12u32, 64] {
            let plain = render(&mut renderer, material, cap);
            start();
            let counted = render(&mut renderer, material, cap);
            let rows = take();
            assert!(
                !rows.is_empty(),
                "{stone} cap {cap}: the census recorded nothing"
            );
            for row in &rows {
                assert_eq!(
                    row.flagged,
                    row.processed > 0,
                    "{stone} cap {cap} round {} {:?}: the flag does not match the rays taken ({} \
                     processed)",
                    row.bounce,
                    row.kernel,
                    row.processed
                );
            }
            assert_eq!(plain.len(), counted.len());
            let same = plain.iter().zip(&counted).all(|(left, right)| {
                left.to_array().map(f32::to_bits) == right.to_array().map(f32::to_bits)
            });
            assert!(
                same,
                "{stone} cap {cap}: the census path renders another image"
            );
            print_census(stone, cap, &Tally::new(&rows));
        }
    }
}
