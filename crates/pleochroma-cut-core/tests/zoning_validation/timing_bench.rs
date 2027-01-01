//! Timing tool of the rough-color fit against its performance budget (this was the
//! `zoning_bench` example; it is an ignored test of this target so that the synthetic rig has one
//! consumer).
//!
//! ```text
//! cargo test --release -p pleochroma-cut-core --test zoning_validation -- --ignored timing_zoning_bench --nocapture
//! ZONING_BENCH_VIEWS=8 ZONING_BENCH_PX=384 ZONING_BENCH_SAMPLES=256 ZONING_BENCH_CONFIGS=frosted,polished,immersion ...
//! ```
//!
//! For each configuration it builds a 30 mm irregular scanned-like rough (a noise-displaced
//! icosphere, 320 triangles unless `ZONING_BENCH_MESH_LEVELS` says more), photographs it with
//! orthographic cameras at 24 px/mm (scaled with `ZONING_BENCH_STONE_MM` so that the stone fills
//! the same part of the picture; the zones of the truth are scaled with the stone), traces the rig
//! at the working resolution (384 px across by default), makes noisy photos of a four-zone stone,
//! and runs the solver (`fit_records` with the default settings: multi-start, model comparison,
//! leave-one-view-out). It prints the trace time, the solve time, the size of the stored records
//! and the color error, next to the budget.
//!
//! The photos come from a second trace of the same scene with another random seed and twice the
//! samples, so the solver does not see the very rays it fits; `ZONING_BENCH_SHARED_PHOTOS=1` makes
//! them from the solver's records instead. The independent check against the main tracer is
//! `cross_check.rs`.
//!
//! More timings are on request (set to `1`): `ZONING_BENCH_APP_FIT` runs the whole fit entry point
//! as the application does (with the roughness search of "Frosted (auto)" for the frosted
//! configuration, and with `ZONING_BENCH_HOST` set to an id a host model), `ZONING_BENCH_REFINE`
//! runs the refinement of the zone boundaries from the true geometry, `ZONING_BENCH_SUGGEST` runs
//! the zone suggestion from the residual maps of the solve.
//!
//! Settings (all optional): `ZONING_BENCH_VIEWS` (8), `_SAMPLES` (256), `_PX` (384), `_THREADS`
//! (0 = all cores), `_STONE_MM` (30), `_MESH_LEVELS` (2, at most 6), `_CONFIGS` (frosted,
//! polished, immersion), `_SKIP_SOLVE`. A setting out of range is refused with the reason
//! (`SetupSpec::validate`).
//!
//! What it does not time: the photometry of multi-megapixel photos. Peak memory is the records'
//! exact size (`ForwardRecords::memory_bytes`) plus the largest view; watch the process in Task
//! Manager to confirm it.

use std::{str::FromStr, sync::atomic::AtomicBool, time::Instant};

use pleochroma_cut_core::rough_plan::colour_fit::{
    forward::{SurfaceMap, ViewRecords},
    solve::{
        ColourFit, FitConfig, FitInputs, ObservedView, RoughnessSearch, fit_colour, fit_records,
    },
    zones::{
        RefineOptions, SuggestOptions, SuggestView, ZoneLocks, refine_zone_geometry, suggest_zones,
    },
};

use crate::synth::{
    ColourCase, NoiseSpec, RoughKind, Setup, SetupSpec, Truth, face_up_errors, photos_forward,
};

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

/// The setting `ZONING_BENCH_<name>` parsed, or `default` when it is not set.
fn setting<T: FromStr>(name: &str, default: T) -> T {
    std::env::var(format!("ZONING_BENCH_{name}"))
        .ok()
        .map_or(default, |text| {
            text.trim()
                .parse()
                .unwrap_or_else(|_| panic!("ZONING_BENCH_{name}: '{text}' is not a valid value"))
        })
}

/// Whether the switch `ZONING_BENCH_<name>` is set to `1`.
fn switch(name: &str) -> bool {
    std::env::var(format!("ZONING_BENCH_{name}")).is_ok_and(|text| text.trim() == "1")
}

/// Where the photos of the solve come from.
#[derive(Clone, Copy, PartialEq, Eq)]
enum PhotoSource {
    /// A second trace of the scene with another seed (the default).
    Independent,
    /// The solver's own records.
    Shared,
}

/// The extra timings on request.
#[derive(Clone, Copy, Default)]
struct ExtraTimings {
    app_fit: bool,
    refine: bool,
    suggest: bool,
}

