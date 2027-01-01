//! Tests of the Bragg structure.
//!
//! They check the domain search, the structure limits, the per-design seed, the structural-color
//! built-ins and the pose. The wavelength and profile tests are in `bragg_profile_tests`.

use super::{
    InclusionSet,
    bragg::{
        BraggParams, BraggStructure, DEFAULT_SEED, LABRADORITE_NORMAL, StructureKind,
        StructurePattern, StructureSpec, structure_kind,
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

pub(super) fn opal_structure(seed: u32) -> BraggStructure {
    BraggStructure::new(BraggParams {
        seed,
        cell_size: 0.2,
        lambda_range_nm: (440.0, 680.0),
        purity: 0.05,
        coverage: 0.8,
        peak_reflectance: 0.6,
        mosaic: 0.03,
        normal: Vec3::ZERO,
    })
}

/// The structures the domain-search tests run on: an opal, a labradorite, a posed opal and two
/// more cell sizes.
fn search_structures() -> Vec<BraggStructure> {
    use glam::Mat3;

    let opal = opal_structure(4321);
    let lab = BraggStructure::new(BraggParams {
        seed: 9,
        cell_size: 0.5,
        lambda_range_nm: (470.0, 740.0),
        purity: 0.06,
        coverage: 0.9,
        peak_reflectance: 0.5,
        mosaic: 0.1,
        normal: Vec3::new(0.0, 0.6, 0.8),
    });
    let posed = opal_structure(77).rotated(Mat3::from_rotation_y(0.9) * Mat3::from_rotation_x(1.2));
    let sized = |seed: u32, cell_size: f32| {
        BraggStructure::new(BraggParams {
            seed,
            cell_size,
            lambda_range_nm: (440.0, 680.0),
            purity: 0.05,
            coverage: 0.5,
            peak_reflectance: 0.6,
            mosaic: 0.03,
            normal: Vec3::ZERO,
        })
    };
    let fine = sized(31, 0.05);
    let coarse = sized(32, 1.5);
    vec![opal, lab, posed, fine, coarse]
}

/// 20,000 points inside and around a stone-sized box: hashed coordinates, and every fourth point
/// a corner or a face of the cells (multiples of `cell_size`).
fn search_points(cell_size: f32) -> Vec<Vec3> {
    use crate::optics::raytracer::sampling::hash_u32;

    let unit = |i: u32| {
        crate::optics::raytracer::unit_from_u32(hash_u32(i.wrapping_mul(0x9E37_79B9) ^ 0x5bd1_e995))
    };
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

/// `domain_at` shares the x and y hash stages across the 27 cells, and returns the
/// very domain (cell, id, wavelength, normal, bit for bit) of the per-cell formula `seed_point`,
/// for points inside cells, on faces, edges and corners.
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
    let lab = BraggStructure::new(BraggParams {
        seed: 9,
        cell_size: 0.5,
        lambda_range_nm: (470.0, 740.0),
        purity: 0.06,
        coverage: 0.9,
        peak_reflectance: 0.5,
        mosaic: 0.1,
        normal,
    });
    for i in 0..200i32 {
        let d = domain_of_cell(&lab, [i, -i, i / 3]);
        assert!((d.normal - normal).length() < 1e-6);
    }
}

#[test]
fn the_structure_values_are_limited_to_their_ranges() {
    let s = BraggStructure::new(BraggParams {
        seed: 1,
        cell_size: f32::NAN,
        lambda_range_nm: (900.0, 100.0),
        purity: 5.0,
        coverage: 2.0,
        peak_reflectance: 1.5,
        mosaic: 9.0,
        normal: Vec3::new(0.0, 3.0, 4.0),
    });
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
    let feldspar_f_minus_c = 0.579 * 0.012;
    assert!((f_minus_c(&lab) - feldspar_f_minus_c).abs() < 2e-4);
    assert!((f_minus_c(&moon) - feldspar_f_minus_c).abs() < 2e-4);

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
    let lab = BraggStructure::new(BraggParams {
        seed: 9,
        cell_size: 0.5,
        lambda_range_nm: (470.0, 740.0),
        purity: 0.06,
        coverage: 0.9,
        peak_reflectance: 0.5,
        mosaic: 0.1,
        normal,
    });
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
