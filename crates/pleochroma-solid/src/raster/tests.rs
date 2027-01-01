//! Unit tests for [`SolidRasterizer`]'s coverage/depth ordering, pick buffer,
//! overlay styling, and (ignored) visual/timing smoke tests against real fixtures.

use super::*;
use glam::DVec3;
use pleochroma::{
    geometry::stone_metrics::{SolidMesh, SolidStatus, build_solid_mesh},
    optics::raytracer::Camera,
};

/// The "plain box" fixture of the `stone_metrics` tests: `x,z in [-1,1]`, `y in [-0.6,0.6]`,
/// six axis-aligned facets, indices `0..=5` (`+X, -X, +Y, -Y, +Z, -Z`).
pub(super) fn unit_box_mesh() -> SolidMesh {
    let planes = vec![
        (DVec3::X, 1.0),
        (DVec3::NEG_X, 1.0),
        (DVec3::Y, 0.6),
        (DVec3::NEG_Y, 0.6),
        (DVec3::Z, 1.0),
        (DVec3::NEG_Z, 1.0),
    ];
    match build_solid_mesh(&planes) {
        SolidStatus::Closed(mesh) => mesh,
        other => panic!("box fixture must close: {other:?}"),
    }
}

// The coverage, facet ids and depth of the box from `+Z` are in `tests_exact`
// (`unit_cube_renders_expected_coverage_and_depth_ordering`).

/// Two axis-facing quads at different depths (0 nearer/smaller, 1 farther/bigger),
/// built directly so the exact expected pixels are known.
pub(super) fn two_quads_mesh() -> SolidMesh {
    let mut mesh = SolidMesh::default();
    for (facet_id, z, half_extent) in [(0usize, 0.0f64, 0.5f64), (1usize, -2.0f64, 1.0f64)] {
        let normal = DVec3::new(0.0, 0.0, 1.0);
        let corners = [
            DVec3::new(-half_extent, -half_extent, z),
            DVec3::new(half_extent, -half_extent, z),
            DVec3::new(half_extent, half_extent, z),
            DVec3::new(-half_extent, half_extent, z),
        ];
        let base = u32::try_from(mesh.positions.len()).expect("a test mesh is tiny");
        for c in corners {
            mesh.positions.push(c);
            mesh.normals.push(normal);
            mesh.facet_id.push(facet_id);
        }
        mesh.indices
            .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
        mesh.rings.push((facet_id, corners.to_vec()));
    }
    mesh
}

/// Camera at `(0,0,5)` looking down `-Z`. Near quad's right edge projects to
/// `screen_x ~= 40.3`, far quad's to `~= 43.9`: `32` sees both (near wins),
/// `42` sees only the far quad, `60` sees neither.
pub(super) fn two_quads_camera() -> Camera {
    Camera::new(0.0, 0.0, 5.0, 42.0).expect("a fixed pose is a valid camera")
}

#[test]
fn a_facet_hidden_behind_another_never_paints() {
    let mesh = two_quads_mesh();
    let camera = two_quads_camera();
    let style = SolidStyle::default();
    let mut rasterizer = SolidRasterizer::new(64, 64);
    rasterizer.render(&mesh, &camera, &style);

    // Where both quads cover the same pixel, the nearer one (facet 0) must win.
    assert_eq!(rasterizer.pick_at(32, 32), Some(0));
}

#[test]
fn pick_buffer_returns_the_right_facet_id_at_known_pixels() {
    let mesh = two_quads_mesh();
    let camera = two_quads_camera();
    let style = SolidStyle::default();
    let mut rasterizer = SolidRasterizer::new(64, 64);
    rasterizer.render(&mesh, &camera, &style);

    assert_eq!(
        rasterizer.pick_at(32, 32),
        Some(0),
        "center: covered by both, near facet (0) wins"
    );
    assert_eq!(
        rasterizer.pick_at(42, 32),
        Some(1),
        "just outside the near quad's footprint, inside the far quad's"
    );
    assert_eq!(
        rasterizer.pick_at(60, 32),
        None,
        "outside both quads' footprints"
    );
}

