//! Tests of the Bragg structure.
//!
//! They check the Bragg wavelength against its formula, the spectral profile,
//! the majorant, the deterministic domain map, the per-design seed and the structural-color
//! built-ins.

use super::{
    InclusionSet,
    bragg::{
        BraggStructure, DEFAULT_SEED, LABRADORITE_NORMAL, LAMELLA_INDEX, MIN_SECOND_ORDER_NM,
        StructureKind, StructurePattern, StructureSpec, bragg_reflect, bragg_wavelength_nm,
        lamella_wavelength_nm, opal_bragg_ratio, opal_diameter_nm, opal_effective_index,
        opal_wavelength_nm, profile_bound, spectral_profile, spectral_profile_x8, structure_kind,
    },
    catalogue::catalogue_arm,
    domains::{active_domain_at, cell_of, domain_at, domain_of_cell, seed_point},
    spec::{DEFAULT_DENSITY, InclusionSpec},
};
use crate::optics::materials::GemMaterial;
use glam::Vec3;

fn builtin(name: &str) -> GemMaterial {
    GemMaterial::built_in()
        .iter()
        .find(|m| m.name == name)
        .unwrap_or_else(|| panic!("no built-in {name}"))
        .clone()
}

fn opal_structure(seed: u32) -> BraggStructure {
    BraggStructure::new(seed, 0.2, (440.0, 680.0), 0.05, 0.8, 0.6, 0.03, Vec3::ZERO)
}

fn relative_error(value: f32, expected: f64) -> f64 {
    ((f64::from(value) - expected) / expected).abs()
}

#[test]
fn a_zero_width_mirror_has_a_finite_density() {
    use crate::optics::inclusions::platelet::{ggx_d, platelet_pdf};
    assert_eq!(ggx_d(1.0, 0.0).to_bits(), 0.0_f32.to_bits());
    let w_i = Vec3::new(0.6, 0.0, -0.8);
    let reflected = bragg_reflect(w_i, Vec3::Z, 0.0, 0.3, 0.7);
    assert!(platelet_pdf(w_i, Vec3::Z, 0.0, reflected).is_finite());
}

/// `sigma` is `sigma_with_kappa` of the structure's own kappa bit for bit, and each lane of the
/// eight-wide form is within 4 ULP of the scalar value at that wavelength.
#[test]
fn sigma_delegates_and_the_x8_lanes_match_the_scalar() {
    let structure = opal_structure(11);
    let domain = (0..64)
        .find_map(|i| active_domain_at(&structure, Vec3::splat(i as f32 * 0.37)))
        .expect("coverage 0.8 gives an active domain within 64 probes");
    let kappa = structure.kappa();
    let cos_theta = 0.9;
    let lambdas = [440.0, 470.0, 500.0, 530.0, 560.0, 590.0, 620.0, 680.0];
    for lambda in lambdas {
        assert_eq!(
            structure.sigma(&domain, cos_theta, lambda).to_bits(),
            structure
                .sigma_with_kappa(kappa, &domain, cos_theta, lambda)
                .to_bits()
        );
    }
    let lanes = structure.sigma_x8_with_kappa(kappa, &domain, cos_theta, &lambdas);
    for (lane, lambda) in lanes.into_iter().zip(lambdas) {
        let scalar = structure.sigma_with_kappa(kappa, &domain, cos_theta, lambda);
        let ulp = f32::EPSILON * scalar.abs().max(f32::MIN_POSITIVE);
        assert!(
            (lane - scalar).abs() <= 4.0 * ulp,
            "lambda {lambda}: lane {lane} scalar {scalar}"
        );
    }
}

#[cfg(feature = "serde")]
mod serde_limits {
    use super::{BraggStructure, InclusionSet, Vec3, opal_structure};
    use crate::optics::inclusions::{FamilyKind, MAX_FAMILIES, ResolvedFamily};

    #[derive(serde::Serialize, serde::Deserialize)]
    struct Holder<T> {
        value: T,
    }

    fn through_toml<T: serde::Serialize + serde::de::DeserializeOwned>(
        value: T,
    ) -> Result<T, toml::de::Error> {
        let text = toml::to_string(&Holder { value }).expect("serialises");
        toml::from_str::<Holder<T>>(&text).map(|holder| holder.value)
    }

    fn needle() -> ResolvedFamily {
        ResolvedFamily {
            kind: FamilyKind::Needle,
            dir: Vec3::Z,
            sigma: 1.0,
            p: 2,
            lobe: 0.1,
            rho: 0.2,
        }
    }

