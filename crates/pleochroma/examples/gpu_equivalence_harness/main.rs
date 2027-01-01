//! GPU/CPU equivalence harness covering: struct-layout echoes, RNG/integer
//! bit-exactness, geometry/environment (camera ray generation,
//! `intersect_polyhedron`, studio environment sampling, CIE 1931 CMF integration, the HDR
//! environment lookup, and the furnace anchor tying all of those together against
//! analytically computable truth), the full isotropic spectral estimator (Fresnel/TIR
//! with PDF-division throughput, Stokes-Mueller polarized transport, pleochroic
//! Beer-Lambert absorption, Russian roulette, spectral MIS -- cubic materials), and
//! birefringence, both uniaxial (the `theta_c` fixed-point iteration, the 50/50
//! ordinary/extraordinary eigenmode split, `extraordinary_poynting_dir` walk-off) and
//! biaxial (see [`pleochroma::optics::materials::GemMaterial::gpu_supported`], which declines
//! materials whose band sets exceed `MAX_ABSORPTION_BANDS` and zoned materials the GPU zone table
//! cannot render (`renderer::buffers::gpu_material_decline`); see
//! [`pleochroma::renderer::gpu::estimator_check`] and
//! [`pleochroma::renderer::gpu::transport_check`]'s own doc comments).
//!
//! Run the hardware suite explicitly as a feature-gated example. It requires `gpu` and
//! `gpu-self-test`; the full suite also requires the `stone-shadow` probes. The example's
//! test target includes scripted regression tests and ignored physical-GPU estimator measurements.
//!
//! ```text
//! cargo run --profile probe -p pleochroma --features gpu,gpu-self-test,stone-shadow --example gpu_equivalence_harness
//! ```
//!
//! Exits nonzero (via [`std::process::exit`]) if any check fails, after printing
//! diagnostic detail for every failing check -- never a bare assert. A self-check that cannot
//! produce a measurement (a refused submission, a poll timeout, a failed readback, a recorded
//! device failure) returns a `SelfCheckError` naming the check; its group is recorded as failed
//! with that text (the `error` entry of the group in the JSON), and the later groups still run. A
//! group that panics is recorded as failed with the panic text (`panic` entry). The console
//! prints [`pleochroma::BUILD_ID`], and the JSON includes the source hash and WGSL unit digests.
//!
//! Missing GPU hardware and checks unavailable in this build are mandatory skips.
//! Failed, skipped and inconclusive mandatory probes block equivalence. A measured
//! probe needs positive coverage.
//!
//! # Recording a run
//!
//! ```text
//! cargo run --profile probe -p pleochroma --features gpu,gpu-self-test,stone-shadow --example gpu_equivalence_harness \
//!     -- --json crates/pleochroma/docs/gpu_harness_last_run.json --date YYYY-MM-DD
//! ```
//!
//! `--json <path>` writes a machine-readable summary (see `summary.rs`): the `--date` passed
//! on the command line, the adapter, `BUILD_ID`, the skipped checks, every group's verdict, the
//! maximum genuine ULP per tier, every ULP check's statistics, and image comparison statistics.
//! The JSON records the probe verdict tree even if a check fails or the adapter is unavailable.
//! `passed` summarizes mandatory probe execution. `qualified` also requires the full hardware
//! suite, an ordinary shader build and a verified numerical dependency. Exit code 0 means the
//! full run qualified or the requested focused checks passed. Code 1 means checks failed or the
//! full run was ineligible. Codes 2 and 3 indicate adapter/argument and report I/O errors.
//!
//! `--transport-regressions` runs only the focused groups in `transport_regressions.rs`. Its
//! JSON identifies this smaller suite explicitly; a focused pass is not a full renderer
//! qualification.
//!
//! # Tiers
//!
//! - **Tier 0** (GPU self-determinism): [`pleochroma::renderer::gpu::determinism_check`],
//!   plus the furnace-anchor determinism check (two `furnace_accumulate_main`
//!   dispatches, byte-for-byte).
//! - **Tier 1** (integer bit-exactness against the CPU, zero tolerance, plus the
//!   struct-layout echo tests): [`pleochroma::renderer::gpu::rng_check`]'s
//!   `RngCheckResult::tier1_passed`, [`pleochroma::renderer::gpu::layout_check`]
//!   (`GpuGemMaterial`, `GpuFacetPlane`, `GpuCameraParams`, `GpuRay`).
//! - **Tier 2** (per-function ULP budgets against `optics::*`): `lambdas`, camera ray
//!   generation, `cie_1931_cmf`, `blackbody_spectrum`, `sample_studio_environment`, and
//!   `hdr_env_radiance_at` -- and `intersect_polyhedron`'s case-bank check
//!   (a discrete facet-index comparison, not a bare ULP sweep). Also the Mueller-matrix
//!   constructors + application, `signed_frame_rotation_psi`, `tir_phase_delta`,
//!   `DispersionModel::evaluate`, `spectral_absorption`,
//!   `ordinary`/`extraordinary_eigen_polarization`, and `isotropic_channel_alpha` --
//!   see [`pleochroma::renderer::gpu::transport_check`]'s own doc comment for what is
//!   deliberately NOT covered as a standalone check (a bare Fresnel
//!   `r_s`/`r_p`/`t_s`/`t_p`-from-physics sweep) and why.
//! - **Furnace anchor**: [`pleochroma::renderer::gpu::furnace_check`] (uniform
//!   environment, zero geometry) plus
//!   [`pleochroma::renderer::gpu::estimator_check::run_furnace`] (a real colorless
//!   non-dispersive gem inside a uniform environment) -- both glue every ported
//!   function together against a uniform environment whose expected XYZ is
//!   analytically computable, checking both CPU and GPU against that
//!   independently-derived truth rather than merely against each other.
//! - **Tier 3** (statistical image comparison):
//!   [`pleochroma::renderer::gpu::estimator_check::run_image_comparison`] -- Welford
//!   per-pixel mean/M2 on CPU and GPU DISJOINT sample ranges (as production renders
//!   would split work), z-score, and connected-component clustering of failing pixels.
//!   The measured, unavoidable ULP-scale float divergence this harness already found
//!   (see `rng_check`'s module doc comment) is exactly why this comparison is
//!   variance-scaled statistical rather than exact. Also two instances on real
//!   uniaxial-birefringent built-ins: Zircon (`birefringence_delta = +0.0590`) and
//!   Tourmaline (strongly negative, `-0.0210`). The pass rule also bounds the image-aggregate
//!   mean z (five standard errors) of whichever of X, Y and Z is farthest from zero, so a
//!   uniform factor error or a color shift that keeps Y passes neither.
//! - **Exit collection** (`exit_collection_checks.rs`): the estimator the applications run
//!   by default, which no other group dispatches (the library default is `Branching`).
//!   Diamond and Zircon on the production frame renderer, with separate Branching and
//!   ExitCollection dispatches. Qualification requires the fixed matched CPU frames, estimator
//!   sensitivity on both backends, and fresh randomized paired convergence.
//!
//! The isotropic estimator dispatch handles cubic materials only. Uniaxial
//! birefringence uses the SAME megakernel and dispatch path (not a separate kernel) --
//! see `shaders/spectral_transport.wgsl`'s own header comment for how the isotropic
//! case is provably a special case of the general uniaxial computation, not a parallel
//! code path. The SAME megakernel further generalizes to genuinely biaxial materials
//! (Alexandrite, Topaz, Tanzanite): the `BiaxialIndicatrix` machinery (`wave_indices`,
//! `eigen_polarizations`, `mode_poynting_dir`, `resolve_entry_mode`) plus the
//! three-coefficient pleochroic absorption path. Whether this verified port is
//! actually routed to for a real render is governed entirely by
//! [`pleochroma::optics::materials::GemMaterial::gpu_supported`] -- read that
//! function's own doc comment for the current state, don't infer it from this harness
//! passing alone.

