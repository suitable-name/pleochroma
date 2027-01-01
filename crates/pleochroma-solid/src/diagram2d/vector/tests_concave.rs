//! The concave path of the printed views: pieces with their own normals, seams between
//! the pieces of one curved facet, and tool pieces that belong to one block. The mesh is built
//! by hand, so the tests pin the rules, not any tool tessellation.

use super::{
    pieces::label_spots,
    sizes::{Measurer, TextSizes},
    tests::{config, count, print},
    *,
};
use crate::diagram2d::layout::compute_single_panel_layout;
use glam::DVec3;
use pleochroma::geometry::meet_solver::Block;

/// The corners of the two pieces of facet 0: a flat top at `y = 0`, cut by a seam at `z = 0.5`
/// into a large piece (`z` from -1 to 0.5) and a small one (`z` from 0.5 to 1).
fn top_pieces() -> [Vec<DVec3>; 2] {
    [
        vec![
            DVec3::new(-1.0, 0.0, -1.0),
            DVec3::new(1.0, 0.0, -1.0),
            DVec3::new(1.0, 0.0, 0.5),
            DVec3::new(-1.0, 0.0, 0.5),
        ],
        vec![
            DVec3::new(-1.0, 0.0, 0.5),
            DVec3::new(1.0, 0.0, 0.5),
            DVec3::new(1.0, 0.0, 1.0),
            DVec3::new(-1.0, 0.0, 1.0),
        ],
    ]
}

/// A groove wall (facet 1): a small square, drawn on its own.
fn wall_piece() -> Vec<DVec3> {
    vec![
        DVec3::new(-0.2, 0.1, -0.2),
        DVec3::new(0.2, 0.1, -0.2),
        DVec3::new(0.2, 0.1, 0.2),
        DVec3::new(-0.2, 0.1, 0.2),
    ]
}

/// The concave mesh of the tests: facet 0 in two pieces with a seam between them, the second
/// piece facing up (`small_faces_up`) or down, and a wall piece of facet 1 when `wall` is set.
fn grooved_mesh(small_faces_up: bool, wall: bool) -> SolidMesh {
    grooved_mesh_in_order(small_faces_up, wall, false)
}

/// [`grooved_mesh`] with the small piece of facet 0 before the large one when `small_first`.
fn grooved_mesh_in_order(small_faces_up: bool, wall: bool, small_first: bool) -> SolidMesh {
    let up = DVec3::Y;
    let small = if small_faces_up { up } else { -up };
    let [large_ring, small_ring] = top_pieces();
    // Per ring, per segment: the seam (segment 2 of the large piece, segment 0 of the small one)
    // is not drawn.
    let large_part = (large_ring, up, vec![true, true, false, true]);
    let small_part = (small_ring, small, vec![false, true, true, true]);
    let parts = if small_first {
        [small_part, large_part]
    } else {
        [large_part, small_part]
    };
    let mut rings = Vec::new();
    let mut normals = Vec::new();
    let mut visible = Vec::new();
    for (ring, normal, flags) in parts {
        rings.push((0, ring));
        normals.push(normal);
        visible.push(flags);
    }
    if wall {
        rings.push((1, wall_piece()));
        normals.push(up);
        visible.push(vec![true; 4]);
    }
    let mut mesh = SolidMesh::default();
    for (facet_id, ring) in &rings {
        for &corner in ring {
            mesh.positions.push(corner);
            mesh.normals.push(up);
            mesh.facet_id.push(*facet_id);
        }
    }
    mesh.rings = rings;
    mesh.piece_normals = Some(normals);
    mesh.edge_visible = Some(visible);
    mesh
}

/// The crown view of `mesh` with `style`.
fn crown_view(mesh: &SolidMesh, style: &DiagramStyle) -> VectorView {
    let config = config();
    let print = print();
    let inputs = Inputs::new(&config, style, &print).expect("the font opens");
    draw_view(mesh, &inputs, PanelKind::Crown, "CROWN")
        .expect("the drawing is finite")
        .view
}

/// A style that labels the two facets and gives them these tool blocks.
fn style_with_blocks(blocks: Vec<Option<Block>>) -> DiagramStyle {
    DiagramStyle {
        facet_labels: vec!["F0".to_string(), "F1".to_string()],
        tool_facet_block: blocks,
        ..DiagramStyle::default()
    }
}