struct Args {
    views: usize,
    samples: usize,
    grid_px: usize,
    threads: usize,
    stone_mm: f64,
    mesh_levels: u32,
    configs: Vec<Config>,
    skip_solve: bool,
    photos: PhotoSource,
    host: Option<String>,
    extra: ExtraTimings,
}

impl Args {
    fn from_environment() -> Self {
        let configs = setting("CONFIGS", "frosted,polished,immersion".to_owned())
            .split(',')
            .map(|name| match name.trim() {
                "frosted" => FROSTED,
                "polished" => POLISHED,
                "immersion" => IMMERSION,
                other => panic!("unknown configuration '{other}'"),
            })
            .collect();
        let args = Self {
            views: setting("VIEWS", 8),
            samples: setting("SAMPLES", 256),
            grid_px: setting("PX", 384),
            threads: setting("THREADS", 0),
            stone_mm: setting("STONE_MM", 30.0),
            mesh_levels: setting("MESH_LEVELS", 2),
            configs,
            skip_solve: switch("SKIP_SOLVE"),
            photos: if switch("SHARED_PHOTOS") {
                PhotoSource::Shared
            } else {
                PhotoSource::Independent
            },
            host: std::env::var("ZONING_BENCH_HOST").ok(),
            extra: ExtraTimings {
                app_fit: switch("APP_FIT"),
                refine: switch("REFINE"),
                suggest: switch("SUGGEST"),
            },
        };
        assert!(
            args.stone_mm.is_finite() && args.stone_mm > 0.0,
            "ZONING_BENCH_STONE_MM needs a positive size"
        );
        for config in &args.configs {
            if let Err(why) = args.spec(*config).validate() {
                panic!("the settings are out of range: {why}");
            }
        }
        args
    }

    /// The setup of `config` for these options.
    fn spec(&self, config: Config) -> SetupSpec {
        SetupSpec {
            rough: config.rough,
            colour: ColourCase::Banded,
            views: self.views,
            grid_px: self.grid_px,
            samples: self.samples,
            threads: self.threads,
            // The irregular stone has a mean radius of 7 mm at scale 1.
            scale: self.stone_mm / 2.0 / 7.0,
            mesh_levels: self.mesh_levels,
            // 24 px/mm for the 30 mm stone; the window keeps its size in pixels, so a stone of
            // another size is photographed at the scale that fills the same part of it.
            px_per_mm: 24.0 * 30.0 / self.stone_mm,
            image_px: 1200,
            window: [100, 100, 1100, 1100],
            dispersion: config.dispersion,
            ..SetupSpec::default()
        }
    }
}

/// Photos of a second trace of the scene: another seed and twice the samples, so the photos do
/// not share the solver's rays.
fn independent_photos(spec: &SetupSpec, truth: &Truth) -> Vec<ObservedView> {
    let photo_spec = SetupSpec {
        seed: spec.seed.wrapping_add(1),
        samples: spec.samples.saturating_mul(2),
        ..spec.clone()
    };
    let records = Setup::with_truth(&photo_spec, truth.clone()).trace();
    photos_forward(&records, truth, &NoiseSpec::RAW, 1)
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
    /// The seconds of the whole fit entry point as the application runs it.
    app_fit_s: Option<f64>,
    /// The seconds and the evaluations of the boundary refinement.
    refine: Option<(f64, usize)>,
    /// The seconds of the zone suggestion and the suggestions made.
    suggest: Option<(f64, usize)>,
}

fn run(config: Config, args: &Args) -> Row {
    let spec = args.spec(config);
    // The zone geometry of the truth is stated for the stone of scale 1: it grows with the stone.
    let truth = Truth::new(spec.colour, spec.offset_mm).scaled(spec.scale);
    let setup = Setup::with_truth(&spec, truth);
    // Made before the solver's records exist, so that the two sets are never in memory together.
    let independent = (!args.skip_solve && args.photos == PhotoSource::Independent).then(|| {
        eprintln!("[{}] tracing the photos ...", config.name);
        independent_photos(&spec, &setup.truth)
    });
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
        suggest: None,
    };
    let largest_view_mb = records
        .views
        .iter()
        .map(ViewRecords::memory_bytes)
        .max()
        .unwrap_or(0) as f64
        / (1024.0 * 1024.0);
    // The per-channel color codes of a colored panel (3 bytes per record, none for a grey one;
    // the bench rig has a uniform surround/panel, so this reads 0 unless a white frame is added).
    let chroma_mb =
        records.views.iter().map(|v| v.chroma.len()).sum::<usize>() as f64 / (1024.0 * 1024.0);
    eprintln!(
        "[{}] traced in {trace_s:.1} s: {valid_pixels} usable pixels, {:.0} MB of records ({chroma_mb:.1} MB of them color codes), peak estimate {:.0} MB",
        config.name,
        row_base.records_mb,
        row_base.records_mb + largest_view_mb
    );
    if args.skip_solve {
        return row_base;
    }

    let photos =
        independent.unwrap_or_else(|| photos_forward(&records, &setup.truth, &NoiseSpec::RAW, 1));
    let fit_config = FitConfig {
        threads: args.threads,
        host_id: args.host.clone(),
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

    let extras = extra_timings(config, args, &setup, &photos, &fit_config, &fit);
    Row {
        solve_s: Some(solve_s),
        worst_delta_e: Some(worst),
        lovo_median: fit.lovo.as_ref().map(|l| l.median_delta_e),
        app_fit_s: extras.app_fit_s,
        refine: extras.refine,
        suggest: extras.suggest,
        ..row_base
    }
}

