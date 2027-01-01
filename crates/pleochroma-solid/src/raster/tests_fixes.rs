//! Regression tests of the solid-view rasterizer review fixes.
//! Every test here failed on the code before its fix.

use super::{
    tests::{two_quads_camera, unit_box_mesh},
    tests_concave::two_pieces_one_facet_mesh,
    *,
};
use crate::{
    diagram2d::{DiagramConfig, DiagramStyle, render_diagram},
    mesh_cache::CachedMesh,
    preview::PickBuffer,
};
use glam::{DVec3, Vec3};
use pleochroma::{geometry::stone_metrics::SolidMesh, optics::raytracer::Camera};

/// Style without the orientation marker, so only the stone is drawn.
pub(super) fn plain_style() -> SolidStyle {
    SolidStyle {
        show_orientation_marker: false,
        ..SolidStyle::default()
    }
}

/// A `size x size` render of `mesh`.
pub(super) fn render_square(
    mesh: &SolidMesh,
    camera: &Camera,
    size: u32,
    style: &SolidStyle,
) -> SolidRasterizer {
    let mut rasterizer = SolidRasterizer::new(size, size);
    rasterizer.render(mesh, camera, style);
    rasterizer
}

/// The pixel `(x, y)` of a `width` wide frame as RGBA.
pub(super) fn pixel_at(rasterizer: &SolidRasterizer, x: u32, y: u32) -> [u8; 4] {
    let start = (y as usize * rasterizer.width() as usize + x as usize) * 4;
    let bytes = &rasterizer.color()[start..start + 4];
    [bytes[0], bytes[1], bytes[2], bytes[3]]
}

/// One facet (id 0, normal `+Z`) with the given ring and per-segment edge flags.
pub(super) fn single_ring_mesh(ring: &[DVec3], visible: Option<Vec<bool>>) -> SolidMesh {
    let mut mesh = SolidMesh::default();
    for &corner in ring {
        mesh.positions.push(corner);
        mesh.normals.push(DVec3::Z);
        mesh.facet_id.push(0);
    }
    let count = u32::try_from(ring.len()).expect("a test ring is tiny");
    for i in 1..count - 1 {
        mesh.indices.extend_from_slice(&[0, i, i + 1]);
    }
    mesh.rings.push((0, ring.to_vec()));
    mesh.edge_visible = visible.map(|flags| vec![flags]);
    mesh
}

// --- the near plane -------------------------------------------------------------

#[test]
fn the_nearest_zoom_distance_stays_outside_the_bounding_sphere() {
    let radius = (1.0_f64 + 0.36 + 1.0).sqrt(); // the box's farthest corner
    let (nearest, _) = crate::preview::camera::orbit_distance_bounds(radius);
    assert!(
        f64::from(nearest) > radius,
        "the nearest camera {nearest} must be outside the stone's sphere of radius {radius}"
    );
    let camera = Camera::new(0.0, 0.0, nearest, 42.0).expect("a fixed pose is a valid camera");
    let rasterizer = render_square(&unit_box_mesh(), &camera, 64, &plain_style());
    assert_eq!(rasterizer.pick_at(32, 32), Some(4), "the stone is drawn");
}

// The facet cut by the camera plane is checked pixel for pixel against the ray cast in
// `tests_clip::a_facet_cut_by_the_camera_plane_matches_the_ray_cast_in_facet_and_depth`.

#[test]
fn clipping_a_facet_at_the_near_plane_creates_an_unstroked_edge() {
    let view = [
        Vec3::new(-1.0, -1.0, 2.0),
        Vec3::new(1.0, -1.0, 2.0),
        Vec3::new(1.0, 1.0, -1.0),
        Vec3::new(-1.0, 1.0, -1.0),
    ];
    let mut clipped = Vec::new();
    geometry::clip_near(&view, &[true; 4], &mut clipped);
    let flags: Vec<bool> = clipped.iter().map(|&(_, drawn)| drawn).collect();
    assert_eq!(
        flags,
        vec![true, true, false, true],
        "only the edge along the near plane is not a facet edge"
    );
    assert!(clipped.iter().all(|&(point, _)| point.z >= NEAR_CLIP));
}

