//! White-furnace energy-conservation tests for transport: a colorless gem in a
//! spatially uniform environment must converge to that environment's radiance.
//!
//! Covers a birefringent gem with a polished and with a frosted girdle, and a
//! concave, dispersive stone. The edge-rounding, lossless-scattering and dispersive
//! lossless-scattering anchors live in `white_furnace_stone_anchors.rs`.
//!
//! Every mean is taken over the pixels whose primary ray enters the stone (a ray that
//! misses returns the environment exactly and would dilute an energy error), and each test
//! asserts how many such pixels, and for the frosted girdle how many girdle entries, it
//! reached.

use glam::Vec3;
use pleochroma::{
    geometry::{StoneGeometry, cuts::StandardGemCuts},
    optics::{
        fluorescence::Fluorescence,
        materials::GemMaterial,
        raytracer::{
            EnvironmentSource, TraceRay, intersect_polyhedron, intersect_stone,
            refraction::exit_split_truncated_energy_take, trace_spectral_ray,
            trace_spectral_ray_geom, trace_spectral_ray_with_finish,
        },
    },
    renderer::env_map::EnvironmentMap,
};

use crate::{
    fixtures::{
        MIN_GIRDLE_PIXELS, bruted_girdle_finishes, concave_groove_tools, furnace_stone_run,
        uniform_furnace_target,
    },
    white_furnace_stone_anchors::{
        DISPERSIVE_LOSSLESS_SCATTERING_TOLERANCE, EDGE_ROUNDING_TOLERANCE,
        LOSSLESS_SCATTERING_TOLERANCE,
    },
};

/// Samples per pixel of the birefringent anchor.
pub const BIREFRINGENT_SAMPLES_PER_PIXEL: u32 = 64;
/// Lowest bounce cap of the birefringent anchor, the one `furnace_noise_floor` measures.
pub const BIREFRINGENT_CAP: u32 = 12;
/// Largest allowed relative error of each cap's mean against the analytic target.
pub const BIREFRINGENT_ANALYTIC_TOLERANCE: f32 = 0.03;
/// Largest allowed drift of a higher-cap mean from the cap-12 mean.
pub const BIREFRINGENT_CROSS_CAP_TOLERANCE: f32 = 0.03;
/// Samples per pixel of the frosted-girdle birefringent anchor.
pub const FROSTED_BIREFRINGENT_SAMPLES_PER_PIXEL: u32 = 1024;
/// Bounce cap of the frosted-girdle birefringent anchor.
pub const FROSTED_BIREFRINGENT_CAP: u32 = 256;
/// Largest allowed relative error of the frosted-girdle birefringent mean.
///
/// Derivation: hashed hero, 1024 spp, cap 256: bias (-0.0009, -0.0009, -0.0009), noise
/// (0.0029, 0.0030, 0.0029) over 16 seeds (`furnace_noise_floor`); the largest
/// |bias| + 4 x noise is 0.0129, rounded up to a step of 0.005: 0.015.
pub const FROSTED_BIREFRINGENT_TOLERANCE: f32 = 0.015;
/// Samples per pixel of the concave anchor.
pub const CONCAVE_SAMPLES_PER_PIXEL: u32 = 1024;
/// Bounce cap of the concave anchor.
pub const CONCAVE_CAP: u32 = 64;
/// Largest allowed relative error of the concave mean, after the dropped exit-split energy
/// is added back.
pub const CONCAVE_TOLERANCE: f32 = 0.04;
/// Largest truncated share of the concave anchor; measured value x 1.25, rounded up to
/// two significant digits.
///
/// measured: 2.678714e-4 on Linux (fixed salt), so the ceiling is
/// 2.678714e-4 x 1.25 = 3.348e-4, rounded up to 3.4e-4.
pub const CONCAVE_TRUNCATED_CEILING: f64 = 3.4e-4;

