//! White-furnace anchors for the edge-rounding, lossless-scattering and dispersive
//! lossless-scattering stones.
//!
//! Every mean is taken over the pixels whose primary ray enters the stone, at bounce cap 256,
//! so no path is dropped at the cap. The birefringent, polished isotropic, frosted-girdle and
//! concave anchors live in `white_furnace_energy_conservation.rs`.

use pleochroma::{
    geometry::cuts::StandardGemCuts,
    optics::{
        materials::GemMaterial,
        raytracer::{EnvironmentSource, TraceRay, intersect_polyhedron, trace_spectral_ray},
    },
    renderer::env_map::EnvironmentMap,
};

use crate::{
    fixtures::{FurnaceHero, furnace_stone_run_with_hero, uniform_furnace_target},
    white_furnace_energy_conservation::BIREFRINGENT_ANALYTIC_TOLERANCE,
};

/// Samples per pixel of the edge-rounding and lossless-scattering anchors.
pub const STONE_ANCHOR_SAMPLES_PER_PIXEL: u32 = 96;
/// Bounce cap of those three anchors: deep enough that no path is dropped at the cap, so the
/// mean carries no truncation loss.
pub const STONE_ANCHOR_CAP: u32 = 256;
/// Largest allowed relative error of the edge-rounding anchor.
///
/// Derivation: hashed hero, 96 spp, cap 256: bias (-0.0001, -0.0001, -0.0001), stone-pixel
/// noise (0.0007, 0.0007, 0.0008) over 16 seeds (`furnace_noise_floor`); the largest
/// |bias| + 4 x noise is 0.0033, rounded up to a step of 0.005: 0.005. At cap 256 there is no
/// truncation bias.
pub const EDGE_ROUNDING_TOLERANCE: f32 = 0.005;
/// Largest allowed relative error of the lossless-scattering anchor.
///
/// Derivation: hashed hero, 96 spp, cap 256: bias (-0.0005, -0.0005, -0.0005), stone-pixel
/// noise (0.0027, 0.0029, 0.0027) over 16 seeds (`furnace_noise_floor`); the largest
/// |bias| + 4 x noise is 0.0121, rounded up to a step of 0.005: 0.015. At cap 256 there is no
/// truncation bias.
pub const LOSSLESS_SCATTERING_TOLERANCE: f32 = 0.015;
/// Largest allowed relative error of the dispersive lossless-scattering anchor.
///
/// Derivation: stratified hero, 625 spp, cap 256: bias (+0.0005, +0.0004, +0.0001), noise
/// (0.0028, 0.0030, 0.0038) over 16 seeds (`furnace_noise_floor`); the largest
/// |bias| + 4 x noise is 0.0153, rounded up to a step of 0.005: 0.020.
pub const DISPERSIVE_LOSSLESS_SCATTERING_TOLERANCE: f32 = 0.020;
/// Samples per pixel of the dispersive lossless-scattering anchor: 5^4, so the stratified
/// base-5 hero sequence fills each of its 625 strata once per pixel. At 5^3 the stone-pixel
/// noise in Y and Z is 0.0074 and four times it exceeds the tolerance of the other scattering
/// anchor; the larger count brings the dispersive anchor to the same size.
pub const DISPERSIVE_SCATTERING_SAMPLES_PER_PIXEL: u32 = 625;
/// The hero draw of that anchor: stratified, as in production. In diamond most samples carry
/// the hero channel alone, so a hashed hero puts the noise of single-wavelength sampling on top
/// of the transport's.
pub const DISPERSIVE_SCATTERING_HERO: FurnaceHero = FurnaceHero::Stratified;

/// The colorless, non-dispersive probe of the edge-rounding anchor, shared with
/// `furnace_noise_floor`.
pub fn edge_rounding_material() -> GemMaterial {
    GemMaterial::new_custom(
        "edge rounding furnace probe",
        1.5,
        0.0,
        0.0,
        [0.0, 0.0, 0.0],
    )
    .with_edge_rounding(0.03)
}

/// The colorless, non-dispersive probe of the lossless-scattering anchor, shared with
/// `furnace_noise_floor`.
pub fn lossless_scattering_material() -> GemMaterial {
    GemMaterial::new_custom("scattering furnace probe", 1.5, 0.0, 0.0, [0.0, 0.0, 0.0])
        .with_scattering(1.2, 0.4)
}

/// Seed salt of the dispersive lossless-scattering anchor.
pub const DISPERSIVE_SCATTERING_SALT: u32 = 0xD15D_A1A1;

/// The dispersive, colorless scattering probe of the dispersive lossless-scattering anchor,
/// shared with `furnace_noise_floor`.
pub fn dispersive_scattering_material() -> GemMaterial {
    GemMaterial::diamond().with_scattering(1.5, 0.3)
}

