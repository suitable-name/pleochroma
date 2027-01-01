use super::{
    build::{weld, weld_cell},
    geometry::index_u32,
    repair, *,
};
use crate::rough_plan::shape::mesh_fixture::{C_SHAPE_OBJ, CUBE_OBJ, icosphere, parse_obj};

pub(super) fn mesh_of(text: &str) -> RoughMesh {
    let (points, tris) = parse_obj(text);
    RoughMesh::new(&points, &tris).expect("a closed mesh")
}

/// Whether `p` is in the C-shaped fixture: the 20 mm cube minus the notch
/// `x > 10, 5 < y < 15`.
fn in_c_shape(p: DVec3) -> bool {
    (0.0..=20.0).contains(&p.x)
        && (0.0..=20.0).contains(&p.y)
        && (0.0..=20.0).contains(&p.z)
        && !(p.x > 10.0 && p.y > 5.0 && p.y < 15.0)
}

/// The points and triangles of the cube `[lo, hi]` on every axis, wound outward, or inward
/// when `inward`.
pub(super) fn cube_shell(lo: f64, hi: f64, inward: bool) -> (Vec<DVec3>, Vec<[u32; 3]>) {
    let (mut points, mut tris) = parse_obj(CUBE_OBJ);
    for p in &mut points {
        *p = *p * ((hi - lo) / 20.0) + DVec3::splat(lo);
    }
    if inward {
        for tri in &mut tris {
            tri.swap(1, 2);
        }
    }
    (points, tris)
}

/// One mesh of several cube shells, each `(lo, hi, wound inward)`, in the order given.
pub(super) fn shells(parts: &[(f64, f64, bool)]) -> (Vec<DVec3>, Vec<[u32; 3]>) {
    let (mut points, mut tris) = (Vec::new(), Vec::new());
    for &(lo, hi, inward) in parts {
        let (shell_points, shell_tris) = cube_shell(lo, hi, inward);
        let base = index_u32(points.len());
        points.extend(shell_points);
        tris.extend(shell_tris.into_iter().map(|tri| tri.map(|v| v + base)));
    }
    (points, tris)
}

/// The six planes `n . p <= d` of the box `[lo, hi]`, a pair per axis (`+n`, then `-n`).
fn box_planes(lo: [f64; 3], hi: [f64; 3]) -> Vec<(DVec3, f64)> {
    let mut planes = Vec::new();
    for axis in 0..3 {
        let mut n = DVec3::ZERO;
        n[axis] = 1.0;
        planes.push((n, hi[axis]));
        planes.push((-n, -lo[axis]));
    }
    planes
}

#[test]
fn the_fixtures_have_their_hand_volumes() {
    // 20 x 20 x 20 minus the 10 x 10 x 20 notch.
    assert!((mesh_of(C_SHAPE_OBJ).volume() - 6000.0).abs() < 1e-9);
    assert!((mesh_of(CUBE_OBJ).volume() - 8000.0).abs() < 1e-9);
}

#[test]
fn a_flipped_mesh_is_turned_outward() {
    let (points, mut tris) = parse_obj(C_SHAPE_OBJ);
    for tri in &mut tris {
        tri.swap(1, 2);
    }
    let mesh = RoughMesh::new(&points, &tris).expect("flipped meshes are accepted");
    assert!((mesh.volume() - 6000.0).abs() < 1e-9);
    assert!(mesh.contains_point(DVec3::new(2.0, 2.0, 2.0)));
}

#[test]
fn an_open_mesh_is_rejected() {
    // A hole as big as a face of the cube is far over the fill limit.
    let (points, mut tris) = parse_obj(C_SHAPE_OBJ);
    tris.pop();
    assert_eq!(RoughMesh::new(&points, &tris), Err(MeshError::Open));
}

