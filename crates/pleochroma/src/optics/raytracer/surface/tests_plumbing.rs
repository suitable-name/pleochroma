//! Tests of the surface plumbing: the merged finish list, the abraded-edge TIS boost, and the
//! Henyey-Greenstein shadow probe's view of the ground band.

use glam::Vec3;

use super::{
    EdgeAbrasion, FacetSurface, FacetingMachine, PolishPreset, SurfaceScene,
    dispatch::{
        FacetSurfaceEvent, SurfaceOutcome, SurfaceQuery, begin_facet_surface, finish_facet_surface,
    },
    edge::{EdgeBand, edge_distance, in_edge_band},
    merged_facet_finishes,
    tis::{tis_reflection, tis_transmission},
};
use crate::{
    geometry::plane::GpuFacetPlane,
    optics::{
        materials::GemMaterial,
        polarization::StokesVector,
        raytracer::{
            EnvironmentSource, NUM_CHANNELS, build_plane_soa,
            camera::FacetFinish,
            hash_u32,
            refraction::{R_UNPOL_PDF_MAX, R_UNPOL_PDF_MIN},
            scattering::{
                NeeContext,
                hg_nee::{NeeScatterPoint, ShadowAlphas, nee_contribution_hg_scatter},
            },
        },
    },
    renderer::env_map::EnvironmentMap,
};

const LAMBDAS: [f32; NUM_CHANNELS] = [450.0, 480.0, 510.0, 540.0, 570.0, 600.0, 630.0, 660.0];

/// The ordinary index of every channel, as the bounce loop's wavelength cache holds it.
fn ordinary(material: &GemMaterial) -> [f32; NUM_CHANNELS] {
    LAMBDAS.map(|lambda| material.dispersion.evaluate(lambda))
}

fn cube(half: f32) -> Vec<GpuFacetPlane> {
    [
        Vec3::X,
        Vec3::NEG_X,
        Vec3::Y,
        Vec3::NEG_Y,
        Vec3::Z,
        Vec3::NEG_Z,
    ]
    .into_iter()
    .map(|n| GpuFacetPlane::new(n, -half))
    .collect()
}

#[test]
fn ground_words_are_reported_as_frosted_in_the_finish_list() {
    let words = [
        FacetSurface::IDEAL,
        FacetSurface::ground(0.3, 1.0),
        FacetSurface::from_preset(PolishPreset::Fine, 0.3),
        FacetSurface::frosted(),
    ];
    let merged = merged_facet_finishes(&[], &words);
    assert!(matches!(merged, std::borrow::Cow::Owned(_)));
    assert_eq!(
        &*merged,
        &[
            FacetFinish::Polished,
            FacetFinish::Frosted,
            FacetFinish::Polished,
            FacetFinish::Frosted
        ]
    );

    // A list that is longer than the words keeps its own entries.
    let list = [FacetFinish::Frosted; 6];
    let merged = merged_facet_finishes(&list, &words);
    assert_eq!(&*merged, &list);
    assert!(
        matches!(merged, std::borrow::Cow::Borrowed(_)),
        "nothing to add: no allocation"
    );

    // Merging a merged list changes nothing and allocates nothing.
    let once = merged_facet_finishes(&[FacetFinish::Polished], &words).into_owned();
    assert!(matches!(
        merged_facet_finishes(&once, &words),
        std::borrow::Cow::Borrowed(_)
    ));

    // No words at all: the list passes through untouched.
    let plain = [FacetFinish::Frosted, FacetFinish::Polished];
    assert!(matches!(
        merged_facet_finishes(&plain, &[]),
        std::borrow::Cow::Borrowed(p) if p == plain
    ));
}