#[test]
fn a_facet_wholly_behind_the_camera_leaves_nothing() {
    let view = [
        Vec3::new(0.0, 0.0, -1.0),
        Vec3::new(1.0, 0.0, -2.0),
        Vec3::new(0.0, 1.0, -3.0),
    ];
    let mut clipped = Vec::new();
    geometry::clip_near(&view, &[true; 3], &mut clipped);
    assert_eq!(clipped.len(), 0);
}

// --- a hidden run of an edge is not stroked -------------------------------------

/// The ring of a square whose bottom side has a collinear midpoint.
fn bottom_midpoint_ring() -> [DVec3; 5] {
    [
        DVec3::new(-1.0, -1.0, 0.0),
        DVec3::new(0.0, -1.0, 0.0),
        DVec3::new(1.0, -1.0, 0.0),
        DVec3::new(1.0, 1.0, 0.0),
        DVec3::new(-1.0, 1.0, 0.0),
    ]
}

/// Whether any pixel of the columns `xs` on the rows 95..=99 (around the bottom side of the
/// square, which projects to row 97 of a 128 px frame) is the edge color.
fn bottom_side_has_edge(rasterizer: &SolidRasterizer, xs: std::ops::RangeInclusive<u32>) -> bool {
    let edge = SolidStyle::default().edge_color;
    xs.into_iter()
        .any(|x| (95..=99).any(|y| pixel_at(rasterizer, x, y)[..3] == edge))
}

#[test]
fn a_hidden_run_of_a_long_edge_is_not_stroked() {
    // The first half of the bottom side is a seam, the second half a facet boundary.
    let mesh = single_ring_mesh(
        &bottom_midpoint_ring(),
        Some(vec![false, true, true, true, true]),
    );
    let rasterizer = render_square(&mesh, &two_quads_camera(), 128, &plain_style());
    assert!(
        bottom_side_has_edge(&rasterizer, 68..=92),
        "the drawn half is stroked"
    );
    assert!(
        !bottom_side_has_edge(&rasterizer, 36..=60),
        "the hidden half must not be stroked"
    );
}

#[test]
fn a_fully_drawn_long_edge_is_stroked_end_to_end() {
    let mesh = single_ring_mesh(&bottom_midpoint_ring(), Some(vec![true; 5]));
    let rasterizer = render_square(&mesh, &two_quads_camera(), 128, &plain_style());
    assert!(bottom_side_has_edge(&rasterizer, 36..=60));
    assert!(bottom_side_has_edge(&rasterizer, 68..=92));
}

// --- piece normals without edge flags -------------------------------------------

/// Two pieces of one facet that both face the camera (`piece_normals = [Z, Z]`) and no edge
/// flags (`edge_visible = None`): both pieces are drawn and picked, through `render` and
/// `render_prepared` alike, so the label-spot collapse of the concave path runs over two
/// drawn pieces and reads the centroid of the second one.
///
/// Fails when a piece without edge flags is dropped or culled, when the two entry points
/// disagree, or when the collapse indexes the centroids of the pieces wrongly (the second
/// piece is then missing or the frame differs).
#[test]
fn piece_normals_without_edge_flags_render_both_pieces() {
    let mut mesh = two_pieces_one_facet_mesh(true);
    mesh.piece_normals = Some(vec![DVec3::Z, DVec3::Z]);
    mesh.edge_visible = None;
    let camera = two_quads_camera();
    let style = SolidStyle {
        facet_labels: vec!["A".to_string()],
        ..SolidStyle::default()
    };
    let mut direct = SolidRasterizer::new(64, 64);
    direct.render(&mesh, &camera, &style);
    let prepared = CachedMesh::build(mesh, 1).expect("a test mesh is tiny");
    let mut via_cache = SolidRasterizer::new(64, 64);
    via_cache.render_prepared(&prepared, &camera, &style);
    assert_eq!(direct.pick(), via_cache.pick());
    assert_eq!(direct.color(), via_cache.color());
    for rasterizer in [&direct, &via_cache] {
        assert_eq!(
            rasterizer.pick_at(20, 32),
            Some(0),
            "the first piece paints"
        );
        assert_eq!(
            rasterizer.pick_at(44, 32),
            Some(0),
            "the second piece paints"
        );
        assert_eq!(
            rasterizer.pick_at(32, 32),
            None,
            "the gap between them is open"
        );
    }
}

