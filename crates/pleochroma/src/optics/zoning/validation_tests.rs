//! Validation tests: zone count, finiteness, units, bands, softness, frames and mesh shells.

use super::{
    MAX_MESH_TRIANGLES, MAX_ZONES, MeshProblem, ZoneAbsorption, ZoneKernel, ZoneShape,
    ZonedAbsorption, ZoningError,
    test_support::{Rng, cube_parts, cube_shape, unit},
    tests::{build, depth_of, one_zone},
};
use crate::optics::{
    absorption::{AbsorptionBand, AbsorptionTensor},
    materials::AbsorptionUnit,
};
use glam::{DQuat, DVec3};

// ---------------------------------------------------------------------------------------------
// Validation
// ---------------------------------------------------------------------------------------------

fn valid_half_space() -> ZonedAbsorption {
    one_zone(ZoneShape::HalfSpace {
        normal: DVec3::Z,
        offset: 0.0,
    })
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "finite positive factor")]
fn scaling_by_zero_is_refused() {
    drop(valid_half_space().scaled(0.0));
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "finite positive factor")]
fn scaling_by_a_negative_factor_is_refused() {
    drop(valid_half_space().scaled(-1.0));
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "finite positive factor")]
fn scaling_by_nan_is_refused() {
    drop(valid_half_space().scaled(f64::NAN));
}

#[test]
fn validation_checks_zone_count_finiteness_and_unit_directions() {
    let ok = valid_half_space();
    assert_eq!(ok.validate(), Ok(()));

    // Zone count.
    let mut too_many = ok;
    let first = too_many.zones[0].clone();
    for _ in 0..MAX_ZONES {
        too_many.zones.push(first.clone());
    }
    assert_eq!(
        too_many.validate(),
        Err(ZoningError::TooManyZones {
            count: MAX_ZONES + 1
        })
    );
    // Exactly the maximum is fine.
    too_many.zones.pop();
    assert_eq!(too_many.validate(), Ok(()));

    // Non-finite parameters.
    let nan_offset = one_zone(ZoneShape::HalfSpace {
        normal: DVec3::Z,
        offset: f64::NAN,
    });
    assert!(matches!(
        nan_offset.validate(),
        Err(ZoningError::NotFinite { zone: Some(1), .. })
    ));
    let inf_radius = one_zone(ZoneShape::CoaxialCylinder {
        axis_point: DVec3::ZERO,
        axis_dir: DVec3::Z,
        r_in: 0.0,
        r_out: f64::INFINITY,
    });
    assert!(matches!(
        inf_radius.validate(),
        Err(ZoningError::NotFinite { .. })
    ));

    // Directions must be unit.
    let long_normal = one_zone(ZoneShape::HalfSpace {
        normal: DVec3::new(0.0, 0.0, 2.0),
        offset: 0.0,
    });
    assert!(matches!(
        long_normal.validate(),
        Err(ZoningError::NotUnit { zone: 1, .. })
    ));
    let zero_axis = one_zone(ZoneShape::Sector {
        axis_point: DVec3::ZERO,
        axis_dir: DVec3::ZERO,
        angle_from: 0.0,
        angle_to: 1.0,
    });
    assert!(matches!(
        zero_axis.validate(),
        Err(ZoningError::NotUnit { .. })
    ));
}

