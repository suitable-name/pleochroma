//! The go / no-go table of the exit-collection estimator ([`crate::optics::raytracer::Estimator`]):
//! variance and efficiency, with a row per estimator.
//!
//! - `exit_collection_table_smoke`: the table plumbing at a tiny size, in the default pass.
//! - `exit_collection_go_no_go_table`: the real table (ignored: run with `--ignored --nocapture`).

use super::{
    super::super::{
        camera::{Camera, DEFAULT_FOV_DEG},
        intersect::{build_plane_soa, intersect_polyhedron},
        sampling::{PixelRotations, SampleDraws, pixel_rotations, sample_draws},
    },
    exit_collection_tests::{Stone, trace},
};
use crate::{
    geometry::{cuts::StandardGemCuts, plane::GpuFacetPlane},
    optics::{LightingPreset, materials::GemMaterial},
};
use std::time::Instant;

/// One estimator configuration of the go / no-go table.
///
/// `draws` is the sampler of the pixel jitter, the hero wavelength and the per-bounce seed; the
/// production sampler is [`sample_draws`]. Another sampler is another configuration with its own
/// `draws`.
struct TableConfig {
    label: &'static str,
    collect: bool,
    draws: fn(u32, u32, &PixelRotations) -> SampleDraws,
}

/// The size of the table: how many pixels, how many runs per pixel, and the sample counts `N`.
struct TableSize<'a> {
    pixels: usize,
    runs: u32,
    counts: &'a [u32],
}

/// Samples per simulated GPU warp: the megakernel traces consecutive samples of a pixel in
/// neighboring invocations, and a warp of 32 runs as long as its longest path.
const WARP: u32 = 32;

/// One cell of the table: one configuration at one `N`.
#[derive(Clone, Debug)]
struct TableCell {
    /// `N` times the variance (over the runs) of the pixel mean of Y, averaged over the pixels.
    var_x_n: f64,
    /// The same per pixel, in pixel order (for the median of the per-pixel ratios).
    pixel_var_x_n: Vec<f64>,
    /// Mean loop iterations per sample.
    segments: f64,
    /// Mean, over groups of [`WARP`] consecutive samples, of the longest path of the group in
    /// loop iterations; NaN when `N` is below [`WARP`].
    warp_max: f64,
    /// Mean trace time per sample, in microseconds.
    micros: f64,
}

/// The stone pixels of the s1 benchmark scene: the camera of `s1_glints.job.json` (top view, roll
/// 18 degrees, distance 3.6257, 512 px) over a deterministic grid, background skipped, `count` of
/// them evenly spread through the hits. Each is `(pixel id, x, y)`.
fn stone_pixels(planes: &[GpuFacetPlane], count: usize) -> (Camera, Vec<(u32, f32, f32)>) {
    const SIZE: f32 = 512.0;
    let camera = Camera::new(
        0.0,
        std::f32::consts::FRAC_PI_2,
        3.625_719_5,
        DEFAULT_FOV_DEG,
    )
    .expect("a fixed pose is a valid camera")
    .with_roll(0.314_159_27);
    let mut hits = Vec::new();
    for py in (4..512).step_by(8) {
        for px in (4..512).step_by(8) {
            let ray = camera.generate_ray(px as f32, py as f32, SIZE, SIZE, 0.0, 0.0);
            if intersect_polyhedron(ray, planes).is_some() {
                hits.push((py * 512 + px, px as f32, py as f32));
            }
        }
    }
    assert!(hits.len() >= count, "the grid found too few stone pixels");
    let picked = (0..count).map(|i| hits[i * hits.len() / count]).collect();
    (camera, picked)
}

/// The pixel ids of the 512 px table frame end below this. Run `r` of a table pixel draws with
/// the id `pixel + r * RUN_PIXEL_STRIDE`, an id no frame pixel and no other run has.
const RUN_PIXEL_STRIDE: u32 = 512 * 512;