/// The orientation marker (a bright line from the stone's centre along +x) is drawn over
/// the fill on the very row these pixels sit on, so the color tests turn it off.
#[test]
fn two_facet_mesh_with_two_colors_paints_two_different_fills() {
    let mesh = two_quads_mesh();
    let camera = two_quads_camera();
    let style = SolidStyle {
        facet_base_colors: vec![[220, 40, 40], [40, 220, 40]],
        show_orientation_marker: false,
        ..SolidStyle::default()
    };
    let mut rasterizer = SolidRasterizer::new(64, 64);
    rasterizer.render(&mesh, &camera, &style);

    assert_eq!(rasterizer.pick_at(32, 32), Some(0));
    assert_eq!(rasterizer.pick_at(42, 32), Some(1));

    let idx0 = ((32 * 64 + 32) * 4) as usize;
    let color = rasterizer.color();
    let color0 = [color[idx0], color[idx0 + 1], color[idx0 + 2]];
    let idx1 = ((32 * 64 + 42) * 4) as usize;
    let color1 = [color[idx1], color[idx1 + 1], color[idx1 + 2]];

    assert_ne!(
        color0, color1,
        "facets with different base colors must produce different fills"
    );
    // Facet 0 has reddish base color, facet 1 has greenish base color
    assert!(color0[0] > color0[1]);
    assert!(color1[1] > color1[0]);
}

#[test]
fn a_facet_index_past_the_end_of_facet_base_colors_falls_back_to_base_color() {
    let mesh = two_quads_mesh();
    let camera = two_quads_camera();
    let render_pixels = |style: &SolidStyle| {
        let mut rasterizer = SolidRasterizer::new(64, 64);
        rasterizer.render(&mesh, &camera, style);
        let pixel = |x: usize| {
            let i = (32 * 64 + x) * 4;
            let color = rasterizer.color();
            [color[i], color[i + 1], color[i + 2]]
        };
        (pixel(32), pixel(42))
    };

    // Only facet 0 has an entry; facet 1 is past the end of the vector.
    let (short_near, short_far) = render_pixels(&SolidStyle {
        facet_base_colors: vec![[220, 40, 40]],
        show_orientation_marker: false,
        ..SolidStyle::default()
    });
    let (plain_near, plain_far) = render_pixels(&SolidStyle {
        show_orientation_marker: false,
        ..SolidStyle::default()
    });
    assert_ne!(short_near, plain_near, "facet 0 must use its own color");
    assert_eq!(
        short_far, plain_far,
        "facet 1 is past the end and must be painted with base_color"
    );

    // The fallback is exactly the color an explicit entry of base_color gives.
    let base_color = SolidStyle::default().base_color;
    let (_, explicit_far) = render_pixels(&SolidStyle {
        facet_base_colors: vec![[220, 40, 40], base_color],
        show_orientation_marker: false,
        ..SolidStyle::default()
    });
    assert_eq!(short_far, explicit_far);
}

// `project` and `project_point` against `Camera::generate_ray`, the hatch and the selected
// tint are in `tests_exact`.

/// The unit box seen from an off-axis camera (`+Z`, id 4, and one side facet are
/// visible): returns the camera, the side facet's id, and the pixel at the middle of
/// the vertical edge the two facets share. With zero pitch that edge projects to an
/// exactly vertical screen line, so its middle pixel is on it whichever pass drew it.
pub(super) fn box_shared_edge() -> (Camera, usize, (i32, i32)) {
    let mesh = unit_box_mesh();
    let camera = Camera::new(0.5, 0.0, 5.0, 42.0).expect("a fixed pose is a valid camera");
    let mut probe = SolidRasterizer::new(128, 128);
    probe.render(
        &mesh,
        &camera,
        &SolidStyle {
            show_orientation_marker: false,
            ..SolidStyle::default()
        },
    );
    let side = usize::from(!probe.pick().contains(&1));
    assert!(probe.pick().contains(&5), "the +Z facet must be visible");
    assert!(
        probe.pick().contains(&(u32::from(side == 1) + 1)),
        "one of the side facets must be visible"
    );
    let x = if side == 0 { 1.0 } else { -1.0 };
    let (sx, sy, _) = geometry::project(&camera, DVec3::new(x, 0.0, 1.0), 128.0, 128.0)
        .expect("the edge midpoint is in front of the camera");
    let spot = (
        crate::stroke::round_to_i32(sx),
        crate::stroke::round_to_i32(sy),
    );
    (camera, side, spot)
}