#[test]
fn validation_rejects_bad_slab_radii_side_counts_and_angles() {
    // Slab, radii, sides, angles.
    let slab = one_zone(ZoneShape::Slab {
        normal: DVec3::Z,
        offset_min: 1.0,
        offset_max: 1.0,
    });
    assert_eq!(slab.validate(), Err(ZoningError::BadSlab { zone: 1 }));
    for (r_in, r_out) in [(1.0, 1.0), (2.0, 1.0), (-0.1, 1.0)] {
        let tube = one_zone(ZoneShape::CoaxialCylinder {
            axis_point: DVec3::ZERO,
            axis_dir: DVec3::Z,
            r_in,
            r_out,
        });
        assert_eq!(
            tube.validate(),
            Err(ZoningError::BadRadii { zone: 1 }),
            "r_in {r_in}, r_out {r_out}"
        );
    }
    for n_sides in [0, 2, 13, 100] {
        let prism = one_zone(ZoneShape::CoaxialPrism {
            axis_point: DVec3::ZERO,
            axis_dir: DVec3::Z,
            n_sides,
            r_in: 0.0,
            r_out: 1.0,
            phase: 0.0,
        });
        assert_eq!(
            prism.validate(),
            Err(ZoningError::BadSideCount { zone: 1, n_sides })
        );
    }
    for n_sides in [3, 12] {
        let prism = one_zone(ZoneShape::CoaxialPrism {
            axis_point: DVec3::ZERO,
            axis_dir: DVec3::Z,
            n_sides,
            r_in: 0.0,
            r_out: 1.0,
            phase: 0.0,
        });
        assert_eq!(prism.validate(), Ok(()));
    }
    for (from, to) in [(1.0, 1.0), (2.0, 1.0), (0.0, 7.0)] {
        let sector = one_zone(ZoneShape::Sector {
            axis_point: DVec3::ZERO,
            axis_dir: DVec3::Z,
            angle_from: from,
            angle_to: to,
        });
        assert_eq!(
            sector.validate(),
            Err(ZoningError::BadAngles { zone: 1 }),
            "{from}..{to}"
        );
    }
}

/// `validate` bounds the softness (0, or `MIN_SOFTNESS_MM` to `MAX_SOFTNESS_MM`), so a
/// subnormal width (`inv_width = inf`, `0 * inf = NaN`), a NaN, and a width above 1e3 mm are
/// refused.
#[test]
fn validation_rejects_bad_units_bands_softness_and_frames() {
    let ok = valid_half_space();

    // Units.
    let mut model_unit = ok.clone();
    model_unit.zones[0].absorption.unit = AbsorptionUnit::ModelUnit;
    assert_eq!(
        model_unit.validate(),
        Err(ZoningError::NotPerMm { zone: Some(1) })
    );
    let mut base_unit = ok.clone();
    base_unit.base.unit = AbsorptionUnit::ModelUnit;
    assert_eq!(
        base_unit.validate(),
        Err(ZoningError::NotPerMm { zone: None })
    );

    // Bands.
    let mut bad_band = ok.clone();
    bad_band.base = ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(vec![AbsorptionBand::new(
        550.0, 0.0, 0.1,
    )]));
    assert_eq!(
        bad_band.validate(),
        Err(ZoningError::BadBands { zone: None })
    );

    // Softness and frame.
    for softness in [
        -0.1_f32,
        f32::NAN,
        f32::INFINITY,
        f32::MIN_POSITIVE,
        1e-7,
        2e3,
    ] {
        let mut z = ok.clone();
        z.boundary_softness_mm = softness;
        assert_eq!(z.validate(), Err(ZoningError::BadSoftness), "{softness}");
    }
    for softness in [0.0_f32, 1e-6, 0.25, 1e3] {
        let mut z = ok.clone();
        z.boundary_softness_mm = softness;
        assert_eq!(z.validate(), Ok(()), "{softness}");
    }
    let mut bad_rotation = ok.clone();
    bad_rotation.frame.rotation = DQuat::from_xyzw(0.0, 0.0, 0.0, 2.0);
    assert_eq!(bad_rotation.validate(), Err(ZoningError::BadFrame));
    let mut bad_translation = ok;
    bad_translation.frame.translation = DVec3::new(f64::NAN, 0.0, 0.0);
    assert_eq!(bad_translation.validate(), Err(ZoningError::BadFrame));
}

/// A mesh shell with an index past its vertex list (which `validate` refuses) cannot
/// panic the kernel.
#[test]
fn a_mesh_shell_with_an_index_out_of_range_does_not_panic_the_kernel() {
    let (vertices, mut triangles) = cube_parts(DVec3::ZERO, 1.0);
    triangles[0][1] = 9_999;
    let z = one_zone(ZoneShape::MeshShell {
        vertices,
        triangles,
    });
    assert!(z.validate().is_err());
    let kernel = ZoneKernel::new(&z);
    let lengths = kernel.lengths(DVec3::new(-3.0, 0.1, 0.2), DVec3::new(3.0, 0.1, 0.2));
    assert!(lengths.iter().all(|l| l.is_finite() && *l >= 0.0));
    let _ = kernel.mesh_contains(0, DVec3::ZERO);
}

