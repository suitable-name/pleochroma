//! Profile-guided-optimization training workload.
//!
//! Run by `scripts/pgo-build.ps1` and `scripts/pgo-bolt-build.sh` inside an instrumented
//! build. It exercises the CPU code paths that a production binary (`pleochroma-worker`,
//! `pleochroma-cut`) runs, across the optical material classes. `main` first sets the
//! estimator every application sets, `Estimator::APP_DEFAULT` (exit collection), and the
//! tracer stages trace through the production frame loop
//! (`renderer::cpu_frame::trace_pixels_interleaved_surface`):
//!
//! - `train_tracer`: the spectral path tracer (`optics::raytracer::transport`) over
//!   isotropic, uniaxial and biaxial built-in materials, with plain and frosted finishes,
//!   inclusion scattering and edge rounding. Also covers `PlanesSoA32` intersection, the
//!   guide prepass, the A-Trous denoiser, and both the linear HDR and the 8-bit sRGB outputs.
//! - `train_branching_fallback`: one frame per material with the library default,
//!   `Estimator::Branching`, the estimator of the frames where exit collection does not
//!   apply (tools, fluorescence, ground or rough facets, Tray Reflection, next-event
//!   estimation) and of the path-cache runs.
//! - `train_adaptive`: the adaptive CPU render (`cpu_frame::render_adaptive_surface`).
//! - `train_lighting`: every `LightingPreset::ALL` entry, which covers all six
//!   `LightingModel`s (Studio, `IsoHemisphere`, `LightTent`, `DaylightDome`, `Aset` and
//!   `DaylightSun`), through the same `TraceJob` path. Also one synthetic HDR
//!   equirectangular map through `EnvironmentSource::HdrMap`, the second branch of the
//!   ray-miss lookup. `train_tracer` visits only two presets, chosen for material coverage.
//! - `train_brep`: the `.asc` writer round trip (`to_asc_string`, reparsed) and B-Rep
//!   reconstruction from real cutting instructions (`reconstruct_validated_brep_from_asc`).
//! - `train_solver`: the meet-point solver, plain and verified (`geometry::meet_solver`), on
//!   three synthetic schedules and five real `.asc` designs. Then the CAD-preview
//!   measurement and mesh build (`stone_metrics::{measure_solid, build_solid_mesh}`).
//! - `train_tilt`: the tilt sweep (`color::metrics::evaluate_full_axis_profile_at_azimuth`)
//!   over every `PROFILE_AZIMUTHS_DEG` axis, as used by the worker's `TILT_CURVES` request
//!   and the cut app's tilt panel.
//! - `train_gpu`: only with `--features gpu` and an adapter present. The CPU-side chunked
//!   dispatch and readback of `GpuFrameRenderer::accumulate`. The WGSL compute shader itself is
//!   not trained, since LLVM PGO cannot see it.
//! - `train_guide`: the guide prepass with the path signature (`n_d = 1.76`) at 800x600 and
//!   1080p (`stages_extra`).
//! - `train_denoise_signature`: the A-Trous denoiser with a path signature at 800x600
//!   (`stages_extra`). `train_tracer` also denoises every second preset with a signature.
//! - `train_tilt_sweep`: `evaluate_all_axes_profiles_geom` and `_stepped_geom`, 721
//!   evaluations each at `PGO_SCALE=1` (`stages_extra`).
//! - `train_ray`, `train_path_cache`, `train_zoned`, `train_inclusions`, `train_tools`,
//!   `train_ground`, `train_nee_scatter`, `train_tables`, `train_optical_image`
//!   (`stages_paths`): one compact stage per app path the stages above leave cold. Each runs one
//!   to three scenes of `96x72` pixels at 8 samples (`PGO_SCALE=1`), far fewer samples per scene
//!   than the `[tracer]` stage. The stage tags are `ray` (the Ray-Traced engine),
//!   `path_cache`, `zoned` (zoned absorption), `inclusions` (oriented inclusions and Bragg
//!   domains), `tools` (concave tools), `ground` (ground and rough facets, abraded edges), `nee`
//!   (next-event estimation in a scattering stone), `tables` (the optics tables on) and `image`
//!   (`evaluate_optical_image_threaded`). Fluorescence is not trained.
//!
//! `train_lighting`'s HDR map is a procedural 1024x512 panorama (sun, softboxes, sky), not
//! a toy 8x4 gradient. `--print-simd-tier` prints the dispatcher's tier and exits.
//!
//! Stage coverage is not measured; the list above is maintained by hand.
//!
//! Not trained here: the database (`pleochroma-vault` is never opened), file I/O, and the
//! WGSL compute shader. `pleochroma-net`'s wire protocol cannot be trained from this crate
//! without a dependency cycle. `scripts/pgo-bolt-build.sh` covers it instead, by running
//! `pleochroma-net`'s `scene_roundtrip` test under instrumentation as a second training
//! binary.
//!
//! Deterministic and self-contained. The runtime scales with `PGO_SCALE`; each stage prints
//! its own time. The `[tracer]` and `[solver]` stages dominate, the solver mostly
//! from CrackOtto-Step's many facet-plane instances. Honours:
//!
//! - `PLEOCHROMA_SIMD=scalar|avx2|avx512` so a portable (scalar) build can be trained on
//!   an AVX machine -- see `simd::simd_level`.
//! - `PLEOCHROMA_SAMPLES=<n>`: overrides the tracer's samples-per-pixel directly (what
//!   `scripts/pgo-bolt-build.sh --samples` sets), at least 1; takes priority over
//!   `PGO_SCALE` for that one number.
//! - `PGO_SCALE=<factor>` (default `1.0`): scales every stage's frame size, sample
//!   count, and iteration count by this factor, for a bounded total runtime, except the
//!   fixed-size `.asc` round trip of `train_brep`. `0.05` is small enough to prove every
//!   stage executes in a few seconds; values above `1.0` are honoured for a deliberately
//!   heavier training run.
//! - `PGO_TRAIN_SKIP_GPU=1`: skips `train_gpu` even in a `gpu`-feature build (the
//!   stage already skips itself gracefully when no adapter is present; this is for
//!   deliberately excluding GPU dispatch code from the profile instead).
//!
//! ```text
//! cargo run --release -p pleochroma --all-features --example pgo_train
//! PGO_SCALE=0.05 cargo run --release -p pleochroma --features hdr,serde --example pgo_train
//! ```