    #[test]
    fn a_valid_structure_and_set_survive_the_round_trip_unchanged() {
        let structure = opal_structure(7);
        assert_eq!(through_toml(structure).expect("valid"), structure);
        let set = InclusionSet::new(&[needle()]).with_structure(structure);
        assert_eq!(through_toml(set).expect("valid"), set);
    }

    #[test]
    fn a_structure_past_the_constructor_limits_is_refused() {
        let base = opal_structure(1);
        let bad = [
            BraggStructure {
                lambda_low_nm: 700.0,
                lambda_high_nm: 500.0,
                ..base
            },
            BraggStructure {
                lambda_low_nm: f32::NAN,
                ..base
            },
            BraggStructure {
                cell_size: 0.0,
                ..base
            },
            BraggStructure {
                peak_reflectance: 1.0,
                ..base
            },
            BraggStructure {
                purity: 0.0,
                ..base
            },
            BraggStructure {
                normal: Vec3::new(0.0, 0.0, 3.0),
                ..base
            },
        ];
        for structure in bad {
            assert!(through_toml(structure).is_err(), "{structure:?}");
        }
    }

    #[test]
    fn a_set_past_the_constructor_limits_is_refused() {
        let too_many = InclusionSet {
            len: u8::try_from(MAX_FAMILIES + 1).expect("small"),
            ..InclusionSet::EMPTY
        };
        assert!(through_toml(too_many).is_err());
        let with_family = |family: ResolvedFamily| {
            let mut set = InclusionSet::EMPTY;
            set.families[0] = family;
            set.len = 1;
            set
        };
        let bad = [
            ResolvedFamily {
                dir: Vec3::new(0.0, 0.0, 2.0),
                ..needle()
            },
            ResolvedFamily {
                dir: Vec3::new(f32::NAN, 0.0, 1.0),
                ..needle()
            },
            ResolvedFamily {
                lobe: 0.0,
                ..needle()
            },
            ResolvedFamily {
                rho: 1.0,
                ..needle()
            },
            ResolvedFamily { p: 3, ..needle() },
        ];
        for family in bad {
            assert!(through_toml(with_family(family)).is_err(), "{family:?}");
        }
    }
}

#[test]
#[expect(
    clippy::suboptimal_flops,
    reason = "test arithmetic written as the formula"
)]
fn opal_bragg_wavelength_follows_the_lattice_formula() {
    // n_eff^2 = 0.74 * 1.45^2 + 0.26 * 1.365^2, lambda_B(0) = 2 sqrt(2/3) D n_eff.
    let n_eff = (0.74f64 * 1.45 * 1.45 + 0.26 * 1.365 * 1.365).sqrt();
    assert!(relative_error(opal_effective_index(), n_eff) < 1e-6);
    let ratio = 2.0 * (2.0f64 / 3.0).sqrt() * n_eff;
    assert!(relative_error(opal_bragg_ratio(), ratio) < 1e-6);
    // About 2.33 D: D = 200 nm is blue, D = 270 nm red.
    assert!((opal_bragg_ratio() - 2.33).abs() < 0.01);
    assert!((opal_wavelength_nm(200.0) - 466.0).abs() < 2.0);
    assert!((opal_wavelength_nm(270.0) - 630.0).abs() < 2.0);
    assert!(relative_error(opal_diameter_nm(opal_wavelength_nm(240.0)), 240.0) < 1e-6);
}

#[test]
fn labradorite_bragg_wavelength_follows_two_n_d() {
    assert!(relative_error(lamella_wavelength_nm(193.0), 2.0 * 1.56 * 193.0) < 1e-6);
    assert!((LAMELLA_INDEX - 1.56).abs() < 1e-6);
    // The published pair period of 193 nm gives the yellow of the paper (597 nm) to within 1 %.
    assert!((lamella_wavelength_nm(193.0) - 597.0).abs() / 597.0 < 0.01);
    // 150 nm is blue, 250 nm is at the red edge.
    assert!(lamella_wavelength_nm(150.0) < 480.0);
    assert!(lamella_wavelength_nm(250.0) > 760.0);
}

#[test]
#[expect(
    clippy::cast_possible_truncation,
    reason = "the cosine of a test angle fits an f32"
)]
fn the_bragg_wavelength_shortens_with_the_cosine_of_the_angle() {
    let lambda_b0 = 600.0f32;
    for angle_deg in [0.0f64, 15.0, 30.0, 60.0] {
        let expected = 600.0 * angle_deg.to_radians().cos();
        let got = bragg_wavelength_nm(lambda_b0, angle_deg.to_radians().cos() as f32);
        assert!(relative_error(got, expected) < 1e-6, "{angle_deg}: {got}");
    }
    // The sign of the normal does not matter.
    assert_eq!(
        bragg_wavelength_nm(600.0, -0.5),
        bragg_wavelength_nm(600.0, 0.5)
    );
}