/// A facet of two pieces that both face the crown panel: the pieces lie at `z` in
/// `-1..-0.2` and `0.2..1` at height `0.3`, with their normals `+Y`, and no edge flags.
fn two_crown_pieces_mesh() -> SolidMesh {
    let mut mesh = SolidMesh::default();
    for (z0, z1) in [(-1.0_f64, -0.2_f64), (0.2, 1.0)] {
        let corners = vec![
            DVec3::new(-1.0, 0.3, z0),
            DVec3::new(-1.0, 0.3, z1),
            DVec3::new(1.0, 0.3, z1),
            DVec3::new(1.0, 0.3, z0),
        ];
        for &corner in &corners {
            mesh.positions.push(corner);
            mesh.normals.push(DVec3::Y);
            mesh.facet_id.push(0);
        }
        mesh.rings.push((0, corners));
    }
    mesh.piece_normals = Some(vec![DVec3::Y, DVec3::Y]);
    mesh.edge_visible = None;
    mesh
}

/// The diagram of the same case: both pieces face the crown panel and both are drawn and
/// picked, whichever way the panel maps `z` to the screen, with the gap between them open.
/// Fails when a piece of a facet without edge flags is dropped from the panel.
#[test]
fn the_diagram_draws_both_pieces_of_a_facet_without_edge_flags() {
    let config = DiagramConfig {
        width: 300,
        height: 120,
        gear_teeth: 96,
        gear_index_offset: 0.0,
        symmetry_order: 1,
        mirror: false,
    };
    let mesh = two_crown_pieces_mesh();
    let frame = render_diagram(&mesh, &config, &DiagramStyle::default());
    assert_eq!((frame.width(), frame.height()), (300, 120));
    let crown = frame
        .layout
        .panels
        .iter()
        .find(|panel| panel.kind == crate::diagram2d::PanelKind::Crown)
        .expect("the diagram has a crown panel");
    // The crown panel puts world z on the screen's x axis: the pieces are `scale * 0.6` either
    // side of the panel centre.
    let at = |offset: f32| {
        let x = crate::stroke::round_to_i32(crown.scale.mul_add(offset, crown.center_x));
        let y = crate::stroke::round_to_i32(crown.center_y);
        frame.pick_at(
            u32::try_from(x).expect("inside the frame"),
            u32::try_from(y).expect("inside the frame"),
        )
    };
    assert_eq!(at(-0.6), Some(0), "the piece at negative z");
    assert_eq!(at(0.6), Some(0), "the piece at positive z");
    assert_eq!(at(0.0), None, "the gap between the pieces");
}

// --- sizes and lookups --------------------------------------------------

#[test]
fn a_frame_over_the_pixel_limit_is_refused() {
    assert!(SolidRasterizer::try_new(u32::MAX, u32::MAX).is_err());
    assert!(
        SolidRasterizer::try_new(1 << 28, 2).is_err(),
        "twice the limit"
    );
    assert!(SolidRasterizer::try_new(16, 16).is_ok());
    let config = DiagramConfig {
        width: 20_000,
        height: 20_000,
        gear_teeth: 96,
        gear_index_offset: 0.0,
        symmetry_order: 1,
        mirror: false,
    };
    assert_eq!(
        crate::diagram2d::try_render_diagram(
            &SolidMesh::default(),
            &config,
            &DiagramStyle::default()
        )
        .err(),
        Some(crate::diagram2d::DiagramError::FrameSize(
            crate::raster::FrameSizeError {
                width: 20_000,
                height: 20_000
            }
        ))
    );
}