mod schedules;
mod stages;
mod stages_extra;
mod stages_paths;

use pleochroma_example_support::{
    pgo_scale_rules as scale_rules, pgo_training_run as training_run,
};

use pleochroma::optics::raytracer::{Estimator, set_default_estimator};
#[cfg(feature = "gpu")]
use stages::train_gpu;
use stages::{
    train_adaptive, train_branching_fallback, train_brep, train_lighting, train_solver, train_tilt,
    train_tracer,
};
use stages_extra::{train_denoise_signature, train_guide, train_tilt_sweep};
use stages_paths::{
    skipped_scenes, train_ground, train_inclusions, train_nee_scatter, train_optical_image,
    train_path_cache, train_ray, train_tables, train_tools, train_zoned,
};
use std::time::Instant;
use training_run::exit_code;

/// `PGO_SCALE` environment variable (default `1.0`, clamped to a sane positive range),
/// read once and shared by every stage below.
fn pgo_scale() -> f32 {
    std::env::var("PGO_SCALE")
        .ok()
        .and_then(|s| s.parse::<f32>().ok())
        .filter(|v| v.is_finite() && *v > 0.0)
        .unwrap_or(1.0)
        .clamp(0.01, 20.0)
}

/// The dispatcher's chosen tier as the `PLEOCHROMA_SIMD` spelling, for
/// `--print-simd-tier`.
const fn tier_name(level: pleochroma::simd::SimdLevel) -> &'static str {
    match level {
        pleochroma::simd::SimdLevel::Scalar => "scalar",
        pleochroma::simd::SimdLevel::Avx2 => "avx2",
        pleochroma::simd::SimdLevel::Avx512 => "avx512",
    }
}