#[test]
fn the_spectral_profile_peaks_at_the_bragg_wavelength_with_the_stated_width() {
    let purity = 0.05;
    assert!((spectral_profile(550.0, 550.0, purity) - 1.0).abs() < 1e-6);
    let one_sigma = 550.0 * (1.0 + purity);
    assert!((spectral_profile(one_sigma, 550.0, purity) - (-0.5f32).exp()).abs() < 1e-5);
    assert!(spectral_profile(700.0, 550.0, purity) < 1e-6);
    // The second order shows while lambda_B / 2 >= 380 nm: a peak at 400 nm of 0.3.
    assert!((spectral_profile(400.0, 800.0, purity) - 0.3).abs() < 1e-4);
    // ... and is gone below it.
    assert!(spectral_profile(350.0, 700.0, purity) < 1e-6);
    assert_eq!(spectral_profile(500.0, 0.0, purity), 0.0);
}

/// The eight-channel profile is the scalar profile per channel up to the few ULP of the vector
/// exponential, with and without the second order, and zero for a non-positive Bragg wavelength.
#[test]
fn the_eight_channel_profile_matches_the_scalar_profile() {
    let mut state = 0x9E37_79B9_u32;
    let mut unit = || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        f32::from(u16::try_from(state >> 16).expect("sixteen bits")) / 65_536.0
    };
    let mut with_second = 0;
    let mut without_second = 0;
    for _ in 0..500 {
        let lambdas: [f32; 8] = std::array::from_fn(|_| unit().mul_add(400.0, 380.0));
        let lambda_b = unit().mul_add(700.0, 300.0);
        let purity = unit().mul_add(0.29, 0.01);
        if 0.5 * lambda_b >= MIN_SECOND_ORDER_NM {
            with_second += 1;
        } else {
            without_second += 1;
        }
        let wide = spectral_profile_x8(&lambdas, lambda_b, purity);
        for (k, &lambda) in lambdas.iter().enumerate() {
            let scalar = spectral_profile(lambda, lambda_b, purity);
            let tolerance = if scalar < 1e-6 { 1e-12 } else { 4e-6 * scalar };
            assert!(
                (wide[k] - scalar).abs() <= tolerance,
                "channel {k} at {lambda} nm, lambda_b {lambda_b}, purity {purity}: {} vs {scalar}",
                wide[k]
            );
        }
    }
    assert!(
        with_second > 50 && without_second > 50,
        "both branches are exercised"
    );
    let lambdas = [450.0, 480.0, 510.0, 540.0, 570.0, 600.0, 630.0, 660.0];
    assert_eq!(spectral_profile_x8(&lambdas, 0.0, 0.05), [0.0; 8]);
    assert_eq!(spectral_profile_x8(&lambdas, -10.0, 0.05), [0.0; 8]);
}

#[test]
fn the_majorant_bounds_the_coefficient_everywhere() {
    for structure in [
        opal_structure(3),
        BraggStructure::new(4, 0.1, (500.0, 820.0), 0.3, 1.0, 0.9, 0.0, Vec3::Z),
    ] {
        let bound = structure.majorant();
        assert!(bound >= structure.kappa());
        for i in 0..400u32 {
            let p = Vec3::new(i as f32 * 0.037, i as f32 * -0.021, i as f32 * 0.013);
            let domain = domain_at(&structure, p);
            for cos in [0.0f32, 0.2, 0.5, 0.8, 1.0] {
                for step in 0..=80u8 {
                    let lambda = f32::from(step).mul_add(5.0, 380.0);
                    let sigma = structure.sigma(&domain, cos, lambda);
                    assert!(sigma <= bound * (1.0 + 1e-6), "{sigma} > {bound}");
                }
            }
        }
    }
}

