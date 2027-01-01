//! Tests of the spectral delta tracking through a Bragg structure: unbiasedness against analytic
//! transmittance (homogeneous and heterogeneous), its composition with the homogeneous
//! extinction, the exact mirror direction, and bit-identity with the plain estimator when no
//! domain reflects.

use super::{
    super::{NUM_CHANNELS, camera::Ray},
    delta_tracking::{
        BRAGG_STEP_STREAM, BraggEvent, MAX_TENTATIVE_COLLISIONS, TrackSegment, draw,
        maybe_scatter_oriented_bragg, tentative_collision_cap, track_bragg,
    },
    oriented::{OrientedMedium, OrientedSegment, maybe_scatter_oriented},
};
use crate::optics::{
    inclusions::{
        InclusionSet,
        bragg::{BraggParams, BraggStructure, KAPPA_EVALUATIONS},
        domains::{cell_of, domain_at, seed_point},
    },
    polarization::StokesVector,
};
use glam::Vec3;

const LAMBDAS: [f32; NUM_CHANNELS] = [470.0, 500.0, 530.0, 550.0, 580.0, 610.0, 640.0, 680.0];
const HERO: usize = 3;

fn fresh_state() -> ([StokesVector; NUM_CHANNELS], [f32; NUM_CHANNELS]) {
    (
        [StokesVector::unpolarized(1.0); NUM_CHANNELS],
        [1.0; NUM_CHANNELS],
    )
}

fn medium<'a>(set: &'a InclusionSet, lambdas: &'a [f32; NUM_CHANNELS]) -> OrientedMedium<'a> {
    OrientedMedium {
        set,
        sigma_hg_model: 0.0,
        g: 0.0,
        lambdas,
        hero_idx: HERO,
        path_scale: 1.0,
    }
}

/// Every domain identical: one normal, one Bragg wavelength, all active. The medium is then
/// homogeneous whatever the domain ids are.
fn uniform_structure(
    normal: Vec3,
    lambda_nm: f32,
    cell: f32,
    r0: f32,
    mosaic: f32,
) -> BraggStructure {
    BraggStructure::new(BraggParams {
        seed: 7,
        cell_size: cell,
        lambda_range_nm: (lambda_nm, lambda_nm),
        purity: 0.06,
        coverage: 1.0,
        peak_reflectance: r0,
        mosaic,
        normal,
    })
}

/// An opal-like structure: many small domains with random normals and colors.
fn varied_structure() -> BraggStructure {
    // A wide band, a strong peak and a mosaic spread, so a segment through random domain
    // normals crosses reflecting domains in several channels.
    BraggStructure::new(BraggParams {
        seed: 11,
        cell_size: 0.25,
        lambda_range_nm: (450.0, 650.0),
        purity: 0.3,
        coverage: 1.0,
        peak_reflectance: 0.95,
        mosaic: 0.3,
        normal: Vec3::ZERO,
    })
}

fn seeds(i: u32) -> u32 {
    i.wrapping_mul(0x9E37_79B9).wrapping_add(0x1234_5677)
}

/// The mean and the standard error of the mean of `n` samples from their sum and sum of squares.
fn mean_and_se(sum: f64, sum_sq: f64, n: f64) -> (f64, f64) {
    let mean = sum / n;
    let mean_sq = mean * mean;
    let var = (sum_sq / n - mean_sq).max(0.0);
    (mean, (var / n).sqrt())
}

/// The exact optical depth `integral sigma_B,k ds` along a segment, by fine midpoint sampling of
/// the domain map.
fn optical_depth(
    structure: &BraggStructure,
    origin: Vec3,
    dir: Vec3,
    length: f32,
) -> [f64; NUM_CHANNELS] {
    let steps = 40_000u32;
    let ds = length / steps as f32;
    let mut tau = [0.0f64; NUM_CHANNELS];
    for i in 0..steps {
        let p = origin + dir * ((i as f32 + 0.5) * ds);
        let domain = domain_at(structure, p);
        let cos = dir.dot(domain.normal).abs();
        for k in 0..NUM_CHANNELS {
            tau[k] =
                f64::from(structure.sigma(&domain, cos, LAMBDAS[k])).mul_add(f64::from(ds), tau[k]);
        }
    }
    tau
}