/// Builds the table: for every configuration and every `N`, `var x N` of Y, the mean iterations
/// and the mean time per sample.
///
/// Each run of a pixel traces the samples `0..max(counts)` of a pixel id of its own
/// (`pixel + r * RUN_PIXEL_STRIDE`) through the pixel's place in the picture, so the runs
/// are independent randomisations of the production sampler, and the mean after the first `N`
/// samples is the run's estimate at `N`: exactly what a render at `N` samples computes. The scene
/// is the s1 benchmark camera and light pose with a standard round brilliant of Synthetic
/// Moissanite under Dark Spotlight, 32 bounces. A cell also holds the per-pixel variances and the
/// mean longest path of each group of 32 consecutive samples. Returns `cells[config][count]`.
fn go_no_go_table(configs: &[TableConfig], size: &TableSize<'_>) -> Vec<Vec<TableCell>> {
    let planes = StandardGemCuts::standard_round_brilliant();
    let plane_soa = build_plane_soa(&planes);
    let material = GemMaterial::by_name("Synthetic Moissanite")
        .expect("Synthetic Moissanite must be a built-in material");
    let stone = Stone {
        planes: &planes,
        plane_soa: &plane_soa,
        material: &material,
        environment: LightingPreset::DarkSpotlight.studio(1.0, 0.85, 0.95),
        max_bounces: 32,
    };
    let (camera, pixels) = stone_pixels(&planes, size.pixels);
    let n_max = *size.counts.iter().max().expect("at least one count");
    let mut cells = Vec::new();
    for config in configs {
        // [count][pixel * runs + run] mean Y; and the totals over every sample of the cell.
        let mut means = vec![Vec::new(); size.counts.len()];
        let mut segments = vec![0.0f64; size.counts.len()];
        let mut micros = vec![0.0f64; size.counts.len()];
        let mut warps = vec![0.0f64; size.counts.len()];
        for &(pixel, x, y) in &pixels {
            for run in 0..size.runs {
                // A run is the samples `0..n_max` of a pixel id of its own at this place of the
                // picture: its own Cranley-Patterson rotations and seeds, as
                // another pixel of a render would have. Consecutive stretches of ONE pixel's
                // sequence are not independent in the base-2 jitter (stretch `r * n_max ..`
                // repeats the jitter of stretch 0 within `r * 2^-15` of a pixel).
                let run_pixel = pixel + run * RUN_PIXEL_STRIDE;
                let rot = pixel_rotations(run_pixel);
                let mut sum_y = 0.0f64;
                let mut run_segments = 0.0f64;
                let mut run_micros = 0.0f64;
                let mut group_max = 0u32;
                let mut warp_sum = 0.0f64;
                for i in 0..n_max {
                    let draws = (config.draws)(run_pixel, i, &rot);
                    let ray =
                        camera.generate_ray(x, y, 512.0, 512.0, draws.jitter_x, draws.jitter_y);
                    let started = Instant::now();
                    let traced = trace(
                        &stone,
                        ray,
                        (draws.seed, draws.hero_rand),
                        false,
                        config.collect,
                    );
                    run_micros = started.elapsed().as_secs_f64().mul_add(1e6, run_micros);
                    run_segments += f64::from(traced.segments);
                    sum_y += f64::from(traced.xyz.y);
                    group_max = group_max.max(traced.segments);
                    if (i + 1).is_multiple_of(WARP) {
                        warp_sum += f64::from(group_max);
                        group_max = 0;
                    }
                    for (c, &count) in size.counts.iter().enumerate() {
                        if i + 1 == count {
                            means[c].push(sum_y / f64::from(count));
                            segments[c] += run_segments;
                            micros[c] += run_micros;
                            warps[c] += warp_sum;
                        }
                    }
                }
            }
        }
        let runs_per_cell = (pixels.len() as f64) * f64::from(size.runs);
        let row = size
            .counts
            .iter()
            .enumerate()
            .map(|(c, &count)| {
                let pixel_var_x_n: Vec<f64> = group_variances(&means[c], size.runs as usize)
                    .into_iter()
                    .map(|variance| variance * f64::from(count))
                    .collect();
                TableCell {
                    var_x_n: pixel_var_x_n.iter().sum::<f64>() / pixel_var_x_n.len() as f64,
                    pixel_var_x_n,
                    segments: segments[c] / (runs_per_cell * f64::from(count)),
                    warp_max: warps[c] / (runs_per_cell * f64::from(count / WARP)),
                    micros: micros[c] / (runs_per_cell * f64::from(count)),
                }
            })
            .collect();
        cells.push(row);
    }
    cells
}