use pleochroma::renderer::gpu::GpuContext;

mod checks;
mod common;
mod event_wavefront_checks;
mod exit_collection_checks;
mod frosted_girdle_and_edge_rounding;
mod lighting_and_pipeline_checks;
mod nee_checks;
mod phase0_1_geometry_environment;
mod phase2_transport;
mod phase3_uniaxial;
mod phase4_biaxial;
mod scattering_and_absorption;
mod summary;
mod transport_regressions;

use event_wavefront_checks::run_event_wavefront_pipeline_checks;
use exit_collection_checks::run_exit_collection_qualification;
use frosted_girdle_and_edge_rounding::{
    run_task2_edge_rounding_checks, run_task2_frosted_girdle_checks,
};
use lighting_and_pipeline_checks::{
    run_all_specialisation_checks, run_chunk_check, run_lighting_model_checks,
    run_wavefront_pipeline_checks,
};
use nee_checks::run_frosted_nee_checks;
use phase0_1_geometry_environment::run_phase0_and_phase1_checks;
use phase2_transport::run_phase2_checks;
use phase3_uniaxial::run_phase3_checks;
use phase4_biaxial::run_phase4_checks;
use scattering_and_absorption::{
    run_p1_absorption_path_scale_checks, run_task1_scattering_checks, run_zoning_checks,
};

