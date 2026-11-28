//! Benchmark of the rough-colour fit against its performance budget.
//!
//! The budget figures are printed at the end of a run.
//!
//! ```text
//! cargo run --release -p pleochroma-cut-core --example zoning_bench
//! cargo run --release -p pleochroma-cut-core --example zoning_bench -- \
//!     --views 8 --px 384 --samples 256 --configs frosted,polished,immersion
//! ```
//!
//! For each configuration it builds a 30 mm irregular scanned-like rough (a noise-displaced
//! icosphere, 320 triangles unless `--mesh-levels` says more), photographs it with orthographic
//! cameras at 24 px/mm (scaled with `--stone-mm` so that the stone fills the same part of the
//! picture), traces the rig at the working resolution (384 px across by default), makes noisy
//! photos of a four-zone stone from the records, and runs the solver (`fit_records` with the
//! default settings: multi-start, model comparison, leave-one-view-out). It prints the trace
//! time, the solve time, the size of the stored records and the color error, next to the budget.
//!
//! Two more timings are on request: `--app-fit` runs `fit_colour` as the application does (it
//! traces again, then fits) and `--refine` runs the refinement of the zone boundaries from the
//! true geometry (the evaluations of one Jacobian and a trial step, not a search from a bad
//! start).
//!
//! What it does not time: the roughness search of "Frosted (auto)", the photometry of
//! multi-megapixel photos and the zone suggestion. The default mesh is far coarser than a scan
//! (up to 200,000 triangles), so the ray-mesh cost is that of a very small mesh unless
//! `--mesh-levels` is raised (6 gives 81,920 triangles). The photos are made from the same
//! records the solver fits, so the solver sees perfectly modelled data.
//!
//! Options (all optional): `--views N` (8, at least 1), `--samples N` (256), `--px N` (384),
//! `--threads N` (0 = all cores), `--stone-mm D` (30), `--mesh-levels N` (2, at most 6),
//! `--configs a,b,c` (frosted, polished, immersion), `--skip-solve`, `--app-fit`, `--refine`.
//!
//! Peak memory: the records are measured exactly (`ForwardRecords::memory_bytes`); the process
//! peak is not (no OS-specific crate such as `windows-sys` is a dependency of this crate). The
//! trace holds every chunk's output until its view is assembled, and a view's store is allocated
//! once at its final size, so the peak of a trace is about the records of all views plus the
//! records of the largest view; the 600 MB budget is judged on that figure, printed below as
//! "records MB" and "peak estimate MB". Watch the process in Task Manager (peak working set) to
//! confirm it.
//!
//! Dispersion is traced in one bin, at the d-line index (`ForwardOptions::trace_dispersion`).
//! The "frosted, dispersion" configuration therefore measures that one bin, which is what the
//! fit uses.

#![allow(
    clippy::too_many_lines,
    clippy::print_stdout,
    clippy::print_stderr,
    clippy::use_debug,
    reason = "a command-line benchmark"
)]

#[expect(
    unused_imports,
    reason = "the file is shared with the validation tests, which use all of its re-exports; the benchmark uses only a part"
)]
#[path = "../tests/zoning_validation/synth.rs"]
mod synth;

use std::{sync::atomic::AtomicBool, time::Instant};

use pleochroma_cut_core::rough_plan::colour_fit::{
    forward::ViewRecords,
    solve::{FitConfig, FitInputs, fit_colour, fit_records},
    zones::{RefineOptions, ZoneLocks, refine_zone_geometry},
};

use synth::{ColourCase, NoiseSpec, RoughKind, Setup, SetupSpec, face_up_errors, photos_forward};

/// One benchmark configuration.
#[derive(Clone, Copy)]
struct Config {
    name: &'static str,
    rough: RoughKind,
    dispersion: bool,
    /// The time budget for the trace, seconds (low, high).
    trace_budget_s: (f64, f64),
}

const FROSTED: Config = Config {
    name: "frosted, dispersion",
    rough: RoughKind::Frosted,
    dispersion: true,
    trace_budget_s: (60.0, 120.0),
};
const POLISHED: Config = Config {
    name: "polished",
    rough: RoughKind::Irregular,
    dispersion: false,
    trace_budget_s: (10.0, 20.0),
};
const IMMERSION: Config = Config {
    name: "immersion",
    rough: RoughKind::Immersion,
    dispersion: false,
    trace_budget_s: (10.0, 20.0),
};

struct Args {
    views: usize,
    samples: usize,
    grid_px: usize,
    threads: usize,
    stone_mm: f64,
    mesh_levels: u32,
    configs: Vec<Config>,
    skip_solve: bool,
    app_fit: bool,
    refine: bool,
}