/// The sample variance of each group of `runs` consecutive means (one group per pixel).
fn group_variances(means: &[f64], runs: usize) -> Vec<f64> {
    means
        .chunks(runs)
        .map(|group| {
            let mean = group.iter().sum::<f64>() / group.len() as f64;
            group.iter().map(|m| (m - mean).powi(2)).sum::<f64>() / (group.len() as f64 - 1.0)
        })
        .collect()
}

/// The median over the pixels of `a / b`, pixel by pixel (a pixel whose `b` is zero is left
/// out; NaN when none is left).
fn median_ratio(a: &[f64], b: &[f64]) -> f64 {
    let mut ratios: Vec<f64> = a
        .iter()
        .zip(b)
        .filter(|&(_, &denominator)| denominator > 0.0)
        .map(|(numerator, denominator)| numerator / denominator)
        .collect();
    if ratios.is_empty() {
        return f64::NAN;
    }
    ratios.sort_by(f64::total_cmp);
    ratios[ratios.len() / 2]
}

/// Megakernel cost model: a sample costs `GPU_FIXED_NS` plus `GPU_NS_PER_WARP_ITERATION` for
/// every loop iteration its warp runs. The constants are fitted to a measured bounce sweep of
/// Synthetic Moissanite in the s1 scene on an A100 (27.6, 43.0, 58.1, 69.1 and 72.6 ns per
/// sample at 8, 16, 32, 64 and 128 bounces). The s1 branching warps run about 24 of 32
/// iterations, while the standard round brilliant of this table runs shorter warps, so the
/// modelled ratio here is specific to this stone.
const GPU_FIXED_NS: f64 = 12.0;
/// See [`GPU_FIXED_NS`].
const GPU_NS_PER_WARP_ITERATION: f64 = 1.94;

/// The modelled megakernel time per sample of `cell`, in nanoseconds, with every iteration
/// `iteration_cost` times as heavy as a branching one.
fn modelled_gpu_ns(cell: &TableCell, iteration_cost: f64) -> f64 {
    (GPU_NS_PER_WARP_ITERATION * iteration_cost).mul_add(cell.warp_max, GPU_FIXED_NS)
}

/// What `other` buys against `base` at one `N`: the variance ratio, the CPU time ratio and the
/// modelled megakernel time ratio (the CPU's cost per iteration, never below one, times the
/// longest path of a warp).
fn against(base: &TableCell, other: &TableCell) -> (f64, f64, f64) {
    let iteration_cost = ((other.micros / other.segments) / (base.micros / base.segments)).max(1.0);
    (
        base.var_x_n / other.var_x_n,
        other.micros / base.micros,
        modelled_gpu_ns(other, iteration_cost) / modelled_gpu_ns(base, 1.0),
    )
}

/// The verdict of the table: `GO` when the modelled megakernel efficiency (variance ratio over
/// time ratio) of the second configuration against the first at the largest `N` is at least 3,
/// `STOP` below 1.5, `UNCLEAR` otherwise (also when it is not a number).
fn verdict(gpu_efficiency: f64) -> &'static str {
    if gpu_efficiency >= 3.0 {
        "GO"
    } else if gpu_efficiency < 1.5 {
        "STOP"
    } else {
        "UNCLEAR"
    }
}