/// The process exit codes, as the module doc's matrix documents them.
#[derive(Clone, Copy)]
enum RunExit {
    /// Every check passed.
    Passed = 0,
    /// A check failed.
    CheckFailed = 1,
    /// No adapter was found, or the command line was bad.
    NoAdapterOrBadArgs = 2,
    /// The `--json` summary could not be written.
    SummaryWriteFailed = 3,
}

impl RunExit {
    /// The code `std::process::exit` takes.
    const fn code(self) -> i32 {
        self as i32
    }
}

/// Runs every check group in order -- a failing or panicking group never stops the later ones --
/// records each group's verdict for the run summary, and returns whether all of them passed.
fn run_all_groups(recorder: &mut summary::Recorder, ctx: &GpuContext) -> bool {
    use summary::group;
    summary::run_groups(
        recorder,
        vec![
            group("phase0_and_phase1", move |rec| {
                run_phase0_and_phase1_checks(rec, &checks::Gpu(ctx))
            }),
            group("phase2_isotropic_estimator", move |rec| {
                run_phase2_checks(rec, ctx)
            }),
            group("phase3_uniaxial", move |rec| run_phase3_checks(rec, ctx)),
            group("phase4_biaxial", move |rec| run_phase4_checks(rec, ctx)),
            group("inclusion_scattering", move |rec| {
                run_task1_scattering_checks(rec, ctx)
            }),
            group("frosted_girdle", move |rec| {
                run_task2_frosted_girdle_checks(rec, ctx)
            }),
            group("edge_rounding", move |rec| {
                run_task2_edge_rounding_checks(rec, ctx)
            }),
            group("absorption_path_scale", move |rec| {
                run_p1_absorption_path_scale_checks(rec, ctx)
            }),
            group("lighting_models", move |rec| {
                run_lighting_model_checks(rec, &checks::Gpu(ctx))
            }),
            group("chunked_dispatch", run_chunk_check),
            group("wavefront_pipeline", run_wavefront_pipeline_checks),
            group("kernel_specialisation", move |rec| {
                run_all_specialisation_checks(rec, ctx)
            }),
            group("hdr_nee", move |rec| run_frosted_nee_checks(rec, ctx)),
            group("zoned_absorption", move |rec| run_zoning_checks(rec, ctx)),
            group("event_wavefront", move |rec| {
                run_event_wavefront_pipeline_checks(rec, ctx)
            }),
            group("event_wavefront_cpu_reference", move |rec| {
                event_wavefront_checks::run_event_wavefront_cpu_checks(rec, ctx)
            }),
            group("exit_collection", move |rec| {
                Ok(run_exit_collection_qualification(rec, ctx))
            }),
        ],
    )
}

