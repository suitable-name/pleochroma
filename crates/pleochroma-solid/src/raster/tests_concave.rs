//! Concave pieces (several rings of one facet id with their own normals and edge flags) and the
//! collinear-point rule of the simplified rings.

use super::{
    SolidRasterizer, SolidStyle, simplified_edge_flags, simplify_ring, tests::two_quads_camera,
};
use glam::DVec3;
use pleochroma::geometry::stone_metrics::SolidMesh;

/// Two rings of one facet id at `z = 0` with opposite per-ring normals
/// (`piece_normals`). The per-facet table (`mesh.normals`) says both face the
/// camera at `+z`, so only the ring normals can cull the far piece.
pub(super) fn two_pieces_one_facet_mesh(visible: bool) -> SolidMesh {
    let mut mesh = SolidMesh::default();
    let mut piece_normals = Vec::new();
    for (x0, x1, normal_z) in [(-1.0_f64, -0.2_f64, 1.0_f64), (0.2, 1.0, -1.0)] {
        let corners = [
            DVec3::new(x0, -0.5, 0.0),
            DVec3::new(x1, -0.5, 0.0),
            DVec3::new(x1, 0.5, 0.0),
            DVec3::new(x0, 0.5, 0.0),
        ];
        let base = u32::try_from(mesh.positions.len()).expect("a test mesh is tiny");
        for c in corners {
            mesh.positions.push(c);
            mesh.normals.push(DVec3::Z);
            mesh.facet_id.push(0);
        }
        mesh.indices
            .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
        mesh.rings.push((0, corners.to_vec()));
        piece_normals.push(DVec3::new(0.0, 0.0, normal_z));
    }
    mesh.piece_normals = Some(piece_normals);
    mesh.edge_visible = Some(vec![vec![visible; 4]; 2]);
    mesh
}

#[test]
fn concave_pieces_are_culled_by_their_own_ring_normal_not_the_facet_table() {
    let mesh = two_pieces_one_facet_mesh(true);
    let mut rasterizer = SolidRasterizer::new(64, 64);
    rasterizer.render(&mesh, &two_quads_camera(), &SolidStyle::default());
    assert_eq!(
        rasterizer.pick_at(20, 32),
        Some(0),
        "the camera-facing piece paints"
    );
    assert_eq!(
        rasterizer.pick_at(44, 32),
        None,
        "the piece facing away is culled although the facet table says it faces the camera"
    );
}

#[test]
fn concave_prepared_render_matches_the_direct_render() {
    // The cached path must read the same per-ring normals and edge flags as the
    // direct one, although the cache drops collapsed rings and re-indexes the rest.
    let mesh = two_pieces_one_facet_mesh(true);
    let camera = two_quads_camera();
    let style = SolidStyle::default();
    let mut direct = SolidRasterizer::new(64, 64);
    direct.render(&mesh, &camera, &style);
    let prepared = crate::mesh_cache::CachedMesh::build(mesh, 1).expect("a test mesh is tiny");
    let mut via_cache = SolidRasterizer::new(64, 64);
    via_cache.render_prepared(&prepared, &camera, &style);
    assert_eq!(direct.color(), via_cache.color());
    assert_eq!(direct.pick(), via_cache.pick());
}

#[test]
fn edges_flagged_invisible_are_not_stroked() {
    let camera = two_quads_camera();
    let style = SolidStyle::default();
    let count_edge_pixels = |visible: bool| {
        let mut rasterizer = SolidRasterizer::new(64, 64);
        rasterizer.render(&two_pieces_one_facet_mesh(visible), &camera, &style);
        rasterizer
            .color()
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|px| px[..3] == style.edge_color)
            .count()
    };
    assert!(count_edge_pixels(true) > 0, "visible edges are drawn");
    assert_eq!(count_edge_pixels(false), 0, "seam edges are skipped");
}

#[test]
fn a_collinear_point_is_kept_where_the_edge_flag_changes() {
    // The bottom edge (0,0)-(1,0) has a midpoint; only its second half is a
    // real boundary. Merging the halves with OR stroked the hidden first half too.
    let ring = [
        DVec3::new(0.0, 0.0, 0.0),
        DVec3::new(0.5, 0.0, 0.0),
        DVec3::new(1.0, 0.0, 0.0),
        DVec3::new(1.0, 1.0, 0.0),
        DVec3::new(0.0, 1.0, 0.0),
    ];
    let visible = [false, true, false, false, false];
    let (mut dedup, mut simplified) = (Vec::new(), Vec::new());
    simplify_ring(&ring, &visible, &mut dedup, &mut simplified);
    assert_eq!(
        simplified.len(),
        5,
        "the midpoint separates a hidden run from a drawn one and stays"
    );
    assert_eq!(
        simplified_edge_flags(&ring, &simplified, &visible),
        visible.to_vec(),
        "only (0.5,0)-(1,0) is stroked"
    );
}

#[test]
fn a_collinear_point_between_equal_flags_is_still_dropped() {
    let ring = [
        DVec3::new(0.0, 0.0, 0.0),
        DVec3::new(0.5, 0.0, 0.0),
        DVec3::new(1.0, 0.0, 0.0),
        DVec3::new(1.0, 1.0, 0.0),
        DVec3::new(0.0, 1.0, 0.0),
    ];
    for flag in [true, false] {
        let visible = [flag; 5];
        let (mut dedup, mut simplified) = (Vec::new(), Vec::new());
        simplify_ring(&ring, &visible, &mut dedup, &mut simplified);
        assert_eq!(simplified.len(), 4, "the midpoint of the bottom edge goes");
        assert_eq!(
            simplified_edge_flags(&ring, &simplified, &visible),
            vec![flag; 4]
        );
    }
}
