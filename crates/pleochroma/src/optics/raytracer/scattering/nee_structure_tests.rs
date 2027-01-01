//! A stone with a play-of-color structure takes no scattering-point NEE.
//!
//! The structure reflects along the segment by delta tracking, and the shadow ray's transmittance
//! has no such term, so a light sample would add light the structure took away.
//! `oriented::try_scatter_step_oriented` therefore turns the context's `enabled` off for every
//! scatter of such a stone, whatever the caller passed. These tests step the real function.

use super::{
    super::{
        NUM_CHANNELS, build_plane_soa,
        camera::Ray,
        environment::EnvironmentSource,
        refraction::{RayMaterialContext, build_ray_wavelength_cache},
    },
    NeeContext,
    hg::{ScatterRayState, ScatterStep, ScatterStepOutcome, try_scatter_step},
};
use crate::{
    geometry::plane::GpuFacetPlane,
    optics::{
        inclusions::{
            FamilyKind, InclusionSet, ResolvedFamily,
            bragg::{BraggParams, BraggStructure},
        },
        materials::GemMaterial,
        polarization::StokesVector,
    },
    renderer::env_map::EnvironmentMap,
};
use glam::Vec3;

const LAMBDAS: [f32; NUM_CHANNELS] = [440.0, 480.0, 520.0, 550.0, 580.0, 620.0, 660.0, 700.0];
const HERO: usize = 3;
const SEEDS: u32 = 96;
/// A segment long enough that a scatter event fires on almost every seed.
const SEGMENT: f32 = 50.0;

/// What one scatter step left behind, as bits where the value is a float.
#[derive(Debug, PartialEq)]
struct StepResult {
    /// 0 not applicable, 1 reached the boundary, 2 scattered and terminated, 3 scattered and
    /// survived.
    kind: u8,
    /// The carried MIS partner (`hero phase` bits, direction bits) of a surviving scatter.
    carry: Option<(u32, [u32; 3])>,
    nee_xyz: [u32; 3],
    ray_dir: [u32; 3],
}

fn bits3(v: Vec3) -> [u32; 3] {
    v.to_array().map(f32::to_bits)
}

/// One scatter step of `material` from the middle of a unit cube under a bright HDR map, with
/// the NEE context's `enabled` as given.
fn step(material: &GemMaterial, seed: u32, enabled: bool) -> StepResult {
    let ctx = RayMaterialContext {
        material,
        lambdas: LAMBDAS,
        hero_idx: HERO,
        c_axis: material.c_axis,
        is_anisotropic: false,
        enable_internal_mode_coupling: false,
    };
    let cache = build_ray_wavelength_cache(&ctx);
    let planes: Vec<GpuFacetPlane> = [
        Vec3::X,
        Vec3::NEG_X,
        Vec3::Y,
        Vec3::NEG_Y,
        Vec3::Z,
        Vec3::NEG_Z,
    ]
    .into_iter()
    .map(|n| GpuFacetPlane::new(n, -1.0))
    .collect();
    let soa = build_plane_soa(&planes);
    let env_map = EnvironmentMap::uniform(4, 2, [2.0, 2.0, 2.0]);
    let nee = NeeContext {
        environment: EnvironmentSource::hdr(&env_map),
        plane_soa: &soa,
        tools: crate::geometry::tool::PreparedTools::none(),
        enabled,
        edge_band: None,
        sun_key_dir: None,
        spectral_bases: ctx.lambdas.map(crate::renderer::env_map::SpectralBasis::at),
    };
    let start_dir = Vec3::new(0.3, 0.5, 0.8).normalize();
    let mut ray = Ray {
        origin: Vec3::ZERO,
        dir: start_dir,
    };
    let mut k = start_dir;
    let mut stokes = [StokesVector::unpolarized(1.0); NUM_CHANNELS];
    let mut path_pdf = [1.0f32; NUM_CHANNELS];
    let mut split = [0.0f32; NUM_CHANNELS];
    let mut nee_xyz = Vec3::ZERO;
    let outcome = try_scatter_step(
        &ScatterStep {
            ctx: &ctx,
            cache: &cache,
            material,
            is_extraordinary: false,
            solved: None,
            hit_t: SEGMENT,
            rng_seed: 0x08_0000 + seed,
            bounce: 0,
            nee,
            lambdas: &LAMBDAS,
            camera_lambdas: &LAMBDAS,
            fluorescence_sampling_rate: 0.0,
            enable_exit_splitting: false,
            compat: [u8::MAX; NUM_CHANNELS],
            facet_finishes: &[],
            facet_surfaces: &[],
            planes: &[],
            remaining_bounces: 8,
            direction_match: crate::optics::raytracer::refraction::DirectionMatch::default(),
            roulette_override: None,
        },
        ScatterRayState {
            current_ray: &mut ray,
            current_k: &mut k,
            stokes: &mut stokes,
            path_pdf: &mut path_pdf,
            split_radiance: &mut split,
            nee_xyz: &mut nee_xyz,
        },
    );
    let (kind, carry) = match outcome {
        ScatterStepOutcome::NotApplicable => (0, None),
        ScatterStepOutcome::ReachedBoundary => (1, None),
        ScatterStepOutcome::ScatteredAndTerminated => (2, None),
        ScatterStepOutcome::ScatteredAndSurvived(carry) => {
            (3, carry.map(|(phase, dir)| (phase.to_bits(), bits3(dir))))
        }
    };
    StepResult {
        kind,
        carry,
        nee_xyz: bits3(nee_xyz),
        ray_dir: bits3(ray.dir),
    }
}

