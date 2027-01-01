//! White-furnace energy conservation of oriented scatterers through the public
//! `trace_spectral_ray`: a lossless stone in a uniform environment must render at that
//! environment's own radiance, whatever the phase function. Grey silk (a needle family with no
//! spectral slope) and a Bragg structure (opal) are the two estimators the plain-haze furnace
//! tests in `white_furnace_energy_conservation.rs` do not reach.
//!
//! Every mean is over the pixels whose primary ray enters the stone
//! (`furnace_stone_run`), at 64 samples per pixel and 64 bounces. The tolerances are
//! set several standard errors above the few percent of paths a bounce cap
//! cuts off; the stone-only mean is not diluted by the rays that miss the stone.

use glam::Vec3;
use pleochroma::{
    geometry::cuts::StandardGemCuts,
    optics::{
        inclusions::{
            FamilyKind, InclusionSet, ResolvedFamily,
            bragg::{StructureKind, StructureSpec},
        },
        materials::GemMaterial,
        raytracer::{EnvironmentSource, TraceRay, intersect_polyhedron, trace_spectral_ray},
    },
    renderer::env_map::EnvironmentMap,
};

use crate::fixtures::{furnace_stone_run, uniform_furnace_target};

const L0: f32 = 2.5;
const SAMPLES_PER_PIXEL: u32 = 64;
const MAX_BOUNCES: u32 = 64;

/// The mean radiance of `material` over the stone pixels of the furnace grid in a uniform map of
/// radiance [`L0`], and the radiance the map itself integrates to (the furnace target), both as
/// XYZ.
fn furnace_mean_and_target(material: &GemMaterial, salt: u32) -> (Vec3, Vec3) {
    let planes = StandardGemCuts::standard_round_brilliant();
    let env_map = EnvironmentMap::uniform(1, 1, [L0, L0, L0]);
    let run = furnace_stone_run(
        SAMPLES_PER_PIXEL,
        salt,
        |ray| intersect_polyhedron(ray, &planes).map(|hit| hit.facet_idx),
        |ray, seed, hero| {
            trace_spectral_ray(
                TraceRay {
                    initial_ray: ray,
                    max_bounces: MAX_BOUNCES,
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
    (run.mean, uniform_furnace_target(L0))
}

fn assert_furnace(label: &str, mean: Vec3, target: Vec3, tolerance: f32) {
    let rel_err = |v: f32, t: f32| (v - t).abs() / t.abs().max(1e-6);
    let errs = [
        rel_err(mean.x, target.x),
        rel_err(mean.y, target.y),
        rel_err(mean.z, target.z),
    ];
    println!("[{label} furnace] mean={mean:?} target={target:?} rel_err={errs:.5?}");
    assert!(
        errs.iter().all(|e| *e <= tolerance),
        "{label}: a lossless stone must render at the uniform environment's radiance \
         (mean={mean:?}, target={target:?}, rel_err={errs:?}, tolerance={tolerance})"
    );
}

/// The colorless, non-dispersive probe stone of the other furnace tests.
fn lossless_stone() -> GemMaterial {
    GemMaterial::new_custom("oriented furnace probe", 1.5, 0.0, 0.0, [0.0, 0.0, 0.0])
}

/// Grey silk (`p = 0` needles, two directions, forward-leaning azimuth) in a lossless stone:
/// the oriented estimator redirects light, it must neither create nor destroy any.
///
/// Stone pixels only.
#[test]
fn grey_silk_in_a_lossless_stone_passes_the_white_furnace() {
    let needle = |dir: Vec3| ResolvedFamily {
        kind: FamilyKind::Needle,
        dir,
        sigma: 0.9,
        p: 0,
        lobe: 0.08,
        rho: 0.4,
    };
    let set = InclusionSet::new(&[
        needle(Vec3::new(1.0, 0.0, 0.0)),
        needle(Vec3::new(0.3, 0.9, 0.1).normalize()),
    ]);
    let material = lossless_stone().with_inclusions(set);
    assert!(material.oriented_inclusions().is_some());
    let (mean, target) = furnace_mean_and_target(&material, 0x5117_4B01);
    assert_furnace("grey silk", mean, target, 0.03);
}

/// An opal's Bragg domains in a lossless stone: a reflection takes light out of one direction and
/// puts the same amount into another, so the furnace still reads the environment's radiance.
///
/// Stone pixels only.
#[test]
fn a_bragg_structure_in_a_lossless_stone_passes_the_white_furnace() {
    let spec = StructureSpec::default_for("Precious Opal (White)").expect("opal default");
    let material = lossless_stone().with_structure_spec_as(StructureKind::Opal, &spec);
    assert!(material.oriented_inclusions().is_some());
    let (mean, target) = furnace_mean_and_target(&material, 0xB4A6_6001);
    assert_furnace("bragg opal", mean, target, 0.04);
}

/// An opal's domains and a plain haze in one lossless stone, under an HDR map (scattering-point
/// next-event estimation requested): a haze scatter's light sample would ignore the structure's
/// reflection along its shadow ray, so the stone would read brighter than the environment.
///
/// Stone pixels only.
#[test]
fn haze_and_a_bragg_structure_in_a_lossless_stone_pass_the_white_furnace() {
    let spec = StructureSpec::default_for("Precious Opal (White)").expect("opal default");
    let mut material = lossless_stone().with_structure_spec_as(StructureKind::Opal, &spec);
    material.scattering_sigma_s = 1.2;
    assert!(material.oriented_inclusions().is_some());
    let (mean, target) = furnace_mean_and_target(&material, 0xB4A6_6002);
    assert_furnace("haze and bragg opal", mean, target, 0.04);
}
