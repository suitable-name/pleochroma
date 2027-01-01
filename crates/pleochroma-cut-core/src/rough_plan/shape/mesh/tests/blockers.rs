//! Tests of the blocker rows, the clipped volumes, the pruning and the cap triangulation.

use super::*;
use crate::rough_plan::shape::mesh::{geometry::area_vector, triangulate::triangulate};

// ---- blocker rows ----

/// The rows `blocker_rows` returns for the stone box `[min, max]` (kept `inset` clear) of
/// `mesh`, with the stone centred at `centre`; the blockers are returned alongside.
fn rows_for_box(
    mesh: &RoughMesh,
    min: [f64; 3],
    max: [f64; 3],
    inset: f64,
    centre: DVec3,
) -> (Vec<u32>, Vec<(DVec3, f64)>) {
    let mut blockers = Vec::new();
    mesh.box_blockers(min, max, inset, &mut blockers);
    let half = (DVec3::from(max) - DVec3::from(min)) * 0.5;
    let rows = mesh.blocker_rows(
        &blockers,
        &[],
        |n, d| n.dot(centre) <= d - inset,
        |n, d| n.dot(centre) + n.abs().dot(half) - (d - inset),
    );
    (blockers, rows)
}

#[test]
fn blocker_rows_add_the_wall_the_centre_is_on_the_material_side_of() {
    let mesh = mesh_of(C_SHAPE_OBJ);
    // A stone reaching from the lower arm into the notch meets only the notch floor y = 5.
    let (min, max) = ([12.0, 2.0, 5.0], [18.0, 8.0, 15.0]);
    let (blockers, rows) = rows_for_box(&mesh, min, max, 0.2, DVec3::new(15.0, 3.0, 10.0));
    assert_ne!(blockers, Vec::<u32>::new());
    for &t in &blockers {
        let (n, d) = mesh.planes[t as usize];
        assert!((n - DVec3::Y).length() < 1e-12 && (d - 5.0).abs() < 1e-12);
    }
    assert_ne!(rows, Vec::<(DVec3, f64)>::new());
    for &(n, _) in &rows {
        assert!((n - DVec3::Y).length() < 1e-12, "only +y walls: {n:?}");
    }
}

#[test]
fn blocker_rows_never_add_facing_walls_for_a_centre_in_the_notch() {
    let mesh = mesh_of(C_SHAPE_OBJ);
    // A stone centred in the notch with a 3.5 mm clearance meets all three walls.
    let (min, max) = ([12.0, 8.0, 5.0], [18.0, 12.0, 15.0]);
    let centre = DVec3::new(15.0, 10.0, 10.0);
    let (blockers, rows) = rows_for_box(&mesh, min, max, 3.5, centre);
    let walls: Vec<DVec3> = blockers
        .iter()
        .map(|&t| mesh.planes[t as usize].0)
        .collect();
    for wall in [DVec3::X, DVec3::Y, -DVec3::Y] {
        assert!(
            walls.iter().any(|n| (*n - wall).length() < 1e-12),
            "{wall:?}"
        );
    }
    // The centre is in the air of the notch: none of the three notch walls is
    // centre-satisfied, so only the least-violated wall (and its own kin) is returned for
    // them. The inflated box also reaches the outer face x = 20 (to x = 21.5), which the
    // centre is on the material side of: that one is legitimately a centre-satisfied row.
    for &t in &blockers {
        let (n, d) = mesh.planes[t as usize];
        if n.dot(centre) <= d - 3.5 {
            assert!(
                (n - DVec3::X).length() < 1e-12 && (d - 20.0).abs() < 1e-12,
                "a notch wall is centre-satisfied: {n:?} {d}"
            );
        }
    }
    assert_ne!(rows, Vec::<(DVec3, f64)>::new());
    for (i, a) in rows.iter().enumerate() {
        for b in &rows[i + 1..] {
            assert!(a.0.dot(b.0) >= -0.5, "facing walls added together");
        }
    }
}