fn opal_with_structure() -> GemMaterial {
    let opal = GemMaterial::built_in()
        .iter()
        .find(|m| m.name == "Precious Opal (White)")
        .expect("the built-in opal")
        .clone();
    opal.with_structure(BraggStructure::new(BraggParams {
        seed: 5,
        cell_size: 0.2,
        lambda_range_nm: (440.0, 680.0),
        purity: 0.05,
        coverage: 0.8,
        peak_reflectance: 0.6,
        mosaic: 0.03,
        normal: Vec3::ZERO,
    }))
}

/// With `NeeContext::enabled` true, a stone with a structure deposits nothing (bit
/// exact zero), carries no MIS partner, and gives the same result bit for bit as the run with
/// `enabled` false.
#[test]
fn a_structure_stone_makes_no_scattering_point_nee_deposit() {
    let material = opal_with_structure();
    assert!(
        material
            .oriented_inclusions()
            .is_some_and(|set| set.structure().is_some())
    );
    let mut scattered = 0;
    for seed in 0..SEEDS {
        let on = step(&material, seed, true);
        let off = step(&material, seed, false);
        assert_eq!(on, off, "seed {seed}: NEE on and off differ");
        assert_eq!(on.nee_xyz, [0; 3], "seed {seed}: a NEE deposit");
        assert!(on.carry.is_none(), "seed {seed}: a MIS partner");
        scattered += u32::from(on.kind >= 2);
    }
    assert!(scattered > 8, "only {scattered} of {SEEDS} seeds scattered");
}

/// Control: the same step for a stone with needles and no structure does deposit a
/// light sample when `enabled` is true and none when false, so the zero above is the structure
/// rule and not a blind harness.
#[test]
fn a_needle_stone_without_a_structure_still_gets_the_light_sample() {
    let needle = ResolvedFamily {
        kind: FamilyKind::Needle,
        dir: Vec3::X,
        sigma: 0.9,
        p: 0,
        lobe: 0.08,
        rho: 0.4,
    };
    let material = GemMaterial::new_custom("silk", 1.5, 0.0, 0.0, [0.0, 0.0, 0.0])
        .with_scattering(3.0, 0.0)
        .with_inclusions(InclusionSet::new(&[needle]));
    let mut deposited = 0;
    for seed in 0..SEEDS {
        let on = step(&material, seed, true);
        let off = step(&material, seed, false);
        assert_eq!(off.nee_xyz, [0; 3], "seed {seed}: NEE off deposits");
        deposited += u32::from(on.nee_xyz != [0; 3]);
    }
    assert!(deposited > 0, "no seed of {SEEDS} deposited a light sample");
}