#[test]
fn the_wear_falls_from_the_boost_to_nothing_over_one_more_width() {
    let edge = EdgeAbrasion {
        width: 0.02,
        alpha: 0.0,
        halo_rq_nm: 20.0,
    };
    assert!(edge.boost_active() && !edge.ground_active() && edge.active());
    assert_eq!(edge.wear_rq_nm(0.0), 20.0);
    assert_eq!(edge.wear_rq_nm(0.02), 20.0);
    assert!((edge.wear_rq_nm(0.03) - 10.0).abs() < 1e-4);
    assert_eq!(edge.wear_rq_nm(0.04), 0.0);
    assert_eq!(edge.wear_rq_nm(5.0), 0.0);
    assert_eq!(EdgeAbrasion::NONE.wear_rq_nm(0.0), 0.0);
    assert!(!EdgeAbrasion::NONE.active());
}

#[test]
fn the_edge_distance_is_the_nearest_other_plane() {
    let planes = cube(0.5);
    assert!((edge_distance(&planes, Vec3::new(0.0, 0.5, 0.0), 2) - 0.5).abs() < 1e-6);
    assert!((edge_distance(&planes, Vec3::new(0.495, 0.5, 0.0), 2) - 0.005).abs() < 1e-6);
    assert_eq!(edge_distance(&planes[..1], Vec3::ZERO, 0), f32::INFINITY);
}

/// Two facets meeting at a shallow angle: the band is `width` wide on the facet, not
/// `width / sin(angle)`.
#[test]
fn the_edge_band_is_measured_along_the_facet() {
    let (sin, cos) = 10.0f32.to_radians().sin_cos();
    let tilted = Vec3::new(sin, 0.0, cos);
    // The top facet is `z = 0.5`; the tilted one meets it along `x = 0.5`.
    let planes = [
        GpuFacetPlane::new(Vec3::Z, -0.5),
        GpuFacetPlane::new(tilted, -0.5f32.mul_add(cos, 0.5 * sin)),
    ];
    let point = |x: f32| Vec3::new(x, 0.0, 0.5);
    assert!((edge_distance(&planes, point(0.4), 0) - 0.1).abs() < 1e-5);
    assert!((edge_distance(&planes, point(0.5), 0)).abs() < 1e-5);
    // 0.1 from the edge is outside a 0.05 band; the plane distance alone (0.017) would be inside.
    assert!(!in_edge_band(&planes, point(0.4), 0, 0.05));
    assert!(in_edge_band(&planes, point(0.46), 0, 0.05));
}

#[test]
fn a_roughness_floor_raises_a_polish_and_keeps_the_rest() {
    let ideal = FacetSurface::IDEAL.with_rq_at_least(12.0);
    assert!(ideal.has_roughness());
    assert!((ideal.rq_nm() - 12.0).abs() < 0.06);
    // Already rougher: unchanged. A zero floor: unchanged. Ground: unchanged.
    let rough = FacetSurface::from_preset(PolishPreset::Prepolish, 0.3);
    assert_eq!(rough.with_rq_at_least(5.0), rough);
    assert_eq!(
        FacetSurface::IDEAL.with_rq_at_least(0.0),
        FacetSurface::IDEAL
    );
    let ground = FacetSurface::ground(0.3, 2.0);
    assert_eq!(ground.with_rq_at_least(50.0), ground);
    // The scratch bits and the anisotropy survive.
    let kept = FacetSurface::from_preset(PolishPreset::Fine, 1.0)
        .with_custom_angle(40.0)
        .with_no_sweep()
        .with_rq_at_least(30.0);
    assert!((kept.rq_nm() - 30.0).abs() < 0.06);
    assert!(kept.no_sweep() && kept.custom_angle_deg().is_some());
    assert!((kept.anisotropy() - 2.0).abs() < 0.07);
}

fn query<'a>(
    scene: &'a SurfaceScene<'a>,
    planes: &'a [GpuFacetPlane],
    n_ordinary: &'a [f32; NUM_CHANNELS],
    seed: u32,
    hit_point: Vec3,
) -> SurfaceQuery<'a> {
    SurfaceQuery {
        scene,
        planes,
        tools: crate::geometry::tool::PreparedTools::none(),
        finish: FacetFinish::Polished,
        facet_idx: 2,
        hit_point,
        normal_out: Vec3::Y,
        k: Vec3::new(0.3, -1.0, 0.1).normalize(),
        travel: Vec3::new(0.3, -1.0, 0.1).normalize(),
        inside_gem: false,
        lambdas: &LAMBDAS,
        n_ordinary,
        hero_idx: 0,
        split_radiance: &[0.0; 8],
        rng_seed: seed,
        bounce: 0,
    }
}

