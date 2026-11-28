//! Tests of meshes with inclusions.

use super::*;

#[test]
fn an_inclusion_leaves_the_usable_volume_and_keeps_the_gross_volume() {
    let mesh = cube_with_inclusion(8.0, 12.0);
    assert_eq!(mesh.inclusion_count(), 1);
    assert!(
        (mesh.volume() - (8000.0 - 64.0)).abs() < 1e-9,
        "{}",
        mesh.volume()
    );
    assert!((mesh.inclusion_volume() - 64.0).abs() < 1e-9);
    assert!(
        (mesh.gross_volume() - 8000.0).abs() < 1e-9,
        "{}",
        mesh.gross_volume()
    );
    // Without inclusions the gross volume is the plain volume, bit for bit.
    let plain = solid(0.0, 20.0);
    assert_eq!(plain.gross_volume().to_bits(), plain.volume().to_bits());
    assert_eq!(plain.inclusion_count(), 0);
    assert_eq!(plain.outer_triangles().len(), plain.triangles().len());
    assert_eq!(plain.outer_vertices().len(), plain.vertices().len());
}

#[test]
fn the_outer_part_of_a_mesh_with_inclusions_is_the_mesh_it_was_added_to() {
    let outer = solid(0.0, 20.0);
    let mesh = RoughMesh::with_inclusions(&outer, &[solid(3.0, 6.0), solid(10.0, 14.0)])
        .expect("two inclusions");
    assert_eq!(mesh.inclusion_count(), 2);
    assert_eq!(mesh.outer_vertices(), outer.vertices());
    assert_eq!(mesh.outer_triangles(), outer.triangles());
    assert_eq!(mesh.inclusion_shells(), &[12, 24]);
    assert_eq!(
        mesh.inclusions()[1].vertices(),
        solid(10.0, 14.0).vertices()
    );
}

#[test]
fn stones_stay_out_of_an_inclusion_and_in_the_rest() {
    let mesh = cube_with_inclusion(8.0, 12.0);
    // The inclusion is not material to place into: its centre is air to the mesh, its walls
    // block, and a box beside it is clear.
    assert!(!mesh.contains_point(DVec3::splat(10.0)));
    assert!(mesh.contains_point(DVec3::splat(3.0)));
    assert_eq!(mesh.box_state([6.0; 3], [14.0; 3], 0.0), BoxState::Crossing);
    assert_eq!(mesh.box_state([9.0; 3], [11.0; 3], 0.0), BoxState::Air);
    assert_eq!(mesh.box_state([1.0; 3], [5.0; 3], 0.0), BoxState::Clear);
    // A clearance reaches the inclusion before the box touches it.
    assert_eq!(mesh.box_state([1.0; 3], [7.9; 3], 0.0), BoxState::Clear);
    assert_eq!(mesh.box_state([1.0; 3], [7.9; 3], 0.2), BoxState::Crossing);
    let mut blockers = Vec::new();
    mesh.box_blockers([6.0; 3], [14.0; 3], 0.0, &mut blockers);
    assert_eq!(blockers.len(), 12, "every triangle of the inclusion");
    mesh.box_blockers([1.0; 3], [5.0; 3], 0.0, &mut blockers);
    assert_eq!(blockers, Vec::<u32>::new());
    // The planes of the inclusion face the way a cavity's do: into the void.
    let (n, d) = mesh.triangle_plane(mesh.inclusion_shells()[0]);
    assert!(n.dot(DVec3::splat(10.0)) > d, "{n} {d}");
}

#[test]
fn a_cut_through_an_inclusion_takes_half_of_it_in_both_volumes() {
    let mesh = cube_with_inclusion(8.0, 12.0);
    let cuts = [(DVec3::X, 10.0)];
    assert!((mesh.volume_within(&cuts) - (4000.0 - 32.0)).abs() < 1e-6);
    assert!((mesh.inclusion_volume_within(&cuts) - 32.0).abs() < 1e-6);
    assert!((mesh.gross_volume_within(&cuts) - 4000.0).abs() < 1e-6);
    // No cuts: the whole.
    assert_eq!(
        mesh.gross_volume_within(&[]).to_bits(),
        mesh.gross_volume().to_bits()
    );
}