#[test]
fn a_prism_depth_uses_the_side_normals_of_its_own_angles() {
    let shape = ZoneShape::CoaxialPrism {
        axis_point: DVec3::new(0.1, -0.2, 0.3),
        axis_dir: unit(0.2, 1.0, -0.4),
        n_sides: 6,
        r_in: 0.2,
        r_out: 1.1,
        phase: 0.37,
    };
    let z = build(vec![shape.clone()], 0.15);
    let kernel = ZoneKernel::new(&z);
    let mut rng = Rng(11);
    for _ in 0..50 {
        let p = rng.point(1.5);
        let want = depth_of(&shape, z.frame.inverse_point(p), false);
        assert!((kernel.depth_at(0, p) - want).abs() < 1e-12, "{p}");
    }
}

/// The bounding box early exit leaves the lengths unchanged (the mechanism itself is
/// pinned in `mesh_tests.rs`).
#[test]
fn a_line_that_misses_a_mesh_shell_has_no_length_inside_it() {
    let z = one_zone(cube_shape(DVec3::ZERO, 1.0));
    let kernel = ZoneKernel::new(&z);
    let miss = kernel.lengths(DVec3::new(-3.0, 5.0, 0.0), DVec3::new(3.0, 5.0, 0.0));
    assert_eq!(miss[1], 0.0);
    assert!((miss[0] - 6.0).abs() < 1e-12);
    let hit = kernel.lengths(DVec3::new(-3.0, 0.1, 0.2), DVec3::new(3.0, 0.1, 0.2));
    assert!((hit[1] - 2.0).abs() < 1e-12);
}

#[test]
fn validation_checks_mesh_shells() {
    let good = one_zone(cube_shape(DVec3::ZERO, 1.0));
    assert_eq!(good.validate(), Ok(()));

    let mesh_problem = |vertices: Vec<[f64; 3]>, triangles: Vec<[u32; 3]>| {
        one_zone(ZoneShape::MeshShell {
            vertices,
            triangles,
        })
        .validate()
    };
    let (vertices, triangles) = cube_parts(DVec3::ZERO, 1.0);
    let problem = |p: MeshProblem| -> Result<(), ZoningError> {
        Err(ZoningError::BadMesh {
            zone: 1,
            problem: p,
        })
    };

    // A hole.
    let mut open = triangles.clone();
    open.pop();
    assert_eq!(
        mesh_problem(vertices.clone(), open),
        problem(MeshProblem::NotClosed)
    );
    // One flipped triangle.
    let mut flipped = triangles.clone();
    let t = flipped[3];
    flipped[3] = [t[0], t[2], t[1]];
    assert_eq!(
        mesh_problem(vertices.clone(), flipped),
        problem(MeshProblem::InconsistentWinding)
    );
    // An index past the end.
    let mut bad_index = triangles.clone();
    bad_index[0] = [0, 1, 99];
    assert_eq!(
        mesh_problem(vertices.clone(), bad_index),
        problem(MeshProblem::IndexOutOfRange)
    );
    // A repeated vertex.
    let mut repeated = triangles.clone();
    repeated[0] = [0, 0, 1];
    assert_eq!(
        mesh_problem(vertices.clone(), repeated),
        problem(MeshProblem::DegenerateTriangle)
    );
    // Too few and too many triangles.
    assert_eq!(
        mesh_problem(vertices.clone(), triangles[..3].to_vec()),
        problem(MeshProblem::TooFewTriangles)
    );
    let many: Vec<[u32; 3]> = (0..=MAX_MESH_TRIANGLES).map(|_| triangles[0]).collect();
    assert_eq!(
        mesh_problem(vertices.clone(), many),
        problem(MeshProblem::TooManyTriangles)
    );
    // A non-finite vertex.
    let mut nan_vertices = vertices;
    nan_vertices[2][1] = f64::NAN;
    assert_eq!(
        mesh_problem(nan_vertices, triangles),
        problem(MeshProblem::NotFinite)
    );

    // Softness and a mesh do not mix.
    let mut soft = good;
    soft.boundary_softness_mm = 0.1;
    assert_eq!(soft.validate(), Err(ZoningError::SoftMeshShell));
}

#[test]
fn errors_display_something_useful() {
    let text = ZoningError::TooManyZones { count: 5 }.to_string();
    assert!(text.contains('5') && text.contains(&MAX_ZONES.to_string()));
    assert!(
        ZoningError::NotPerMm { zone: None }
            .to_string()
            .contains("base zone")
    );
}