#[test]
fn a_non_orientable_surface_stays_inconsistent() {
    // A Moebius band: four quads round a ring, bottom 0..4 and top 4..8, the last one
    // joining bottom 3 to top 0 and top 3 to bottom 0.
    let mut tris: Vec<[u32; 3]> = vec![
        [0, 1, 5],
        [0, 5, 4],
        [1, 2, 6],
        [1, 6, 5],
        [2, 3, 7],
        [2, 7, 6],
        [3, 4, 0],
        [3, 0, 7],
    ];
    assert_eq!(repair::wind_consistently(&mut tris), None);
}

#[test]
fn an_edge_of_three_faces_is_rejected() {
    let (points, mut tris) = parse_obj(CUBE_OBJ);
    // A fin on the edge of vertices 0 and 1.
    let mut points = points;
    points.push(DVec3::new(-5.0, -5.0, -5.0));
    tris.push([0, 1, index_u32(points.len() - 1)]);
    assert_eq!(RoughMesh::new(&points, &tris), Err(MeshError::NonManifold));
}

#[test]
fn bad_input_is_named() {
    let (points, tris) = parse_obj(CUBE_OBJ);
    assert_eq!(RoughMesh::new(&points, &[]), Err(MeshError::NoFaces));
    let mut bad = tris;
    bad[2][1] = 99;
    assert_eq!(RoughMesh::new(&points, &bad), Err(MeshError::BadFace(2)));
    let flat = [points[0], points[1], points[2]];
    assert_eq!(RoughMesh::new(&flat, &[[0, 1, 2]]), Err(MeshError::Open));
    let line = [DVec3::ZERO, DVec3::X, DVec3::X * 2.0];
    assert_eq!(
        RoughMesh::new(&line, &[[0, 1, 2]]),
        Err(MeshError::Degenerate)
    );
    let many = vec![[0, 1, 2]; MAX_MESH_TRIANGLES + 1];
    assert_eq!(
        RoughMesh::new(&points, &many),
        Err(MeshError::TooManyTriangles(MAX_MESH_TRIANGLES + 1))
    );
}

#[test]
fn duplicate_vertices_are_welded() {
    // Every triangle with its own copies of its corners.
    let (points, tris) = parse_obj(C_SHAPE_OBJ);
    let split: Vec<DVec3> = tris
        .iter()
        .flat_map(|tri| tri.map(|v| points[v as usize]))
        .collect();
    let split_tris: Vec<[u32; 3]> = (0..index_u32(tris.len()))
        .map(|i| [3 * i, 3 * i + 1, 3 * i + 2])
        .collect();
    let mesh = RoughMesh::new(&split, &split_tris).expect("welds shut");
    assert_eq!(mesh.vertices().len(), 16);
    assert!((mesh.volume() - 6000.0).abs() < 1e-9);
}

/// The cells count from the mesh's lowest corner, so the test puts its anchor at
/// -5 quanta and asserts that the two copies really fall into different cells (5 and 6) with the
/// weld's own cell function: it straddles a boundary, and the weld must still join them.
#[test]
fn copies_of_a_vertex_on_both_sides_of_a_weld_cell_boundary_still_weld() {
    // The cells are counted from the lowest point, here the anchor at x = -5 quanta, so a cell
    // boundary lies at every whole quantum: x = 1 quantum. The two copies lie 0.2 quantum either
    // side of it (cells 5 and 6 from the anchor) and 0.4 quantum apart: one vertex.
    let scale = 20.0;
    let quantum = WELD_FRACTION * scale;
    let points = [
        DVec3::new(-5.0 * quantum, 0.0, 0.0),
        DVec3::new(0.8 * quantum, 0.0, 0.0),
        DVec3::new(1.2 * quantum, 0.0, 0.0),
    ];
    let cells = points.map(|p| weld_cell(p, points[0], quantum));
    assert_eq!(cells[1], [5, 0, 0]);
    assert_eq!(cells[2], [6, 0, 0], "the copies lie in two cells");
    assert_ne!(cells[1], cells[2]);
    let (verts, welded) = weld(&points, &[[0, 1, 2]], scale);
    assert_eq!(verts, [points[0], points[1]]);
    assert_eq!(welded, [[0, 1, 1]]);
}