/// The Monte Carlo transmittance of every channel through `length` of the medium `structure`
/// with the per-channel absorption `alphas`: the mean of the channel's Stokes intensity over
/// the paths that reach the end of the segment, with the standard error.
fn transmittance(
    structure: &BraggStructure,
    origin: Vec3,
    dir: Vec3,
    length: f32,
    alphas: &[f32; NUM_CHANNELS],
    trials: u32,
) -> [(f64, f64); NUM_CHANNELS] {
    let set = InclusionSet::EMPTY.with_structure(*structure);
    let m = medium(&set, &LAMBDAS);
    let mut sum = [0.0f64; NUM_CHANNELS];
    let mut sum_sq = [0.0f64; NUM_CHANNELS];
    for i in 0..trials {
        let (mut stokes, mut path_pdf) = fresh_state();
        let event = maybe_scatter_oriented_bragg(
            OrientedSegment {
                medium: &m,
                ray: Ray { origin, dir },
                hit_t: length,
                rng_seed: seeds(i),
                bounce: 1,
            },
            structure,
            alphas,
            &mut stokes,
            &mut path_pdf,
        );
        if event.is_none() {
            for k in 0..NUM_CHANNELS {
                let w = f64::from(stokes[k].intensity());
                sum[k] += w;
                let w_sq = w * w;
                sum_sq[k] += w_sq;
            }
        }
    }
    std::array::from_fn(|k| mean_and_se(sum[k], sum_sq[k], f64::from(trials)))
}

fn assert_matches(estimate: (f64, f64), exact: f64, what: &str) {
    let (mean, se) = estimate;
    let four_se = 4.0 * se;
    assert!(
        (mean - exact).abs() <= four_se + 2e-3,
        "{what}: estimated {mean} (se {se}), exact {exact}"
    );
}

/// A homogeneous Bragg medium transmits `exp(-sigma_B(lambda) L)` at every wavelength of the comb
/// at once, though only the hero drives the path.
#[test]
fn a_uniform_structure_transmits_the_analytic_transmittance_at_every_wavelength() {
    let normal = Vec3::new(0.0, 0.0, 1.0);
    let structure = uniform_structure(normal, 560.0, 0.5, 0.9, 0.0);
    // 30 degrees to the normal: lambda_B = 560 cos(30) = 485 nm.
    let dir = Vec3::new(0.5, 0.0, 0.866_025_4).normalize();
    let length = 1.0;
    let estimates = transmittance(
        &structure,
        Vec3::ZERO,
        dir,
        length,
        &[0.0; NUM_CHANNELS],
        150_000,
    );
    let domain = domain_at(&structure, Vec3::ZERO);
    let cos = dir.dot(normal);
    let mut reflected = 0;
    for k in 0..NUM_CHANNELS {
        let sigma = structure.sigma(&domain, cos, LAMBDAS[k]);
        let exact = (-f64::from(sigma) * f64::from(length)).exp();
        assert_matches(estimates[k], exact, &format!("lambda {}", LAMBDAS[k]));
        if sigma > 0.05 {
            reflected += 1;
        }
    }
    assert!(
        reflected >= 2,
        "the comb must straddle the band for the check to mean anything"
    );
}

/// The hero reflects with the band's own probability, and the other channels weigh in so that
/// their transmittance is right even though the hero's path decided the event.
#[test]
fn an_off_band_hero_still_transmits_the_other_channels_correctly() {
    let normal = Vec3::new(0.0, 0.0, 1.0);
    // The band sits at the red end; the hero (550 nm) is far from it.
    let structure = uniform_structure(normal, 700.0, 0.5, 0.9, 0.0);
    let dir = normal;
    let estimates = transmittance(
        &structure,
        Vec3::ZERO,
        dir,
        1.0,
        &[0.0; NUM_CHANNELS],
        50_000,
    );
    let domain = domain_at(&structure, Vec3::ZERO);
    for k in 0..NUM_CHANNELS {
        let sigma = structure.sigma(&domain, 1.0, LAMBDAS[k]);
        assert_matches(estimates[k], (-f64::from(sigma)).exp(), "off-band hero");
    }
}

/// Many domains with random normals and colors: the heterogeneous transmittance equals
/// `exp(-tau)` for the optical depth integrated along the segment through the domain map.
#[test]
fn a_heterogeneous_structure_transmits_the_integrated_optical_depth() {
    let structure = varied_structure();
    let origin = Vec3::new(-0.2, 0.1, 0.05);
    let dir = Vec3::new(0.8, 0.3, 0.5).normalize();
    let length = 1.5;
    let tau = optical_depth(&structure, origin, dir, length);
    let estimates = transmittance(
        &structure,
        origin,
        dir,
        length,
        &[0.0; NUM_CHANNELS],
        150_000,
    );
    let mut informative = 0;
    for k in 0..NUM_CHANNELS {
        assert_matches(estimates[k], (-tau[k]).exp(), &format!("channel {k}"));
        if tau[k] > 0.1 {
            informative += 1;
        }
    }
    assert!(
        informative >= 2,
        "the segment must cross reflecting domains for the check to mean anything: {tau:?}"
    );
}