impl Args {
    fn parse() -> Self {
        let mut args = Self {
            views: 8,
            samples: 256,
            grid_px: 384,
            threads: 0,
            stone_mm: 30.0,
            mesh_levels: 2,
            configs: vec![FROSTED, POLISHED, IMMERSION],
            skip_solve: false,
            app_fit: false,
            refine: false,
        };
        let mut it = std::env::args().skip(1);
        while let Some(flag) = it.next() {
            let mut value =
                |name: &str| it.next().unwrap_or_else(|| panic!("{name} needs a value"));
            match flag.as_str() {
                "--views" => args.views = value("--views").parse().expect("a number of views"),
                "--samples" => {
                    args.samples = value("--samples").parse().expect("a sample count");
                }
                "--px" => args.grid_px = value("--px").parse().expect("a pixel count"),
                "--threads" => args.threads = value("--threads").parse().expect("a thread count"),
                "--stone-mm" => args.stone_mm = value("--stone-mm").parse().expect("a size in mm"),
                "--mesh-levels" => {
                    args.mesh_levels = value("--mesh-levels").parse().expect("a subdivision level");
                }
                "--skip-solve" => args.skip_solve = true,
                "--app-fit" => args.app_fit = true,
                "--refine" => args.refine = true,
                "--configs" => {
                    args.configs = value("--configs")
                        .split(',')
                        .map(|name| match name.trim() {
                            "frosted" => FROSTED,
                            "polished" => POLISHED,
                            "immersion" => IMMERSION,
                            other => panic!("unknown configuration '{other}'"),
                        })
                        .collect();
                }
                other => panic!("unknown option '{other}'"),
            }
        }
        assert!(args.views >= 1, "--views needs at least one view");
        assert!(
            args.stone_mm.is_finite() && args.stone_mm > 0.0,
            "--stone-mm needs a positive size"
        );
        assert!(
            args.mesh_levels <= 6,
            "--mesh-levels is at most 6 (81,920 triangles; a scan has up to 200,000)"
        );
        args
    }
}

struct Row {
    config: Config,
    valid_pixels: usize,
    pixels_per_view: f64,
    trace_s: f64,
    records_mb: f64,
    samples: u64,
    lost_depth: f64,
    max_range_mm: f32,
    solve_s: Option<f64>,
    worst_delta_e: Option<f64>,
    lovo_median: Option<f64>,
    /// The seconds of `fit_colour` as the application runs it (`--app-fit`).
    app_fit_s: Option<f64>,
    /// The seconds and the evaluations of the boundary refinement (`--refine`).
    refine: Option<(f64, usize)>,
}

