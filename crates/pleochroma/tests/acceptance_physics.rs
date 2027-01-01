//! Analytic acceptance checks. See `docs/acceptance.md` for preregistered bounds.

use std::io::{self, Write};

use glam::{DVec3, Mat3, Vec3};
use pleochroma::{
    color::body_color::{Illuminant, body_colors},
    geometry::{GpuFacetPlane, brep::GemPolyhedron},
    optics::{
        absorption::{AbsorptionBand, AbsorptionTensor, BandShape},
        birefringence::BiaxialIndicatrix,
        chromophore::{ChromophoreCatalogue, ColorRecipe, resolve, solver::solve_physics},
        fresnel::fresnel_dielectric,
        polarization::{MuellerMatrix, StokesVector},
        tables::{beer_lambert_factors, fresnel_amplitudes},
        zoning::{
            Zone, ZoneAbsorption, ZoneKernel, ZoneShape, ZonedAbsorption,
            optical_depth_from_lengths, segment_optical_depth,
        },
    },
};

fn accepts<const N: usize>(actual: [f64; N], expected: [f64; N], absolute: f64) -> bool {
    actual
        .into_iter()
        .zip(expected)
        .all(|(got, want)| (got - want).abs() <= absolute)
}

fn assert_observation<const N: usize>(
    label: &str,
    actual: [f64; N],
    expected: [f64; N],
    absolute: f64,
    biased: [f64; N],
) {
    writeln!(
        io::stdout().lock(),
        "{label}: observed={actual:?} expected={expected:?} absolute_bound={absolute}"
    )
    .expect("write fixture evidence");
    assert!(
        accepts(actual, expected, absolute),
        "{label}: observed {actual:?}, expected {expected:?} within {absolute}"
    );
    let (reference, candidate) = (biased, biased);
    assert_eq!(reference.map(f64::to_bits), candidate.map(f64::to_bits));
    assert!(
        !accepts(reference, expected, absolute),
        "{label}: shared fault passed"
    );
    assert!(
        !accepts(candidate, expected, absolute),
        "{label}: shared fault passed"
    );
}

fn interface_power(cos_i: f32, cos_t: f32) -> [f64; 4] {
    let amplitudes = fresnel_amplitudes(None, 1.0, 1.5, cos_i, cos_t);
    let reflection = MuellerMatrix::fresnel_reflection(amplitudes.r_s, amplitudes.r_p);
    let transmission =
        MuellerMatrix::fresnel_transmission(1.0, 1.5, cos_i, cos_t, amplitudes.t_s, amplitudes.t_p);
    let s_polarized = StokesVector::new(1.0, 1.0, 0.0, 0.0);
    let p_polarized = StokesVector::new(1.0, -1.0, 0.0, 0.0);
    [
        s_polarized.apply_matrix(&reflection).intensity(),
        s_polarized.apply_matrix(&transmission).intensity(),
        p_polarized.apply_matrix(&reflection).intensity(),
        p_polarized.apply_matrix(&transmission).intensity(),
    ]
    .map(f64::from)
}

#[test]
fn interface_power_and_polarization_reject_shared_bias() {
    let sqrt_13 = 13.0_f32.sqrt();
    for (label, power, expected) in [
        (
            "normal",
            interface_power(1.0, 1.0),
            [0.04, 0.96, 0.04, 0.96],
        ),
        (
            "Brewster",
            interface_power(2.0 / sqrt_13, 3.0 / sqrt_13),
            [25.0 / 169.0, 144.0 / 169.0, 0.0, 1.0],
        ),
    ] {
        assert_observation(label, power, expected, 3e-6, power.map(|v| 0.90 * v));
    }
    let reflection = [fresnel_dielectric(0.5, 1.5, 1.0)];
    assert_observation(
        "total internal reflection",
        reflection,
        [1.0],
        1e-14,
        [0.90],
    );

    let crystal = BiaxialIndicatrix::new(1.5, 1.6, 1.7, Mat3::IDENTITY);
    for normal in [Vec3::Z, Vec3::new(1.0, 2.0, 3.0).normalize()] {
        let (slow, fast) = crystal.eigen_polarizations(normal);
        let observation = |u: Vec3, v: Vec3| {
            [
                u.length(),
                v.length(),
                u.dot(v),
                u.dot(normal),
                v.dot(normal),
            ]
            .map(f64::from)
        };
        assert_observation(
            "transverse displacement modes",
            observation(slow, fast),
            [1.0, 1.0, 0.0, 0.0, 0.0],
            2e-5,
            observation(slow, slow),
        );
    }
    let (slow, fast) = crystal.eigen_polarizations(Vec3::Z);
    assert_observation(
        "principal section",
        [
            f64::from(slow.dot(Vec3::Y).abs()),
            f64::from(fast.dot(Vec3::X).abs()),
        ],
        [1.0, 1.0],
        2e-6,
        [0.0, 0.0],
    );
}

fn absorption(peak: f32) -> ZoneAbsorption {
    ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(vec![AbsorptionBand {
        center_nm: 550.0,
        width_nm: 40.0,
        peak,
        shape: BandShape::GaussianEnergy,
    }]))
}