/// With absorption the homogeneous extinction composes with the Bragg reflection:
/// `T_k = exp(-(alpha_k + sigma_B,k) L)`.
#[test]
fn absorption_and_reflection_compose() {
    let normal = Vec3::new(0.0, 0.0, 1.0);
    let structure = uniform_structure(normal, 560.0, 0.5, 0.8, 0.0);
    let dir = Vec3::new(0.3, 0.1, 0.9).normalize();
    let length = 0.8;
    let alphas: [f32; NUM_CHANNELS] = std::array::from_fn(|k| {
        let slope = 0.15 * k as f32;
        0.2 + slope
    });
    let estimates = transmittance(&structure, Vec3::ZERO, dir, length, &alphas, 150_000);
    let domain = domain_at(&structure, Vec3::ZERO);
    let cos = dir.dot(normal).abs();
    for k in 0..NUM_CHANNELS {
        let sigma = structure.sigma(&domain, cos, LAMBDAS[k]);
        let exact = (-(f64::from(alphas[k]) + f64::from(sigma)) * f64::from(length)).exp();
        assert_matches(estimates[k], exact, &format!("channel {k}"));
    }
}

/// A reflection mirrors the ray in the lattice normal exactly when there is no mosaic spread,
/// at a place inside the segment, with all channels sharing the direction.
#[test]
fn a_reflection_is_the_exact_mirror_without_mosaic() {
    let normal = Vec3::new(0.0, 0.0, 1.0);
    // A band at normal incidence the whole comb sits in, and a thin dense structure: the first
    // tentative collision reflects.
    let structure = uniform_structure(normal, 550.0, 0.01, 0.95, 0.0);
    let set = InclusionSet::EMPTY.with_structure(structure);
    let lambdas = [550.0f32; NUM_CHANNELS];
    let m = medium(&set, &lambdas);
    let dir = Vec3::new(0.0, 0.0, 1.0);
    let mut reflected = 0;
    for i in 0..200u32 {
        let (mut stokes, mut path_pdf) = fresh_state();
        let found = maybe_scatter_oriented_bragg(
            OrientedSegment {
                medium: &m,
                ray: Ray {
                    origin: Vec3::ZERO,
                    dir,
                },
                hit_t: 1.0,
                rng_seed: seeds(i),
                bounce: 2,
            },
            &structure,
            &[0.0; NUM_CHANNELS],
            &mut stokes,
            &mut path_pdf,
        )
        .expect("a thin dense structure reflects");
        assert!(found.bragg);
        assert!(found.scatter.t_free_model >= 0.0 && found.scatter.t_free_model < 1.0);
        let mirror = dir - 2.0 * dir.dot(normal) * normal;
        assert!((found.scatter.new_dir - mirror).length() < 1e-5);
        assert!(found.scatter.phase_ratio.iter().all(|r| *r == 1.0));
        // One comb of one wavelength: every channel weighs like the hero.
        for s in &stokes {
            assert!((s.intensity() - 1.0).abs() < 1e-5);
        }
        reflected += 1;
    }
    assert_eq!(reflected, 200);
}

/// The mosaic spread turns the mirror direction, normalised and about the exact mirror.
#[test]
fn the_mosaic_spread_scatters_about_the_mirror_direction() {
    let normal = Vec3::new(0.0, 0.0, 1.0);
    let structure = uniform_structure(normal, 550.0, 0.01, 0.95, 0.1);
    let set = InclusionSet::EMPTY.with_structure(structure);
    let lambdas = [550.0f32; NUM_CHANNELS];
    let m = medium(&set, &lambdas);
    let dir = Vec3::new(0.0, 0.0, 1.0);
    let mirror = -dir;
    let mut mean_cos = 0.0f64;
    let trials = 400u32;
    for i in 0..trials {
        let (mut stokes, mut path_pdf) = fresh_state();
        let found = maybe_scatter_oriented_bragg(
            OrientedSegment {
                medium: &m,
                ray: Ray {
                    origin: Vec3::ZERO,
                    dir,
                },
                hit_t: 1.0,
                rng_seed: seeds(i),
                bounce: 3,
            },
            &structure,
            &[0.0; NUM_CHANNELS],
            &mut stokes,
            &mut path_pdf,
        )
        .expect("reflects");
        let d = found.scatter.new_dir;
        assert!((d.length() - 1.0).abs() < 1e-4);
        mean_cos += f64::from(d.dot(mirror));
    }
    mean_cos /= f64::from(trials);
    assert!(
        mean_cos > 0.9 && mean_cos < 0.9999,
        "a small spread about the mirror direction: mean cosine {mean_cos}"
    );
}