/// The scalar profile stays at or below the tight bound, and every lane of the eight-channel
/// profile within 1e-4 of it (the vector exponential's rounding), for every purity, peak and
/// wavelength scanned.
#[test]
fn the_profile_never_exceeds_its_bound() {
    for purity in [0.02f32, 0.05, 0.1, 0.2, 0.35, 0.5] {
        let bound = profile_bound(purity, true);
        let wide_bound = bound * (1.0 + 1.0e-4);
        for peak_step in 0..=185u16 {
            let peak = f32::from(peak_step).mul_add(7.0, 300.0);
            for chunk in 0..800u16 {
                let base = f32::from(chunk).mul_add(2.0, 200.0);
                let lambdas =
                    [0.0f32, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0].map(|k| k.mul_add(0.25, base));
                let wide = spectral_profile_x8(&lambdas, peak, purity);
                for (k, &lambda) in lambdas.iter().enumerate() {
                    let scalar = spectral_profile(lambda, peak, purity);
                    assert!(
                        scalar <= bound,
                        "{scalar} > {bound} at {lambda} nm, peak {peak}, purity {purity}"
                    );
                    assert!(
                        wide[k] <= wide_bound,
                        "{} > {wide_bound} at {lambda} nm, peak {peak}, purity {purity}",
                        wide[k]
                    );
                }
            }
        }
    }
}

#[test]
fn the_bound_is_tight_for_a_pure_structure() {
    let pure = profile_bound(0.05, true);
    assert!((1.0..1.0 + 1e-6).contains(&pure), "{pure}");
    assert!((profile_bound(0.05, false) - 1.0).abs() < 1e-9);
    assert!((profile_bound(0.0, true) - 1.3).abs() < 1e-6);
    assert!((profile_bound(f32::NAN, true) - 1.3).abs() < 1e-6);
}

#[test]
fn kappa_is_the_log_reflectance_over_the_domain_size() {
    let s = BraggStructure::new(1, 0.2, (500.0, 600.0), 0.05, 1.0, 0.5, 0.0, Vec3::ZERO);
    assert!((s.kappa() - (-(0.5f32).ln() / 0.2)).abs() < 1e-5);
}

#[test]
#[expect(
    clippy::suboptimal_flops,
    reason = "test arithmetic written as the formula"
)]
fn a_reflection_without_mosaic_is_the_exact_mirror() {
    let g = Vec3::new(0.2, 0.9, -0.3).normalize();
    for (i, w) in [Vec3::X, Vec3::new(0.4, -0.8, 0.2).normalize(), -Vec3::Z]
        .into_iter()
        .enumerate()
    {
        let expected = w - 2.0 * w.dot(g) * g;
        let got = bragg_reflect(w, g, 0.0, 0.1 + 0.2 * i as f32, 0.7);
        assert!((got - expected).length() < 1e-6, "{got} vs {expected}");
    }
}

#[test]
#[expect(
    clippy::suboptimal_flops,
    reason = "test arithmetic written as the formula"
)]
fn the_domain_map_is_a_pure_function_of_the_seed_and_the_point() {
    let a = opal_structure(1234);
    let b = opal_structure(1234);
    let other = opal_structure(1235);
    let mut differing = 0;
    for i in 0..10_000u32 {
        let p = Vec3::new(
            (i % 37) as f32 * 0.113,
            (i % 91) as f32 * 0.071 - 3.0,
            (i / 100) as f32 * 0.059,
        );
        let (da, db) = (domain_at(&a, p), domain_at(&b, p));
        assert_eq!(da, db);
        if domain_at(&other, p).id != da.id {
            differing += 1;
        }
    }
    assert!(differing > 9_900, "a new seed is a new map: {differing}");
}

#[test]
fn a_seed_point_belongs_to_its_own_domain() {
    let s = opal_structure(77);
    for i in 0..500i32 {
        let cell = [i % 7 - 3, i % 11 - 5, i % 13 - 6];
        let p = seed_point(&s, cell);
        assert_eq!(
            cell_of(s.cell_size, p),
            cell,
            "the jitter stays in the cell"
        );
        assert_eq!(domain_at(&s, p).cell, cell);
        assert_eq!(domain_at(&s, p), domain_of_cell(&s, cell));
    }
}

/// The structures the domain-search tests run on: an opal, a labradorite, a posed opal and two
/// more cell sizes.
fn search_structures() -> Vec<BraggStructure> {
    use glam::Mat3;

    let opal = opal_structure(4321);
    let lab = BraggStructure::new(
        9,
        0.5,
        (470.0, 740.0),
        0.06,
        0.9,
        0.5,
        0.1,
        Vec3::new(0.0, 0.6, 0.8),
    );
    let posed = opal_structure(77).rotated(Mat3::from_rotation_y(0.9) * Mat3::from_rotation_x(1.2));
    let fine = BraggStructure::new(31, 0.05, (440.0, 680.0), 0.05, 0.5, 0.6, 0.03, Vec3::ZERO);
    let coarse = BraggStructure::new(32, 1.5, (440.0, 680.0), 0.05, 0.5, 0.6, 0.03, Vec3::ZERO);
    vec![opal, lab, posed, fine, coarse]
}