/// Renders the unit box from [`box_shared_edge`]'s camera with `style`.
pub(super) fn render_box_edge(camera: &Camera, style: SolidStyle) -> SolidRasterizer {
    let mut rasterizer = SolidRasterizer::new(128, 128);
    rasterizer.render(
        &unit_box_mesh(),
        camera,
        &SolidStyle {
            show_orientation_marker: false,
            ..style
        },
    );
    rasterizer
}

/// Whether any pixel in the three columns around `(x, y)` is exactly `color`.
pub(super) fn edge_window_has(
    rasterizer: &SolidRasterizer,
    (x, y): (i32, i32),
    color: [u8; 3],
) -> bool {
    (x - 1..=x + 1).any(|column| {
        let row = usize::try_from(y).expect("the probe pixel is inside the frame");
        let column = usize::try_from(column).expect("the probe window is inside the frame");
        let index = (row * rasterizer.width() as usize + column) * 4;
        rasterizer.color()[index..index + 3] == color
    })
}

#[test]
fn provisional_facets_overpaint_a_shared_edge_against_a_selected_facet() {
    let (camera, side, spot) = box_shared_edge();
    let defaults = SolidStyle::default();
    for (selected_id, provisional_id) in [(4_usize, side), (side, 4_usize)] {
        let mut selected = vec![false; 6];
        selected[selected_id] = true;
        let rasterizer = render_box_edge(
            &camera,
            SolidStyle {
                selected,
                provisional: vec![u32::try_from(provisional_id).expect("a facet id")],
                ..SolidStyle::default()
            },
        );
        assert!(
            edge_window_has(&rasterizer, spot, defaults.provisional_color),
            "the provisional outline must own the shared edge (selected {selected_id})"
        );
        assert!(
            !edge_window_has(&rasterizer, spot, defaults.selected_color),
            "the selected outline must not survive on the shared edge (selected {selected_id})"
        );
    }
}

#[test]
fn moved_facets_are_outlined_but_lose_a_shared_edge_to_a_selected_facet() {
    let (camera, side, spot) = box_shared_edge();
    let defaults = SolidStyle::default();
    let lone = render_box_edge(
        &camera,
        SolidStyle {
            moved: vec![4],
            ..SolidStyle::default()
        },
    );
    assert!(
        edge_window_has(&lone, spot, defaults.moved_color),
        "a moved facet beside an ordinary one must show the moved outline"
    );
    for (selected_id, moved_id) in [(side, 4_usize), (4_usize, side)] {
        let mut selected = vec![false; 6];
        selected[selected_id] = true;
        let rasterizer = render_box_edge(
            &camera,
            SolidStyle {
                selected,
                moved: vec![u32::try_from(moved_id).expect("a facet id")],
                ..SolidStyle::default()
            },
        );
        assert!(
            edge_window_has(&rasterizer, spot, defaults.selected_color),
            "the selected outline must own the shared edge (selected {selected_id})"
        );
        assert!(
            !edge_window_has(&rasterizer, spot, defaults.moved_color),
            "the moved outline must lose the shared edge (selected {selected_id})"
        );
    }
}

#[test]
fn provisional_and_moved_colors_have_their_documented_defaults() {
    let style = SolidStyle::default();
    assert_eq!(style.provisional_color, [74, 222, 128]);
    assert_eq!(style.moved_color, [251, 146, 60]);
    assert!(style.provisional.is_empty() && style.moved.is_empty());
}

// The preform tint (`preform_facets_are_tinted_and_never_hidden`) is in `tests_exact`.