/// An ideal facet next to an abraded edge scatters a halo of the worn roughness: the halo
/// fraction at the rim is the TIS of the boost, it is smaller farther out, and the middle of the
/// facet is untouched bit for bit.
#[test]
fn the_tis_boost_dulls_the_polish_next_to_the_band() {
    let material = GemMaterial::new_custom("surface", 1.8, 0.02, 0.0, [0.0; 3]);
    let planes = cube(0.5);
    let scene = SurfaceScene {
        facet_surfaces: &[],
        machine: FacetingMachine::DEFAULT,
        scratch: super::ScratchBasis::MODEL,
        edge: EdgeAbrasion {
            width: 0.01,
            alpha: 0.0,
            halo_rq_nm: 25.0,
        },
    };
    assert!(!scene.is_ideal());
    let k = Vec3::new(0.3, -1.0, 0.1).normalize();
    let cos_i = (-k).dot(Vec3::Y);
    let seeds = 40_000u32;
    let n_ord = ordinary(&material);
    let fraction_at = |hit_point: Vec3| {
        let halo = (0..seeds)
            .filter(|&seed| {
                let q = query(&scene, &planes, &n_ord, hash_u32(seed), hit_point);
                let event = begin_facet_surface(&q);
                assert_eq!(event.finish, FacetFinish::Polished);
                event.normal_out != Vec3::Y
            })
            .count();
        halo as f64 / f64::from(seeds)
    };

    // 0.005 model units from the +X face: the full boost.
    let n_hero = material.dispersion.evaluate(LAMBDAS[0]);
    let halo_at = |rq: f32| {
        f64::from(
            tis_reflection(rq, 1.0, cos_i, LAMBDAS[0])
                .max(tis_transmission(rq, 1.0, n_hero, cos_i, LAMBDAS[0])),
        )
    };
    let rim = fraction_at(Vec3::new(0.495, 0.5, 0.0));
    let expected = halo_at(25.0);
    let sigma = (expected * (1.0 - expected) / f64::from(seeds)).sqrt();
    assert!(
        (rim - expected).abs() < 5.0 * sigma,
        "rim halo fraction {rim}, expected {expected}"
    );
    // 0.015 model units: half the boost, so less scatter.
    let outer = fraction_at(Vec3::new(0.485, 0.5, 0.0));
    let expected_outer = halo_at(12.5);
    let sigma_outer = (expected_outer * (1.0 - expected_outer) / f64::from(seeds)).sqrt();
    assert!(
        (outer - expected_outer).abs() < 5.0 * sigma_outer,
        "outer halo fraction {outer}, expected {expected_outer}"
    );
    assert!(outer < rim);
    // The middle of the facet takes no halo draw at all.
    let q = query(&scene, &planes, &n_ord, 7, Vec3::new(0.0, 0.5, 0.0));
    let event = begin_facet_surface(&q);
    assert_eq!(event.finish, FacetFinish::Polished);
    assert_eq!(event.normal_out, Vec3::Y);
}

/// Inside a ground band the TIS boost does not apply: the band takes the ground arm first.
#[test]
fn the_ground_band_still_wins_inside_the_band() {
    let material = GemMaterial::new_custom("surface", 1.8, 0.02, 0.0, [0.0; 3]);
    let planes = cube(0.5);
    let scene = SurfaceScene {
        facet_surfaces: &[],
        machine: FacetingMachine::DEFAULT,
        scratch: super::ScratchBasis::MODEL,
        edge: EdgeAbrasion {
            width: 0.01,
            alpha: 0.3,
            halo_rq_nm: 25.0,
        },
    };
    let n_ord = ordinary(&material);
    let q = query(&scene, &planes, &n_ord, 3, Vec3::new(0.495, 0.5, 0.0));
    assert_eq!(begin_facet_surface(&q).finish, FacetFinish::Frosted);
    // Just outside the band the boost applies: still the polished dispatch.
    let q = query(&scene, &planes, &n_ord, 3, Vec3::new(0.485, 0.5, 0.0));
    assert_eq!(begin_facet_surface(&q).finish, FacetFinish::Polished);
}