/// 20,000 points inside and around a stone-sized box: hashed coordinates, and every fourth point
/// a corner or a face of the cells (multiples of `cell_size`).
fn search_points(cell_size: f32) -> Vec<Vec3> {
    use crate::optics::raytracer::sampling::hash_u32;

    let unit =
        |i: u32| hash_u32(i.wrapping_mul(0x9E37_79B9) ^ 0x5bd1_e995) as f32 / 4_294_967_295.0;
    (0..20_000u32)
        .map(|i| {
            let coordinate = |axis: u32| (unit(i * 3 + axis) - 0.5) * 12.0;
            let mut p = Vec3::new(coordinate(0), coordinate(1), coordinate(2));
            if i % 4 == 0 {
                // Snap one to three axes onto a cell face.
                let axes = 1 + (i / 4) % 3;
                for axis in 0..axes as usize {
                    p[axis] = (p[axis] / cell_size).round() * cell_size;
                }
            }
            p
        })
        .collect()
}

/// The 27-cell search written out with `seed_point`, the reference for `domain_at`.
fn domain_at_reference(structure: &BraggStructure, p: Vec3) -> super::domains::Domain {
    let p = structure.to_lattice(p);
    let home = cell_of(structure.cell_size, p);
    let mut best = home;
    let mut best_d2 = f32::INFINITY;
    for dx in -1..=1 {
        for dy in -1..=1 {
            for dz in -1..=1 {
                let cell = [home[0] + dx, home[1] + dy, home[2] + dz];
                let d2 = (seed_point(structure, cell) - p).length_squared();
                if d2 < best_d2 {
                    best_d2 = d2;
                    best = cell;
                }
            }
        }
    }
    domain_of_cell(structure, best)
}

#[test]
fn the_domain_search_finds_the_domain_of_the_reference_loop() {
    for structure in search_structures() {
        for p in search_points(structure.cell_size) {
            assert_eq!(domain_at(&structure, p), domain_at_reference(&structure, p));
        }
    }
}

#[test]
fn active_domain_at_is_domain_at_without_the_gaps() {
    for structure in search_structures() {
        let mut gaps = 0u32;
        for p in search_points(structure.cell_size) {
            let d = domain_at(&structure, p);
            if d.active {
                assert_eq!(active_domain_at(&structure, p), Some(d));
            } else {
                gaps += 1;
                assert_eq!(active_domain_at(&structure, p), None);
            }
        }
        assert!(gaps > 0, "the structure has clear gaps to compare");
    }
}

#[test]
fn domain_properties_follow_the_structure() {
    let s = opal_structure(9);
    let mut active = 0u32;
    let mut normals_differ = false;
    let first = domain_of_cell(&s, [0, 0, 0]).normal;
    let n = 4000u32;
    for i in 0..n {
        let j = i.cast_signed();
        let d = domain_of_cell(&s, [j % 20, (j / 20) % 20, j / 400]);
        assert!(d.lambda_b0_nm >= 440.0 && d.lambda_b0_nm <= 680.0);
        assert!((d.normal.length() - 1.0).abs() < 1e-5);
        normals_differ |= (d.normal - first).length() > 1e-3;
        active += u32::from(d.active);
    }
    let fraction = f64::from(active) / f64::from(n);
    assert!((fraction - 0.8).abs() < 0.03, "coverage {fraction}");
    assert!(normals_differ, "an opal's lattice normals are random");

    // Labradorite: one normal for every domain.
    let normal = Vec3::new(0.0, 0.6, 0.8);
    let lab = BraggStructure::new(9, 0.5, (470.0, 740.0), 0.06, 0.9, 0.5, 0.1, normal);
    for i in 0..200i32 {
        let d = domain_of_cell(&lab, [i, -i, i / 3]);
        assert!((d.normal - normal).length() < 1e-6);
    }
}

#[test]
fn the_structure_values_are_limited_to_their_ranges() {
    let s = BraggStructure::new(
        1,
        f32::NAN,
        (900.0, 100.0),
        5.0,
        2.0,
        1.5,
        9.0,
        Vec3::new(0.0, 3.0, 4.0),
    );
    assert!(s.cell_size > 0.0 && s.cell_size.is_finite());
    assert!(s.lambda_low_nm <= s.lambda_high_nm);
    assert_eq!(s.purity, 0.3);
    assert_eq!(s.coverage, 1.0);
    assert_eq!(s.peak_reflectance, 0.95);
    assert_eq!(s.mosaic, 0.5);
    assert!((s.normal - Vec3::new(0.0, 0.6, 0.8)).length() < 1e-6);
}