#[test]
fn slightly_offset_copies_of_every_corner_of_a_cube_weld_to_eight_vertices() {
    // The 20 mm cube welds within 2e-6 mm. Every triangle gets its own copies of its
    // corners, and the copies of the even and the odd triangles differ by 2e-9 mm in x.
    let (points, tris) = parse_obj(CUBE_OBJ);
    let quantum = WELD_FRACTION * 20.0;
    for offset in [0.0, 0.25 * quantum, 0.5 * quantum] {
        let mut split = Vec::new();
        for (i, tri) in tris.iter().enumerate() {
            let dx = if i % 2 == 0 { -1e-9 } else { 1e-9 };
            for &v in tri {
                let p = points[v as usize];
                split.push(DVec3::new(p.x + offset + dx, p.y, p.z));
            }
        }
        let split_tris: Vec<[u32; 3]> = (0..index_u32(tris.len()))
            .map(|i| [3 * i, 3 * i + 1, 3 * i + 2])
            .collect();
        let mesh = RoughMesh::new(&split, &split_tris)
            .unwrap_or_else(|err| panic!("offset {offset}: {err}"));
        assert_eq!(mesh.vertices().len(), 8, "offset {offset}");
        assert!((mesh.volume() - 8000.0).abs() < 1e-2, "{}", mesh.volume());
    }
}

#[test]
fn welding_joins_what_is_close_and_keeps_what_is_not() {
    let scale = 20.0;
    let quantum = WELD_FRACTION * scale;
    let points = [
        DVec3::ZERO,
        // Close to the first on x, across a cell boundary, and on y below zero.
        DVec3::new(0.4 * quantum, 0.0, 0.0),
        DVec3::new(10.0 * quantum, 0.0, 0.0),
        DVec3::new(0.0, -0.4 * quantum, 0.0),
    ];
    let (verts, welded) = weld(&points, &[[0, 1, 2], [3, 2, 1]], scale);
    assert_eq!(verts, [DVec3::ZERO, points[2]]);
    assert_eq!(welded, [[0, 0, 1], [0, 1, 0]]);
}

#[test]
fn a_cube_with_a_cubic_cavity_has_one_volume_whichever_way_the_cavity_is_wound() {
    let centre = DVec3::splat(10.0);
    for inward in [true, false] {
        let (points, tris) = shells(&[(0.0, 20.0, false), (5.0, 15.0, inward)]);
        let mesh = RoughMesh::new(&points, &tris).expect("two closed shells");
        assert!(
            (mesh.volume() - 7000.0).abs() < 1e-9,
            "cavity wound inward {inward}: {}",
            mesh.volume()
        );
        assert!(mesh.contains_point(DVec3::splat(2.0)));
        assert!(!mesh.contains_point(centre), "the cavity is air");
        // The planes keep the material on the inner side: the outer faces point out of the
        // cube, the cavity faces point into the void.
        for (t, tri) in mesh.triangles().iter().enumerate() {
            let in_cavity = tri.iter().all(|&v| {
                let p = mesh.vertices()[v as usize];
                p.min_element() >= 5.0 - 1e-9 && p.max_element() <= 15.0 + 1e-9
            });
            let (n, d) = mesh.triangle_plane(index_u32(t));
            assert_eq!(n.dot(centre) > d, in_cavity, "triangle {t}");
        }
        // A cut through the cavity takes the half of both: 10 x 20 x 20 less 5 x 10 x 10.
        assert!((mesh.volume_within(&[(DVec3::X, 10.0)]) - 3500.0).abs() < 1e-6);
    }
}

