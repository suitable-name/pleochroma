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
//! Not a `cargo test` target: it needs a real GPU adapter, which isn't guaranteed on
//! every machine that builds this workspace, so this is a `gpu`-feature-gated example
//! instead (see this crate's `Cargo.toml`, `required-features = ["gpu", "gpu-self-test"]`;
//! `gpu-self-test` builds the `renderer::gpu` check modules it runs), run explicitly. The
//! qualification command also enables `stone-shadow`, without which the three tray-shadow
//! checks (the shadow lookup, "Diamond, Stone Shadow" and "Tray Reflection + Stone Shadow")
//! are left out:
//!
//! ```text
//! cargo run --profile probe -p pleochroma --features gpu,gpu-self-test,stone-shadow --example gpu_equivalence_harness
//! ```
//!
//! Exits nonzero (via [`std::process::exit`]) if any check fails, after printing
//! diagnostic detail for every failing check -- never a bare assert. A group that panics
//! (a library check that cannot read a rejected dispatch back) is recorded as failed with the
//! panic text, and the later groups still run. Prints [`pleochroma::BUILD_ID`] at the top so a
//! failure report is traceable to the exact source snapshot (Rust *and* WGSL) that produced it.
//!
//! If no GPU adapter is available at all, this reports that plainly and exits nonzero
//! -- it does not panic, and it does not report untested checks as passing. A check the
//! build leaves out is a skipped check: it is listed on the verdict line and in the JSON's
//! `skipped_checks`, never counted as passed. A check that compares nothing fails.
//!
//! # Recording a run
//!
//! ```text
//! cargo run --profile probe -p pleochroma --features gpu,gpu-self-test,stone-shadow --example gpu_equivalence_harness \
//!     -- --json crates/pleochroma/docs/gpu_harness_last_run.json --date 2026-09-30
//! ```
//!
//! `--json <path>` writes a machine-readable summary (see `summary.rs`): the `--date` passed
//! on the command line, the adapter, `BUILD_ID`, the skipped checks, every group's verdict, the
//! maximum genuine ULP per tier, every ULP check's statistics, every image comparison's z-score
//! statistics and the verdict. The verdict line is built from what the run recorded, not from a
//! fixed list. The JSON is written even when a check failed (with `"passed": false`), and never
//! when no adapter was found -- a run that tested nothing leaves no artefact. Exit codes: 0 all
//! passed, 1 a check failed, 2 no adapter or bad command line, 3 the summary could not be
//! written.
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
//!   (`GpuGemMaterial`, `GpuFacetPlane`, `GpuCameraParams`, `GpuRay`, `GpuHitRecord`).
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
//!   Diamond and Zircon on the production frame renderer, collected against branching, and
//!   against the CPU tracer's frames of the same samples.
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

mod common;
mod event_wavefront_checks;
mod exit_collection_checks;
mod frosted_girdle_and_edge_rounding;
mod lighting_and_pipeline_checks;
mod nee_and_g7_checks;
mod phase0_1_geometry_environment;
mod phase2_transport;
mod phase3_uniaxial;
mod phase4_biaxial;
mod scattering_and_absorption;
mod summary;
mod transport_regressions;

use event_wavefront_checks::run_event_wavefront_pipeline_checks;
use exit_collection_checks::run_exit_collection_checks;
use frosted_girdle_and_edge_rounding::{
    run_task2_edge_rounding_checks, run_task2_frosted_girdle_checks,
};
use lighting_and_pipeline_checks::{
    run_all_specialisation_checks, run_chunk_check, run_lighting_model_checks,
    run_wavefront_pipeline_checks,
};
use nee_and_g7_checks::run_finding_g7_nee_checks;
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
fn run_all_groups(ctx: &GpuContext) -> bool {
    use summary::group;
    summary::run_groups(vec![
        group("phase0_and_phase1", move || {
            run_phase0_and_phase1_checks(ctx)
        }),
        group("phase2_isotropic_estimator", move || run_phase2_checks(ctx)),
        group("phase3_uniaxial", move || run_phase3_checks(ctx)),
        group("phase4_biaxial", move || run_phase4_checks(ctx)),
        group("inclusion_scattering", move || {
            run_task1_scattering_checks(ctx)
        }),
        group("frosted_girdle", move || {
            run_task2_frosted_girdle_checks(ctx)
        }),
        group("edge_rounding", move || run_task2_edge_rounding_checks(ctx)),
        group("absorption_path_scale", move || {
            run_p1_absorption_path_scale_checks(ctx)
        }),
        group("lighting_models", move || run_lighting_model_checks(ctx)),
        group("chunked_dispatch", run_chunk_check),
        group("wavefront_pipeline", run_wavefront_pipeline_checks),
        group("kernel_specialisation", move || {
            run_all_specialisation_checks(ctx)
        }),
        group("hdr_nee", move || run_finding_g7_nee_checks(ctx)),
        group("zoned_absorption", move || run_zoning_checks(ctx)),
        group("event_wavefront", move || {
            run_event_wavefront_pipeline_checks(ctx)
        }),
        group("event_wavefront_cpu_reference", move || {
            event_wavefront_checks::run_event_wavefront_cpu_checks(ctx)
        }),
        group("exit_collection", run_exit_collection_checks),
    ])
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

    let ctx = match GpuContext::acquire() {
        Ok(ctx) => ctx,
        Err(e) => {
            eprintln!("gpu_equivalence_harness: cannot acquire a GPU adapter: {e}");
            eprintln!(
                "gpu_equivalence_harness: this is a clean skip, not a crash -- no GPU-feature \
                 check below could run. Nothing was tested; do not treat this as a pass."
            );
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

    let (suite, all_passed) = if options.transport_regressions {
        ("transport_regressions", transport_regressions::run(&ctx))
    } else {
        ("full", run_all_groups(&ctx))
    };

    if let (Some(path), Some(date)) = (&options.json_path, &options.date) {
        let header = summary::RunHeader {
            suite,
            date,
            build_id: pleochroma::BUILD_ID,
            adapter: &adapter_label,
        };
        match summary::write_json(path, &header, all_passed) {
            Ok(()) => println!("gpu_equivalence_harness: wrote {}", path.display()),
            Err(e) => {
                eprintln!(
                    "gpu_equivalence_harness: cannot write {}: {e}",
                    path.display()
                );
                std::process::exit(RunExit::SummaryWriteFailed.code());
            }
        }
    }

    report_run_verdict(all_passed, options.transport_regressions)
}

/// Prints the final suite verdict and exits: 0 when every check passed, 1 otherwise.
fn report_run_verdict(all_passed: bool, transport_regressions: bool) -> ! {
    println!();
    println!(
        "gpu_equivalence_harness: {}",
        summary::verdict_line(all_passed, transport_regressions)
    );
    let exit = if all_passed {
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