#[test]
fn only_the_structural_color_stones_have_a_structure() {
    for name in ["Precious Opal (White)", "Precious Opal (Black)"] {
        assert_eq!(structure_kind(name), Some(StructureKind::Opal));
        assert!(StructureSpec::default_for(name).is_some());
    }
    assert_eq!(
        structure_kind("Labradorite"),
        Some(StructureKind::Labradorite)
    );
    for name in ["Opal", "Moonstone", "Quartz", "Diamond"] {
        assert_eq!(structure_kind(name), None, "{name}");
        assert!(StructureSpec::default_for(name).is_none());
        assert!(
            StructureSpec {
                pattern: StructurePattern::Harlequin,
                seed: 1,
                size: None,
                color_low_nm: 450.0,
                color_high_nm: 650.0,
                purity: 0.05,
                coverage: 0.8,
            }
            .resolve(&builtin(name))
            .is_none()
        );
    }
}

#[test]
fn the_seed_is_per_design_and_changes_the_map_only() {
    let material = builtin("Precious Opal (White)");
    let mut spec = StructureSpec::default_for(&material.name).expect("opal has a default");
    assert_eq!(spec.seed, DEFAULT_SEED);
    let a = spec.resolve(&material).expect("opal resolves");
    spec.seed = 99;
    let b = spec.resolve(&material).expect("opal resolves");
    assert_ne!(a.seed, b.seed);
    assert_eq!(
        BraggStructure { seed: 0, ..a },
        BraggStructure { seed: 0, ..b },
        "the seed is the only difference"
    );
    let p = Vec3::new(0.3, 0.1, -0.2);
    assert_ne!(domain_at(&a, p).id, domain_at(&b, p).id);
}

#[test]
fn the_pattern_sets_the_cell_size_unless_the_design_overrides_it() {
    let material = builtin("Precious Opal (White)");
    let mut spec = StructureSpec::default_for(&material.name).expect("opal has a default");
    for pattern in [
        StructurePattern::Pinfire,
        StructurePattern::Harlequin,
        StructurePattern::BroadFlash,
    ] {
        spec.pattern = pattern;
        let got = spec.resolve(&material).expect("resolves");
        assert!((got.cell_size - pattern.cell_size()).abs() < 1e-6);
    }
    spec.size = Some(0.33);
    assert!((spec.resolve(&material).expect("resolves").cell_size - 0.33).abs() < 1e-6);
    assert!(StructurePattern::Pinfire.cell_size() < StructurePattern::Harlequin.cell_size());
    assert!(StructurePattern::Harlequin.cell_size() < StructurePattern::BroadFlash.cell_size());
}

/// `resolve_as` is `resolve` for a built-in of that kind, and gives a custom material (any name)
/// the structure of the kind it imitates.
#[test]
fn resolve_as_reads_a_custom_material_as_the_kind_it_names() {
    for (name, kind) in [
        ("Precious Opal (White)", StructureKind::Opal),
        ("Labradorite", StructureKind::Labradorite),
    ] {
        let material = builtin(name);
        let spec = StructureSpec::default_for(name).expect("has a default");
        assert_eq!(
            spec.resolve(&material),
            Some(spec.resolve_as(kind, &material))
        );
        let mut custom = material.clone();
        custom.name = "My Stone".into();
        assert!(spec.resolve(&custom).is_none());
        assert_eq!(
            spec.resolve_as(kind, &custom),
            spec.resolve_as(kind, &material)
        );
        let applied = custom.with_structure_spec_as(kind, &spec);
        assert!(
            applied
                .inclusions
                .is_some_and(|set| set.structure.is_some())
        );
        assert_eq!(StructureKind::from_name(kind.name()), Some(kind));
    }
    assert_eq!(StructureKind::from_name("quartz"), None);
}

/// The lamella normal is fixed in the crystal frame, so it turns with the Crystal Axis: the angle
/// to the stone's `n_gamma` axis is the same whichever way the axis points.
#[test]
fn the_labradorite_flash_follows_the_crystal_axis() {
    let spec = StructureSpec::default_for("Labradorite").expect("labradorite has a default");
    let super::CrystalDir::Tilted { tilt_deg, .. } = LABRADORITE_NORMAL else {
        panic!("the lamella normal is a tilted direction");
    };
    let mut normals = Vec::new();
    for axis in [Vec3::Y, Vec3::X, Vec3::new(1.0, 1.0, 0.3).normalize()] {
        let mut material = builtin("Labradorite");
        material.c_axis = axis;
        let structure = spec.resolve(&material).expect("labradorite resolves");
        assert!((structure.normal.length() - 1.0).abs() < 1e-5);
        let angle = structure
            .normal
            .dot(axis)
            .clamp(-1.0, 1.0)
            .acos()
            .to_degrees();
        assert!((angle - tilt_deg).abs() < 0.01, "{angle}");
        normals.push(structure.normal);
    }
    assert!(
        (normals[0] - normals[1]).length() > 0.1,
        "the flash turns with the axis"
    );
}