/// A round measures each blocker's violation once; the rows read the stored numbers
/// instead of measuring again, and they equal the rows of the form that measures itself.
#[test]
fn a_rounds_blocker_violations_are_measured_once_and_feed_the_rows() {
    let mesh = mesh_of(C_SHAPE_OBJ);
    let (min, max, inset) = ([12.0, 8.0, 5.0], [18.0, 12.0, 15.0], 3.5);
    let centre = DVec3::new(15.0, 10.0, 10.0);
    let half = (DVec3::from(max) - DVec3::from(min)) * 0.5;
    let mut blockers = Vec::new();
    mesh.box_blockers(min, max, inset, &mut blockers);
    let before = blockers.len();
    assert_ne!(before, 0, "the stone meets the notch walls");

    let calls = std::cell::Cell::new(0_usize);
    let plain = |n: DVec3, d: f64| n.dot(centre) + n.abs().dot(half) - (d - inset);
    let counted = |n: DVec3, d: f64| {
        calls.set(calls.get() + 1);
        plain(n, d)
    };
    let mut violations = Vec::new();
    mesh.drop_cleared_scored(&mut blockers, &mut violations, counted);
    assert_eq!(calls.get(), before, "one measurement per blocker");
    assert_eq!(
        violations.len(),
        blockers.len(),
        "one number per kept blocker"
    );

    let inside = |n: DVec3, d: f64| n.dot(centre) <= d - inset;
    let mut rows = Vec::new();
    mesh.blocker_rows_scored(&blockers, &violations, &[], inside, &mut rows);
    assert_eq!(calls.get(), before, "the rows measure nothing again");
    assert_eq!(rows, mesh.blocker_rows(&blockers, &[], inside, plain));
}

#[test]
fn blocker_rows_clear_every_corner_contact_of_a_cube_in_a_sphere() {
    let (points, tris) = icosphere(3, 10.0);
    let mesh = RoughMesh::new(&points, &tris).expect("a closed mesh");
    // A 12 mm cube pokes out of the 10 mm sphere at its eight corners.
    let (blockers, rows) = rows_for_box(&mesh, [-6.0; 3], [6.0; 3], 0.0, DVec3::ZERO);
    assert_ne!(blockers, Vec::<u32>::new());
    assert!(rows.len() >= 8 && rows.len() <= 64, "{} rows", rows.len());
    for sx in [-1.0, 1.0] {
        for sy in [-1.0, 1.0] {
            for sz in [-1.0, 1.0] {
                assert!(
                    rows.iter()
                        .any(|&(n, _)| n.x * sx > 0.0 && n.y * sy > 0.0 && n.z * sz > 0.0),
                    "no row for the octant {sx} {sy} {sz}"
                );
            }
        }
    }
}

#[test]
fn volume_within_cuts_matches_hand_value() {
    let mesh = mesh_of(C_SHAPE_OBJ);
    assert!((mesh.volume_within(&[]) - 6000.0).abs() < 1e-9);
    let plane = |n: DVec3, m: f64| (n, m);
    let close = |a: f64, b: f64| (a - b).abs() < 1e-6 * b.max(1.0);

    // x <= 5: the left slab, 5 x 20 x 20, no notch in it.
    assert!(close(mesh.volume_within(&[plane(DVec3::X, 5.0)]), 2000.0));
    // x <= 15: the full left half (10 x 20 x 20) plus the two arms' 5 mm: 2 x (5 x 5 x 20).
    let expect = 5000.0;
    assert!(close(mesh.volume_within(&[plane(DVec3::X, 15.0)]), expect));
    // A cut through the notch's floor plane y <= 5: 20 x 5 x 20.
    assert!(close(mesh.volume_within(&[plane(DVec3::Y, 5.0)]), 2000.0));
    // z <= 10: half of everything.
    assert!(close(mesh.volume_within(&[plane(DVec3::Z, 10.0)]), 3000.0));
    // Along the notch wall x <= 10 (coincident with a face), and beyond everything.
    assert!(close(mesh.volume_within(&[plane(DVec3::X, 10.0)]), 4000.0));
    assert!(close(mesh.volume_within(&[plane(DVec3::X, 25.0)]), 6000.0));
    // Two cuts: x <= 15 and y <= 10 keep the lower half's arm: x <= 10 part is
    // 10 x 10 x 20 = 2000, and x in 10..15 with y <= 5 is 5 x 5 x 20 = 500.
    let two = [plane(DVec3::X, 15.0), plane(DVec3::Y, 10.0)];
    assert!(close(mesh.volume_within(&two), 2500.0));
    // A slanted cut x + y <= 10: the triangle below it, 50 x 20 (the notch starts at
    // x > 10 so it does not interfere).
    let slant = DVec3::new(1.0, 1.0, 0.0) / 2.0_f64.sqrt();
    assert!(close(
        mesh.volume_within(&[plane(slant, 10.0 / 2.0_f64.sqrt())]),
        1000.0
    ));
    // A cut that leaves nothing.
    assert_eq!(mesh.volume_within(&[plane(DVec3::X, -1.0)]), 0.0);
}