/// A seam between the two drawn pieces of one curved facet is not printed, the outline of
/// the facet and the walls of a groove are.
#[test]
fn seams_are_not_printed_and_groove_walls_are() {
    let view = crown_view(
        &grooved_mesh(true, true),
        &style_with_blocks(vec![None, Some(Block::Crown)]),
    );
    // Three outer edges of each piece and the four walls; the seam is the one edge both pieces
    // share and it is hidden.
    assert_eq!(count(&view, LineWeight::Outline), 10);
    assert_eq!(count(&view, LineWeight::Edge), 0);
}

/// A seam that only one drawn piece has is a stretch of the silhouette of the visible
/// part; it prints, at edge weight (not as the heavy outline of a facet edge).
#[test]
fn a_seam_with_one_drawn_piece_prints_at_edge_weight() {
    let view = crown_view(
        &grooved_mesh(false, false),
        &style_with_blocks(vec![None, None]),
    );
    assert_eq!(count(&view, LineWeight::Outline), 3);
    assert_eq!(count(&view, LineWeight::Edge), 1);
}

/// A tool piece of the pavilion block is not drawn on the crown view; one of the crown
/// block is.
#[test]
fn a_view_that_does_not_show_the_block_omits_the_piece() {
    let mesh = grooved_mesh(true, true);
    let pavilion_wall = crown_view(&mesh, &style_with_blocks(vec![None, Some(Block::Pavilion)]));
    assert_eq!(count(&pavilion_wall, LineWeight::Outline), 6);
    let crown_wall = crown_view(&mesh, &style_with_blocks(vec![None, Some(Block::Crown)]));
    assert_eq!(count(&crown_wall, LineWeight::Outline), 10);
}

/// The range on one screen axis of the corners of `piece`.
fn projected_range(piece: &Piece, axis: impl Fn((f32, f32)) -> f32) -> (f32, f32) {
    piece
        .points
        .iter()
        .copied()
        .map(axis)
        .fold((f32::INFINITY, f32::NEG_INFINITY), |(low, high), value| {
            (low.min(value), high.max(value))
        })
}

/// The label of a facet in two pieces sits on its largest piece, whichever piece the mesh
/// lists first. Crown projects world z to screen x, so the two rectangles share their y range
/// and meet along a vertical seam. The large one covers three quarters of the facet.
///
///
/// Fails when the choice of the piece ignores the areas: with the small piece listed first the
/// label then sits on the small piece (`piece` 0, its centre in the small piece's `x` range).
#[test]
fn the_label_of_a_split_facet_sits_on_its_largest_piece() {
    for small_first in [false, true] {
        let mesh = grooved_mesh_in_order(true, false, small_first);
        let layout = compute_single_panel_layout(
            &mesh,
            560,
            600,
            PanelKind::Crown,
            crate::diagram2d::tests::text_metrics(),
        );
        let style = style_with_blocks(vec![None, None]);
        let pieces = facing_pieces(&mesh, &layout, &style, Turn::None);
        assert_eq!(pieces.len(), 2);
        let mut measurer = Measurer::new().expect("the font opens");
        let sizes = TextSizes::new(560.0, 600.0, 0.5);
        let spots = label_spots(&pieces, &style, &[], 0.06, &mut measurer, sizes);
        assert_eq!(spots.len(), 1);
        let (large, small) = if small_first { (1, 0) } else { (0, 1) };
        assert_eq!(spots[0].piece, large, "small piece first: {small_first}");
        let (low, high) = projected_range(&pieces[large], |(_, y)| y);
        let (left, right) = projected_range(&pieces[large], |(x, _)| x);
        let (small_left, small_right) = projected_range(&pieces[small], |(x, _)| x);
        assert!(
            right <= small_left,
            "the vertical seam separates the pieces"
        );
        let (x, y) = spots[0].centre;
        assert!(x > left && x < right, "the centre is on the large piece");
        assert!(
            y > low && y < high,
            "{:?} outside the large piece {low}..{high}",
            spots[0].centre
        );
        assert!(
            x <= small_left || x >= small_right,
            "{:?} inside the small piece {small_left}..{small_right}",
            spots[0].centre
        );
    }
}
