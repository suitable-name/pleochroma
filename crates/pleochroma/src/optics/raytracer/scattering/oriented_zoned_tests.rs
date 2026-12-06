//! Tests of oriented inclusions in a zoned host: the zoned estimator against the homogeneous one
//! for a single covering zone, the whole tracer against the unzoned stone, and the unchanged
//! zoned stone without inclusions.

use super::{
    super::{
        NUM_CHANNELS,
        absorption::channel_absorption_alphas_assigned,
        camera::{Camera, Ray},
        environment::LightingPreset,
        refraction::{RayMaterialContext, build_ray_wavelength_cache},
        sampling::hash_u32,
        transport::trace_spectral_ray,
        zoned::optical_depths,
    },
    hg::{ZonedScatterParams, maybe_scatter_or_extinguish_zoned},
    oriented::{OrientedMedium, maybe_scatter_oriented},
    oriented_zoned::{maybe_scatter_oriented_zoned, zoned_hero_free_flight},
};
use crate::{
    geometry::cuts::StandardGemCuts,
    optics::{
        absorption::{AbsorptionBand, AbsorptionTensor},
        inclusions::{FamilyKind, InclusionSet, ResolvedFamily},
        materials::{AbsorptionUnit, GemMaterial},
        polarization::StokesVector,
        zoning::{Zone, ZoneAbsorption, ZoneFrame, ZoneShape, ZonedAbsorption},
    },
    render_setup::{absorption_path_scale_for, measure_model_width},
};
use glam::{DVec3, Vec3};

const LAMBDAS: [f32; NUM_CHANNELS] = [420.0, 460.0, 500.0, 540.0, 580.0, 620.0, 660.0, 700.0];

fn band_tensor() -> AbsorptionTensor {
    AbsorptionTensor::isotropic(vec![AbsorptionBand::new(540.0, 60.0, 0.10)])
}

fn silk() -> InclusionSet {
    InclusionSet::new(&[ResolvedFamily {
        kind: FamilyKind::Needle,
        dir: Vec3::Y,
        sigma: 0.8,
        p: 2,
        lobe: 0.2,
        rho: 0.3,
    }])
}

fn probe(name: &str) -> GemMaterial {
    GemMaterial::new_custom(name, 1.76, 0.0, 0.0, [0.0, 0.0, 0.0])
}

/// A zoned material whose base zone and one half-space zone carry the same `tensor`.
fn identical_zones(tensor: &AbsorptionTensor, scale: f32) -> GemMaterial {
    probe("identical zones")
        .with_zoning(ZonedAbsorption {
            frame: ZoneFrame::IDENTITY,
            base: ZoneAbsorption::per_mm(tensor.clone()),
            zones: vec![Zone {
                shape: ZoneShape::HalfSpace {
                    normal: DVec3::X,
                    offset: -1.0e6,
                },
                absorption: ZoneAbsorption::per_mm(tensor.clone()),
            }],
            boundary_softness_mm: 0.0,
            follows_axis: false,
        })
        .with_absorption_path_scale(scale)
}

const fn context(material: &GemMaterial) -> RayMaterialContext<'_> {
    RayMaterialContext {
        material,
        lambdas: LAMBDAS,
        hero_idx: 0,
        c_axis: Vec3::Y,
        is_anisotropic: false,
        enable_internal_mode_coupling: true,
    }
}

const fn unit_stokes() -> [StokesVector; NUM_CHANNELS] {
    [StokesVector::unpolarized(1.0); NUM_CHANNELS]
}