/// Whether the truncated share of the concave anchor is a real fraction
/// within the measured `ceiling`. The add-back repairs the mean whatever the share, so the
/// share itself needs its own bound. An unmeasured (non-finite) ceiling never passes.
pub fn truncated_share_verdict(fraction: f64, ceiling: f64) -> Result<(), String> {
    if !ceiling.is_finite() {
        return Err(format!("the ceiling was never measured: {ceiling}"));
    }
    if !fraction.is_finite() || fraction < 0.0 {
        return Err(format!("the truncated fraction {fraction} is not a share"));
    }
    if fraction > ceiling {
        return Err(format!(
            "the truncated fraction {fraction:.6e} exceeds the measured ceiling {ceiling:.6e}"
        ));
    }
    Ok(())
}

/// Birefringent (uniaxial) colorless gem in a spatially uniform environment, traced at
/// several bounce caps.
///
/// The polished boundary resolves reflected and transmitted mode fluxes together.
/// The selected channel carries its own physical Stokes vector divided by its proposal
/// probability. The absolute target checks entry weighting, and the depth sweep checks
/// for errors that compound through repeated internal reflection and conversion.
///
/// The mean is over stone pixels only (`furnace_stone_run`).
///
/// The test runs on the CPU only, so a default `cargo test` covers it. Each cap's mean
/// must match the analytic radiance; the finiteness, ceiling and cross-cap drift checks
/// guard the compounding case directly.
#[test]
fn birefringent_white_furnace_energy_conservation_holds() {
    const L0: f32 = 2.5;
    const SAMPLES_PER_PIXEL: u32 = BIREFRINGENT_SAMPLES_PER_PIXEL;
    // Largest allowed drift of a higher-cap mean from the cap-12 mean, relative to the
    // cap-12 value per XYZ component. Measured over the stone pixels at cap 12 and 64
    // samples per pixel: bias -0.0233, noise 0.0013. The loss is the truncation at cap 12
    // (paths still inside the gem at the cap are dropped); it is zero at cap 256, and the
    // drift to cap 256 justifies 0.030. A compounding gain exceeds it by orders of
    // magnitude.
    const CROSS_CAP_TOLERANCE: f32 = BIREFRINGENT_CROSS_CAP_TOLERANCE;
    // Largest allowed relative error of each cap's mean against the analytic target. Far
    // below the ~48-50 percent error of an unguarded entry-split regression, and tight
    // enough to catch a branch mis-weighted by a few percent.
    const ANALYTIC_TOLERANCE: f32 = BIREFRINGENT_ANALYTIC_TOLERANCE;
    // Generous finite bound on plausible brightness: above the analytic target, far below
    // what an unbounded per-bounce gain reaches at high caps.
    const SANITY_CEILING: f32 = 50.0 * L0;
    // Truncated (12), moderately deep (64) and effectively untruncated (256) caps.
    const BOUNCE_CAPS: [u32; 3] = [BIREFRINGENT_CAP, 64, 256];

    let planes = StandardGemCuts::standard_round_brilliant();
    // Colorless, non-dispersive and uniaxial: the nonzero `birefringence_delta` selects
    // the anisotropic boundary solver. `new_custom` sets `crystal_system: Trigonal`
    // and `optical_character: UniaxialPositive` for this delta. The empty absorption
    // bands (last argument) keep the material colorless.
    let material = GemMaterial::new_custom(
        "CPU birefringent furnace probe",
        1.5,
        0.0,
        0.03,
        [0.0, 0.0, 0.0],
    );
    assert!(
        material.birefringence_delta.abs() > 1e-4,
        "test assumes this material is genuinely birefringent"
    );
    let env_map = EnvironmentMap::uniform(1, 1, [L0, L0, L0]);

    // Analytic radiance of the uniform environment: the truth anchor for the furnace checks.
    let target = uniform_furnace_target(L0);

    let mut means: Vec<(u32, Vec3)> = Vec::with_capacity(BOUNCE_CAPS.len());
    for &max_bounces in &BOUNCE_CAPS {
        // A polished entry draws among the air channel and the available crystal modes
        // using the boundary's flux-based proposal. At later polished facets it also
        // draws from the resolved internal reflections, including converted modes.
        let run = furnace_stone_run(
            SAMPLES_PER_PIXEL,
            0x4257_4946,
            |ray| intersect_polyhedron(ray, &planes).map(|hit| hit.facet_idx),
            |ray, seed, hero| {
                trace_spectral_ray(
                    TraceRay {
                        initial_ray: ray,
                        max_bounces,
                        environment: EnvironmentSource::hdr(&env_map),
                        rng_seed: seed,
                        hero_rand: hero,
                    },
                    &planes,
                    &material,
                    None,
                )
            },
        );
        let (mean, count) = (run.mean, run.samples);
        let rel_err = |v: f32, t: f32| (v - t).abs() / t.abs().max(1e-6);
        let (ex, ey, ez) = (
            rel_err(mean.x, target.x),
            rel_err(mean.y, target.y),
            rel_err(mean.z, target.z),
        );
        println!(
            "[birefringent furnace] max_bounces={max_bounces} mean={mean:?} \
             analytic_target={target:?} rel_err_vs_target=({ex:.4}, {ey:.4}, {ez:.4}) over \
             {count} samples over {} stone pixels",
            run.stone_pixels
        );
        assert!(
            mean.x.is_finite() && mean.y.is_finite() && mean.z.is_finite(),
            "max_bounces={max_bounces}: birefringent furnace mean must stay finite, got {mean:?} \
             -- a non-finite value here is the exact signature of the internal-mode-coupling \
             energy-doubling bug this test guards against"
        );
        assert!(
            mean.x <= SANITY_CEILING && mean.y <= SANITY_CEILING && mean.z <= SANITY_CEILING,
            "max_bounces={max_bounces}: birefringent furnace mean {mean:?} exceeds the sanity \
             ceiling {SANITY_CEILING} -- this is the signature of unbounded per-bounce energy \
             growth, exactly what the internal-mode-coupling bug produced"
        );
        assert!(
            ex <= ANALYTIC_TOLERANCE && ey <= ANALYTIC_TOLERANCE && ez <= ANALYTIC_TOLERANCE,
            "max_bounces={max_bounces}: birefringent furnace mean {mean:?} strays from the \
             analytic target {target:?} by rel_err=({ex}, {ey}, {ez}), tolerance=\
             {ANALYTIC_TOLERANCE} -- with both the internal-mode-coupling and entry-split \
             energy-conservation bugs fixed, a lossless closed system must return its own \
             uniform radiance to within ordinary sampling noise"
        );
        means.push((max_bounces, mean));
    }

    let (low_cap, low_mean) = means[0];
    for &(hi_cap, hi_mean) in &means[1..] {
        let drift = |lo: f32, hi: f32| (hi - lo).abs() / lo.abs().max(1e-6);
        let (dx, dy, dz) = (
            drift(low_mean.x, hi_mean.x),
            drift(low_mean.y, hi_mean.y),
            drift(low_mean.z, hi_mean.z),
        );
        assert!(
            dx <= CROSS_CAP_TOLERANCE && dy <= CROSS_CAP_TOLERANCE && dz <= CROSS_CAP_TOLERANCE,
            "a lossless closed system's expected brightness must not depend on the bounce \
             cap: max_bounces={low_cap} gave mean={low_mean:?}, max_bounces={hi_cap} gave \
             mean={hi_mean:?}, drift=({dx}, {dy}, {dz}), tolerance={CROSS_CAP_TOLERANCE} -- \
             this is exactly the property the original per-internal-bounce `stokes *= 2.0` \
             broke (each additional internal bounce compounded the brightness further)"
        );
    }
}