#[test]
fn a_big_enough_facet_label_changes_the_rendered_pixels() {
    let mesh = unit_box_mesh();
    // A 128 px frame and a closer camera on purpose: `draw_facet_labels` skips
    // any facet whose projected span is under `MIN_LABEL_SPAN` (26 px), and in a
    // smaller frame or at distance 5 this box lands under it, so the label would be
    // skipped by design and the assertion below would prove nothing.
    let camera = Camera::new(0.0, 0.0, 4.0, 42.0).expect("a fixed pose is a valid camera");
    let mut plain = SolidRasterizer::new(128, 128);
    plain.render(
        &mesh,
        &camera,
        &SolidStyle {
            show_orientation_marker: false,
            ..SolidStyle::default()
        },
    );
    // Label the facet that covers the frame centre. A fixed id can be edge-on
    // at this pose, where its span is under `MIN_LABEL_SPAN` and
    // `draw_facet_labels` skips it by design.
    let visible = plain
        .pick_at(64, 64)
        .expect("the box must paint the frame centre") as usize;
    let mut labels = vec![String::new(); 6];
    labels[visible] = "T".to_string();

    let mut labeled = SolidRasterizer::new(128, 128);
    labeled.render(
        &mesh,
        &camera,
        &SolidStyle {
            facet_labels: labels,
            show_orientation_marker: false,
            ..SolidStyle::default()
        },
    );

    // The label sits at the projected centroid of its facet, centred as the text module centres
    // it, in the color `label_text_color` picks for the fill under it. The expected ink is
    // drawn here on a blank canvas, independently of the rasterizer's own label pass.
    let centroid = project(&camera, DVec3::new(0.0, 0.0, 1.0), 128.0, 128.0)
        .expect("the centre of the +Z face is in front of the camera");
    let mut text = crate::text::Typesetter::new().expect("the fonts open");
    let run = text.shape("T", crate::text::TextRole::FacetLabel, 1.0);
    let pen = crate::text::centred_pen(&run, centroid.0, centroid.1);
    let (left, top, right, bottom) = crate::text::box_at(&run, pen);
    let fill = {
        let at = (64 * 128 + 64) * 4;
        [
            plain.color()[at],
            plain.color()[at + 1],
            plain.color()[at + 2],
        ]
    };
    let text_color = shading::label_text_color(fill, SolidStyle::default().edge_color);
    let mut canvas = vec![0_u8; 128 * 128 * 4];
    text.draw(&run, &mut canvas, (128, 128), pen, text_color, None);
    let lit = canvas
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|pixel| **pixel != [0, 0, 0, 0])
        .count();
    assert!(lit > 3, "the glyph T lights {lit} pixels");

    let mut changed = 0_usize;
    for (index, (a, b)) in plain
        .color()
        .as_chunks::<4>()
        .0
        .iter()
        .zip(labeled.color().as_chunks::<4>().0)
        .enumerate()
    {
        if a == b {
            continue;
        }
        changed += 1;
        let (x, y) = (
            super::tests_exact::fl(u32::try_from(index % 128).expect("small")),
            super::tests_exact::fl(u32::try_from(index / 128).expect("small")),
        );
        assert!(
            x >= left && x <= right && y >= top && y <= bottom,
            "pixel ({x}, {y}) differs outside the label's box {left}..{right} x {top}..{bottom}"
        );
    }
    assert!(
        changed >= lit,
        "the label changes {changed} pixels, the glyph lights {lit}"
    );
}

// The marker's three elements (`orientation_marker_draws_a_crown_pavilion_label_and_can_be_turned_off`)
// are in `tests_exact`.

/// A bottom caption with an inset of N raster pixels is drawn wholly above `height - N`:
/// the bottom N rows hold no marker pixel, and the caption does appear just above them.
#[test]
fn bottom_caption_inset_keeps_the_caption_out_of_the_covered_rows() {
    const SIZE: u32 = 400;
    const INSET: u32 = 100;
    let mesh = unit_box_mesh();
    let camera = Camera::new(0.0, 0.6, 5.0, 42.0).expect("a fixed pose is a valid camera");

    let mut bare = SolidRasterizer::new(SIZE, SIZE);
    bare.render(
        &mesh,
        &camera,
        &SolidStyle {
            show_orientation_marker: false,
            ..SolidStyle::viewport()
        },
    );
    let mut inset = SolidRasterizer::new(SIZE, SIZE);
    inset.render(
        &mesh,
        &camera,
        &SolidStyle {
            orientation_caption_bottom_inset: Some(INSET),
            ..SolidStyle::viewport()
        },
    );

    // The marker's own pixels: everything that differs from the same render without it.
    let row_bytes = SIZE as usize * 4;
    let marker_in_rows = |rows: std::ops::Range<u32>| {
        rows.filter(|&row| {
            let start = row as usize * row_bytes;
            inset.color()[start..start + row_bytes] != bare.color()[start..start + row_bytes]
        })
        .count()
    };
    assert_eq!(
        marker_in_rows(SIZE - INSET..SIZE),
        0,
        "no caption pixel may land in the bottom {INSET} rows"
    );
    assert!(
        marker_in_rows(SIZE - INSET - 24..SIZE - INSET) > 0,
        "the caption must be drawn, just above the covered rows"
    );
}