/// One zone covering the segment: the zoned estimator makes the homogeneous one's decision,
/// free-flight distance, direction, weights and phase ratios.
#[test]
fn a_single_covering_zone_matches_the_homogeneous_oriented_estimator() {
    let scale = 3.0;
    let tensor = band_tensor();
    let plain = probe("plain")
        .with_chromophore_absorption(tensor.clone())
        .with_absorption_path_scale(scale);
    let covering = identical_zones(&tensor, scale);
    let set = silk();
    let ctx_plain = context(&plain);
    let ctx_zoned = context(&covering);
    let cache_plain = build_ray_wavelength_cache(&ctx_plain);
    let cache_zoned = build_ray_wavelength_cache(&ctx_zoned);
    let zoned_cache = cache_zoned.zoned.as_ref().expect("zoned cache");
    let k_hat = Vec3::new(1.0, 0.2, 0.3).normalize();
    let zone_alphas = zoned_cache.zone_alphas(&ctx_zoned, &cache_zoned, k_hat, false);
    let alphas = channel_absorption_alphas_assigned(&ctx_plain, &cache_plain, k_hat, false);
    let medium = OrientedMedium {
        set: &set,
        sigma_hg_model: 0.1,
        g: 0.3,
        lambdas: &LAMBDAS,
        hero_idx: 0,
        path_scale: scale,
    };
    let ray = Ray {
        origin: Vec3::new(-0.2, 0.1, -0.9),
        dir: k_hat,
    };
    let hit_t = 1.8;

    let (mut scattered, mut survived) = (0, 0);
    for rng_seed in 0..96_u32 {
        let (mut stokes_h, mut stokes_z) = (unit_stokes(), unit_stokes());
        let (mut pdf_h, mut pdf_z) = ([1.0_f32; NUM_CHANNELS], [1.0_f32; NUM_CHANNELS]);
        let homogeneous = maybe_scatter_oriented(
            &medium,
            &alphas,
            ray.dir,
            hit_t,
            rng_seed,
            0,
            &mut stokes_h,
            &mut pdf_h,
        );
        let zoned = maybe_scatter_oriented_zoned(
            &medium,
            zoned_cache,
            &zone_alphas,
            ray,
            hit_t,
            rng_seed,
            0,
            &mut stokes_z,
            &mut pdf_z,
        );
        assert_eq!(
            homogeneous.is_some(),
            zoned.is_some(),
            "seed {rng_seed}: scatter-or-survive must agree"
        );
        if let (Some(h), Some(z)) = (&homogeneous, &zoned) {
            scattered += 1;
            assert!(
                (h.t_free_model - z.t_free_model).abs() <= 1e-4 * h.t_free_model.max(1e-3),
                "seed {rng_seed}: {} vs {}",
                h.t_free_model,
                z.t_free_model
            );
            assert!((h.new_dir - z.new_dir).length() <= 1e-5, "seed {rng_seed}");
            for k in 0..NUM_CHANNELS {
                assert!(
                    (h.phase_ratio[k] - z.phase_ratio[k]).abs() <= 1e-4,
                    "seed {rng_seed}, channel {k}: phase ratio"
                );
            }
        } else {
            survived += 1;
        }
        for k in 0..NUM_CHANNELS {
            let (a, b) = (stokes_h[k].intensity(), stokes_z[k].intensity());
            assert!(
                (a - b).abs() <= 2e-3 * a.abs().max(1e-3),
                "seed {rng_seed}, channel {k}: weight {a} vs {b}"
            );
            let (a, b) = (pdf_h[k], pdf_z[k]);
            assert!(
                (a - b).abs() <= 2e-3 * a.abs().max(1e-3),
                "seed {rng_seed}, channel {k}: path pdf {a} vs {b}"
            );
        }
    }
    assert!(
        scattered > 0 && survived > 0,
        "the seeds must exercise both branches ({scattered} scattered, {survived} survived)"
    );
}

/// The two-zone haze host: the base zone absorbs red, the half space `x > 0` absorbs blue.
fn bicolour_host(scale: f32) -> GemMaterial {
    let band = |centre: f32, width: f32, peak: f32| {
        ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(vec![AbsorptionBand::new(
            centre, width, peak,
        )]))
    };
    probe("bicolour haze host")
        .with_zoning(ZonedAbsorption {
            frame: ZoneFrame::IDENTITY,
            base: band(620.0, 50.0, 0.25),
            zones: vec![Zone {
                shape: ZoneShape::HalfSpace {
                    normal: DVec3::X,
                    offset: 0.0,
                },
                absorption: band(450.0, 40.0, 0.30),
            }],
            boundary_softness_mm: 0.0,
            follows_axis: false,
        })
        .with_absorption_path_scale(scale)
}