/// Samples per pixel of the polished isotropic anchor.
pub const POLISHED_ISOTROPIC_SAMPLES_PER_PIXEL: u32 = BIREFRINGENT_SAMPLES_PER_PIXEL;
/// Bounce cap of the polished isotropic anchor: deep enough that no path is dropped at the cap.
pub const POLISHED_ISOTROPIC_CAP: u32 = 256;
/// Seed salt of the polished isotropic anchor.
pub const POLISHED_ISOTROPIC_SALT: u32 = 0x4953_4F46;
/// Largest allowed relative error of the polished isotropic anchor.
///
/// Four sigma of the noise measured by `furnace_noise_floor`, rounded up to a step of
/// 0.005. Measured on Linux: noise 0.0010-0.0011 per channel at
/// 64 spp, bias below 0.0004, so the measurements justify 0.005.
pub const POLISHED_ISOTROPIC_TOLERANCE: f32 = 0.005;

/// The colorless, non-dispersive, non-birefringent probe of the polished isotropic anchor,
/// shared with `furnace_noise_floor`.
pub fn polished_isotropic_material() -> GemMaterial {
    GemMaterial::new_custom(
        "CPU isotropic furnace probe",
        1.5,
        0.0,
        0.0,
        [0.0, 0.0, 0.0],
    )
}