/// The constant-size constructor is the checked one: `one_pixel` holds exactly what
/// `try_new(1, 1)` holds, so no caller needs an unchecked or silently empty rasterizer.
///
/// Fails when the placeholder differs from a checked 1 x 1 rasterizer (size or buffers).
#[test]
fn the_one_pixel_rasterizer_is_the_checked_one_by_one() {
    let placeholder = SolidRasterizer::one_pixel();
    let checked = SolidRasterizer::try_new(1, 1).expect("1 x 1 is inside the limit");
    assert_eq!((placeholder.width(), placeholder.height()), (1, 1));
    assert_eq!(placeholder.color(), checked.color());
    assert_eq!(placeholder.pick(), checked.pick());
    assert_eq!(placeholder.depth(), checked.depth());
}

#[test]
fn a_pick_lookup_stays_inside_the_buffer() {
    let mut pick = vec![0_u32; 12];
    pick[11] = 3;
    let buffer = PickBuffer::new(4, 3, pick).expect("4 x 3 is 12 entries");
    assert_eq!(buffer.facet_at(3, 2), Some(2), "the last pixel");
    assert_eq!(buffer.facet_at(4, 2), None, "one past the row");
    assert_eq!(buffer.facet_at(3, 3), None, "one past the column");
    assert_eq!(buffer.facet_at(u32::MAX, u32::MAX), None);
    assert!(
        PickBuffer::new(4, 3, vec![0; 11]).is_err(),
        "a short vector"
    );
    assert!(
        PickBuffer::new(u32::MAX, u32::MAX, Vec::new()).is_err(),
        "a size whose product overflows"
    );
}

/// The pick buffer moves out of the rasterizer without a copy, holds the frame's
/// facet ids, and a later render of the same rasterizer is whole again.
#[test]
fn a_taken_pick_buffer_is_the_frames_and_the_next_render_is_whole() {
    let mesh = unit_box_mesh();
    let camera = Camera::new(0.5, 0.3, 4.0, 42.0).expect("a fixed pose is a valid camera");
    let style = plain_style();
    let reference = render_square(&mesh, &camera, 24, &style);

    let mut rasterizer = render_square(&mesh, &camera, 24, &style);
    let taken = rasterizer.take_pick();
    assert_eq!(taken, reference.pick(), "the frame's own facet ids");
    assert!(taken.iter().any(|&id| id != 0));
    assert!(rasterizer.pick().is_empty(), "moved out, not copied");
    assert_eq!(rasterizer.pick_at(12, 12), None, "no facet while it is out");

    rasterizer.render(&mesh, &camera, &style);
    assert_eq!(
        rasterizer.pick(),
        reference.pick(),
        "the next render is whole"
    );
    assert_eq!(rasterizer.color(), reference.color());
}

// --- the orientation caption ----------------------------------------------------

#[test]
fn the_caption_follows_the_view_direction_not_the_panned_eye() {
    let pitch = 15.0_f32.to_radians();
    for pan in [0.8, -0.8, 0.0] {
        let camera = Camera::new(0.3, pitch, 5.0, 42.0)
            .expect("a fixed pose is a valid camera")
            .with_pan([0.0, pan]);
        assert_eq!(
            overlays::orientation_caption(&camera),
            "CROWN",
            "looking down onto the crown, panned {pan}"
        );
    }
    let below = Camera::new(0.3, -pitch, 5.0, 42.0)
        .expect("a fixed pose is a valid camera")
        .with_pan([0.0, 0.8]);
    assert_eq!(overlays::orientation_caption(&below), "PAVILION");
}