/// The unbiasedness of the plain-haze zoned estimator's survival branch: through two zones with a
/// haze, the survivors' mean Stokes intensity is `exp(-depth_k)` in every channel (the survival
/// probability `exp(-depth_hero)` times the weight `exp(-depth_k) / exp(-depth_hero)`), and each
/// survivor's `path_pdf` is exactly `exp(-depth_k)`.
#[test]
fn zoned_haze_survival_is_unbiased_through_two_zones() {
    let scale = 3.0f32;
    let host = bicolour_host(scale);
    let dir = Vec3::new(0.7, 0.1, 0.7).normalize();
    let origin = Vec3::new(-0.4, 0.1, -0.3);
    let length = 1.2f32;
    let (sigma_s_model, g) = (0.3f32, 0.3f32);
    let ctx = context(&host);
    let cache = build_ray_wavelength_cache(&ctx);
    let zoned = cache.zoned.as_ref().expect("a zoned cache");
    let zone_alphas = zoned.zone_alphas(&ctx, &cache, dir, false);
    let lengths = zoned.lengths_mm(origin, dir, 0.0, length, scale);
    assert!(
        lengths[0] > 0.0 && lengths[1] > 0.0,
        "the segment must cross the zone boundary: {lengths:?}"
    );
    let depth = optical_depths(&zone_alphas, &lengths, sigma_s_model / scale);

    let trials = 20_000u32;
    let mut survivors = 0u32;
    let mut sum = [0.0f64; NUM_CHANNELS];
    let mut sum_sq = [0.0f64; NUM_CHANNELS];
    for i in 0..trials {
        let mut stokes = unit_stokes();
        let mut path_pdf = [1.0f32; NUM_CHANNELS];
        let event = maybe_scatter_or_extinguish_zoned(
            zoned,
            &zone_alphas,
            &ZonedScatterParams {
                sigma_s_model,
                g,
                hero_idx: 0,
                ray: Ray { origin, dir },
                hit_t: length,
                path_scale: scale,
                rng_seed: i.wrapping_mul(0x9E37_79B9).wrapping_add(0x1234_5677),
                bounce: 1,
            },
            &mut stokes,
            &mut path_pdf,
        );
        if event.is_some() {
            continue;
        }
        survivors += 1;
        for k in 0..NUM_CHANNELS {
            let w = f64::from(stokes[k].intensity());
            sum[k] += w;
            sum_sq[k] = w.mul_add(w, sum_sq[k]);
            let exact = (-depth[k]).exp();
            assert!(
                (path_pdf[k] - exact).abs() <= 1e-4 * exact,
                "channel {k}: path pdf {} vs exp(-depth) {exact}",
                path_pdf[k]
            );
        }
    }
    let n = f64::from(trials);
    let p_survive = f64::from(-depth[0]).exp();
    let se_p = (p_survive * (1.0 - p_survive) / n).sqrt();
    assert!(
        (f64::from(survivors) / n - p_survive).abs() <= se_p.mul_add(4.0, 2e-3),
        "{survivors} of {trials} survived, expected {p_survive}"
    );
    for k in 0..NUM_CHANNELS {
        let mean = sum[k] / n;
        let var = (-mean).mul_add(mean, sum_sq[k] / n).max(0.0);
        let se = (var / n).sqrt();
        let exact = f64::from(-depth[k]).exp();
        assert!(
            (mean - exact).abs() <= se.mul_add(4.0, 2e-3),
            "channel {k} ({} nm): estimated {mean} (se {se}), exact {exact}",
            LAMBDAS[k]
        );
    }
}