/// `a` is within the relative `tol` of `b`.
fn rel_close(a: f32, b: f32, tol: f32) -> bool {
    (a - b).abs() <= tol * b.abs().max(1e-6)
}

/// A transmission through a polish with roughness is weighted by its own scatter fraction: the
/// specular branch by `(1 - TIS_t) / (1 - P)`, the halo branch by `TIS_t / P` times the masking of
/// the outgoing direction (zero when it ends on the wrong side), and `path_pdf` takes each channel's
/// own branch probability. The exit-split radiance staged during the dispatch scales the same way.
#[test]
fn finish_facet_surface_weights_a_transmission_by_its_scatter_fraction() {
    let material = GemMaterial::new_custom("surface", 1.8, 0.02, 0.0, [0.0; 3]);
    let planes = cube(0.5);
    // Rq 25 nm, a round halo: the hero's scatter fraction is about 0.35, so both branches come up.
    let words = [FacetSurface::from_preset(PolishPreset::Prepolish, 0.0); 6];
    let scene = SurfaceScene {
        facet_surfaces: &words,
        machine: FacetingMachine::DEFAULT,
        scratch: super::ScratchBasis::MODEL,
        edge: EdgeAbrasion::NONE,
    };
    let k = Vec3::new(0.3, -1.0, 0.1).normalize();
    let cos_i = (-k).dot(Vec3::Y);
    let rq = words[2].rq_nm();
    let tis_r: [f32; NUM_CHANNELS] =
        std::array::from_fn(|c| tis_reflection(rq, 1.0, cos_i, LAMBDAS[c]));
    let tis_t: [f32; NUM_CHANNELS] = std::array::from_fn(|c| {
        let n_c = material.dispersion.evaluate(LAMBDAS[c]);
        tis_transmission(rq, 1.0, n_c, cos_i, LAMBDAS[c])
    });
    let probability = |c: usize| {
        tis_r[c]
            .max(tis_t[c])
            .clamp(R_UNPOL_PDF_MIN, R_UNPOL_PDF_MAX)
    };
    let p_hero = probability(0);

    let mut halo: Option<FacetSurfaceEvent> = None;
    let mut specular: Option<FacetSurfaceEvent> = None;
    let n_ord = ordinary(&material);
    for seed in 0..400u32 {
        let q = query(
            &scene,
            &planes,
            &n_ord,
            hash_u32(seed),
            Vec3::new(0.0, 0.5, 0.0),
        );
        let event = begin_facet_surface(&q);
        if event.normal_out == Vec3::Y {
            specular.get_or_insert(event);
        } else {
            halo.get_or_insert(event);
        }
    }
    let halo = halo.expect("a halo draw among 400 seeds");
    let specular = specular.expect("a specular draw among 400 seeds");

    let finish = |event: &FacetSurfaceEvent, new_k: Vec3| {
        let mut stokes = [StokesVector::unpolarized(1.0); NUM_CHANNELS];
        let mut path_pdf = [1.0f32; NUM_CHANNELS];
        let mut split = [0.7f32; NUM_CHANNELS];
        let outcome = SurfaceOutcome {
            inside_before: false,
            inside_after: true,
            new_k,
        };
        finish_facet_surface(event, outcome, &mut stokes, &mut path_pdf, &mut split);
        (stokes.map(|s| s.intensity()), path_pdf, split)
    };
    // A transmission continues into the stone (down), on the right side of the macro surface.
    let down = Vec3::new(0.2, -1.0, 0.0).normalize();

    // The specular transmit.
    let (intensity, path_pdf, split) = finish(&specular, down);
    for c in 0..NUM_CHANNELS {
        let scale = (1.0 - tis_t[c]) / (1.0 - p_hero);
        assert!(
            rel_close(intensity[c], scale, 1e-5),
            "specular, channel {c}: {} vs {scale}",
            intensity[c]
        );
        let technique = (1.0 - probability(c)).clamp(R_UNPOL_PDF_MIN, R_UNPOL_PDF_MAX);
        assert!(rel_close(path_pdf[c], technique, 1e-6), "specular pdf {c}");
        assert!(rel_close(split[c], 0.7 * scale, 1e-5), "specular split {c}");
    }

    // The halo transmit on the right side: the masking is common to every channel, so the channels
    // differ by their scatter fractions alone, and none exceeds `TIS_t / P`.
    let (intensity, path_pdf, split) = finish(&halo, down);
    assert!(
        intensity[0] > 0.0 && intensity[0] <= tis_t[0] / p_hero * (1.0 + 1e-5),
        "halo hero weight {} vs bound {}",
        intensity[0],
        tis_t[0] / p_hero
    );
    for c in 0..NUM_CHANNELS {
        assert!(
            rel_close(intensity[c] / intensity[0], tis_t[c] / tis_t[0], 1e-4),
            "halo, channel {c}: {} vs {}",
            intensity[c] / intensity[0],
            tis_t[c] / tis_t[0]
        );
        assert!(rel_close(path_pdf[c], probability(c), 1e-6), "halo pdf {c}");
        assert!(
            rel_close(split[c], 0.7 * intensity[c], 1e-5),
            "halo split {c}"
        );
    }

    // The halo transmit that ends on the wrong side of the macro surface (heading back up) is
    // killed in every channel, split radiance included.
    let (intensity, path_pdf, split) = finish(&halo, -down);
    assert_eq!(intensity, [0.0; NUM_CHANNELS]);
    assert_eq!(split, [0.0; NUM_CHANNELS]);
    for (c, &pdf) in path_pdf.iter().enumerate() {
        assert!(rel_close(pdf, probability(c), 1e-6), "killed pdf {c}");
    }
}