#[test]
fn a_single_shell_is_turned_outward_as_before() {
    // A lone closed shell keeps its winding when it is outward, and is turned when not.
    for inward in [false, true] {
        let (points, tris) = shells(&[(0.0, 20.0, inward)]);
        let mesh = RoughMesh::new(&points, &tris).expect("closed");
        assert!((mesh.volume() - 8000.0).abs() < 1e-9, "inward {inward}");
        for t in 0..index_u32(mesh.triangles().len()) {
            let (n, d) = mesh.triangle_plane(t);
            assert!(
                n.dot(DVec3::splat(10.0)) < d,
                "inward {inward}, triangle {t}"
            );
        }
    }
}

#[test]
fn nested_shells_are_turned_by_their_depth_whatever_the_file_says() {
    // A 20 mm body, a 12 mm cavity in it and a 4 mm island in the cavity: the bodies less
    // the cavity, 8000 - 1728 + 64 mm^3 (the island is 12 - 8 = 4 mm across, not 8).
    let nest = [(0.0, 20.0), (4.0, 16.0), (8.0, 12.0)];
    let cube = |(lo, hi): (f64, f64)| (hi - lo).powi(3);
    let expected = cube(nest[0]) - cube(nest[1]) + cube(nest[2]);
    assert!((expected - 6336.0).abs() < 1e-9, "{expected}");
    for winding in 0..8_u32 {
        for reversed in [false, true] {
            let mut parts: Vec<(f64, f64, bool)> = nest
                .iter()
                .enumerate()
                .map(|(i, &(lo, hi))| (lo, hi, (winding & (1 << i)) != 0))
                .collect();
            if reversed {
                parts.reverse();
            }
            let (points, tris) = shells(&parts);
            let mesh = RoughMesh::new(&points, &tris).expect("closed shells");
            let what = format!("winding {winding:03b}, reversed {reversed}");
            assert!(
                (mesh.volume() - expected).abs() < 1e-9,
                "{what}: volume {} against {expected}",
                mesh.volume()
            );
            assert!(mesh.contains_point(DVec3::splat(2.0)), "{what}");
            assert!(!mesh.contains_point(DVec3::splat(6.0)), "{what}: cavity");
            assert!(mesh.contains_point(DVec3::splat(10.0)), "{what}: island");
        }
    }
}

#[test]
fn two_separate_bodies_add_whichever_way_each_is_wound() {
    let mut parts = [(0.0, 10.0, false), (20.0, 30.0, false)];
    for first in [false, true] {
        for second in [false, true] {
            parts[0].2 = first;
            parts[1].2 = second;
            let (points, tris) = shells(&parts);
            let mesh = RoughMesh::new(&points, &tris).expect("closed shells");
            assert!((mesh.volume() - 2000.0).abs() < 1e-9, "{first} {second}");
        }
    }
}

#[test]
fn two_bodies_that_touch_corner_to_corner_still_add() {
    // The cubes share the welded vertex (10, 10, 10), which is the second cube's first
    // vertex, and no edge, so they are two shells.
    for first in [false, true] {
        for second in [false, true] {
            let (points, tris) = shells(&[(0.0, 10.0, first), (10.0, 20.0, second)]);
            let mesh = RoughMesh::new(&points, &tris).expect("two closed shells");
            assert_eq!(mesh.vertices().len(), 15, "the corner is welded");
            assert!((mesh.volume() - 2000.0).abs() < 1e-9, "{first} {second}");
        }
    }
}