// --- the depth tolerance of the edges scales with the stone ----------------------
//
// It is pinned exactly by
// `tests_clip::the_edge_pixels_are_the_same_set_at_every_stone_scale`; the marker color from
// every side by `tests_marker::the_marker_tick_shows_through_the_stone_in_the_marker_color`.

// --- the pixel convention -------------------------------------------------------

#[test]
fn the_silhouette_is_symmetric_about_the_centre_pixel() {
    let rasterizer = render_square(
        &unit_box_mesh(),
        &Camera::new(0.0, 0.0, 5.0, 42.0).expect("a fixed pose is a valid camera"),
        64,
        &plain_style(),
    );
    let covered = |x: u32, y: u32| rasterizer.pick_at(x, y).is_some();
    let columns: Vec<u32> = (0..64)
        .filter(|&x| (0..64).any(|y| covered(x, y)))
        .collect();
    let rows: Vec<u32> = (0..64)
        .filter(|&y| (0..64).any(|x| covered(x, y)))
        .collect();
    let (first_x, last_x) = (columns[0], columns[columns.len() - 1]);
    let (first_y, last_y) = (rows[0], rows[rows.len() - 1]);
    // Pixel p is centred on the integer p, so the frame's centre ray goes through pixel 32.
    assert_eq!(first_x + last_x, 64, "columns {first_x}..={last_x}");
    assert_eq!(first_y + last_y, 64, "rows {first_y}..={last_y}");
}

// --- the orientation marker -----------------------------------------------------

#[test]
fn an_empty_mesh_draws_only_the_background() {
    let background = [1, 2, 3, 255];
    let style = SolidStyle {
        background,
        ..SolidStyle::default()
    };
    let rasterizer = render_square(
        &SolidMesh::default(),
        &Camera::new(0.3, 0.3, 5.0, 42.0).expect("a fixed pose is a valid camera"),
        32,
        &style,
    );
    assert!(
        rasterizer
            .color()
            .as_chunks::<4>()
            .0
            .iter()
            .all(|pixel| *pixel == background),
        "no marker or caption over an empty frame"
    );
}

// --- one shade per facet --------------------------------------------------------

/// The two facing pieces of one facet (`piece_normals = [Z, Z]`, no edge flags); with
/// `collinear_first` every ring starts with a point halfway along its first side, which the
/// simplified ring drops.
fn two_facing_pieces(collinear_first: bool) -> SolidMesh {
    let mut mesh = two_pieces_one_facet_mesh(true);
    mesh.piece_normals = Some(vec![DVec3::Z, DVec3::Z]);
    mesh.edge_visible = None;
    if collinear_first {
        for (_, ring) in &mut mesh.rings {
            let midpoint = (ring[0] + ring[1]) * 0.5;
            ring.insert(0, midpoint);
        }
    }
    mesh
}