/// Traces `material` over the stone pixels of the furnace grid at [`STONE_ANCHOR_CAP`] and
/// asserts every component's relative error against the analytic radiance is within
/// `tolerance`. Prints the errors with five decimals.
fn assert_stone_furnace(
    label: &str,
    material: &GemMaterial,
    salt: u32,
    tolerance: f32,
    samples_per_pixel: u32,
    hero: FurnaceHero,
) {
    const L0: f32 = 2.5;
    let planes = StandardGemCuts::standard_round_brilliant();
    let env_map = EnvironmentMap::uniform(1, 1, [L0, L0, L0]);
    let target = uniform_furnace_target(L0);
    let run = furnace_stone_run_with_hero(
        samples_per_pixel,
        salt,
        hero,
        |ray| intersect_polyhedron(ray, &planes).map(|hit| hit.facet_idx),
        |ray, seed, hero| {
            trace_spectral_ray(
                TraceRay {
                    initial_ray: ray,
                    max_bounces: STONE_ANCHOR_CAP,
                    environment: EnvironmentSource::hdr(&env_map),
                    rng_seed: seed,
                    hero_rand: hero,
                },
                &planes,
                material,
                None,
            )
        },
    );
    let mean = run.mean;
    let rel_err = |v: f32, t: f32| (v - t).abs() / t.abs().max(1e-6);
    let (ex, ey, ez) = (
        rel_err(mean.x, target.x),
        rel_err(mean.y, target.y),
        rel_err(mean.z, target.z),
    );
    println!(
        "[{label} furnace] mean={mean:?} target={target:?} rel_err=({ex:.5}, {ey:.5}, {ez:.5}) \
         over {} samples from {} stone pixels",
        run.samples, run.stone_pixels
    );
    assert!(
        ex <= tolerance && ey <= tolerance && ez <= tolerance,
        "{label}: the stone must converge to the uniform environment's own radiance \
         (mean={mean:?}, target={target:?}, rel_err=({ex}, {ey}, {ez}), tolerance={tolerance})"
    );
}

/// White furnace, applied to edge rounding: a perfectly colorless, non-absorbing gem with
/// rounded edges immersed in a uniform environment must still render at exactly that
/// environment's own radiance. Edge rounding only perturbs the shading normal fed into the
/// already energy-conserving Fresnel reflect/transmit split, it introduces no energy source or
/// sink of its own.
///
/// The mean is over the stone pixels (`furnace_stone_run`) at cap 256, with the
/// tolerance derived at [`EDGE_ROUNDING_TOLERANCE`]; rays that miss the stone do not dilute
/// the error.
#[test]
fn edge_rounding_white_furnace_energy_conservation_holds() {
    assert_stone_furnace(
        "edge-rounding",
        &edge_rounding_material(),
        0xABAD_1DEA,
        EDGE_ROUNDING_TOLERANCE,
        STONE_ANCHOR_SAMPLES_PER_PIXEL,
        FurnaceHero::Hashed,
    );
}

/// Rounded edges lose no light, in a crystal (a colorless probe with
/// sapphire's indices) and in an isotropic stone, at a radius large enough that many hits use a
/// bent normal. A bent normal that faces away from the ray is not used; a ray it sends through
/// its facet meets the facet again from inside, and has left for good from outside. Without
/// that, such paths run to the bounce cap or end without radiance.
#[test]
fn rounded_stones_give_back_all_light_in_a_uniform_environment() {
    let colorless = |name, index, birefringence| {
        GemMaterial::new_custom(name, index, 0.0, birefringence, [0.0, 0.0, 0.0])
            .with_edge_rounding(0.1)
    };
    for (label, material, tolerance) in [
        (
            "rounded sapphire",
            colorless("rounded crystal probe", 1.7695, -0.0081),
            BIREFRINGENT_ANALYTIC_TOLERANCE,
        ),
        (
            "rounded isotropic",
            colorless("rounded isotropic probe", 1.7695, 0.0),
            EDGE_ROUNDING_TOLERANCE,
        ),
    ] {
        assert_stone_furnace(
            label,
            &material,
            0x0ED6_E5A1,
            tolerance,
            STONE_ANCHOR_SAMPLES_PER_PIXEL,
            FurnaceHero::Hashed,
        );
    }
}

/// A lossless scattering medium (`sigma_a == 0`, `sigma_s > 0`) must render a uniform
/// environment at its own radiance: scattering redirects energy, it must not create or destroy
/// it. Compare `frosted_girdle_white_furnace_energy_conservation_still_holds`.
///
/// Stone pixels only, cap 256, tolerance [`LOSSLESS_SCATTERING_TOLERANCE`], like
/// the edge-rounding anchor.
#[test]
fn lossless_scattering_white_furnace_energy_conservation_holds() {
    assert_stone_furnace(
        "lossless-scattering",
        &lossless_scattering_material(),
        0x5CA1_AB1E,
        LOSSLESS_SCATTERING_TOLERANCE,
        STONE_ANCHOR_SAMPLES_PER_PIXEL,
        FurnaceHero::Hashed,
    );
}

/// A dispersive, colorless scattering probe for the chromatic MIS weights the furnace test above
/// misses. That probe is non-dispersive (every channel shares one index), so it cannot see the
/// exit-split MIS weight or the NEE deposit's `path_pdf`/`compat` timing, both chromatic
/// multi-technique effects. `GemMaterial::diamond()` is dispersive (`Sellmeier3`) yet colorless
/// (`sigma_a == 0`), which isolates them from chromatic absorption. Traced through the public
/// [`trace_spectral_ray`] entry point (NEE on for an HDR map, as in production). Double-counting
/// the exit-split radiance or mis-weighting the NEE deposit pushes the mean above the target.
///
/// Stone pixels only, cap 256, tolerance
/// [`DISPERSIVE_LOSSLESS_SCATTERING_TOLERANCE`].
#[test]
fn dispersive_lossless_scattering_white_furnace_energy_conservation_holds() {
    assert_stone_furnace(
        "dispersive-scattering",
        &dispersive_scattering_material(),
        DISPERSIVE_SCATTERING_SALT,
        DISPERSIVE_LOSSLESS_SCATTERING_TOLERANCE,
        DISPERSIVE_SCATTERING_SAMPLES_PER_PIXEL,
        DISPERSIVE_SCATTERING_HERO,
    );
}