#[test]
fn the_clipped_surface_encloses_the_same_volume() {
    let mesh = mesh_of(C_SHAPE_OBJ);
    let cuts = [
        (DVec3::X, 15.0),
        (
            DVec3::new(0.0, 1.0, 1.0) / 2.0_f64.sqrt(),
            20.0 / 2.0_f64.sqrt(),
        ),
    ];
    let surface = mesh.clipped_surface(&cuts);
    assert_eq!(surface.caps.len(), 2);
    let tetra = |tri: &[DVec3; 3]| tri[0].dot(tri[1].cross(tri[2])) / 6.0;
    let from_surface: f64 = surface
        .triangles
        .iter()
        .chain(surface.caps.iter().flat_map(|cap| &cap.triangles))
        .map(tetra)
        .sum();
    let exact = mesh.volume_within(&cuts);
    assert!(
        (from_surface - exact).abs() < 1e-6 * exact,
        "{from_surface} vs {exact}"
    );
    // With no cuts the surface is the mesh.
    let whole = mesh.clipped_surface(&[]);
    assert_eq!(whole.triangles.len(), mesh.triangles().len());
    assert_eq!(whole.caps, [] as [SurfaceCap; 0]);
}

/// `mesh` with a tree of one leaf that holds every triangle and whose box reaches past every
/// cut: nothing is pruned, so every triangle is clipped by every cut, as a full scan does.
fn unpruned(mesh: &RoughMesh) -> RoughMesh {
    let mut flat = mesh.clone();
    flat.bvh = vec![BvhNode {
        min: DVec3::splat(-1e30),
        max: DVec3::splat(1e30),
        first: 0,
        count: index_u32(mesh.tris.len()),
    }];
    flat.order = (0..index_u32(mesh.tris.len())).collect();
    flat
}

/// The library has no unpruned code path (no `prune` switch); the pruned walk gives bit
/// for bit the volume of a test-built single-leaf tree that clips every triangle by every cut.
#[test]
fn pruned_volumes_are_bit_identical_to_the_full_scan() {
    use crate::rough_plan::shape::mesh_fixture::noisy_c_shape;
    let (points, tris) = noisy_c_shape(3, 0.2);
    let mesh = RoughMesh::new(&points, &tris).expect("a closed mesh");
    let full_scan = unpruned(&mesh);
    let slant = DVec3::new(1.0, 2.0, 0.5).normalize();
    let boxed = box_planes;
    let cases = [
        boxed([0.0; 3], [20.0; 3]),
        boxed([2.0, 3.0, 1.0], [9.0, 14.0, 17.0]),
        boxed([8.0, 4.0, 0.0], [18.0, 16.0, 20.0]),
        boxed([12.0, 6.0, 1.0], [16.0, 10.0, 4.0]),
        boxed([-5.0, -5.0, -5.0], [30.0, 30.0, 30.0]),
        vec![(DVec3::X, 15.0), (slant, 14.0)],
        vec![(DVec3::X, 10.0)],
        vec![(DVec3::new(0.0, 1.0, 0.0), 5.0)],
    ];
    for cuts in &cases {
        let pruned = mesh.volume_within(cuts);
        let full = full_scan.volume_within(cuts);
        assert_eq!(
            pruned.to_bits(),
            full.to_bits(),
            "{cuts:?}: {pruned} {full}"
        );
    }
}

#[test]
fn a_large_cap_outline_is_triangulated_quickly() {
    // A 3000-pointed star: half its vertices are reflex, so a cubic ear clip would
    // never finish.
    let count = 3000;
    let ring: Vec<DVec3> = (0..count)
        .map(|i| {
            let angle = std::f64::consts::TAU * f64::from(i) / f64::from(count);
            let radius = if i % 2 == 0 { 10.0 } else { 8.0 };
            DVec3::new(radius * angle.cos(), radius * angle.sin(), 0.0)
        })
        .collect();
    let triangles = triangulate(std::slice::from_ref(&ring), DVec3::Z, 0.0);
    assert_eq!(
        triangles.len(),
        usize::try_from(count).expect("a positive vertex count") - 2
    );
    let area: f64 = triangles
        .iter()
        .map(|t| (t[1] - t[0]).cross(t[2] - t[0]).z * 0.5)
        .sum();
    let outline = DVec3::Z.dot(area_vector(&ring));
    assert!(
        (area - outline).abs() < 1e-6 * outline,
        "{area} vs {outline}"
    );
}
