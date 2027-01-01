//! A hostile `scattering_g` or `scattering_sigma_s` (`|g| >= 1`, NaN, infinite) reaches the
//! scatter step of the tracer, plain haze and oriented inclusions alike, and must leave a finite
//! unit direction, finite weights and a positive hero phase. The clamp lives where the medium
//! reads the material (`hg::try_scatter_step`, `oriented::try_scatter_step_oriented`); these
//! tests step the real functions, so removing the clamp at either read site fails them.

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
        inclusions::{FamilyKind, InclusionSet, ResolvedFamily},
        materials::GemMaterial,
        polarization::StokesVector,
    },
    renderer::env_map::EnvironmentMap,
};
use glam::Vec3;

const LAMBDAS: [f32; NUM_CHANNELS] = [440.0, 480.0, 520.0, 550.0, 580.0, 620.0, 660.0, 700.0];
const HERO: usize = 3;
const HALF: f32 = 1.0;
const SEEDS: u32 = 64;

/// The hostile `(sigma_s, g)` pairs. NaN `sigma_s` is left out because `GemMaterial::scatters`
/// already refuses it.
const HOSTILE: [(f32, f32); 5] = [
    (f32::INFINITY, 1.0),
    (f32::INFINITY, -1.0),
    (3.0, f32::NAN),
    (3.0, 7.0),
    (3.0, -1.0),
];

/// What a run of [`SEEDS`] scatter steps saw.
struct Seen {
    scattered: u32,
    carried: u32,
}

/// The six facet planes of the cube with half-extent [`HALF`], as the tracer's plane arrays.
fn unit_cube_planes() -> crate::simd::PlanesSoA32 {
    let planes: Vec<GpuFacetPlane> = [
        Vec3::X,
        Vec3::NEG_X,
        Vec3::Y,
        Vec3::NEG_Y,
        Vec3::Z,
        Vec3::NEG_Z,
    ]
    .into_iter()
    .map(|n| GpuFacetPlane::new(n, -HALF))
    .collect();
    build_plane_soa(&planes)
}

/// Whether a ray from `origin` inside the cube of half-extent [`HALF`] along `dir` leaves it
/// through its first face without total internal reflection (`index` the stone's index).
fn escapes_through_one_face(origin: Vec3, dir: Vec3, index: f64) -> bool {
    let mut first = (f32::INFINITY, 0.0_f64);
    for axis in 0..3 {
        if dir[axis] == 0.0 {
            continue;
        }
        let face = if dir[axis] > 0.0 { HALF } else { -HALF };
        let t = (face - origin[axis]) / dir[axis];
        if t >= 0.0 && t < first.0 {
            first = (t, f64::from(dir[axis].abs()));
        }
    }
    let cos_i = first.1;
    let sin_sq = (-cos_i).mul_add(cos_i, 1.0);
    index * index * sin_sq < 1.0
}

/// The state one scatter step left behind.
struct Stepped<'a> {
    ray: &'a Ray,
    k: Vec3,
    stokes: &'a [StokesVector; NUM_CHANNELS],
    path_pdf: &'a [f32; NUM_CHANNELS],
    nee_xyz: Vec3,
}

/// Checks the state of a scatter step that survived and says whether it carried the phase
/// density.
fn check_scattered(
    label: &str,
    seed: u32,
    material: &GemMaterial,
    stepped: &Stepped<'_>,
    carry: Option<(f32, Vec3)>,
) -> bool {
    let Stepped {
        ray,
        k,
        stokes,
        path_pdf,
        nee_xyz,
    } = *stepped;
    assert!(
        ray.dir.is_finite() && (ray.dir.length() - 1.0).abs() < 1e-3,
        "{label} seed {seed}: new direction {:?}",
        ray.dir
    );
    assert_eq!(k, ray.dir, "{label} seed {seed}: wave normal follows");
    assert!(
        stokes.iter().all(|s| s.intensity().is_finite()),
        "{label} seed {seed}: stokes {stokes:?}"
    );
    assert!(
        path_pdf.iter().all(|p| p.is_finite()),
        "{label} seed {seed}: path_pdf {path_pdf:?}"
    );
    assert!(nee_xyz.is_finite(), "{label} seed {seed}: nee {nee_xyz:?}");
    // The phase density is carried exactly where the continuation shares
    // its path with a shadow ray (`phase_path_is_shared`), i.e. where that ray leaves the
    // stone through one polished interface. The prediction is independent of production:
    // the first cube face the new direction meets, and Snell's law at it.
    let index = f64::from(material.dispersion.evaluate(LAMBDAS[HERO]));
    let escapes = escapes_through_one_face(ray.origin, ray.dir, index);
    assert_eq!(
        carry.is_some(),
        escapes,
        "{label} seed {seed}: carry {carry:?}, shadow escape predicted {escapes}"
    );
    let Some((phase, dir)) = carry else {
        return false;
    };
    assert!(
        phase.is_finite() && phase > 0.0,
        "{label} seed {seed}: hero phase {phase}"
    );
    assert!(
        (dir - ray.dir).length() < 1e-6,
        "{label}: carried direction"
    );
    true
}