/// The points and triangles of an octahedron of radius `r` about `centre`, wound outward
/// (inward when `inward`), whose first vertex is its top apex.
fn octahedron(centre: DVec3, r: f64, inward: bool) -> (Vec<DVec3>, Vec<[u32; 3]>) {
    let points = [
        DVec3::new(0.0, 0.0, r),
        DVec3::new(r, 0.0, 0.0),
        DVec3::new(0.0, r, 0.0),
        DVec3::new(-r, 0.0, 0.0),
        DVec3::new(0.0, -r, 0.0),
        DVec3::new(0.0, 0.0, -r),
    ]
    .map(|p| p + centre);
    let mut tris = [
        [0, 1, 2],
        [0, 2, 3],
        [0, 3, 4],
        [0, 4, 1],
        [5, 2, 1],
        [5, 3, 2],
        [5, 4, 3],
        [5, 1, 4],
    ];
    if inward {
        for tri in &mut tris {
            tri.swap(1, 2);
        }
    }
    (points.to_vec(), tris.to_vec())
}

#[test]
fn a_body_whose_apex_rests_on_another_shell_is_still_a_body() {
    // A 20 mm cube and, under it, an octahedron (a body of 288 mm^3) whose top apex rests
    // on the cube's bottom face, off its diagonal. The apex is the octahedron's first vertex
    // and every fixed ray runs up from it into the cube, so a probe at that vertex reads the
    // octahedron as lying inside the cube: a cavity, whose volume would be subtracted. The
    // probe is a point inside a face of the shell instead, and the octahedron stays a body
    // whichever way the file winds it and whichever shell comes first.
    let centre = DVec3::new(12.0, 6.0, -6.0);
    for inward in [false, true] {
        for cube_first in [true, false] {
            let parts = [
                cube_shell(0.0, 20.0, false),
                octahedron(centre, 6.0, inward),
            ];
            let order = if cube_first { [0, 1] } else { [1, 0] };
            let mut points: Vec<DVec3> = Vec::new();
            let mut tris: Vec<[u32; 3]> = Vec::new();
            for part in order {
                let (shell_points, shell_tris) = &parts[part];
                let base = index_u32(points.len());
                points.extend(shell_points);
                tris.extend(shell_tris.iter().map(|tri| tri.map(|v| v + base)));
            }
            let mesh = RoughMesh::new(&points, &tris).expect("two closed shells");
            let what = format!("octahedron wound inward {inward}, cube first {cube_first}");
            assert!(
                (mesh.volume() - 8288.0).abs() < 1e-9,
                "{what}: volume {}",
                mesh.volume()
            );
            assert!(mesh.contains_point(DVec3::splat(2.0)), "{what}: cube");
            assert!(mesh.contains_point(centre), "{what}: octahedron");
            assert!(!mesh.contains_point(DVec3::new(18.0, 18.0, -6.0)), "{what}");
            // Every plane faces out of the body it belongs to.
            for (t, tri) in mesh.triangles().iter().enumerate() {
                let in_octahedron = tri.iter().any(|&v| mesh.vertices()[v as usize].z < -1.0);
                let inside = if in_octahedron {
                    centre
                } else {
                    DVec3::splat(10.0)
                };
                let (n, d) = mesh.triangle_plane(index_u32(t));
                assert!(n.dot(inside) < d, "{what}: triangle {t}");
            }
        }
    }
}

#[test]
fn points_inside_and_outside_are_told_apart_even_on_a_lattice_of_edges() {
    // Coordinates on the planes of the notch walls and the faces, so axis-aligned
    // rays would run along edges and through vertices; the fixed irrational rays
    // must not care.
    let mesh = mesh_of(C_SHAPE_OBJ);
    // Tenths of a millimetre, so the wall test is an integer comparison; `n / 10` of these
    // values is exactly the literal (2.5, 5.0, ...).
    let at = [25_i32, 50, 75, 100, 125, 150, 175];
    let tenths = |n: i32| f64::from(n) / 10.0;
    let mut checked = 0;
    for &x in &at {
        for &y in &at {
            for &z in &at {
                let p = DVec3::new(tenths(x), tenths(y), tenths(z));
                // Points on a wall may go either way.
                let on_wall = x == 100 || y == 50 || y == 150;
                if on_wall {
                    continue;
                }
                assert_eq!(mesh.contains_point(p), in_c_shape(p), "{p}");
                checked += 1;
            }
        }
    }
    assert!(checked > 100);
    assert!(!mesh.contains_point(DVec3::new(-1.0, 10.0, 10.0)));
    assert!(!mesh.contains_point(DVec3::new(15.0, 10.0, 25.0)));
}