#[test]
fn with_structure_adds_to_the_families_and_makes_the_stone_scatter() {
    let plain = builtin("Precious Opal (White)");
    assert!(plain.inclusions.is_none() && !plain.scatters());
    let structure = opal_structure(5);
    let stone = plain.with_structure(structure);
    assert!(stone.scatters());
    assert_eq!(
        stone
            .oriented_inclusions()
            .and_then(InclusionSet::structure),
        Some(&structure)
    );

    // A moonstone keeps its platelet family when a structure is added.
    let moonstone = builtin("Moonstone")
        .with_inclusion_spec(
            &InclusionSpec {
                preset: "Adularescence".to_string(),
                density: DEFAULT_DENSITY,
                turn_deg: None,
                sheen: None,
                color: None,
            },
            None,
        )
        .with_structure(structure);
    let set = moonstone.oriented_inclusions().expect("active");
    assert_eq!(set.families().len(), 1);
    assert!(set.structure().is_some());

    // A spec for a material without a structure changes nothing.
    let spec = StructureSpec::default_for("Precious Opal (White)").expect("default");
    let quartz = builtin("Quartz");
    assert_eq!(quartz.clone().with_structure_spec(&spec), quartz);
    // ... and an empty set clears everything.
    assert!(
        stone
            .with_inclusions(InclusionSet::EMPTY)
            .inclusions
            .is_none()
    );
}

#[test]
#[expect(
    clippy::suboptimal_flops,
    reason = "test arithmetic written as the formula"
)]
fn the_new_built_ins_have_their_catalogue_and_optics() {
    let names = [
        "Precious Opal (White)",
        "Precious Opal (Black)",
        "Labradorite",
        "Moonstone",
    ];
    for name in names {
        let material = builtin(name);
        assert!(catalogue_arm(name).is_some(), "{name}");
        assert!(material.inclusions.is_none() && material.zoning.is_none());
        assert_eq!(material.scattering_sigma_s, 0.0);
        assert!(material.recommended_scattering().0 > 0.0, "{name}");
    }
    let opal = builtin("Opal");
    for name in &names[..2] {
        let precious = builtin(name);
        assert_eq!(precious.dispersion, opal.dispersion, "the Opal optics");
        assert_eq!(precious.birefringence_delta, 0.0);
    }

    let n_d = |name: &str| builtin(name).dispersion.evaluate(589.3);
    assert!((n_d("Labradorite") - 1.5625).abs() < 1e-4);
    assert!((n_d("Moonstone") - 1.523).abs() < 1e-4);
    // Labradorite: biaxial positive, n_beta nearer n_alpha; moonstone biaxial negative.
    let lab = builtin("Labradorite");
    let moon = builtin("Moonstone");
    let sign_check = |m: &GemMaterial, positive: bool| {
        let dba = m.biaxial_delta_beta_alpha.expect("biaxial");
        let gamma_minus_beta = m.birefringence_delta - dba;
        assert_eq!(dba < gamma_minus_beta, positive, "{}", m.name);
    };
    sign_check(&lab, true);
    sign_check(&moon, false);
    // The dispersion is that of a feldspar (the gemological 0.012 B-G, F-C about 0.007).
    let f_minus_c = |m: &GemMaterial| m.dispersion.evaluate(486.1) - m.dispersion.evaluate(656.3);
    assert!((f_minus_c(&lab) - 0.579 * 0.012).abs() < 2e-4);
    assert!((f_minus_c(&moon) - 0.579 * 0.012).abs() < 2e-4);

    // Black opal is darker than white opal at every wavelength. White opal's milky body keeps a
    // faint cream band at 400 nm, so it absorbs a little in the blue.
    let (white, black) = (builtin(names[0]), builtin(names[1]));
    for lambda in [450.0f32, 550.0, 650.0] {
        let alpha = |m: &GemMaterial| -> f32 {
            m.absorption.o_ray.iter().map(|b| b.evaluate(lambda)).sum()
        };
        assert!(
            alpha(&black) > 1.0 && alpha(&white) < 0.1 * alpha(&black),
            "{lambda}"
        );
    }
}