/// Prints the table, the efficiency lines and the verdict line. The first configuration is the
/// baseline of the ratio column; the verdict compares the second configuration (exit collection)
/// with the first (branching) at the largest `N`.
fn print_table(configs: &[TableConfig], size: &TableSize<'_>, cells: &[Vec<TableCell>]) {
    println!("exit collection go / no-go table (Synthetic Moissanite, Dark Spotlight, s1 camera)");
    for (c, &count) in size.counts.iter().enumerate() {
        println!("N = {count}");
        for (config, row) in configs.iter().zip(cells) {
            let cell = &row[c];
            println!(
                "  {:<18} var x N of Y {:>11.4e}   ratio vs {} {:>6.1} (median pixel {:>6.1})   \
                 iterations/sample {:>6.2}   longest of {WARP} {:>6.2}   time/sample {:>8.1} us",
                config.label,
                cell.var_x_n,
                configs[0].label,
                cells[0][c].var_x_n / cell.var_x_n,
                median_ratio(&cells[0][c].pixel_var_x_n, &cell.pixel_var_x_n),
                cell.segments,
                cell.warp_max,
                cell.micros,
            );
        }
    }
    if cells.len() < 2 {
        return;
    }
    println!(
        "efficiency = variance ratio / time ratio (above 1: the first needs less time for the \
         same noise); the GPU time is modelled"
    );
    for (c, &count) in size.counts.iter().enumerate() {
        let (variance, cpu_time, gpu_time) = against(&cells[0][c], &cells[1][c]);
        println!(
            "  N = {count:>6}  {} against {}: variance ratio {variance:>6.2}, CPU time ratio \
             {cpu_time:>5.2}, CPU efficiency {:>6.2}, GPU time ratio {gpu_time:>5.2}, GPU \
             efficiency {:>6.2}",
            configs[1].label,
            configs[0].label,
            variance / cpu_time,
            variance / gpu_time,
        );
    }
    let Some(last) = size.counts.len().checked_sub(1) else {
        return;
    };
    let (variance, _, gpu_time) = against(&cells[0][last], &cells[1][last]);
    let gpu_efficiency = variance / gpu_time;
    println!(
        "verdict: {} (modelled GPU efficiency of {} against {} at N = {} is {gpu_efficiency:.2}; \
         GO >= 3, STOP < 1.5)",
        verdict(gpu_efficiency),
        configs[1].label,
        configs[0].label,
        size.counts[last],
    );
}

/// The two configurations of the table: branching and exit collection, both with the hashed
/// discrete draws and the production sampler.
///
/// The first is the baseline of the ratio column; the pair is the go / no-go pair that
/// [`print_table`] judges with [`verdict`].
fn production_configs() -> [TableConfig; 2] {
    [
        TableConfig {
            label: "Branching+Hash",
            collect: false,
            draws: sample_draws,
        },
        TableConfig {
            label: "Collect+Hash",
            collect: true,
            draws: sample_draws,
        },
    ]
}

/// The table plumbing at a tiny size: finite positive cells for every configuration. Runs in a
/// default test pass; the real table is [`exit_collection_go_no_go_table`].
#[test]
fn exit_collection_table_smoke() {
    let configs = production_configs();
    let size = TableSize {
        pixels: 2,
        runs: 2,
        counts: &[4, 8],
    };
    let cells = go_no_go_table(&configs, &size);
    assert_eq!(cells.len(), 2);
    for row in &cells {
        assert_eq!(row.len(), 2);
        for cell in row {
            assert!(
                cell.var_x_n.is_finite() && cell.var_x_n >= 0.0,
                "variance cell {cell:?} is not a finite non-negative number"
            );
            assert_eq!(cell.pixel_var_x_n.len(), 2, "one variance per pixel");
            // `micros` is a wall-clock reading: a coarse `Instant` may read zero.
            assert!(cell.segments >= 1.0 && cell.micros >= 0.0, "cell {cell:?}");
        }
    }
    // The printer must not panic on a table too small for a warp (its longest-path cells are NaN).
    print_table(&configs, &size, &cells);
    assert_eq!(verdict(f64::NAN), "UNCLEAR");
    assert_eq!(verdict(3.0), "GO");
    assert_eq!(verdict(1.49), "STOP");
}

/// The go / no-go table of the exit-collection estimator.
///
/// 32 fixed stone pixels of the s1 scene (a standard round brilliant of Synthetic Moissanite under
/// Dark Spotlight, the s1 camera and light pose), 8 independent runs of 16384 samples per
/// pixel, for branching and exit collection, at `N` = 64, 256, 1024, 4096 and 16384. Prints
/// `var x N` of Y, the ratio against the first row, the mean loop iterations, the longest path of
/// each group of 32 samples and the mean time per sample, then the efficiency lines (variance
/// ratio over time ratio, CPU measured and GPU modelled) and the verdict (exit collection against
/// branching, by modelled GPU efficiency at the largest N). About eight million traces: about
/// five minutes, so it is ignored in the default run.
#[test]
#[ignore = "prints the go/no-go table of research ALG section 6.2; run with --ignored --nocapture"]
fn exit_collection_go_no_go_table() {
    let configs = production_configs();
    let size = TableSize {
        pixels: 32,
        runs: 8,
        counts: &[64, 256, 1024, 4096, 16384],
    };
    let cells = go_no_go_table(&configs, &size);
    print_table(&configs, &size, &cells);
}