#[test]
fn box_states_follow_the_surface() {
    let mesh = mesh_of(C_SHAPE_OBJ);
    let state = |min: [f64; 3], max: [f64; 3], inset: f64| mesh.box_state(min, max, inset);
    // Well inside the left arm, the lower arm and the back.
    assert_eq!(state([1.0; 3], [4.0; 3], 0.0), BoxState::Clear);
    assert_eq!(
        state([12.0, 0.5, 1.0], [18.0, 4.0, 19.0], 0.0),
        BoxState::Clear
    );
    // Wholly in the notch.
    assert_eq!(
        state([12.0, 7.0, 1.0], [18.0, 13.0, 19.0], 0.0),
        BoxState::Air
    );
    // Straddling the notch wall at x = 10.
    assert_eq!(
        state([8.0, 6.0, 1.0], [12.0, 9.0, 4.0], 0.0),
        BoxState::Crossing
    );
    // Resting on a wall is clear without a clearance and crossing with one.
    assert_eq!(
        state([2.0, 2.0, 2.0], [10.0, 5.0, 8.0], 0.0),
        BoxState::Clear
    );
    assert_eq!(
        state([2.0, 2.0, 2.0], [10.0, 5.0, 8.0], 0.1),
        BoxState::Crossing
    );
    // A box that flush to the outer face with no clearance is clear.
    assert_eq!(state([0.0; 3], [4.0; 3], 0.0), BoxState::Clear);
}

#[test]
fn polytope_in_the_notch_is_blocked_and_a_stone_in_the_arm_is_not() {
    let mesh = mesh_of(C_SHAPE_OBJ);
    // The cube 12..18 x 7..13 x 1..19 as planes: in the notch.
    let cube = box_planes;
    let mut blockers = Vec::new();
    // Entirely in air: nothing of the surface is inside it, the centre is outside.
    mesh.polytope_blockers(
        &cube([12.0, 7.0, 1.0], [18.0, 13.0, 19.0]),
        0.0,
        &mut blockers,
    );
    assert_eq!(blockers, [] as [u32; 0]);
    assert!(!mesh.contains_point(DVec3::new(15.0, 10.0, 10.0)));
    // Reaching into the wall at x = 10 (two triangles of the wall and the notch faces).
    mesh.polytope_blockers(&cube([8.0, 6.0, 1.0], [12.0, 9.0, 4.0]), 0.0, &mut blockers);
    assert_ne!(blockers, [] as [u32; 0]);
    // Inside the lower arm: clear, and with a clearance as well.
    mesh.polytope_blockers(
        &cube([11.0, 1.0, 1.0], [19.0, 4.0, 19.0]),
        0.5,
        &mut blockers,
    );
    assert_eq!(blockers, [] as [u32; 0]);
    // The clearance alone can block: 0.5 from the notch floor at y = 5 with a 1 mm margin.
    mesh.polytope_blockers(
        &cube([11.0, 1.0, 1.0], [19.0, 4.5, 19.0]),
        1.0,
        &mut blockers,
    );
    assert_ne!(blockers, [] as [u32; 0]);
    // The row to add is the one the stone passes least far: here only the notch floor
    // (y = 5, outward normal +y) blocks; a plane already known is never chosen again.
    let reach = |n: DVec3, d: f64| n.dot(DVec3::new(15.0, 4.5, 10.0)) - d;
    let (n, d) = mesh
        .least_violated_blocker(&blockers, &[], reach)
        .expect("a blocker");
    assert!((n - DVec3::Y).length() < 1e-12 && (d - 5.0).abs() < 1e-12);
    assert_eq!(
        mesh.least_violated_blocker(&blockers, &[(n, d)], reach),
        None
    );
}