fn run(config: Config, args: &Args) -> Row {
    let diameter_mm = args.stone_mm;
    let spec = SetupSpec {
        rough: config.rough,
        colour: ColourCase::Banded,
        views: args.views,
        grid_px: args.grid_px,
        samples: args.samples,
        threads: args.threads,
        // The irregular stone has a mean radius of 7 mm at scale 1.
        scale: diameter_mm / 2.0 / 7.0,
        mesh_levels: args.mesh_levels,
        // 24 px/mm for the 30 mm stone; the window keeps its size in pixels, so a stone of another
        // size is photographed at the scale that fills the same part of it.
        px_per_mm: 24.0 * 30.0 / diameter_mm,
        image_px: 1200,
        window: [100, 100, 1100, 1100],
        dispersion: config.dispersion,
        ..SetupSpec::default()
    };
    let setup = Setup::new(&spec);
    eprintln!("[{}] tracing {} views ...", config.name, setup.views.len());
    let started = Instant::now();
    let records = setup.trace();
    let trace_s = started.elapsed().as_secs_f64();
    let valid_pixels = records.valid_pixels();
    let row_base = Row {
        config,
        valid_pixels,
        pixels_per_view: valid_pixels as f64 / args.views as f64,
        trace_s,
        records_mb: records.memory_bytes() as f64 / (1024.0 * 1024.0),
        samples: records.stats.samples,
        lost_depth: records.lost_depth_fraction(),
        max_range_mm: records.stats.max_cluster_range_mm,
        solve_s: None,
        worst_delta_e: None,
        lovo_median: None,
        app_fit_s: None,
        refine: None,
    };
    let largest_view_mb = records
        .views
        .iter()
        .map(ViewRecords::memory_bytes)
        .max()
        .unwrap_or(0) as f64
        / (1024.0 * 1024.0);
    // The per-channel colour codes of a coloured panel (3 bytes per record, none for a grey one;
    // the bench rig has a uniform surround/panel, so this reads 0 unless a white frame is added).
    let chroma_mb =
        records.views.iter().map(|v| v.chroma.len()).sum::<usize>() as f64 / (1024.0 * 1024.0);
    eprintln!(
        "[{}] traced in {trace_s:.1} s: {valid_pixels} usable pixels, {:.0} MB of records ({chroma_mb:.1} MB of them colour codes), peak estimate {:.0} MB",
        config.name,
        row_base.records_mb,
        row_base.records_mb + largest_view_mb
    );
    if args.skip_solve {
        return row_base;
    }

    let photos = photos_forward(&records, &setup.truth, &NoiseSpec::RAW, 1);
    let fit_config = FitConfig {
        threads: args.threads,
        ..FitConfig::default()
    };
    eprintln!("[{}] solving ...", config.name);
    let started = Instant::now();
    let fit = fit_records(
        &records,
        &photos,
        &fit_config,
        &AtomicBool::new(false),
        &mut |_| {},
    )
    .unwrap_or_else(|e| panic!("[{}] the fit failed: {e}", config.name));
    let solve_s = started.elapsed().as_secs_f64();
    let worst = face_up_errors(&fit, &setup.truth)
        .iter()
        .map(|e| e.delta_e)
        .fold(0.0_f64, f64::max);
    eprintln!("[{}] solved in {solve_s:.1} s", config.name);

    // The two runs of the application: the whole `fit_colour` (it traces again) and the
    // refinement of the zone boundaries.
    let inputs = FitInputs {
        forward: setup.input(),
        observed: &photos,
        config: &fit_config,
        surfaces_for_roughness: None,
    };
    let app_fit_s = args.app_fit.then(|| {
        eprintln!("[{}] fit_colour ...", config.name);
        let started = Instant::now();
        let _fitted = fit_colour(&inputs, &AtomicBool::new(false), &mut |_| {})
            .unwrap_or_else(|e| panic!("[{}] fit_colour failed: {e}", config.name));
        started.elapsed().as_secs_f64()
    });
    let refine = args.refine.then(|| {
        eprintln!("[{}] refining the zone boundaries ...", config.name);
        let zoned = setup
            .truth
            .geometry
            .as_ref()
            .expect("the banded truth has zones");
        let started = Instant::now();
        let result = refine_zone_geometry(
            &inputs,
            zoned,
            &ZoneLocks::new(),
            &RefineOptions::default(),
            &AtomicBool::new(false),
            &mut |_| {},
        )
        .unwrap_or_else(|e| panic!("[{}] the refinement failed: {e}", config.name));
        (started.elapsed().as_secs_f64(), result.evaluations)
    });
    Row {
        solve_s: Some(solve_s),
        worst_delta_e: Some(worst),
        lovo_median: fit.lovo.as_ref().map(|l| l.median_delta_e),
        app_fit_s,
        refine,
        ..row_base
    }
}

fn main() {
    let args = Args::parse();
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    println!(
        "zoning_bench: {} views, {} samples/px, {} px working grid, {} mm stone, {} threads ({} cores)",
        args.views,
        args.samples,
        args.grid_px,
        args.stone_mm,
        if args.threads == 0 {
            "all".to_owned()
        } else {
            args.threads.to_string()
        },
        cores
    );
    let rows: Vec<Row> = args.configs.iter().map(|c| run(*c, &args)).collect();

    println!();
    println!(
        "{:<22} {:>9} {:>9} {:>9} {:>11} {:>9} {:>9} {:>8} {:>9}",
        "configuration",
        "px/view",
        "trace s",
        "budget s",
        "records MB",
        "solve s",
        "worst dE",
        "LOVO",
        "lost dep."
    );
    for row in &rows {
        println!(
            "{:<22} {:>9.0} {:>9.1} {:>4.0}-{:<4.0} {:>11.0} {:>9} {:>9} {:>8} {:>8.3}%",
            row.config.name,
            row.pixels_per_view,
            row.trace_s,
            row.config.trace_budget_s.0,
            row.config.trace_budget_s.1,
            row.records_mb,
            row.solve_s
                .map_or_else(|| "-".to_owned(), |s| format!("{s:.1}")),
            row.worst_delta_e
                .map_or_else(|| "-".to_owned(), |d| format!("{d:.2}")),
            row.lovo_median
                .map_or_else(|| "-".to_owned(), |d| format!("{d:.2}")),
            row.lost_depth * 100.0,
        );
    }
    println!();
    for row in &rows {
        if let Some(seconds) = row.app_fit_s {
            println!(
                "  {}: fit_colour (traces again, then fits) {seconds:.1} s",
                row.config.name
            );
        }
        if let Some((seconds, evaluations)) = row.refine {
            println!(
                "  {}: refinement from the true geometry {seconds:.1} s for {evaluations} evaluations (a trace and a fit each)",
                row.config.name
            );
        }
    }
    println!("budget: solve about 10 s, records + working set under 600 MB peak");
    for row in &rows {
        println!(
            "  {}: {} usable pixels in all views, {} camera-ray samples traced, widest cluster {:.3} mm",
            row.config.name, row.valid_pixels, row.samples, row.max_range_mm
        );
    }
}