/// The timings on request that follow the solve.
struct Extras {
    app_fit_s: Option<f64>,
    refine: Option<(f64, usize)>,
    suggest: Option<(f64, usize)>,
}

/// The runs of the application: the whole fit entry point (it traces again), the refinement of
/// the zone boundaries, and the zone suggestion.
fn extra_timings(
    config: Config,
    args: &Args,
    setup: &Setup,
    photos: &[ObservedView],
    fit_config: &FitConfig,
    fit: &ColourFit,
) -> Extras {
    let inputs = FitInputs {
        forward: setup.input(),
        observed: photos,
        config: fit_config,
        surfaces_for_roughness: None,
    };
    // The application searches the skin roughness of a frosted rough ("Frosted (auto)"), which
    // traces and fits again for every roughness tried.
    let app_config = FitConfig {
        roughness: (config.rough == RoughKind::Frosted).then(RoughnessSearch::default),
        ..fit_config.clone()
    };
    let frosted: &(dyn Fn(f32) -> SurfaceMap + Sync) = &SurfaceMap::frosted;
    let app_inputs = FitInputs {
        forward: setup.input(),
        observed: photos,
        config: &app_config,
        surfaces_for_roughness: app_config.roughness.is_some().then_some(frosted),
    };
    let app_fit_s = args.extra.app_fit.then(|| {
        eprintln!("[{}] whole fit ...", config.name);
        let started = Instant::now();
        let _fitted = fit_colour(&app_inputs, &AtomicBool::new(false), &mut |_| {})
            .unwrap_or_else(|e| panic!("[{}] the whole fit failed: {e}", config.name));
        started.elapsed().as_secs_f64()
    });
    let suggest = args.extra.suggest.then(|| {
        eprintln!("[{}] suggesting zones ...", config.name);
        let grid = setup.views[0].grid;
        let views: Vec<SuggestView> = fit
            .residuals
            .iter()
            .map(|map| SuggestView::from_residual(grid, map))
            .collect();
        let options = SuggestOptions {
            structure_evidence: Some(fit.suggest_zoning),
            ..SuggestOptions::default()
        };
        let started = Instant::now();
        let report = suggest_zones(&setup.scene(), &views, &options)
            .unwrap_or_else(|e| panic!("[{}] the suggestion failed: {e}", config.name));
        (started.elapsed().as_secs_f64(), report.suggestions.len())
    });
    let refine = args.extra.refine.then(|| {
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
    Extras {
        app_fit_s,
        refine,
        suggest,
    }
}

/// The table of the rows and the budget lines.
fn print_rows(rows: &[Row]) {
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
    for row in rows {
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
    for row in rows {
        if let Some(seconds) = row.app_fit_s {
            println!(
                "  {}: whole fit (traces again, then fits) {seconds:.1} s",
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
    for row in rows {
        if let Some((seconds, count)) = row.suggest {
            println!(
                "  {}: zone suggestion {seconds:.1} s, {count} suggestions",
                row.config.name
            );
        }
    }
    println!("budget: solve about 10 s, records + working set under 600 MB peak");
    for row in rows {
        println!(
            "  {}: {} usable pixels in all views, {} camera-ray samples traced, widest cluster {:.3} mm",
            row.config.name, row.valid_pixels, row.samples, row.max_range_mm
        );
    }
}

/// The timing tool: the trace, the solve and the budget lines of every configuration.
#[test]
#[ignore = "timing tool: the zoning pipeline on the synthetic rig; run with --release --test zoning_validation -- --ignored timing_zoning_bench --nocapture"]
fn timing_zoning_bench() {
    let args = Args::from_environment();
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
    print_rows(&rows);
}