/// A stone turned by the identity keeps the structure and every lookup exactly: a point is not
/// touched by any arithmetic and the domain is the one of the structure as designed.
#[test]
fn the_identity_pose_leaves_every_lookup_unchanged() {
    use glam::Mat3;

    let s = opal_structure(21);
    assert!(!s.is_posed());
    assert_eq!(s.lattice_from_world, Mat3::IDENTITY);
    assert_eq!(s.rotated(Mat3::IDENTITY), s);
    let same = s.rotated(Mat3::IDENTITY);
    for i in 0..200i16 {
        let x = f32::from(i);
        let p = Vec3::new(
            0.037f32.mul_add(x, -3.0),
            0.011f32.mul_add(x, -1.0),
            0.029f32.mul_add(-x, 1.3),
        );
        assert_eq!(s.to_lattice(p).to_array(), p.to_array());
        assert_eq!(s.lattice_to_world(p).to_array(), p.to_array());
        assert_eq!(domain_at(&same, p), domain_at(&s, p));
    }
}

/// A point turned with the stone lands in the same domain, and that domain's normal is the
/// original one turned by the same rotation (opal: random normals per domain).
#[test]
fn an_opal_domain_map_follows_a_rotated_stone() {
    use glam::Mat3;

    let s = opal_structure(77);
    let r = Mat3::from_rotation_y(0.9) * Mat3::from_rotation_x(1.2) * Mat3::from_rotation_y(0.3);
    let posed = s.rotated(r);
    assert!(posed.is_posed());
    assert_eq!(posed.normal, Vec3::ZERO, "an opal keeps its random normals");
    for i in 0..300i32 {
        let cell = [i % 7 - 3, i % 11 - 5, i % 13 - 6];
        let p = seed_point(&s, cell);
        let before = domain_at(&s, p);
        let after = domain_at(&posed, r * p);
        assert_eq!(after.cell, cell);
        assert_eq!(after.id, before.id);
        assert_eq!(after.active, before.active);
        assert_eq!(after.lambda_b0_nm, before.lambda_b0_nm);
        assert!(
            (after.normal - r * before.normal).length() < 1e-5,
            "{:?} against {:?}",
            after.normal,
            r * before.normal
        );
    }
}

/// A labradorite's shared lamella normal turns with the stone and every domain reports it.
#[test]
fn a_labradorite_normal_turns_with_the_stone() {
    use glam::Mat3;

    let normal = Vec3::new(0.0, 0.6, 0.8);
    let lab = BraggStructure::new(9, 0.5, (470.0, 740.0), 0.06, 0.9, 0.5, 0.1, normal);
    let r = Mat3::from_rotation_x(1.1) * Mat3::from_rotation_y(2.0);
    let posed = lab.rotated(r);
    assert!((posed.normal - r * normal).length() < 1e-6);
    for i in 0..200i32 {
        let cell = [i % 5 - 2, i % 9 - 4, i % 3 - 1];
        let d = domain_at(&posed, r * seed_point(&lab, cell));
        assert_eq!(d.cell, cell);
        assert!((d.normal - r * normal).length() < 1e-6);
    }
}

/// Two turns compose: `lattice_from_world` of the second turn is the first one times `r^T`, so the
/// map follows the stone through both.
#[test]
fn successive_rotations_compose_in_the_lattice() {
    use glam::Mat3;

    let s = opal_structure(5);
    let a = Mat3::from_rotation_z(0.5);
    let b = Mat3::from_rotation_x(-0.8);
    let twice = s.rotated(a).rotated(b);
    let once = s.rotated(b * a);
    for i in 0..100i32 {
        let cell = [i % 7 - 3, i % 5 - 2, i % 11 - 5];
        let p = b * (a * seed_point(&s, cell));
        assert_eq!(domain_at(&twice, p).cell, cell);
        assert_eq!(domain_at(&once, p).cell, cell);
    }
}

/// The lattice never travels: a structure writes the text it wrote before the pose existed, and
/// a posed one reads back unposed, since the pose is applied where the stone is rendered.
#[cfg(feature = "serde")]
#[test]
fn the_lattice_is_never_serialized() {
    use glam::Mat3;

    let s = opal_structure(8);
    let text = toml::to_string(&s).expect("a structure serializes");
    assert!(!text.contains("lattice_from_world"), "{text}");
    let back: BraggStructure = toml::from_str(&text).expect("an unposed structure reads back");
    assert_eq!(back, s);

    let posed = s.rotated(Mat3::from_rotation_y(0.6));
    let text = toml::to_string(&posed).expect("a posed structure serializes");
    assert!(!text.contains("lattice_from_world"), "{text}");
    let back: BraggStructure = toml::from_str(&text).expect("a posed structure reads back");
    assert_eq!(back, s);
}
