//! Checksum-regression and timing micro-benchmark for the two CPU hot paths: the spectral
//! tracer (a fixed ray set through a Tourmaline round brilliant, 24 bounces) and the
//! meet-point solver (repeated full solves of one mid-size design). Prints wall
//! times, the detected SIMD dispatch level, and two CHECKSUMS that must never change
//! unless a numerical change is deliberate and re-baselined:
//!
//! - tracer: [`TRACER_CHECKSUM`] -- checksum for a fixed ray set through Tourmaline (uniaxial),
//!   sensitive to any physics change in `optics::raytracer`/`simd`; re-baseline deliberately,
//!   never silently
//! - solver mast checksum: [`SOLVER_CHECKSUM`]; it changes only with a deliberate solver
//!   numerics change
//!
//! Each checksum is compared with its pinned value, and the run exits with status 1 when one
//! differs. After a deliberate numerical change, run with `--rebaseline` to print the new values
//! (the run then exits 0) and update the constants. The tracer checksum is compared to 1e-6
//! relative and the solver's to 1e-8 relative, so a drift below those tolerances is not detected.
//!
//! Run before and after any change to `optics::raytracer`, `simd`, or
//! `geometry::meet_solver`. The timings are single runs, so use an otherwise idle machine.
//!
//! ```text
//! cargo run --profile probe -p pleochroma --example simd_bench
//! ```

use glam::Vec3;
use pleochroma::{
    geometry::cuts::StandardGemCuts,
    optics::{
        materials::GemMaterial,
        raytracer::{
            LightingPreset, Ray, build_plane_soa, hash_u32, trace_spectral_ray_with_finish_soa,
        },
    },
};
use std::time::Instant;

/// The pinned tracer checksum of the fixed ray set.
const TRACER_CHECKSUM: Vec3 = Vec3::new(17811.94, 20155.729, 17381.953);

/// The pinned solver mast checksum.
const SOLVER_CHECKSUM: f64 = 154.252_885_863;

/// Relative tolerance of the tracer comparison: the pinned digits were written with five to
/// seven significant figures.
const TRACER_TOLERANCE: f32 = 1e-6;

/// Whether the tracer checksum matches the pinned one to the digits written down.
fn tracer_matches(checksum: Vec3) -> bool {
    checksum
        .to_array()
        .into_iter()
        .zip(TRACER_CHECKSUM.to_array())
        .all(|(got, want)| (got - want).abs() <= TRACER_TOLERANCE * want.abs())
}