#[test]
fn an_inclusion_that_reaches_the_surface_is_refused() {
    let outer = solid(0.0, 20.0);
    // Through the +x face.
    assert_eq!(
        RoughMesh::with_inclusions(&outer, &[solid(15.0, 25.0)]),
        Err(MeshError::InclusionReachesSurface(0))
    );
    // The second of two is the one named.
    assert_eq!(
        RoughMesh::with_inclusions(&outer, &[solid(3.0, 5.0), solid(15.0, 25.0)]),
        Err(MeshError::InclusionReachesSurface(1))
    );
    let text = MeshError::InclusionReachesSurface(0).to_string();
    assert!(
        text.contains("must be cut away") && text.contains("notch in the rough's own mesh"),
        "{text}"
    );
}

#[test]
fn an_inclusion_outside_the_rough_or_in_a_hollow_is_refused() {
    let outer = solid(0.0, 20.0);
    assert_eq!(
        RoughMesh::with_inclusions(&outer, &[solid(30.0, 40.0)]),
        Err(MeshError::InclusionOutside(0))
    );
    // In the hollow of a cube with a cavity.
    let (points, tris) = shells(&[(0.0, 20.0, false), (5.0, 15.0, true)]);
    let hollow = RoughMesh::new(&points, &tris).expect("a hollow cube");
    assert_eq!(
        RoughMesh::with_inclusions(&hollow, &[solid(8.0, 12.0)]),
        Err(MeshError::InclusionOutside(0))
    );
    // And inside an inclusion that is already there.
    let with_one = cube_with_inclusion(5.0, 15.0);
    assert_eq!(
        RoughMesh::with_inclusions(&with_one, &[solid(8.0, 12.0)]),
        Err(MeshError::InclusionOutside(0))
    );
}

#[test]
fn inclusions_that_cross_or_nest_in_one_call_are_refused() {
    let outer = solid(0.0, 20.0);
    assert_eq!(
        RoughMesh::with_inclusions(&outer, &[solid(5.0, 10.0), solid(8.0, 14.0)]),
        Err(MeshError::InclusionsOverlap)
    );
    assert_eq!(
        RoughMesh::with_inclusions(&outer, &[solid(5.0, 15.0), solid(8.0, 12.0)]),
        Err(MeshError::InclusionsOverlap)
    );
    // Side by side is fine.
    assert!(RoughMesh::with_inclusions(&outer, &[solid(2.0, 6.0), solid(10.0, 14.0)]).is_ok());
}

#[test]
fn too_many_triangles_with_the_inclusions_are_refused() {
    let outer = solid(0.0, 20.0);
    let (points, tris) = icosphere(4, 3.0);
    let inclusion = RoughMesh::new(
        &points
            .iter()
            .map(|&p| p + DVec3::splat(10.0))
            .collect::<Vec<_>>(),
        &tris,
    )
    .expect("a sphere");
    let bodies = vec![inclusion; MAX_MESH_TRIANGLES / tris.len() + 1];
    assert!(matches!(
        RoughMesh::with_inclusions(&outer, &bodies),
        Err(MeshError::TooManyTriangles(_))
    ));
}

#[test]
fn removing_inclusions_gives_back_exactly_the_earlier_meshes() {
    let outer = solid(0.0, 20.0);
    let one = RoughMesh::with_inclusions(&outer, &[solid(3.0, 6.0)]).expect("one");
    let two = RoughMesh::with_inclusions(&one, &[solid(10.0, 14.0)]).expect("two");
    assert_eq!(two.inclusion_count(), 2);
    assert_eq!(two.without_inclusion(1).as_ref(), Some(&one));
    assert_eq!(one.without_inclusion(0).as_ref(), Some(&outer));
    // Removing the first leaves the second, as if it had been added alone.
    let alone = RoughMesh::with_inclusions(&outer, &[solid(10.0, 14.0)]).expect("alone");
    assert_eq!(two.without_inclusion(0).as_ref(), Some(&alone));
    assert_eq!(two.without_inclusion(2), None);
    assert_eq!(outer.without_inclusion(0), None);
}