#[test]
fn moving_a_mesh_that_collapses_gives_none() {
    let mesh = mesh_of(C_SHAPE_OBJ);
    assert!(mesh.translated(DVec3::splat(f64::NAN)).is_none());
    assert!(mesh.scaled(0.0).is_none() && mesh.scaled(f64::NAN).is_none());
    let moved = mesh.translated(DVec3::new(1.0, 2.0, 3.0)).expect("moves");
    assert!((moved.volume() - 6000.0).abs() < 1e-9);
    let doubled = mesh.scaled(2.0).expect("scales");
    assert!((doubled.volume() - 48000.0).abs() < 1e-6);
}

// ---- repair ----

#[test]
fn a_closed_mesh_is_not_repaired_and_has_no_note() {
    assert_eq!(mesh_of(C_SHAPE_OBJ).repair_note(), None);
    assert_eq!(mesh_of(CUBE_OBJ).repair_note(), None);
}

#[test]
fn one_face_turned_the_wrong_way_is_turned_back() {
    let (points, mut tris) = parse_obj(C_SHAPE_OBJ);
    tris[3].swap(1, 2);
    let mesh = RoughMesh::new(&points, &tris).expect("the winding is repaired");
    assert!((mesh.volume() - 6000.0).abs() < 1e-9);
    let note = mesh.repair_note().expect("a note");
    assert!(note.contains("turned 1 face "), "{note}");
    // The repaired mesh is the closed one, bit for bit.
    assert_eq!(mesh.triangles(), mesh_of(C_SHAPE_OBJ).triangles());
}

#[test]
fn a_mostly_flipped_component_is_turned_the_short_way() {
    // All but one face reversed: the repair turns the one, then the shell is turned out.
    let (points, mut tris) = parse_obj(C_SHAPE_OBJ);
    for tri in tris.iter_mut().skip(1) {
        tri.swap(1, 2);
    }
    let mesh = RoughMesh::new(&points, &tris).expect("repaired");
    assert!((mesh.volume() - 6000.0).abs() < 1e-9);
    assert!(
        mesh.repair_note()
            .expect("a note")
            .contains("turned 1 face ")
    );
}

#[test]
fn a_hair_wide_gap_is_welded_shut() {
    // Every triangle with its own corners, the odd ones 1e-5 mm away: further apart than
    // the ordinary weld (2e-6 mm on this mesh), inside the retry (2e-5 mm).
    let (points, tris) = parse_obj(C_SHAPE_OBJ);
    let mut split = Vec::new();
    for (i, tri) in tris.iter().enumerate() {
        let shift = if i % 2 == 1 {
            DVec3::new(1e-5, 0.0, 0.0)
        } else {
            DVec3::ZERO
        };
        split.extend(tri.map(|v| points[v as usize] + shift));
    }
    let split_tris: Vec<[u32; 3]> = (0..index_u32(tris.len()))
        .map(|i| [3 * i, 3 * i + 1, 3 * i + 2])
        .collect();
    let mesh = RoughMesh::new(&split, &split_tris).expect("the gaps are closed");
    assert!((mesh.volume() - 6000.0).abs() < 1e-2);
    let note = mesh.repair_note().expect("a note");
    assert!(note.contains("joining") && note.contains("mm"), "{note}");
}

#[test]
fn a_gap_wider_than_the_retry_stays_open() {
    let (points, tris) = parse_obj(C_SHAPE_OBJ);
    let mut split = Vec::new();
    for (i, tri) in tris.iter().enumerate() {
        let shift = if i % 2 == 1 {
            DVec3::new(1e-3, 0.0, 0.0)
        } else {
            DVec3::ZERO
        };
        split.extend(tri.map(|v| points[v as usize] + shift));
    }
    let split_tris: Vec<[u32; 3]> = (0..index_u32(tris.len()))
        .map(|i| [3 * i, 3 * i + 1, 3 * i + 2])
        .collect();
    assert_eq!(RoughMesh::new(&split, &split_tris), Err(MeshError::Open));
}