/// Where no domain reflects (coverage zero), the wrapper is the plain estimator bit for bit.
#[test]
fn an_inactive_structure_is_bit_identical_to_the_plain_estimator() {
    let structure = BraggStructure::new(BraggParams {
        seed: 5,
        cell_size: 0.2,
        lambda_range_nm: (500.0, 600.0),
        purity: 0.05,
        coverage: 0.0,
        peak_reflectance: 0.5,
        mosaic: 0.0,
        normal: Vec3::ZERO,
    });
    let set = InclusionSet::EMPTY.with_structure(structure);
    let m = OrientedMedium {
        set: &set,
        sigma_hg_model: 0.4,
        g: 0.3,
        lambdas: &LAMBDAS,
        hero_idx: HERO,
        path_scale: 1.0,
    };
    let alphas: [f32; NUM_CHANNELS] = std::array::from_fn(|k| 0.05 * k as f32);
    let dir = Vec3::new(0.2, -0.9, 0.3).normalize();
    for i in 0..500u32 {
        let (mut stokes_a, mut pdf_a) = fresh_state();
        let (mut stokes_b, mut pdf_b) = fresh_state();
        // The plain estimator reads only the segment's direction, so both share one segment.
        let segment = OrientedSegment {
            medium: &m,
            ray: Ray {
                origin: Vec3::new(0.1, 0.2, 0.3),
                dir,
            },
            hit_t: 1.2,
            rng_seed: seeds(i),
            bounce: 1,
        };
        let plain = maybe_scatter_oriented(segment, &alphas, &mut stokes_a, &mut pdf_a);
        let tracked =
            maybe_scatter_oriented_bragg(segment, &structure, &alphas, &mut stokes_b, &mut pdf_b);
        assert_eq!(plain.is_some(), tracked.is_some());
        if let (Some(a), Some(b)) = (&plain, &tracked) {
            assert!(!b.bragg);
            assert_eq!(a.t_free_model.to_bits(), b.scatter.t_free_model.to_bits());
            assert_eq!(a.new_dir, b.scatter.new_dir);
        }
        for k in 0..NUM_CHANNELS {
            assert_eq!(
                stokes_a[k].intensity().to_bits(),
                stokes_b[k].intensity().to_bits()
            );
            assert_eq!(pdf_a[k].to_bits(), pdf_b[k].to_bits());
        }
    }
}

/// The same inputs give the same result, and the hero's null weight is exactly one.
#[test]
fn tracking_is_deterministic_and_the_hero_weighs_one() {
    // Half the domains reflect, and weaker than `varied_structure`'s, so the segments both
    // reflect and pass (with full coverage every segment reflects).
    let structure = BraggStructure::new(BraggParams {
        seed: 11,
        cell_size: 0.25,
        lambda_range_nm: (450.0, 650.0),
        purity: 0.3,
        coverage: 0.5,
        peak_reflectance: 0.6,
        mosaic: 0.3,
        normal: Vec3::ZERO,
    });
    let segment = TrackSegment {
        origin: Vec3::new(0.3, -0.2, 0.1),
        dir: Vec3::new(0.1, 0.9, 0.4).normalize(),
        t_max_model: 2.0,
        lambdas: &LAMBDAS,
        hero_idx: HERO,
        rng_seed: 99,
        bounce: 4,
    };
    let (mut events, mut passes) = (0, 0);
    for i in 0..300u32 {
        let seg = TrackSegment {
            rng_seed: seeds(i),
            ..segment
        };
        let a = track_bragg(&structure, &seg);
        let b = track_bragg(&structure, &seg);
        assert_eq!(a, b);
        assert_eq!(a.null_weight[HERO], 1.0);
        assert!(a.null_weight.iter().all(|w| w.is_finite() && *w >= 0.0));
        match a.event {
            BraggEvent::Reflect { t_model, .. } => {
                events += 1;
                assert!((0.0..2.0).contains(&t_model));
            }
            BraggEvent::Pass => passes += 1,
        }
    }
    assert!(
        events > 0 && passes > 0,
        "{events} reflections, {passes} passes"
    );
}