/// Every piece of a facet takes the one shade computed at the facet's own shade point (the
/// centroid the mesh cache keeps), whatever vertex a ring starts with.
///
/// The camera is close and the rim term strong, so the shade differs by tens of bytes between
/// the first vertices of the two pieces (asserted first: a camera that shades the vertices
/// alike could not tell the rule from the old one). Fails when a piece is shaded at its own
/// first vertex (the pieces then differ), and when a ring with a collinear first vertex
/// (dropped by the simplification) takes another point than the facet centroid.
#[test]
fn all_pieces_of_one_facet_share_one_fill_color() {
    let camera = Camera::new(0.9, 0.2, 1.6, 42.0).expect("a fixed pose is a valid camera");
    let style = SolidStyle {
        rim_strength: 1.0,
        ..plain_style()
    };
    let size = 96_u32;
    let wide = 96.0_f32;
    for collinear_first in [false, true] {
        let mesh = two_facing_pieces(collinear_first);
        let shade_at =
            |point: Vec3| shading::shade(Vec3::Z, point, &camera, &style, style.base_color);
        let firsts = [mesh.rings[0].1[0].as_vec3(), mesh.rings[1].1[0].as_vec3()];
        assert_ne!(
            shade_at(firsts[0]),
            shade_at(firsts[1]),
            "fixture: the first vertices of the pieces shade differently"
        );
        let prepared = CachedMesh::build(mesh.clone(), 1).expect("a test mesh is tiny");
        let centroid = prepared.facet_centroids[0].expect("the facet has a centroid");
        let [red, green, blue] = shade_at(centroid);
        let expected = [red, green, blue, 255];
        let mut direct = SolidRasterizer::new(size, size);
        direct.render(&mesh, &camera, &style);
        let mut via_cache = SolidRasterizer::new(size, size);
        via_cache.render_prepared(&prepared, &camera, &style);
        for rasterizer in [&direct, &via_cache] {
            for piece_centre in [DVec3::new(-0.6, 0.0, 0.0), DVec3::new(0.6, 0.0, 0.0)] {
                let (x, y, _) =
                    project(&camera, piece_centre, wide, wide).expect("the piece is in front");
                let (x, y) = (
                    u32::try_from(crate::stroke::round_to_i32(x)).expect("inside the frame"),
                    u32::try_from(crate::stroke::round_to_i32(y)).expect("inside the frame"),
                );
                assert_eq!(rasterizer.pick_at(x, y), Some(0), "({x}, {y}) is a piece");
                assert_eq!(
                    pixel_at(rasterizer, x, y),
                    expected,
                    "collinear first vertex {collinear_first}: the piece at ({x}, {y}) is shaded \
                     at the facet centroid"
                );
            }
        }
    }
}

// --- the closed solid -----------------------------------------------------

#[test]
fn the_preform_tint_changes_colors_never_the_silhouette() {
    let camera = Camera::new(0.5, 0.4, 5.0, 42.0).expect("a fixed pose is a valid camera");
    let render_with = |tint_preform: bool| {
        render_square(
            &unit_box_mesh(),
            &camera,
            96,
            &SolidStyle {
                preform_facets: vec![true; 6],
                tint_preform,
                ..plain_style()
            },
        )
    };
    let tinted = render_with(true);
    let untinted = render_with(false);
    assert_eq!(
        tinted.pick(),
        untinted.pick(),
        "the same facets, pixel for pixel"
    );
    assert!(tinted.pick().iter().any(|&id| id != 0));
    assert_ne!(
        tinted.color(),
        untinted.color(),
        "the tint is the only difference"
    );
    // No pixel inside the silhouette is background: every covered pixel is opaque.
    assert!(
        untinted
            .pick()
            .iter()
            .zip(untinted.color().as_chunks::<4>().0)
            .all(|(&id, pixel)| id == 0 || pixel[3] == 255)
    );
}

// --- the transparent layer ------------------------------------------------

/// A transparent-layer render of the box seen from `+Z` with `style`'s flags.
fn layer_of(style: SolidStyle) -> SolidRasterizer {
    render_square(
        &unit_box_mesh(),
        &Camera::new(0.0, 0.0, 5.0, 42.0).expect("a fixed pose is a valid camera"),
        64,
        &SolidStyle {
            fill_mode: FillMode::Transparent,
            show_orientation_marker: false,
            ..style
        },
    )
}

#[test]
fn the_layer_is_opaque_exactly_at_edge_and_hatch_pixels() {
    let mut flagged = vec![false; 6];
    flagged[4] = true;
    let style = SolidStyle {
        flagged,
        ..SolidStyle::default()
    };
    let (edge, hatch) = (style.edge_color, style.hatch_color);
    let layer = layer_of(style);
    let (mut hatch_pixels, mut edge_pixels) = (0, 0);
    for y in 0..64_u32 {
        for x in 0..64_u32 {
            let pixel = pixel_at(&layer, x, y);
            let inside = layer.pick_at(x, y) == Some(4);
            let stripe = (x + y) % (HATCH_PERIOD * 2) < HATCH_PERIOD;
            if pixel[..3] == edge && pixel[3] == 255 {
                edge_pixels += 1;
            } else if inside && stripe {
                assert_eq!(pixel, [hatch[0], hatch[1], hatch[2], 255], "({x}, {y})");
                hatch_pixels += 1;
            } else {
                assert_eq!(pixel, [0, 0, 0, 0], "({x}, {y}) is neither edge nor hatch");
            }
        }
    }
    assert!(hatch_pixels > 50, "the flagged facet is hatched");
    assert!(edge_pixels > 50, "the outline is drawn");
}

