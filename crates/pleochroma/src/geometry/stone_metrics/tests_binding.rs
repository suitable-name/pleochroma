use std::{collections::BTreeMap, f64::consts::PI};

use glam::{DVec3, Vec3};

use super::*;
use crate::geometry::tool::{ToolPrimitive, ToolSweep, piece_builds};

fn slab(x: f64, y: f64, z: f64) -> Vec<(DVec3, f64)> {
    vec![
        (DVec3::X, x),
        (DVec3::NEG_X, x),
        (DVec3::Y, y),
        (DVec3::NEG_Y, y),
        (DVec3::Z, z),
        (DVec3::NEG_Z, z),
    ]
}

fn closed(status: SolidStatus) -> SolidMesh {
    let SolidStatus::Closed(mesh) = status else {
        panic!("expected closed: {status:?}");
    };
    mesh
}

/// Uses independently oriented tetrahedra on emitted triangles, accumulating
/// enough precision for the small analytic fixtures here.
fn tetrahedral_volume(mesh: &SolidMesh) -> f64 {
    mesh.indices
        .as_chunks::<3>()
        .0
        .iter()
        .map(|&[a, b, c]| {
            let [a, b, c] = [a, b, c].map(|i| mesh.positions[i as usize]);
            let cross_x = a.y.mul_add(b.z, -(a.z * b.y));
            let cross_y = a.z.mul_add(b.x, -(a.x * b.z));
            let cross_z = a.x.mul_add(b.y, -(a.y * b.x));
            cross_x.mul_add(c.x, cross_y.mul_add(c.y, cross_z * c.z)) / 6.0
        })
        .sum()
}

fn area(mesh: &SolidMesh) -> f64 {
    mesh.indices
        .as_chunks::<3>()
        .0
        .iter()
        .map(|&[a, b, c]| {
            let [a, b, c] = [a, b, c].map(|i| mesh.positions[i as usize]);
            (b - a).cross(c - a).length() * 0.5
        })
        .sum()
}

fn assert_opposite_edges(mesh: &SolidMesh) {
    let key = |p: DVec3| p.to_array().map(|x| if x == 0.0 { 0 } else { x.to_bits() });
    let mut edges = BTreeMap::<_, (usize, i32)>::new();
    for (_, ring) in &mesh.rings {
        for (&a, &b) in ring.iter().zip(ring.iter().cycle().skip(1)) {
            let (a, b) = (key(a), key(b));
            assert_ne!(a, b);
            let edge = edges.entry((a.min(b), a.max(b))).or_default();
            edge.0 += 1;
            edge.1 += if a < b { 1 } else { -1 };
        }
    }
    assert!(
        edges
            .values()
            .all(|&(degree, direction)| degree == 2 && direction == 0)
    );
}