/// The polished isotropic anchor the other furnaces lack. A colorless, non-dispersive,
/// non-birefringent stone with polished facets in a uniform environment, at a bounce cap deep
/// enough that nothing is truncated, must return the environment's radiance within
/// [`POLISHED_ISOTROPIC_TOLERANCE`].
#[test]
fn polished_isotropic_white_furnace_energy_conservation_holds() {
    const L0: f32 = 2.5;
    const CAP: u32 = POLISHED_ISOTROPIC_CAP;
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = polished_isotropic_material();
    assert!(
        material.birefringence_delta.abs() < 1e-9,
        "test assumes this material is isotropic"
    );
    let env_map = EnvironmentMap::uniform(1, 1, [L0, L0, L0]);
    let target = uniform_furnace_target(L0);
    let run = furnace_stone_run(
        POLISHED_ISOTROPIC_SAMPLES_PER_PIXEL,
        POLISHED_ISOTROPIC_SALT,
        |ray| intersect_polyhedron(ray, &planes).map(|hit| hit.facet_idx),
        |ray, seed, hero| {
            trace_spectral_ray(
                TraceRay {
                    initial_ray: ray,
                    max_bounces: CAP,
                    environment: EnvironmentSource::hdr(&env_map),
                    rng_seed: seed,
                    hero_rand: hero,
                },
                &planes,
                &material,
                None,
            )
        },
    );
    let mean = run.mean;
    let rel_err = |v: f32, t: f32| (v - t).abs() / t.abs().max(1e-6);
    let errors = [
        rel_err(mean.x, target.x),
        rel_err(mean.y, target.y),
        rel_err(mean.z, target.z),
    ];
    println!(
        "[isotropic furnace] cap={CAP} mean={mean:?} target={target:?} rel_err={errors:?} over {} stone pixels",
        run.stone_pixels
    );
    assert!(
        errors.iter().all(|e| *e <= POLISHED_ISOTROPIC_TOLERANCE),
        "a polished isotropic lossless stone must return the uniform radiance: mean {mean:?}, \
         target {target:?}, rel_err {errors:?}, tolerance {POLISHED_ISOTROPIC_TOLERANCE}"
    );
}

/// The polished isotropic tolerance is its own measured value, a step of
/// 0.005 between 0.005 and 0.015 (the lossless-scattering anchor's), not the birefringent
/// anchor's 0.03 that was borrowed for it.
#[test]
fn the_polished_isotropic_tolerance_is_its_own_measured_value() {
    let t = POLISHED_ISOTROPIC_TOLERANCE;
    assert!(t.is_finite(), "the tolerance was never measured: {t}");
    assert!((0.005..=0.015).contains(&t), "tolerance {t} out of range");
    let steps = (t / 0.005).round();
    assert!(
        steps.mul_add(0.005, -t).abs() < 1e-6,
        "tolerance {t} is not a step of 0.005"
    );
}