#[test]
fn without_flagged_facets_the_layer_holds_edge_pixels_only() {
    let style = SolidStyle::default();
    let edge = style.edge_color;
    let layer = layer_of(style);
    let opaque = layer
        .color()
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|pixel| pixel[3] != 0)
        .inspect(|pixel| assert_eq!(pixel[..3], edge))
        .count();
    assert!(opaque > 50);
}

#[test]
fn a_selected_facet_adds_no_fill_pixel_to_the_layer() {
    let mut selected = vec![false; 6];
    selected[4] = true;
    let defaults = SolidStyle::default();
    let (edge, tint) = (defaults.edge_color, defaults.selected_color);
    let chosen = layer_of(SolidStyle {
        selected,
        ..defaults
    });
    // A selected outline is wider than the ordinary one (`EdgePass::width`), so the alpha of
    // the two layers differs along the edge. What the selection must not add is a fill: every
    // opaque pixel is an outline pixel in one of the two colors, and the interior of the
    // facet (every pixel at least three pixels from a pixel of another facet) stays clear.
    let mut interior = 0;
    for y in 0..64_u32 {
        for x in 0..64_u32 {
            let pixel = pixel_at(&chosen, x, y);
            if pixel[3] != 0 {
                assert!(
                    pixel[..3] == edge || pixel[..3] == tint,
                    "({x}, {y}) is opaque in neither outline color: {pixel:?}"
                );
            }
            let deep = chosen.pick_at(x, y) == Some(4)
                && (x.saturating_sub(3)..=(x + 3).min(63)).all(|nx| {
                    (y.saturating_sub(3)..=(y + 3).min(63))
                        .all(|ny| chosen.pick_at(nx, ny) == Some(4))
                });
            if deep {
                interior += 1;
                assert_eq!(
                    pixel[3], 0,
                    "({x}, {y}) inside the selected facet is filled"
                );
            }
        }
    }
    assert!(interior > 50, "the selected facet has an interior to check");
}

/// A bare mesh with more facets than an id can number is
/// refused with the typed error, and the frame it leaves is the empty background. A synthetic
/// facet id stands in for the count (no real mesh has billions of facets).
///
/// Fails while the bare-mesh entry point draws the blank frame and says nothing.
#[cfg(target_pointer_width = "64")]
#[test]
fn a_mesh_with_more_facets_than_an_id_can_number_is_refused_with_the_typed_error() {
    let mut mesh = SolidMesh::default();
    let last_id = usize::try_from(u32::MAX).expect("a 64 bit usize holds a u32");
    mesh.rings.push((last_id, Vec::new()));
    let style = SolidStyle {
        background: [9, 8, 7, 255],
        ..SolidStyle::default()
    };
    let camera = Camera::new(0.3, 0.3, 5.0, 42.0).expect("a fixed pose is a valid camera");
    let mut rasterizer = SolidRasterizer::new(8, 8);
    let refused = rasterizer.try_render(&mesh, &camera, &style);
    assert_eq!(
        refused,
        Err(crate::mesh_cache::FacetCountError {
            facets: last_id + 1
        })
    );
    assert!(
        rasterizer
            .color()
            .as_chunks::<4>()
            .0
            .iter()
            .all(|pixel| *pixel == [9, 8, 7, 255]),
        "the refused frame is the empty background"
    );
    assert!(
        rasterizer
            .try_render(&unit_box_mesh(), &camera, &style)
            .is_ok(),
        "a mesh of a few facets is drawn"
    );
}