#[test]
fn thin_box_excludes_nearby_nonbinding_planes_and_keeps_real_facets() {
    let h = 0.003;
    let unit_x = (1.0_f64 - 1e-6).sqrt();
    let tilted = DVec3::new(unit_x, 0.0, 0.001);
    let mut planes = slab(1.0, 1.0, h);
    let base = closed(build_solid_mesh(&planes));
    planes.extend([
        (tilted, 1.000_015),
        (DVec3::X, 1.0),
        (DVec3::X, 1.0_f64.next_up()),
    ]);
    let untouched = closed(build_solid_mesh(&planes));
    let measured = measure_solid(&planes).expect("thin box measure");
    assert_eq!(
        untouched
            .rings
            .iter()
            .map(|(id, _)| *id)
            .collect::<Vec<_>>(),
        [0, 1, 2, 3, 4, 5]
    );
    assert!((measured.volume - 0.024).abs() < 1e-16);
    assert!(2.65_f64.mul_add(measured.volume, -(2.65 * 0.024)).abs() < 1e-15);
    assert_eq!(area(&untouched), area(&base));
    assert!((tetrahedral_volume(&untouched) - measured.volume).abs() < 1e-16);
    assert_opposite_edges(&untouched);
    let owned = closed(build_solid_mesh_owned(&planes, 6));
    assert!(
        owned.rings.iter().any(|(id, _)| *id == 7),
        "exact repeat owns the wall"
    );
    assert!(!owned.rings.iter().any(|(id, _)| *id == 8));
    let mut loose = slab(1.0, 1.0, h);
    loose.push((DVec3::X, 1.000_000_1));
    let loose = closed(build_solid_mesh_owned(&loose, 6));
    assert!(
        loose.rings.iter().any(|(id, _)| *id == 0),
        "unrelated loose cut owns no wall"
    );

    let cutting_offset = 0.999_99;
    planes[6].1 = cutting_offset;
    let cut = closed(build_solid_mesh(&planes));
    let expected = 4.0 * h * (1.0 + cutting_offset / unit_x);
    assert!(cut.rings.iter().any(|(id, _)| *id == 6));
    assert!(!cut.rings.iter().any(|(id, _)| *id == 0));
    assert!((tetrahedral_volume(&cut) - expected).abs() < 1e-16);
    assert_opposite_edges(&cut);
    for (n, m) in &mut planes {
        *n *= 8.0;
        *m *= 8.0;
    }
    planes.reverse();
    let reordered = closed(build_solid_mesh(&planes));
    assert!((measure_solid(&planes).unwrap().volume - expected).abs() < 1e-16);
    assert!((tetrahedral_volume(&reordered) - expected).abs() < 1e-16);
    assert_opposite_edges(&reordered);
}

#[test]
fn one_tiny_binding_facet_survives_without_promoting_its_nonbinding_neighbor() {
    let mut planes = slab(1.0, 1.0, 1.0);
    let tilted = 2.0_f64.powi(-35);
    planes.extend([
        (DVec3::ONE, 3.0 - 1e-10),
        (DVec3::ONE, 3.0_f64.next_up()),
        (
            DVec3::new(1.0, 1.0 + tilted, 1.0),
            3.0 + tilted + 2.0_f64.powi(-44),
        ),
    ]);
    let mesh = closed(build_solid_mesh(&planes));
    let ring = &mesh
        .rings
        .iter()
        .find(|(id, _)| *id == 6)
        .expect("tiny face")
        .1;
    assert_eq!(ring.len(), 3);
    assert!((ring[1] - ring[0]).cross(ring[2] - ring[0]).length() > 0.0);
    assert!(!mesh.rings.iter().any(|(id, _)| *id >= 7));
    assert!((tetrahedral_volume(&mesh) - 8.0).abs() < 1e-14);
    assert_opposite_edges(&mesh);
}

fn octahedron() -> Vec<(DVec3, f64)> {
    [-1.0, 1.0]
        .into_iter()
        .flat_map(|x| {
            [-1.0, 1.0].into_iter().flat_map(move |y| {
                [-1.0, 1.0]
                    .into_iter()
                    .map(move |z| (DVec3::new(x, y, z), 1.0))
            })
        })
        .collect()
}

#[test]
fn girdle_measurement_requires_a_positive_area_face() {
    let mut octa = octahedron();
    octa.push((DVec3::X, 1.0));
    octa.push((DVec3::new(1.0, 0.0, 1.0), 1.0));
    let reexpress = |input: &[(DVec3, f64)]| {
        input
            .iter()
            .rev()
            .map(|&(n, m)| (n * 8.0, m * 8.0))
            .collect::<Vec<_>>()
    };
    for planes in [octa.clone(), reexpress(&octa)] {
        let contact = measure_solid(&planes).expect("octahedron");
        assert_eq!(
            (
                contact.crown_height,
                contact.pavilion_depth,
                contact.girdle_thickness
            ),
            (None, None, None)
        );
    }
    octa[9].1 = 0.75;
    let face = measure_solid(&octa).expect("cut octahedron");
    assert_eq!(face.girdle_thickness, Some(0.5));
    assert_eq!(face.crown_height, Some(0.75));
    assert_eq!(face.pavilion_depth, Some(0.75));
    for height in [0.125, 1e-9] {
        let mut prism = slab(1.0, height, 0.5);
        prism.push((DVec3::new(1.0, 0.0, 1.0), 1.5));
        for planes in [prism.clone(), reexpress(&prism)] {
            assert_eq!(
                measure_solid(&planes).unwrap().girdle_thickness,
                Some(2.0 * height)
            );
        }
    }
}