/// Frosted girdle combined with a birefringent material, so a girdle entry takes the
/// anisotropic branch of `apply_ground_bounce` (`entering_anisotropic` in
/// `optics::raytracer::surface`) and uses its diffuse 50/50 mode choice.
///
/// Same material as `birefringent_white_furnace_energy_conservation_holds`, with the girdle
/// from `bruted_girdle_finishes`. The cap of 256 leaves room for paths to escape,
/// so the analytic comparison checks the diffuse entry weight with negligible
/// truncation. The mean is over stone pixels only (`furnace_stone_run`).
#[test]
fn frosted_girdle_birefringent_white_furnace_energy_conservation_holds() {
    const L0: f32 = 2.5;
    const SAMPLES_PER_PIXEL: u32 = FROSTED_BIREFRINGENT_SAMPLES_PER_PIXEL;
    // At cap 256 no path is dropped at the cap, so the mean carries no truncation loss
    // (measured bias over the stone pixels: -0.0022). Only 5 of the 84 stone pixels enter
    // through the girdle, so the mean is noisy: 0.0027 measured at 1024 samples per pixel.
    // The value is the bias plus four times that noise (0.015), with room to 0.02;
    // `furnace_noise_floor` measures it at these settings. A girdle entry weighted wrong by
    // half shifts the mean by about 3 percent and fails this.
    const ANALYTIC_TOLERANCE: f32 = FROSTED_BIREFRINGENT_TOLERANCE;

    let planes = StandardGemCuts::standard_round_brilliant();
    let finishes = bruted_girdle_finishes(planes.len());
    // Birefringent, so a girdle entry can reach the `entering_anisotropic` branch.
    let material = GemMaterial::new_custom(
        "CPU frosted birefringent furnace probe",
        1.5,
        0.0,
        0.03,
        [0.0, 0.0, 0.0],
    );
    assert!(
        material.birefringence_delta.abs() > 1e-4,
        "test assumes this material is genuinely birefringent"
    );
    let env_map = EnvironmentMap::uniform(1, 1, [L0, L0, L0]);

    let run = furnace_stone_run(
        SAMPLES_PER_PIXEL,
        0x4652_4247,
        |ray| intersect_polyhedron(ray, &planes).map(|hit| hit.facet_idx),
        |ray, seed, hero| {
            trace_spectral_ray_with_finish(
                TraceRay {
                    initial_ray: ray,
                    max_bounces: FROSTED_BIREFRINGENT_CAP,
                    environment: EnvironmentSource::hdr(&env_map),
                    rng_seed: seed,
                    hero_rand: hero,
                },
                &planes,
                &finishes,
                &material,
                None,
            )
        },
    );
    let (mean, count) = (run.mean, run.samples);
    // The test is about the girdle's entry split: enough pixels must enter through it.
    assert!(
        run.girdle_pixels >= MIN_GIRDLE_PIXELS,
        "only {} furnace pixels enter through the frosted girdle, the test would not reach \
         the anisotropic frosted entry",
        run.girdle_pixels
    );

    // Analytic radiance of the uniform environment.
    let target = uniform_furnace_target(L0);

    let rel_err = |v: f32, t: f32| (v - t).abs() / t.abs().max(1e-6);
    let (ex, ey, ez) = (
        rel_err(mean.x, target.x),
        rel_err(mean.y, target.y),
        rel_err(mean.z, target.z),
    );
    println!(
        "[frosted-girdle birefringent furnace] mean={mean:?} target={target:?} \
         rel_err=({ex:.4}, {ey:.4}, {ez:.4}) over {count} samples, {} stone pixels, {} \
         girdle entries",
        run.stone_pixels, run.girdle_pixels
    );
    assert!(
        ex <= ANALYTIC_TOLERANCE && ey <= ANALYTIC_TOLERANCE && ez <= ANALYTIC_TOLERANCE,
        "frosted-girdle birefringent furnace should still converge to the uniform \
         environment's own radiance (mean={mean:?}, target={target:?}, rel_err=({ex}, {ey}, \
         {ez}), tolerance={ANALYTIC_TOLERANCE}) -- a residual here is the signature of \
         apply_frosted_bounce's anisotropic entry-split bug (dividing stokes by its own \
         0.5 mode-selection probability on top of an already-full-share diffuse-transmitted \
         intensity)"
    );
}