/// The 10 mm sphere with this many triangles removed from the first one on, each next to the
/// last (a hole of a few small faces). A level-5 icosphere's faces are about 0.33 mm.
fn sphere_with_hole(removed: usize) -> (Vec<DVec3>, Vec<[u32; 3]>) {
    let (points, mut tris) = icosphere(5, 10.0);
    let mut gone = tris.remove(0);
    for _ in 1..removed {
        let Some(at) = tris
            .iter()
            .position(|tri| tri.iter().filter(|v| gone.contains(v)).count() == 2)
        else {
            break;
        };
        gone = tris.remove(at);
    }
    (points, tris)
}

#[test]
fn a_small_hole_is_filled_and_the_volume_is_nearly_the_spheres() {
    let sphere = (4.0 / 3.0) * std::f64::consts::PI * 1000.0;
    for removed in [1, 2] {
        let (points, tris) = sphere_with_hole(removed);
        let mesh = RoughMesh::new(&points, &tris).expect("the hole is filled");
        let note = mesh.repair_note().expect("a note");
        assert!(note.contains("filled 1 hole"), "{note}");
        assert!(note.contains("mm across"), "{note}");
        // The icosphere's own facets lose 0.3 % or so of the volume.
        assert!(
            (mesh.volume() - sphere).abs() < 0.01 * sphere,
            "{}",
            mesh.volume()
        );
        assert!(mesh.contains_point(DVec3::ZERO));
        // Determinism: the same repair twice.
        assert_eq!(RoughMesh::new(&points, &tris), Ok(mesh));
    }
}

#[test]
fn a_hole_over_the_limit_is_not_filled() {
    // Fifty small faces missing is far over 5 % of the diagonal.
    let (points, tris) = sphere_with_hole(50);
    assert_eq!(RoughMesh::new(&points, &tris), Err(MeshError::Open));
}

#[test]
fn a_hole_with_a_pinched_boundary_is_not_filled() {
    // Two faces that touch at one vertex only: the boundary visits that vertex twice.
    let (points, mut tris) = icosphere(5, 10.0);
    let first = tris.remove(0);
    let at = tris
        .iter()
        .position(|tri| tri.iter().filter(|v| first.contains(v)).count() == 1)
        .expect("a face touching at a corner");
    tris.remove(at);
    assert_eq!(RoughMesh::new(&points, &tris), Err(MeshError::Open));
}

#[test]
fn the_hole_loops_come_out_in_order_of_their_lowest_vertex() {
    // Three separate single-triangle holes, given the high vertex numbers first.
    let tris = [[5, 6, 7], [8, 9, 10], [1, 2, 3]];
    let loops = repair::boundary_loops(&tris).expect("simple loops");
    let starts: Vec<u32> = loops.iter().map(|ring| ring[0]).collect();
    assert_eq!(starts, [1, 5, 8]);
    assert_eq!(loops[1], [5, 6, 7]);
}

// ---- inclusions ----

/// The cube `[lo, hi]` on every axis as a solid wound outward.
pub(super) fn solid(lo: f64, hi: f64) -> RoughMesh {
    let (points, tris) = cube_shell(lo, hi, false);
    RoughMesh::new(&points, &tris).expect("a closed cube")
}

/// The 20 mm cube with the inclusion cube `[lo, hi]` in it.
fn cube_with_inclusion(lo: f64, hi: f64) -> RoughMesh {
    RoughMesh::with_inclusions(&solid(0.0, 20.0), &[solid(lo, hi)]).expect("the inclusion fits")
}

mod blockers;
mod inclusions;
mod intersections;