fn main() {
    let options = match summary::parse_cli(std::env::args().skip(1)) {
        Ok(options) => options,
        Err(message) => {
            eprintln!("gpu_equivalence_harness: {message}");
            eprintln!("{}", summary::USAGE);
            std::process::exit(RunExit::NoAdapterOrBadArgs.code());
        }
    };

    // Without a subscriber, `GpuContext::acquire_async`'s `on_uncaptured_error` handler's
    // `tracing::error!` call goes nowhere -- the actual wgpu validation/device error text
    // that produces a `GpuFrameError::DeviceLost` report below would otherwise be
    // unrecoverable from this binary's output. `warn` level (not `info`/`debug`) keeps
    // this quiet on a clean run; `fmt().with_writer(stderr)` keeps it off the
    // check-by-check `stdout` log this harness is meant to be grepped from.
    tracing_subscriber::fmt()
        .with_max_level(tracing::Level::WARN)
        .with_writer(std::io::stderr)
        .init();

    println!("pleochroma::BUILD_ID = {}", pleochroma::BUILD_ID);

    let mut recorder = summary::Recorder::new();
    let ctx = match GpuContext::acquire() {
        Ok(ctx) => ctx,
        Err(e) => {
            let suite = if options.transport_regressions {
                "transport_regressions"
            } else {
                "full"
            };
            let reason = format!("cannot acquire a GPU adapter: {e}");
            record_unavailable_hardware(&mut recorder, &reason);
            write_report(
                &recorder,
                options.json_path.as_deref().zip(options.date.as_deref()),
                suite,
                &summary::AdapterIdentity::unavailable(),
                false,
            );
            eprintln!("gpu_equivalence_harness: {reason}");
            std::process::exit(RunExit::NoAdapterOrBadArgs.code());
        }
    };
    let adapter_info = ctx.adapter.get_info();
    let adapter_label = format!(
        "{} ({:?}, backend={:?}, vendor={:#06x}, device={:#06x}, driver={} {})",
        adapter_info.name,
        adapter_info.device_type,
        adapter_info.backend,
        adapter_info.vendor,
        adapter_info.device,
        adapter_info.driver,
        adapter_info.driver_info,
    );
    println!("adapter: {adapter_label}");

    let hardware = matches!(
        adapter_info.device_type,
        wgpu::DeviceType::IntegratedGpu | wgpu::DeviceType::DiscreteGpu
    );
    if !hardware {
        record_unavailable_hardware(
            &mut recorder,
            "adapter did not identify itself as a physical GPU",
        );
    }

    let (suite, all_passed) = if options.transport_regressions {
        (
            "transport_regressions",
            transport_regressions::run(&mut recorder, &ctx),
        )
    } else {
        ("full", run_all_groups(&mut recorder, &ctx))
    };

    let all_passed = summary::execution_passed(&recorder, all_passed && hardware);
    let identity = summary::AdapterIdentity {
        label: adapter_label,
        driver: adapter_info.driver.clone(),
        driver_info: adapter_info.driver_info,
        features: ctx
            .adapter
            .features()
            .iter_names()
            .map(|(name, _)| name.to_owned())
            .collect(),
    };
    write_report(
        &recorder,
        options.json_path.as_deref().zip(options.date.as_deref()),
        suite,
        &identity,
        all_passed,
    );
    report_run_verdict(&recorder, all_passed, options.transport_regressions)
}

fn record_unavailable_hardware(recorder: &mut summary::Recorder, reason: &str) {
    summary::run_groups(
        recorder,
        vec![summary::group("hardware_availability", |rec| {
            summary::record_required_skip(rec, "real_gpu", reason);
            Ok(false)
        })],
    );
}

fn write_report(
    recorder: &summary::Recorder,
    destination: Option<(&std::path::Path, &str)>,
    suite: &str,
    adapter: &summary::AdapterIdentity,
    passed: bool,
) {
    let Some((path, date)) = destination else {
        return;
    };
    let header = summary::RunHeader {
        suite,
        date,
        build_id: pleochroma::BUILD_ID,
        adapter: &adapter.label,
        driver: &adapter.driver,
        driver_info: &adapter.driver_info,
        features: &adapter.features,
    };
    match summary::write_json(recorder, path, &header, passed) {
        Ok(()) => println!("gpu_equivalence_harness: wrote {}", path.display()),
        Err(error) => {
            eprintln!(
                "gpu_equivalence_harness: cannot write {}: {error}",
                path.display()
            );
            std::process::exit(RunExit::SummaryWriteFailed.code());
        }
    }
}

/// Prints the verdict and selects the exit code for the requested suite.
fn report_run_verdict(
    recorder: &summary::Recorder,
    all_passed: bool,
    transport_regressions: bool,
) -> ! {
    println!();
    println!(
        "gpu_equivalence_harness: {}",
        summary::verdict_line(recorder, all_passed, transport_regressions)
    );
    let qualified = summary::qualified(recorder, all_passed, transport_regressions);
    if all_passed && !transport_regressions && !qualified {
        println!(
            "gpu_equivalence_harness: equivalence qualification blocked (shader diagnostic: {}, verified numerical dependency: {})",
            pleochroma::SHADER_DIAGNOSTIC,
            pleochroma::NUMERICAL_DEPENDENCY_VERIFIED
        );
    }
    let exit = if all_passed && (transport_regressions || qualified) {
        RunExit::Passed
    } else {
        RunExit::CheckFailed
    };
    std::process::exit(exit.code());
}

#[cfg(test)]
mod tests {
    use super::RunExit;

    #[test]
    fn exit_codes_match_the_documented_matrix() {
        assert_eq!(RunExit::Passed.code(), 0);
        assert_eq!(RunExit::CheckFailed.code(), 1);
        assert_eq!(RunExit::NoAdapterOrBadArgs.code(), 2);
        assert_eq!(RunExit::SummaryWriteFailed.code(), 3);
    }
}