/// The mean with the exit-split truncation added back, and the truncated fraction itself.
///
/// `truncated` is the dropped intensity from `exit_split_truncated_energy_take` over
/// `samples` traced samples; the eight channels of a sample share one unit of throughput, so
/// the fraction is `truncated / (8 samples)`. The dropped energy would have returned the
/// environment's radiance `target`, so that share of it is added to `mean`. The sum runs in
/// f64 and narrows with glam, so no cast is needed.
pub fn add_back_truncated_energy(
    mean: Vec3,
    target: Vec3,
    samples: u32,
    truncated: f64,
) -> (Vec3, f64) {
    let fraction = truncated / (f64::from(samples) * 8.0);
    let corrected = mean.as_dvec3() + target.as_dvec3() * fraction;
    (corrected.as_vec3(), fraction)
}

/// Main check for the concave transport shortcuts: a dispersive stone with a table groove.
///
/// The stone must return the uniform environment's radiance. A missed re-entry across the
/// groove (bounce loop, HG probe, NEE shadow, exit-split probe) shows up as lost energy.
///
/// The fixture is `concave_groove_tools`: the groove runs along X, its axis 0.12 above the
/// table plane (y = 0.32), radius 0.3, removing a 0.18-deep, about 0.55-wide channel across
/// the table.
///
/// The gate is a fixed analytic tolerance on the mean with the exit-split truncation added
/// back. `try_split_exit_channel` drops a dispersive channel whose exit ray re-enters the
/// stone, which is common across a groove. The truncated fraction is the dropped intensity
/// per traced stone sample over the eight channels that share a sample's unit throughput;
/// that share of the environment's radiance is added to the mean, and the corrected mean must
/// meet the bare tolerance. The counter exists in debug builds only, so a build without
/// `debug_assertions` would assert the bare tolerance on the uncorrected mean, a different
/// invariant; the test is ignored there. The mean is over stone pixels only
/// (`furnace_stone_run`).
#[test]
#[cfg_attr(
    not(debug_assertions),
    ignore = "needs the debug-only exit-split truncation counter to correct the mean"
)]
fn concave_fixture_white_furnace_energy_conservation_holds() {
    const L0: f32 = 2.5;
    const SAMPLES_PER_PIXEL: u32 = CONCAVE_SAMPLES_PER_PIXEL;
    const ANALYTIC_TOLERANCE: f32 = CONCAVE_TOLERANCE;
    const MAX_BOUNCES: u32 = CONCAVE_CAP;

    let planes = StandardGemCuts::standard_round_brilliant();
    let tools = concave_groove_tools();
    let geom = StoneGeometry {
        planes: &planes,
        tools: &tools,
    };
    assert!(!geom.is_convex(), "the fixture must be concave");
    // Dispersive, so exit events split channels and the truncation counter has something
    // to report; colorless and isotropic otherwise.
    let material =
        GemMaterial::new_custom("Concave furnace probe", 1.5, 0.02, 0.0, [0.0, 0.0, 0.0]);
    let env_map = EnvironmentMap::uniform(1, 1, [L0, L0, L0]);
    let target = uniform_furnace_target(L0);

    let _ = exit_split_truncated_energy_take();
    let run = furnace_stone_run(
        SAMPLES_PER_PIXEL,
        0x434F_4E43,
        |ray| intersect_stone(ray, geom).map(|hit| hit.facet_idx),
        |ray, seed, hero| {
            trace_spectral_ray_geom(
                TraceRay {
                    initial_ray: ray,
                    max_bounces: MAX_BOUNCES,
                    environment: EnvironmentSource::hdr(&env_map),
                    rng_seed: seed,
                    hero_rand: hero,
                },
                geom,
                &material,
                Fluorescence::none(),
                None,
            )
        },
    );
    let (mean, count) = (run.mean, run.samples);
    let truncated = exit_split_truncated_energy_take();
    let (corrected, truncated_fraction) = add_back_truncated_energy(mean, target, count, truncated);

    let rel_err = |v: f32, t: f32| (v - t).abs() / t.abs().max(1e-6);
    let (ex, ey, ez) = (
        rel_err(corrected.x, target.x),
        rel_err(corrected.y, target.y),
        rel_err(corrected.z, target.z),
    );
    println!(
        "[concave furnace] mean={mean:?} corrected={corrected:?} target={target:?} \
         rel_err=({ex:.4}, {ey:.4}, {ez:.4}) over {count} samples from {} stone pixels; \
         exit-split truncated energy={truncated:.1} (~{:.2}% of throughput)",
        run.stone_pixels,
        truncated_fraction * 100.0
    );
    println!("[concave furnace] truncated_fraction={truncated_fraction:.6e}");
    // The counter is wired (the fixture is known to truncate), and the add-back below
    // never excuses more than the measured ceiling.
    assert!(
        truncated_fraction > 0.0,
        "the concave fixture truncates exit-split energy, so a zero fraction means the counter \
         is not connected and the ceiling proves nothing"
    );
    if let Err(message) = truncated_share_verdict(truncated_fraction, CONCAVE_TRUNCATED_CEILING) {
        panic!("{message}");
    }
    assert!(
        mean.x.is_finite() && mean.y.is_finite() && mean.z.is_finite(),
        "concave furnace mean must stay finite, got {mean:?}"
    );
    assert!(
        ex <= ANALYTIC_TOLERANCE && ey <= ANALYTIC_TOLERANCE && ez <= ANALYTIC_TOLERANCE,
        "concave furnace should converge to the uniform environment's radiance \
         (mean={mean:?}, corrected for the exit-split truncation {truncated_fraction} \
         to {corrected:?}, target={target:?}, rel_err=({ex}, {ey}, {ez}), \
         tolerance={ANALYTIC_TOLERANCE}) -- a residual beyond the dropped energy is a missed \
         re-entry or a double-counted exit in the concave transport"
    );
}