#[test]
fn optical_depth_reversal_and_absorption_reject_shared_bias() {
    let mut zoning = ZonedAbsorption::new(absorption(0.25));
    zoning.zones.push(Zone {
        shape: ZoneShape::Slab {
            normal: DVec3::X,
            offset_min: 0.0,
            offset_max: 1.0,
        },
        absorption: absorption(0.75),
    });
    zoning.validate().expect("analytic two-zone slab");
    let (a, b, mid) = (DVec3::NEG_X, 3.0 * DVec3::X, DVec3::X);
    let length_kernel = ZoneKernel::new(&zoning);
    let depth = |from, to| segment_optical_depth(&zoning, from, to, 550.0);
    let forward = depth(a, b);
    let backward = depth(b, a);
    let prepared = optical_depth_from_lengths(&zoning, &length_kernel.lengths(a, b), 550.0, None);
    let split = depth(a, mid) + depth(mid, b);
    let depths = [forward, backward, prepared, split];
    assert_observation(
        "three mm of base and one mm of slab",
        depths,
        [1.5; 4],
        2e-6,
        depths.map(|v| v + 0.25),
    );

    let tau = [0.0_f32, 0.25, 0.75, 1.5, 2.0, 4.0, 8.0, 16.0];
    let expected = tau.map(|v| (-f64::from(v)).exp());
    let transport = beer_lambert_factors(None, tau.map(|v| -v)).map(f64::from);
    assert!(
        transport
            .windows(2)
            .all(|pair| pair[0] > pair[1] && pair[1] > 0.0)
    );
    let ratios = std::array::from_fn(|i| transport[i] / expected[i]);
    let mut biased = ratios;
    biased[7] *= 2.0;
    assert_observation(
        "Beer-Lambert relative transmission, including tau=16",
        ratios,
        [1.0; 8],
        3e-6,
        biased,
    );
}

#[test]
fn redundant_planes_and_scales_reject_shared_bias() {
    for half_width in [1.0_f32 / 16.0, 1.0, 16.0] {
        let mut planes: Vec<_> = [
            Vec3::X,
            Vec3::NEG_X,
            Vec3::Y,
            Vec3::NEG_Y,
            Vec3::Z,
            Vec3::NEG_Z,
        ]
        .map(|normal| GpuFacetPlane::try_new(normal, -half_width).expect("a valid cube face"))
        .into();
        let base = GemPolyhedron::from_planes(planes.clone()).expect("cube");
        planes.push(
            GpuFacetPlane::try_new(Vec3::ONE, -2.0 * half_width).expect("a valid corner cut"),
        );
        planes.rotate_left(2);
        let redundant = GemPolyhedron::from_planes(planes).expect("cube with loose plane");
        for hull in [&base, &redundant] {
            assert_eq!(hull.vertices.len(), 8);
            for x in [-1.0, 1.0] {
                for y in [-1.0, 1.0] {
                    for z in [-1.0, 1.0] {
                        let corner = Vec3::new(x, y, z) * half_width;
                        assert!(
                            hull.vertices
                                .iter()
                                .any(|v| v.distance(corner) <= 2e-6 * half_width)
                        );
                    }
                }
            }
        }
        let edge = 2.0 * f64::from(half_width);
        let volume = [f64::from(base.volume()), f64::from(redundant.volume())];
        assert_observation(
            "cube volume",
            volume.map(|v| v / edge.powi(3)),
            [1.0; 2],
            3e-6,
            volume.map(|v| 0.875 * v / edge.powi(3)),
        );
        assert_eq!(redundant.untouched_planes().len(), 1);
    }
}

#[test]
fn locked_concentrations_reject_shared_bias() {
    let catalogue = ChromophoreCatalogue::global();
    let amount = 0.30_f64;
    let locked = [("Cr".to_owned(), amount)];
    let mut input = ColorRecipe::new("corundum", catalogue.data_version);
    input.set_amount("Cr", amount);
    let (tensor, _) = resolve(&input, catalogue).expect("color target");
    let lab = body_colors(&tensor, 5.0, Illuminant::D65).unpolarised.lab;
    let solved = solve_physics(catalogue, "corundum", lab, None, 5.0, &locked)
        .expect("reachable locked recipe");
    assert!(solved.reachable && solved.delta_e.is_finite() && solved.delta_e <= 1.0);
    let measurements = std::iter::once(&solved.recipe).chain(
        solved
            .alternatives
            .iter()
            .map(|alternative| &alternative.recipe),
    );
    let correct = |entries: &[pleochroma::optics::chromophore::RecipeEntry]| {
        let mut matches = entries.iter().filter(|entry| entry.id == "Cr");
        matches
            .next()
            .is_some_and(|entry| entry.amount.to_bits() == amount.to_bits())
            && matches.next().is_none()
    };
    for recipe in measurements {
        assert!(
            correct(&recipe.entries),
            "lock changed: {:?}",
            recipe.entries
        );
    }

    writeln!(
        io::stdout().lock(),
        "locked Cr: observed={:?}, expected_bits={:016x}, delta_e={}, alternatives={}",
        solved.recipe.entries,
        amount.to_bits(),
        solved.delta_e,
        solved.alternatives.len()
    )
    .expect("write fixture evidence");
    let mut biased = solved.recipe.entries;
    for entry in biased.iter_mut().filter(|entry| entry.id == "Cr") {
        entry.amount *= 0.9;
    }
    let (reference, candidate) = (&biased, &biased);
    assert_eq!(reference, candidate);
    assert!(!correct(reference));
    assert!(!correct(candidate));
}