/// A shadow ray of the scattering-point estimator that leaves through the ground band deposits
/// nothing (the bounce loop treats that exit as a ground bounce); a band too thin to catch any
/// exit leaves every deposit as it was.
#[test]
fn the_hg_shadow_probe_drops_exits_through_the_ground_band() {
    let half = 0.25;
    let planes = cube(half);
    let soa = build_plane_soa(&planes);
    let env_map = EnvironmentMap::uniform(4, 2, [2.0, 2.0, 2.0]);
    let material =
        GemMaterial::new_custom("band", 1.5, 0.0, 0.0, [0.0; 3]).with_scattering(1.0, 0.2);
    let stokes = [StokesVector::unpolarized(1.0); NUM_CHANNELS];
    let alphas = [0.0f32; NUM_CHANNELS];
    let k_in = Vec3::new(0.05, -1.0, 0.02).normalize();
    let deposit = |edge_band: Option<EdgeBand<'_>>, seed: u32| {
        let nee = NeeContext {
            environment: EnvironmentSource::hdr(&env_map),
            plane_soa: &soa,
            tools: crate::geometry::tool::PreparedTools::none(),
            enabled: true,
            edge_band,
            sun_key_dir: None,
            spectral_bases: LAMBDAS.map(crate::renderer::env_map::SpectralBasis::at),
        };
        let mut out = [0.0f32; NUM_CHANNELS];
        nee_contribution_hg_scatter(
            &NeeScatterPoint {
                nee,
                n_inside_hero: 1.5,
                scatter_point: Vec3::ZERO,
                scatter_dir_in: k_in,
                rng_seed: seed,
                bounce: 1,
                shadow_alphas: ShadowAlphas::Fixed(&alphas),
                facet_finishes: &[],
            },
            &LAMBDAS,
            material.scattering_g,
            &stokes,
            &mut out,
            material.scattering_sigma_s,
            material.absorption_path_scale,
        );
        out
    };
    let everywhere = EdgeBand::of(
        &EdgeAbrasion {
            width: 10.0,
            alpha: 0.3,
            halo_rq_nm: 0.0,
        },
        &planes,
        false,
    );
    let hairline = EdgeBand::of(
        &EdgeAbrasion {
            width: 1e-7,
            alpha: 0.3,
            halo_rq_nm: 0.0,
        },
        &planes,
        false,
    );
    assert!(everywhere.is_some() && hairline.is_some());
    // Tools switch the band off; so does a band with no ground.
    assert!(EdgeBand::of(&EdgeAbrasion::NONE, &planes, false).is_none());
    assert!(
        EdgeBand::of(
            &EdgeAbrasion {
                width: 1.0,
                alpha: 0.3,
                halo_rq_nm: 0.0
            },
            &planes,
            true
        )
        .is_none()
    );

    let mut deposited = 0;
    for seed in 0..32u32 {
        let seed = 91_000 + seed;
        let open = deposit(None, seed);
        if open.iter().any(|&v| v > 0.0) {
            deposited += 1;
        }
        assert!(
            deposit(everywhere, seed).iter().all(|&v| v == 0.0),
            "seed {seed}: an exit inside the band deposits nothing"
        );
        let thin = deposit(hairline, seed);
        assert_eq!(
            thin.map(f32::to_bits),
            open.map(f32::to_bits),
            "seed {seed}: a hairline band changes nothing"
        );
    }
    assert!(deposited >= 8, "premise: {deposited} of 32 draws deposit");
}