/// The concave gate is the bare `CONCAVE_TOLERANCE` on the mean with the dropped
/// exit-split energy added back, never a tolerance that grows with the counter. A deficit
/// that the counter explains is restored exactly; a further loss of the same size stays a
/// deficit that exceeds the fixed gate, however large the counter is.
#[test]
fn the_concave_gate_adds_the_truncated_energy_back_and_stays_fixed() {
    let target = Vec3::new(1.0, 2.0, 3.0);
    let samples = 100;
    // One unit is one fully transmitted channel; a sample carries eight channels, so 80
    // units over 100 samples are a tenth of the throughput.
    let (explained, fraction) = add_back_truncated_energy(target * 0.9, target, samples, 80.0);
    assert!((fraction - 0.1).abs() < 1e-12, "fraction {fraction}");
    assert!(
        (explained - target).abs().max_element() < 1e-5,
        "a deficit the counter explains must be restored, got {explained:?}"
    );
    // The same counter with a second, unexplained loss of a tenth: the gate must fail.
    let (unexplained, _) = add_back_truncated_energy(target * 0.8, target, samples, 80.0);
    let rel = ((unexplained - target).abs() / target).max_element();
    assert!(
        rel > CONCAVE_TOLERANCE,
        "an unexplained loss of 10 percent stays above the fixed gate, got {rel}"
    );
    // A doubled counter over-restores the mean and is also outside the gate, in the other
    // direction.
    let (doubled, _) = add_back_truncated_energy(target * 0.9, target, samples, 160.0);
    let rel = ((doubled - target).abs() / target).max_element();
    assert!(
        rel > CONCAVE_TOLERANCE,
        "a doubled counter must not pass, got {rel}"
    );
}