#[test]
fn measurement_copies_vertices_only_on_request_and_propagates_resource_refusal() {
    let planes = slab(1.0, 1.0, 1.0);
    let start = measure::SCALED_VERTEX_COPIES.with(std::cell::Cell::get);
    for _ in 0..4 {
        assert!((measure_solid(&planes).unwrap().volume - 8.0).abs() < 1e-14);
        let (status, metrics) = build_solid_mesh_and_measure(&planes);
        assert!(matches!(status, SolidStatus::Closed(_)));
        assert!((metrics.unwrap().volume - 8.0).abs() < 1e-14);
    }
    assert_eq!(
        measure::SCALED_VERTEX_COPIES.with(std::cell::Cell::get),
        start
    );
    let (_, vertices) = measure_solid_with_vertices(&planes).unwrap();
    assert_eq!(vertices.len(), 8);
    assert_eq!(
        measure::SCALED_VERTEX_COPIES.with(std::cell::Cell::get),
        start + 8
    );

    let oversized = vec![(DVec3::X, 1.0); super::super::brep::MAX_PLANES + 1];
    let (status, metrics) = build_solid_mesh_and_measure_with_vertices(&oversized);
    assert!(metrics.is_none());
    assert!(matches!(
        status,
        SolidStatus::Incomplete {
            reason: SolidIncompleteReason::ResourceLimit
        }
    ));
    assert!(matches!(
        measure_solid_checked(&oversized),
        Err(SolidIncompleteReason::ResourceLimit),
    ));
    assert!(matches!(
        measure_solid_with_vertices_checked(&oversized),
        Err(SolidIncompleteReason::ResourceLimit),
    ));
    assert_eq!(
        measure::SCALED_VERTEX_COPIES.with(std::cell::Cell::get),
        start + 8
    );
}

#[test]
fn carved_queries_decompose_once_per_tool_and_match_independent_volume() {
    let planes = slab(1.0, 1.0, 1.0);
    let radius = f64::from(0.3_f32);
    let sphere = 4.0 * PI * radius.powi(3) / 3.0;
    let single = ToolPrimitive::ball(Vec3::new(0.1, -0.05, 0.05), 0.3);
    let swept = single.with_sweep(ToolSweep::AcrossAxis, 0.2, Vec3::X);
    let pair = [
        ToolPrimitive::ball(Vec3::new(-0.15, 0.0, 0.0), 0.3),
        ToolPrimitive::ball(Vec3::new(0.15, 0.0, 0.0), 0.3),
    ];
    let separation = 2.0 * f64::from(0.15_f32);
    let overlap =
        PI * 4.0_f64.mul_add(radius, separation) * 2.0_f64.mul_add(radius, -separation).powi(2)
            / 12.0;
    for (tools, analytic, tolerance) in [
        (&[single][..], sphere, 1e-8),
        (
            &[swept][..],
            (0.4 * PI).mul_add(radius.powi(2), sphere),
            0.015,
        ),
        (&pair[..], 2.0_f64.mul_add(sphere, -overlap), 0.015),
    ] {
        for _ in 0..2 {
            let before = piece_builds();
            let mesh = closed(build_solid_mesh_geom(&planes, tools));
            assert_eq!(piece_builds() - before, tools.len());
            let volume = mesh_volume(&mesh);
            assert!((volume - tetrahedral_volume(&mesh)).abs() < 1e-9);
            assert!((8.0 - volume - analytic).abs() < tolerance);
        }
    }
}