#[test]
fn prepared_effective_frost_blocks_the_same_hg_shadow_exits() {
    use super::PreparedSurface;

    let planes = cube(0.25);
    let soa = build_plane_soa(&planes);
    let sky = EnvironmentMap::uniform(4, 2, [2.0; 3]);
    let alphas = [0.0; NUM_CHANNELS];
    let stokes = [StokesVector::unpolarized(1.0); NUM_CHANNELS];
    let legacy = [FacetFinish::Frosted; 6];
    let words = [FacetSurface::frosted(); 6];
    let surface = SurfaceScene {
        facet_surfaces: &words,
        ..SurfaceScene::IDEAL
    };
    let ideal = PreparedSurface::new(&[], SurfaceScene::IDEAL, planes.len());
    let policies = [
        PreparedSurface::new(&legacy, SurfaceScene::IDEAL, planes.len()),
        PreparedSurface::new(&[], surface, planes.len()),
        PreparedSurface::new(&legacy[..3], surface, planes.len()),
    ];

    let shadow_deposit = |policy: &PreparedSurface<'_, '_>, seed| {
        let nee = NeeContext {
            environment: EnvironmentSource::hdr(&sky),
            plane_soa: &soa,
            tools: crate::geometry::tool::PreparedTools::none(),
            enabled: true,
            edge_band: None,
            sun_key_dir: None,
            spectral_bases: LAMBDAS.map(crate::renderer::env_map::SpectralBasis::at),
        };
        let mut out = [0.0; NUM_CHANNELS];
        nee_contribution_hg_scatter(
            &NeeScatterPoint {
                nee,
                n_inside_hero: 1.5,
                scatter_point: Vec3::ZERO,
                scatter_dir_in: Vec3::new(0.05, -1.0, 0.02).normalize(),
                rng_seed: seed,
                bounce: 1,
                shadow_alphas: ShadowAlphas::Fixed(&alphas),
                facet_finishes: policy.finishes(),
            },
            &LAMBDAS,
            0.2,
            &stokes,
            &mut out,
            1.0,
            1.0,
        );
        out
    };
    let mut unblocked = 0;
    for seed in 91_000..91_032 {
        unblocked += usize::from(
            shadow_deposit(&ideal, seed)
                .iter()
                .any(|value| *value > 0.0),
        );
        for policy in &policies {
            assert_eq!(shadow_deposit(policy, seed), [0.0; NUM_CHANNELS]);
        }
    }
    assert!(
        unblocked >= 8,
        "premise: {unblocked} ideal exits contribute"
    );
}