fn main() {
    let rebaseline = std::env::args().any(|arg| arg == "--rebaseline");
    println!("simd level: {:?}", pleochroma::simd::simd_level());

    // ---- Tracer benchmark: fixed ray set, real material, deep bounces. ----
    let planes = StandardGemCuts::standard_round_brilliant();
    // Bare built-in on purpose (scale 1.0, no `material_for_stone`): a fixed material for a
    // checksum that pins the numerics, not the render's color scale.
    let material = GemMaterial::by_name("Tourmaline").expect("built-in material");
    let lighting = LightingPreset::RingLights.studio(1.0, 0.85, 0.95);
    // The `PlanesSoA32` arena is built once and reused for all 60,000 samples, the case
    // `build_plane_soa` is meant for. The output is bit-identical to rebuilding per sample,
    // so the pinned checksum above holds either way.
    let plane_soa = build_plane_soa(&planes);
    let samples = 60_000u32;
    let start = Instant::now();
    let mut checksum = Vec3::ZERO;
    for s in 0..samples {
        let jitter = (hash_u32(s) as f32) / 4_294_967_295.0;
        let ray = Ray {
            origin: Vec3::new(0.0, 2.5, 0.0),
            dir: Vec3::new(
                0.30f32.mul_add(jitter, -0.15),
                -1.0,
                0.25f32.mul_add(jitter, 0.05),
            )
            .normalize(),
        };
        checksum += trace_spectral_ray_with_finish_soa(
            ray,
            &planes,
            &plane_soa,
            &[],
            &material,
            24,
            lighting,
            s,
            (hash_u32(s.wrapping_mul(7919)) as f32) / 4_294_967_295.0,
            None,
        );
    }
    let tracer_elapsed = start.elapsed();
    println!(
        "tracer: {samples} samples in {tracer_elapsed:.2?} ({:.1} ns/sample), checksum {checksum:?}",
        tracer_elapsed.as_nanos() as f64 / f64::from(samples)
    );

    // ---- Solver benchmark: repeated full solves of a mid-size design. ----
    let Some(bench) = bench_design() else {
        println!(
            "solver: skipped (its design, Round Trichecker-12, comes from the design library)"
        );
        if !rebaseline && !tracer_matches(checksum) {
            eprintln!(
                "simd_bench: CHECKSUM MISMATCH (tracer CHANGED): expected tracer {TRACER_CHECKSUM:?}. \
                 A numerical change that is deliberate is re-baselined with --rebaseline."
            );
            std::process::exit(1);
        }
        return;
    };
    let schedule = pleochroma_formats::asc::parse_asc(&bench).expect("bench schedule parses");
    let mut tiers = pleochroma::geometry::meet_solver::meet_tier_inputs_from_asc(&schedule);
    for i in [0usize, 1, 2] {
        tiers[i].constraint = pleochroma::geometry::meet_solver::MeetConstraint::ScaleReference(
            schedule.tiers[i].mast,
        );
    }
    let solves = 40u32;
    let start = Instant::now();
    let mut mast_sum = 0.0f64;
    for _ in 0..solves {
        let meets =
            pleochroma::geometry::meet_solver::solve_meet_points(schedule.gear_teeth_abs(), &tiers);
        mast_sum += meets.iter().map(|s| s.mast).sum::<f64>();
    }
    let solver_elapsed = start.elapsed();
    println!(
        "solver: {solves} solves in {solver_elapsed:.2?} ({:.2} ms/solve), mast checksum {mast_sum:.9}",
        solver_elapsed.as_secs_f64() * 1000.0 / f64::from(solves)
    );

    let tracer_ok = tracer_matches(checksum);
    let solver_ok = (mast_sum - SOLVER_CHECKSUM).abs() <= 1e-8 * SOLVER_CHECKSUM;
    if rebaseline {
        println!(
            "re-baseline: TRACER_CHECKSUM = Vec3::new({}, {}, {}), SOLVER_CHECKSUM = {mast_sum:.9}",
            checksum.x, checksum.y, checksum.z
        );
    } else if !(tracer_ok && solver_ok) {
        eprintln!(
            "simd_bench: CHECKSUM MISMATCH (tracer {}, solver {}): expected tracer {TRACER_CHECKSUM:?} \
             and solver {SOLVER_CHECKSUM:.9}. A numerical change that is deliberate is re-baselined \
             with --rebaseline.",
            if tracer_ok { "ok" } else { "CHANGED" },
            if solver_ok { "ok" } else { "CHANGED" },
        );
        std::process::exit(1);
    }
}

/// The "Bench design" design: the five tiers of PC 45.149 Round Trichecker-12 (Fred W. Van Sant,
/// facetdiagrams.org), read from the design library, under its own header and with a table
/// tier added. `None` without the library (see `pleochroma_vault::test_designs`).
fn bench_design() -> Option<String> {
    use pleochroma_vault::test_designs::{self, TestDesign};
    let text = test_designs::asc(TestDesign::RoundTrichecker12)?;
    let tiers = test_designs::pick_lines(
        &text,
        &[
            "a -41.000000",
            "a -90.000000",
            "a 29.730000",
            "a 25.000000",
            "a 10.000000",
        ],
    )?;
    Some(format!(
        "GemCad 5.0\ng 96 0.0\ny 6 y\nI 1.72\nH Bench design\n{tiers}a 0.000000 0.44000000 n T\n"
    ))
}