fn main() {
    // `scripts/pgo-build.ps1` runs this with `PLEOCHROMA_SIMD` unset to learn the host's
    // native tier, then trains the tier build again at that tier.
    if std::env::args().any(|a| a == "--print-simd-tier") {
        println!("{}", tier_name(pleochroma::simd::simd_level()));
        return;
    }
    let scale = pgo_scale();
    // The estimator every application sets at start-up; the frames below prepare their
    // materials with it, as the apps do.
    set_default_estimator(Estimator::APP_DEFAULT);
    println!(
        "pgo_train: simd level {:?}, PGO_SCALE={scale}, estimator {}",
        pleochroma::simd::simd_level(),
        pleochroma::optics::raytracer::default_estimator().cli_word()
    );
    let start = Instant::now();

    let t0 = Instant::now();
    let tracer_checksum = train_tracer(scale);
    println!("pgo_train: [tracer] stage done in {:.2?}", t0.elapsed());

    let t0 = Instant::now();
    let lighting_checksum = train_lighting(scale);
    println!("pgo_train: [lighting] stage done in {:.2?}", t0.elapsed());

    let t0 = Instant::now();
    let branching_checksum = train_branching_fallback(scale);
    println!("pgo_train: [branching] stage done in {:.2?}", t0.elapsed());

    let t0 = Instant::now();
    let adaptive_checksum = train_adaptive(scale);
    println!("pgo_train: [adaptive] stage done in {:.2?}", t0.elapsed());

    let t0 = Instant::now();
    let brep_checksum = train_brep();
    println!("pgo_train: [brep]   stage done in {:.2?}", t0.elapsed());

    let t0 = Instant::now();
    let solver_checksum = train_solver(scale);
    println!("pgo_train: [solver] stage done in {:.2?}", t0.elapsed());

    let t0 = Instant::now();
    let tilt_checksum = train_tilt(scale);
    println!("pgo_train: [tilt]   stage done in {:.2?}", t0.elapsed());

    let t0 = Instant::now();
    let guide_checksum = train_guide(scale);
    println!("pgo_train: [guide]  stage done in {:.2?}", t0.elapsed());

    let t0 = Instant::now();
    let denoise_checksum = train_denoise_signature(scale);
    println!(
        "pgo_train: [denoise_sig] stage done in {:.2?}",
        t0.elapsed()
    );

    let t0 = Instant::now();
    let sweep_checksum = train_tilt_sweep(scale);
    println!("pgo_train: [tilt_sweep] stage done in {:.2?}", t0.elapsed());

    let t0 = Instant::now();
    let ray_checksum = train_ray(scale);
    println!("pgo_train: [ray]    stage done in {:.2?}", t0.elapsed());

    let t0 = Instant::now();
    let cache_checksum = train_path_cache(scale);
    println!("pgo_train: [path_cache] stage done in {:.2?}", t0.elapsed());

    let t0 = Instant::now();
    let zoned_checksum = train_zoned(scale);
    println!("pgo_train: [zoned]  stage done in {:.2?}", t0.elapsed());

    let t0 = Instant::now();
    let inclusions_checksum = train_inclusions(scale);
    println!("pgo_train: [inclusions] stage done in {:.2?}", t0.elapsed());

    let t0 = Instant::now();
    let tools_checksum = train_tools(scale);
    println!("pgo_train: [tools]  stage done in {:.2?}", t0.elapsed());

    let t0 = Instant::now();
    let ground_checksum = train_ground(scale);
    println!("pgo_train: [ground] stage done in {:.2?}", t0.elapsed());

    let t0 = Instant::now();
    let nee_checksum = train_nee_scatter(scale);
    println!("pgo_train: [nee]    stage done in {:.2?}", t0.elapsed());

    let t0 = Instant::now();
    let tables_checksum = train_tables(scale);
    println!("pgo_train: [tables] stage done in {:.2?}", t0.elapsed());

    let t0 = Instant::now();
    let image_checksum = train_optical_image(scale);
    println!("pgo_train: [image] stage done in {:.2?}", t0.elapsed());

    #[cfg(feature = "gpu")]
    let gpu_checksum = {
        let t0 = Instant::now();
        let c = train_gpu(scale);
        println!("pgo_train: [gpu]    stage done in {:.2?}", t0.elapsed());
        c
    };
    #[cfg(not(feature = "gpu"))]
    let gpu_checksum = 0.0f32;

    println!(
        "pgo_train done in {:.1?} (checksums tracer={tracer_checksum:.3} lighting={lighting_checksum:.3} \
         branching={branching_checksum:.3} adaptive={adaptive_checksum:.3} brep={brep_checksum:.6} solver={solver_checksum:.6} tilt={tilt_checksum:.3} guide={guide_checksum:.3} \
         denoise_sig={denoise_checksum:.3} tilt_sweep={sweep_checksum:.3} ray={ray_checksum:.3} \
         path_cache={cache_checksum:.3} zoned={zoned_checksum:.3} inclusions={inclusions_checksum:.3} \
         tools={tools_checksum:.3} ground={ground_checksum:.3} nee={nee_checksum:.3} \
         tables={tables_checksum:.3} image={image_checksum:.3} gpu={gpu_checksum:.3})",
        start.elapsed()
    );
    // A scene the engine refused leaves its path cold in the profile. The run fails,
    // so the instrumented build is not used to optimise an untrained path.
    let skipped = skipped_scenes();
    let code = exit_code(skipped);
    if code != 0 {
        eprintln!("pgo_train: {skipped} training scene(s) were refused (see SKIPPED above)");
        std::process::exit(code);
    }
}