/// The truncated-share verdict rejects a share above the measured ceiling
/// (the doubled-counter case, which the add-back would still repair), an unmeasured ceiling
/// and a share that is not a number; the ceiling itself is pinned.
#[test]
fn the_concave_furnace_fails_when_too_much_energy_is_truncated() {
    assert!(
        CONCAVE_TRUNCATED_CEILING.is_finite()
            && CONCAVE_TRUNCATED_CEILING > 0.0
            && CONCAVE_TRUNCATED_CEILING < 0.5,
        "the concave truncated ceiling was never measured: {CONCAVE_TRUNCATED_CEILING}"
    );
    assert!(
        truncated_share_verdict(0.5 * CONCAVE_TRUNCATED_CEILING, CONCAVE_TRUNCATED_CEILING).is_ok()
    );
    let doubled =
        truncated_share_verdict(2.0 * CONCAVE_TRUNCATED_CEILING, CONCAVE_TRUNCATED_CEILING)
            .expect_err("a doubled share exceeds the ceiling");
    assert!(
        doubled.contains(&format!("{:.6e}", 2.0 * CONCAVE_TRUNCATED_CEILING))
            && doubled.contains(&format!("{CONCAVE_TRUNCATED_CEILING:.6e}")),
        "the message names both numbers: {doubled}"
    );
    assert!(truncated_share_verdict(0.01, f64::NAN).is_err());
    assert!(truncated_share_verdict(f64::NAN, 0.01).is_err());
    assert!(truncated_share_verdict(-0.001, 0.01).is_err());
}

/// Every furnace test that has a noise-floor anchor, with the tolerance constant it asserts.
/// `furnace_noise_floor` measures each of them and checks that a tolerance lies between the
/// floor its measurement justifies and three times it; the guard
/// `every_furnace_test_has_a_noise_floor_anchor_with_its_own_tolerance` keeps this list, the
/// anchors and the furnace tests together.
pub const FURNACE_ANCHOR_TESTS: [(&str, f32); 8] = [
    (
        "birefringent_white_furnace_energy_conservation_holds",
        BIREFRINGENT_ANALYTIC_TOLERANCE,
    ),
    (
        "polished_isotropic_white_furnace_energy_conservation_holds",
        POLISHED_ISOTROPIC_TOLERANCE,
    ),
    (
        "frosted_girdle_birefringent_white_furnace_energy_conservation_holds",
        FROSTED_BIREFRINGENT_TOLERANCE,
    ),
    (
        "frosted_girdle_white_furnace_energy_conservation_still_holds",
        crate::material_equivalence_finish::FROSTED_ISOTROPIC_TOLERANCE,
    ),
    (
        "concave_fixture_white_furnace_energy_conservation_holds",
        CONCAVE_TOLERANCE,
    ),
    (
        "edge_rounding_white_furnace_energy_conservation_holds",
        EDGE_ROUNDING_TOLERANCE,
    ),
    (
        "lossless_scattering_white_furnace_energy_conservation_holds",
        LOSSLESS_SCATTERING_TOLERANCE,
    ),
    (
        "dispersive_lossless_scattering_white_furnace_energy_conservation_holds",
        DISPERSIVE_LOSSLESS_SCATTERING_TOLERANCE,
    ),
];