/// Steps `material` once per seed from the middle of a unit cube under a bright HDR map (so the
/// scattering-point light sample and the MIS carry are both live) and checks every result.
fn step_and_check(material: &GemMaterial, label: &str) -> Seen {
    let ctx = RayMaterialContext {
        material,
        lambdas: LAMBDAS,
        hero_idx: HERO,
        c_axis: material.c_axis,
        is_anisotropic: false,
        enable_internal_mode_coupling: false,
    };
    let cache = build_ray_wavelength_cache(&ctx);
    let soa = unit_cube_planes();
    let env_map = EnvironmentMap::uniform(4, 2, [2.0, 2.0, 2.0]);
    let nee = NeeContext {
        environment: EnvironmentSource::hdr(&env_map),
        plane_soa: &soa,
        tools: crate::geometry::tool::PreparedTools::none(),
        enabled: true,
        edge_band: None,
        sun_key_dir: None,
        spectral_bases: ctx.lambdas.map(crate::renderer::env_map::SpectralBasis::at),
    };
    let start_dir = Vec3::new(0.3, 0.5, 0.8).normalize();
    let mut seen = Seen {
        scattered: 0,
        carried: 0,
    };
    for seed in 0..SEEDS {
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
                hit_t: HALF,
                rng_seed: 0x51_0000 + seed,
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
        let ScatterStepOutcome::ScatteredAndSurvived(carry) = outcome else {
            continue;
        };
        seen.scattered += 1;
        let stepped = Stepped {
            ray: &ray,
            k,
            stokes: &stokes,
            path_pdf: &path_pdf,
            nee_xyz,
        };
        if check_scattered(label, seed, material, &stepped, carry) {
            seen.carried += 1;
        }
    }
    seen
}

/// Plain haze with a hostile `g` or `sigma_s` still scatters into finite unit directions
/// with finite weights and a positive hero phase.
#[test]
fn plain_haze_with_hostile_values_steps_to_finite_unit_directions() {
    for (sigma_s, g) in HOSTILE {
        let material = GemMaterial::new_custom("hostile haze", 1.5, 0.0, 0.0, [0.0, 0.0, 0.0])
            .with_scattering(sigma_s, g);
        let seen = step_and_check(&material, &format!("haze sigma_s={sigma_s} g={g}"));
        assert!(
            seen.scattered > 16 && seen.carried > 0 && seen.carried <= seen.scattered,
            // `carried` counts exactly the predicted escapes (asserted per seed above).
            "sigma_s={sigma_s} g={g}: {} scattered, {} carried",
            seen.scattered,
            seen.carried
        );
    }
}

/// The same for a stone with oriented inclusions, whose Henyey-Greenstein share reads the
/// same hostile `g` and `sigma_s` in `try_scatter_step_oriented`.
#[test]
fn oriented_inclusions_with_hostile_haze_values_step_to_finite_unit_directions() {
    let needle = ResolvedFamily {
        kind: FamilyKind::Needle,
        dir: Vec3::X,
        sigma: 0.9,
        p: 0,
        lobe: 0.08,
        rho: 0.4,
    };
    for (sigma_s, g) in HOSTILE {
        let material = GemMaterial::new_custom("hostile silk", 1.5, 0.0, 0.0, [0.0, 0.0, 0.0])
            .with_scattering(sigma_s, g)
            .with_inclusions(InclusionSet::new(&[needle]));
        assert!(material.oriented_inclusions().is_some());
        let seen = step_and_check(&material, &format!("silk sigma_s={sigma_s} g={g}"));
        assert!(
            seen.scattered > 16,
            "sigma_s={sigma_s} g={g}: only {} scattered",
            seen.scattered
        );
    }
}