/// The free-flight inversion at its edge: a target equal to the hero's total depth survives
/// (`None`); one just below it scatters (`Some`) at a distance within the segment.
#[test]
fn zoned_hero_free_flight_edge_cases() {
    let hit_t = 1.0f32;
    // A linear depth of 2 per unit length: the total is exactly 2.
    let depth_to = |t: f32| [2.0 * t; NUM_CHANNELS];
    let depth_full = 2.0f32;
    assert_eq!(
        zoned_hero_free_flight(&depth_to, 0, hit_t, depth_full, depth_full),
        None
    );
    assert_eq!(
        zoned_hero_free_flight(&depth_to, 0, hit_t, depth_full + 1.0, depth_full),
        None
    );
    let just_below = f32::from_bits(depth_full.to_bits() - 1);
    let t_free = zoned_hero_free_flight(&depth_to, 0, hit_t, just_below, depth_full)
        .expect("a target just below the total depth scatters");
    assert!(
        t_free <= hit_t && t_free > 0.99 * hit_t,
        "t_free {t_free} must sit at the end of the segment"
    );
    // A zero target scatters at the very start.
    let early = zoned_hero_free_flight(&depth_to, 0, hit_t, 0.0, depth_full)
        .expect("a zero target scatters");
    assert!((0.0..1e-6).contains(&early), "early {early}");
}

/// The mean of a grid of rays through the whole tracer (the studio rig has no NEE).
fn mean_radiance(material: &GemMaterial) -> Vec3 {
    const GRID: usize = 10;
    const SAMPLES: u32 = 24;
    let planes = StandardGemCuts::standard_round_brilliant();
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0);
    let mut sum = Vec3::ZERO;
    for iy in 0..GRID {
        for ix in 0..GRID {
            let ray = camera.generate_ray(ix as f32, iy as f32, GRID as f32, GRID as f32, 0.5, 0.5);
            for s in 0..SAMPLES {
                let pixel_id = u32::try_from(iy * GRID + ix).expect("a small grid");
                let seed = hash_u32(pixel_id ^ hash_u32(s ^ 0x5CA7));
                sum += trace_spectral_ray(
                    ray,
                    &planes,
                    material,
                    16,
                    LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
                    seed,
                    (hash_u32(seed) as f32) / 4_294_967_295.0,
                    None,
                );
            }
        }
    }
    sum / (GRID * GRID) as f32 / SAMPLES as f32
}

fn path_scale() -> f32 {
    let planes = StandardGemCuts::standard_round_brilliant();
    absorption_path_scale_for(AbsorptionUnit::PerMm, 7.0, measure_model_width(&planes))
        .expect("measurable width")
}

/// A zoned stone with silk whose zones share the host absorption scatters like the unzoned stone
/// with the same silk.
#[test]
fn a_zoned_stone_with_silk_renders_like_the_unzoned_one() {
    let scale = path_scale();
    let tensor = band_tensor();
    let plain = probe("plain")
        .with_chromophore_absorption(tensor.clone())
        .with_absorption_path_scale(scale)
        .with_inclusions(silk());
    let zoned = identical_zones(&tensor, scale).with_inclusions(silk());
    assert!(zoned.oriented_inclusions().is_some() && zoned.scatters());
    let (a, b) = (mean_radiance(&plain), mean_radiance(&zoned));
    let rel = ((a - b).abs() / a.abs().max(Vec3::splat(1e-6))).max_element();
    assert!(
        rel < 0.03,
        "identical zones with silk must render like no zones: {a:?} vs {b:?} (relative {rel})"
    );
    // The silk is visible at all: the stone differs from the silk-free zoned one.
    let clear = mean_radiance(&identical_zones(&tensor, scale));
    assert!(
        ((a - clear).abs() / clear.abs().max(Vec3::splat(1e-6))).max_element() > 0.01,
        "silk must change the render: {a:?} vs {clear:?}"
    );
}

/// With no active inclusion set a zoned stone is the stone it was: clearing the set changes
/// nothing, bit for bit.
#[test]
fn a_zoned_stone_without_inclusions_is_unchanged() {
    let scale = path_scale();
    let tensor = band_tensor();
    let base = identical_zones(&tensor, scale);
    let cleared = base.clone().with_inclusions(InclusionSet::EMPTY);
    assert!(cleared.inclusions.is_none() && !cleared.scatters());
    assert_eq!(mean_radiance(&base), mean_radiance(&cleared));
}