/// A reflecting domain is found where the map says it is: the segment through the seed point of
/// a domain reflects inside that domain's cell.
#[test]
fn a_reflection_happens_inside_the_domain_that_reflects() {
    let structure = varied_structure();
    let origin = seed_point(&structure, [0, 0, 0]) - Vec3::new(0.05, 0.0, 0.0);
    let dir = Vec3::X;
    let mut reflections = 0u32;
    for i in 0..100u32 {
        let seg = TrackSegment {
            origin,
            dir,
            t_max_model: 1.0,
            lambdas: &LAMBDAS,
            hero_idx: HERO,
            rng_seed: seeds(i),
            bounce: 1,
        };
        if let BraggEvent::Reflect { t_model, domain } = track_bragg(&structure, &seg).event {
            reflections += 1;
            let point = origin + dir * t_model;
            assert!(domain.active);
            // The reflecting domain's seed point is the nearest of the 27 cells around the point
            // (a brute-force search, not `domain_at`).
            let own = (seed_point(&structure, domain.cell) - point).length_squared();
            let home = cell_of(structure.cell_size, point);
            for dx in -1..=1 {
                for dy in -1..=1 {
                    for dz in -1..=1 {
                        let other =
                            seed_point(&structure, [home[0] + dx, home[1] + dy, home[2] + dz]);
                        assert!(own <= (other - point).length_squared() + 1e-6);
                    }
                }
            }
        }
    }
    assert!(reflections > 0, "no reflection in 100 segments");
}

/// The densest structure the constructor allows (cell 0.01, R0 0.95: a majorant near 300 per
/// unit) with every domain at 600 nm, and eight wavelengths whose hero (380 nm) is far outside
/// the band while the other seven sit in its tail (about 1 % of the peak).
fn dense_structure_and_lambdas() -> (BraggStructure, [f32; NUM_CHANNELS]) {
    let structure = BraggStructure::new(BraggParams {
        seed: 3,
        cell_size: 0.01,
        lambda_range_nm: (600.0, 600.0),
        purity: 0.05,
        coverage: 1.0,
        peak_reflectance: 0.95,
        mosaic: 0.0,
        normal: Vec3::Z,
    });
    let mut lambdas = [691.0f32; NUM_CHANNELS];
    lambdas[HERO] = 380.0;
    (structure, lambdas)
}

/// The cap on the tentative collisions is the floor of 1024 and, where the expected count
/// `sigma_bar * t_max` is larger, twice the count plus a margin, at most `1 << 20`; a value that
/// is not finite and positive keeps the floor.
#[test]
fn the_collision_cap_scales_with_the_expected_collision_count() {
    assert_eq!(tentative_collision_cap(10.0, 1.0), MAX_TENTATIVE_COLLISIONS);
    assert_eq!(tentative_collision_cap(390.0, 100.0), 78_064);
    assert_eq!(tentative_collision_cap(390.0, 1.0e9), 1 << 20);
    for bad in [f32::NAN, f32::INFINITY, -1.0, 0.0] {
        assert_eq!(
            tentative_collision_cap(bad, 5.0),
            MAX_TENTATIVE_COLLISIONS,
            "sigma_bar {bad}"
        );
    }
}

/// A hero outside every band in the densest structure is followed to the end of a segment
/// that needs more than 1024 tentative collisions. Every collision multiplies a companion's null
/// weight by `1 - sigma_k / sigma_bar`, so the log of that weight counts the collisions followed:
/// it must match the expected `sigma_bar * length`, where a cap of 1024 would stop at a third.
#[test]
fn a_dense_structure_is_tracked_to_the_end_of_the_segment() {
    let (structure, lambdas) = dense_structure_and_lambdas();
    let sigma_bar = structure.majorant();
    let domain = domain_at(&structure, Vec3::ZERO);
    assert!(domain.active);
    let sigma = structure.sigma_x8_with_kappa(structure.kappa(), &domain, 1.0, &lambdas);
    let ratio = sigma[1] / sigma_bar;
    assert!(
        (0.002..0.03).contains(&ratio),
        "the scenario needs a companion in the tail: {ratio}"
    );
    let length = 10.0f32;
    let expected = f64::from(sigma_bar * length);
    assert!(expected > 2.0 * f64::from(MAX_TENTATIVE_COLLISIONS));
    let runs = 20u32;
    let mut followed = 0.0f64;
    for i in 0..runs {
        let segment = TrackSegment {
            origin: Vec3::ZERO,
            dir: Vec3::Z,
            t_max_model: length,
            lambdas: &lambdas,
            hero_idx: HERO,
            rng_seed: seeds(i),
            bounce: 1,
        };
        let track = track_bragg(&structure, &segment);
        assert_eq!(track.event, BraggEvent::Pass);
        assert_eq!(track.null_weight[HERO], 1.0);
        let ln_weight = f64::from(track.null_weight[1]).ln();
        let ln_base = f64::from(1.0 - ratio).ln();
        followed += ln_weight / ln_base;
    }
    let mean = followed / f64::from(runs);
    assert!(
        (mean / expected - 1.0).abs() < 0.05,
        "followed {mean} collisions, expected about {expected}"
    );
}