#[test]
fn the_inclusions_move_and_scale_with_the_mesh() {
    let mesh = cube_with_inclusion(8.0, 12.0);
    let big = mesh.scaled(2.0).expect("scales");
    assert!((big.gross_volume() - 64_000.0).abs() < 1e-6);
    assert!((big.inclusion_volume() - 512.0).abs() < 1e-6);
    assert_eq!(big.inclusion_count(), 1);
    assert_eq!(big.outer_triangles().len(), 12);
    let moved = mesh.translated(DVec3::new(5.0, -3.0, 2.0)).expect("moves");
    assert!((moved.volume() - mesh.volume()).abs() < 1e-9);
    assert!((moved.gross_volume() - 8000.0).abs() < 1e-9);
    assert!(
        !moved.contains_point(DVec3::new(15.0, 7.0, 12.0)),
        "the inclusion moved too"
    );
    assert!(moved.contains_point(DVec3::new(10.0, 10.0, 10.0)));
}

#[test]
fn a_margin_grows_a_cube_by_the_margin_on_every_face() {
    let body = solid(8.0, 12.0);
    let grown = body.grown(0.3).expect("a grown cube");
    let (lo, hi) = grown.bounds();
    assert!((lo - DVec3::splat(7.7)).abs().max_element() < 1e-8, "{lo}");
    assert!((hi - DVec3::splat(12.3)).abs().max_element() < 1e-8, "{hi}");
    assert!((grown.volume() - 4.6_f64.powi(3)).abs() < 1e-6);
    // No margin, or one that is not a number, changes nothing.
    assert_eq!(body.grown(0.0).as_ref(), Ok(&body));
    assert_eq!(body.grown(f64::NAN).as_ref(), Ok(&body));
    assert_eq!(body.grown(-1.0).as_ref(), Ok(&body));
}

#[test]
fn a_margin_keeps_a_stone_away_from_an_inclusion() {
    let outer = solid(0.0, 20.0);
    let plain = RoughMesh::with_inclusions(&outer, &[solid(8.0, 12.0)]).expect("fits");
    let padded = RoughMesh::with_inclusions(&outer, &[solid(8.0, 12.0).grown(0.3).expect("grows")])
        .expect("fits");
    // A box 0.1 mm from the inclusion's +x face: clear without a margin, in the way with one.
    let (min, max) = ([12.1, 8.0, 8.0], [14.0, 12.0, 12.0]);
    assert_eq!(plain.box_state(min, max, 0.0), BoxState::Clear);
    assert_eq!(padded.box_state(min, max, 0.0), BoxState::Crossing);
    let mut blockers = Vec::new();
    plain.box_blockers(min, max, 0.0, &mut blockers);
    assert_eq!(blockers, Vec::<u32>::new());
    padded.box_blockers(min, max, 0.0, &mut blockers);
    assert_ne!(blockers, Vec::<u32>::new());
    // The gross volume is the outer cube's either way.
    assert!((padded.gross_volume() - 8000.0).abs() < 1e-9);
}

#[test]
fn an_inclusion_whose_margin_reaches_the_surface_is_refused() {
    // The inclusion fits as given; grown by 0.3 mm it pokes through the rough's surface.
    let outer = solid(0.0, 20.0);
    assert!(RoughMesh::with_inclusions(&outer, &[solid(0.1, 5.0)]).is_ok());
    let close = solid(0.1, 5.0).grown(0.3).expect("grows");
    assert_eq!(
        RoughMesh::with_inclusions(&outer, &[close]),
        Err(MeshError::InclusionReachesSurface(0))
    );
}