/// The kappa evaluations on this thread while `run` ran, and its result.
fn counting_kappa<T>(run: impl FnOnce() -> T) -> (u32, T) {
    let before = KAPPA_EVALUATIONS.with(std::cell::Cell::get);
    let result = run();
    (
        KAPPA_EVALUATIONS.with(std::cell::Cell::get) - before,
        result,
    )
}

/// The tentative collisions of a segment of `length` under the majorant `sigma_bar`: the
/// distance draws of the stream, added up.
fn tentative_collisions(rng_seed: u32, sigma_bar: f32, length: f32) -> u32 {
    let mut t = 0.0f32;
    let mut collisions = 0;
    loop {
        let step = draw(rng_seed, 1, BRAGG_STEP_STREAM, collisions);
        t += -(1.0 - step).ln() / sigma_bar;
        if t >= length {
            return collisions;
        }
        collisions += 1;
    }
}

/// An active segment evaluates `kappa` exactly twice (the majorant
/// and the hoisted value), with no, few or many tentative collisions. A tracker that evaluates
/// it per collision, not at all or without the count fails; a medium without a structure
/// evaluates nothing.
#[test]
fn tracking_evaluates_kappa_twice_per_segment_whatever_the_collision_count() {
    let (structure, lambdas) = dense_structure_and_lambdas();
    // `-ln(1 - R0) / s`; with one reachable order the majorant is kappa itself.
    let sigma_bar = -(1.0f32 - 0.95).ln() / 0.01;
    // A companion at 691 nm, three bandwidths above the 600 nm peak.
    let deviations = (691.0f32 - 600.0) / (0.05 * 600.0);
    let ratio = (-0.5 * deviations * deviations).exp();
    let mut seen = Vec::new();
    for length in [0.0f32, 0.5, 5.0] {
        let segment = TrackSegment {
            origin: Vec3::ZERO,
            dir: Vec3::Z,
            t_max_model: length,
            lambdas: &lambdas,
            hero_idx: HERO,
            rng_seed: 5,
            bounce: 1,
        };
        let collisions = tentative_collisions(5, sigma_bar, length);
        let (evaluations, track) = counting_kappa(|| track_bragg(&structure, &segment));
        assert_eq!(evaluations, 2, "length {length}, {collisions} collisions");
        // The hero is far off the band and passes; every collision multiplies a companion
        // by the chance of a null collision.
        assert_eq!(track.event, BraggEvent::Pass);
        assert_eq!(track.null_weight[HERO], 1.0);
        let followed = f64::from(track.null_weight[1]).log(f64::from(1.0 - ratio));
        assert!(
            (followed - f64::from(collisions)).abs() < 0.5,
            "length {length}: followed {followed}, drew {collisions}"
        );
        seen.push(collisions);
    }
    assert_eq!(seen[0], 0, "{seen:?}");
    assert!(seen[1] > 50 && seen[2] > 5 * seen[1], "{seen:?}");

    // The bypass: the same segment through the estimator of a medium without a structure.
    let set = InclusionSet::EMPTY;
    let m = medium(&set, &lambdas);
    let (mut stokes, mut path_pdf) = fresh_state();
    let segment = OrientedSegment {
        medium: &m,
        ray: Ray {
            origin: Vec3::ZERO,
            dir: Vec3::Z,
        },
        hit_t: 5.0,
        rng_seed: 5,
        bounce: 1,
    };
    let (evaluations, event) = counting_kappa(|| {
        maybe_scatter_oriented(segment, &[0.0; NUM_CHANNELS], &mut stokes, &mut path_pdf)
    });
    assert_eq!(evaluations, 0);
    assert!(event.is_none(), "an empty medium scatters nothing");
}
