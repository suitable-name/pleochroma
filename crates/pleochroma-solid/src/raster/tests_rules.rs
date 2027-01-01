//! Rules of the Solid raster that no other test pinned: degenerate and reused
//! frames, resize, coverage and depth against an independent ray cast, a facet whose corners lie
//! far off screen, the highlight passes, labels that must be skipped, and the marker's caption
//! and its tip behind the camera.

use super::{
    tests::{
        box_shared_edge, edge_window_has, render_box_edge, two_quads_camera, two_quads_mesh,
        unit_box_mesh,
    },
    tests_concave::two_pieces_one_facet_mesh,
    tests_exact::{assert_matches_cast, cast_grid, no_marker},
    tests_fixes::pixel_at,
    *,
};
use crate::{
    mesh_cache::CachedMesh,
    text::{TextRole, Typesetter, box_at},
};
use glam::DVec3;
use pleochroma::{geometry::stone_metrics::SolidMesh, optics::raytracer::Camera};

/// Asserts that two rasterizers hold the same frame, buffer by buffer.
fn assert_same_frame(reused: &SolidRasterizer, fresh: &SolidRasterizer, what: &str) {
    assert_eq!(reused.color(), fresh.color(), "{what}: color");
    assert_eq!(reused.pick(), fresh.pick(), "{what}: pick");
    assert_eq!(reused.depth(), fresh.depth(), "{what}: depth");
}

/// A `width x height` frame of `mesh`, drawn by a rasterizer that has never drawn before.
fn fresh_frame(
    mesh: &SolidMesh,
    camera: &Camera,
    (width, height): (u32, u32),
    style: &SolidStyle,
) -> SolidRasterizer {
    let mut raster = SolidRasterizer::new(width, height);
    raster.render(mesh, camera, style);
    raster
}

/// A frame with no pixels renders nothing, whatever the style asks for, and a `1 x 1` frame
/// renders its one pixel.
///
/// The eye is `0.2` in front of the `+Z` face, so the one pixel's ray (the frame's top-left
/// corner, `fov_tan * 0.2` off the axis) lands inside the face; the ray cast confirms it. Fails
/// when a zero dimension reaches a division or an index (a panic), when the empty frame holds
/// pixels, or when the `1 x 1` frame is left unpainted.
#[test]
fn a_zero_sized_raster_renders_nothing_and_a_1x1_raster_renders_its_pixel() {
    let busy = SolidStyle {
        facet_labels: vec!["1".to_string(); 6],
        hovered: Some(4),
        ..SolidStyle::default()
    };
    let camera = Camera::new(0.0, 0.0, 5.0, 42.0).expect("a fixed pose is a valid camera");
    for (width, height) in [(0, 0), (0, 7), (7, 0)] {
        let mut raster = SolidRasterizer::new(width, height);
        raster.render(&unit_box_mesh(), &camera, &busy);
        assert_eq!(
            (
                raster.color().len(),
                raster.pick().len(),
                raster.depth().len()
            ),
            (0, 0, 0)
        );
        assert_eq!(raster.pick_at(0, 0), None);
        let mut layer = SolidRasterizer::new(3, 3);
        layer
            .draw_edge_layer(&raster, &busy)
            .expect("an empty source is a size every raster accepts");
        assert_eq!(
            layer.color().len(),
            0,
            "the edge layer of an empty frame is empty"
        );
    }

    let close = Camera::new(0.0, 0.0, 1.2, 42.0).expect("a fixed pose is a valid camera");
    let grid = cast_grid(&close, 1, 1);
    assert_eq!(
        grid.cells[0].certain_facet(),
        Some(4),
        "fixture: the ray hits the +Z face"
    );
    let raster = fresh_frame(&unit_box_mesh(), &close, (1, 1), &no_marker());
    assert_matches_cast(&raster, &grid);
    assert_eq!(raster.pick_at(0, 0), Some(4));
    assert_eq!(raster.color()[3], 255, "the pixel is painted");
    assert!(raster.depth()[0].is_finite());
}

/// A resize to the same size keeps the frame, a new size starts a cleared frame of that size,
/// a refused size leaves an empty one, and the rasterizer draws again afterwards.
///
/// Fails when `resize` reallocates needlessly, keeps stale pixels or depth of the old size, or
/// leaves the buffers in different sizes.
#[test]
fn resize_discards_the_old_frame_only_when_the_size_changes() {
    let (mesh, camera, style) = (
        unit_box_mesh(),
        Camera::new(0.5, 0.3, 4.0, 42.0).expect("a fixed pose is a valid camera"),
        no_marker(),
    );
    let mut raster = fresh_frame(&mesh, &camera, (16, 16), &style);
    let before = raster.clone();
    assert!(
        before.pick().iter().any(|&tag| tag != 0),
        "fixture: the frame has a stone"
    );
    raster.resize(16, 16).expect("a small size");
    assert_same_frame(&raster, &before, "same size");

    raster.resize(24, 12).expect("a small size");
    assert_eq!((raster.width(), raster.height()), (24, 12));
    assert_eq!(
        (
            raster.color().len(),
            raster.pick().len(),
            raster.depth().len()
        ),
        (24 * 12 * 4, 24 * 12, 24 * 12)
    );
    assert!(
        raster.color().iter().all(|&byte| byte == 0),
        "no stale color"
    );
    assert!(raster.pick().iter().all(|&tag| tag == 0), "no stale pick");
    assert!(
        raster.depth().iter().all(|depth| depth.is_infinite()),
        "no stale depth"
    );
    raster.render(&mesh, &camera, &style);
    assert_same_frame(
        &raster,
        &fresh_frame(&mesh, &camera, (24, 12), &style),
        "after resize",
    );

    assert_eq!(
        raster.resize(u32::MAX, u32::MAX),
        Err(FrameSizeError {
            width: u32::MAX,
            height: u32::MAX
        }),
        "a refused size is reported, not swallowed"
    );
    assert_eq!(
        (raster.width(), raster.height()),
        (0, 0),
        "a refused size is empty"
    );
    raster.resize(8, 8).expect("a small size");
    raster.render(&mesh, &camera, &style);
    assert_same_frame(
        &raster,
        &fresh_frame(&mesh, &camera, (8, 8), &style),
        "after a refusal",
    );
}

/// One rasterizer reused across different sizes, meshes (planar, then concave pieces) and
/// styles draws every frame like a fresh one.
///
/// Fails when the scratch buffers (rings, labels, classes, edge lists) keep anything of an
/// earlier frame.
#[test]
fn one_rasterizer_reused_across_different_frames_draws_like_a_fresh_one() {
    let mut reused = SolidRasterizer::new(64, 64);
    let box_camera = Camera::new(0.5, 0.3, 4.0, 42.0).expect("a fixed pose is a valid camera");
    reused.render(&unit_box_mesh(), &box_camera, &SolidStyle::default());

    reused.resize(40, 30).expect("a small size");
    let quads = SolidStyle {
        hovered: Some(1),
        ..SolidStyle::default()
    };
    reused.render(&two_quads_mesh(), &two_quads_camera(), &quads);
    let expected = fresh_frame(&two_quads_mesh(), &two_quads_camera(), (40, 30), &quads);
    assert_same_frame(&reused, &expected, "two quads after a box");

    let pieces = two_pieces_one_facet_mesh(true);
    reused.render(&pieces, &two_quads_camera(), &SolidStyle::default());
    let expected = fresh_frame(
        &pieces,
        &two_quads_camera(),
        (40, 30),
        &SolidStyle::default(),
    );
    assert_same_frame(&reused, &expected, "concave pieces after planar quads");

    let selected = SolidStyle {
        selected: vec![true; 6],
        ..SolidStyle::default()
    };
    reused.render(&unit_box_mesh(), &box_camera, &selected);
    let expected = fresh_frame(&unit_box_mesh(), &box_camera, (40, 30), &selected);
    assert_same_frame(&reused, &expected, "the box again");
}

/// The box agrees with an independent ray cast on every pixel, for several poses and frames.
///
/// Every pixel the rays put on one facet carries that facet and the analytic depth, every
/// pixel they miss is background, so no pixel between two facets is left unfilled or filled
/// by a facet the rays do not see there. The set of facets seen is the cast's. Fails on a gap
/// or a stray pixel along a shared edge, a wrong facet id, or a depth off the facet's plane.
#[test]
fn the_box_matches_an_independent_ray_cast_on_every_pixel() {
    let cameras = [
        Camera::new(0.5, 0.3, 4.0, 42.0).expect("a fixed pose is a valid camera"),
        Camera::new(-2.0, -0.7, 2.5, 42.0).expect("a fixed pose is a valid camera"),
        // At distance 3 the top face alone fills every frame (checked by an independent cast),
        // so the eye sits further out to see the top and two sides.
        Camera::new(2.4, 0.6, 5.0, 42.0).expect("a fixed pose is a valid camera"),
        Camera::new(3.5, -0.2, 6.0, 42.0).expect("a fixed pose is a valid camera"),
    ];
    for camera in &cameras {
        for (width, height) in [(64_u32, 64_u32), (97, 53), (40, 120)] {
            let raster = fresh_frame(&unit_box_mesh(), camera, (width, height), &no_marker());
            let grid = cast_grid(camera, width, height);
            let (certain, _) = assert_matches_cast(&raster, &grid);
            assert!(
                certain > 100,
                "{certain} certain pixels in {width} x {height}"
            );
            let seen_by_cast = grid.cells.iter().fold(0_u8, |bits, cell| {
                bits | cell.certain_facet().map_or(0, |f| 1 << f)
            });
            let seen_by_pick = raster
                .pick()
                .iter()
                .filter_map(|&tag| tag.checked_sub(1))
                .fold(0_u8, |bits, facet| bits | (1 << facet));
            assert_eq!(seen_by_pick, seen_by_cast, "the visible facets");
            assert!(
                seen_by_cast.count_ones() >= 2,
                "an oblique camera sees two or more faces"
            );
        }
    }
}

/// A facet whose corners lie tens of thousands of pixels off screen fills the frame and draws
/// no stray edge.
///
/// The eye is `0.0015` in front of the `+Z` face (past the near plane `1e-3`, so the face is not
/// clipped), which puts its corners about `50 000` px away and its four edges far outside the
/// frame. Fails when a long edge is not clipped to the image (stray lines, a hang or a panic) or
/// when the fill of such a polygon leaves holes.
#[test]
fn a_facet_with_far_off_screen_corners_fills_the_frame_without_edges() {
    let camera = Camera::new(0.0, 0.0, 1.0015, 42.0).expect("a fixed pose is a valid camera");
    let raster = fresh_frame(&unit_box_mesh(), &camera, (64, 64), &no_marker());
    assert!(
        raster.pick().iter().all(|&tag| tag == 5),
        "the +Z face is on every pixel"
    );
    assert!(
        raster
            .depth()
            .iter()
            .all(|&depth| depth > 0.001 && depth < 0.002),
        "every depth is the face's 0.0015"
    );
    let first = pixel_at(&raster, 0, 0);
    assert_eq!(first[3], 255);
    for y in 0..64 {
        for x in 0..64 {
            assert_eq!(pixel_at(&raster, x, y), first, "({x}, {y}) is edge or hole");
        }
    }
}

/// The hovered, exact-facet and multi-selected highlights each outline their facet in their own
/// color, and the exact facet wins a shared edge against a hover.
///
/// Fails when a pass is not drawn, uses another pass's color, or is overpainted by a weaker one.
#[test]
fn the_hovered_selected_facet_and_multi_selected_passes_outline_in_their_colors() {
    let (camera, side, spot) = box_shared_edge();
    let defaults = SolidStyle::default();
    for (name, style, color) in [
        (
            "hovered",
            SolidStyle {
                hovered: Some(4),
                ..SolidStyle::default()
            },
            defaults.hover_color,
        ),
        (
            "selected facet",
            SolidStyle {
                selected_facet: Some(4),
                ..SolidStyle::default()
            },
            defaults.selected_facet_color,
        ),
        (
            "multi-selected",
            SolidStyle {
                multi_selected: vec![4],
                ..SolidStyle::default()
            },
            defaults.multi_selected_color,
        ),
    ] {
        let raster = render_box_edge(&camera, style);
        assert!(edge_window_has(&raster, spot, color), "the {name} outline");
    }

    let both = render_box_edge(
        &camera,
        SolidStyle {
            hovered: Some(u32::try_from(side).expect("a facet id")),
            selected_facet: Some(4),
            ..SolidStyle::default()
        },
    );
    assert!(edge_window_has(&both, spot, defaults.selected_facet_color));
    assert!(
        !edge_window_has(&both, spot, defaults.hover_color),
        "the exact facet's outline owns the edge it shares with the hovered one"
    );
}

/// A two-quad frame (`size x size`) with `labels` for facets 0 (near) and 1 (far).
pub(super) fn labeled_quads(size: u32, labels: [&str; 2]) -> SolidRasterizer {
    let style = SolidStyle {
        facet_labels: labels.iter().map(ToString::to_string).collect(),
        ..no_marker()
    };
    fresh_frame(&two_quads_mesh(), &two_quads_camera(), (size, size), &style)
}

/// A label is skipped when its facet is occluded at its own centroid or is too small.
///
/// The far quad (half extent `1` at depth `7`) and the near one (`0.5` at depth `5`) span
/// `size * half / (depth * fov_tan)` pixels, which is over [`MIN_LABEL_SPAN`] at `400 px` for
/// both and under it for the near one at `64 px`. The near label is drawn at `400 px` (the
/// control); the far label shares its centroid but loses the depth test there; the small
/// near facet gets none. Fails when the occlusion test or the size threshold is dropped.
#[test]
fn a_label_is_skipped_when_its_facet_is_occluded_or_too_small() {
    let fov_tan = two_quads_camera().fov_tan;
    let span = |size: f32, half: f32, depth: f32| size * half / (depth * fov_tan);
    assert!(
        span(400.0, 1.0, 7.0) >= MIN_LABEL_SPAN,
        "fixture: the far quad is big enough"
    );
    assert!(
        span(400.0, 0.5, 5.0) >= MIN_LABEL_SPAN,
        "fixture: the near quad is big enough"
    );
    assert!(
        span(64.0, 0.5, 5.0) < MIN_LABEL_SPAN,
        "fixture: the near quad is small at 64 px"
    );

    let blank = labeled_quads(400, ["", ""]);
    assert_ne!(
        blank.color(),
        labeled_quads(400, ["M", ""]).color(),
        "control: a big enough, visible facet is labelled"
    );
    assert_eq!(
        blank.pick_at(200, 200),
        Some(0),
        "fixture: the near quad covers the far one's centroid"
    );
    assert_eq!(
        blank.color(),
        labeled_quads(400, ["", "M"]).color(),
        "an occluded facet gets no label"
    );
    assert_eq!(
        labeled_quads(64, ["", ""]).color(),
        labeled_quads(64, ["M", ""]).color(),
        "a facet under the minimum span gets no label"
    );
}

/// The caption is the word for the side the camera looks at, at the top-left corner.
///
/// The expected pixels are the same word drawn by the shared text routine on a blank canvas with
/// its ink box starting at `(8, 8)` in the marker color; the stone is far from the corner. Fails
/// when the caption moves, takes another color, or names the wrong side (`PAVILION` from below).
#[test]
fn the_caption_is_the_word_of_the_side_at_the_top_left_corner() {
    const SIZE: u32 = 200;
    let marker = SolidStyle::default().marker_color;
    let mut text = Typesetter::new().expect("the fonts open");
    for (pitch, word) in [(0.6_f32, "CROWN"), (-0.6, "PAVILION")] {
        let camera = Camera::new(0.0, pitch, 12.0, 42.0).expect("a fixed pose is a valid camera");
        assert_eq!(overlays::orientation_caption(&camera), word);
        let raster = fresh_frame(
            &unit_box_mesh(),
            &camera,
            (SIZE, SIZE),
            &SolidStyle::default(),
        );
        let run = text.shape(word, TextRole::SideCaption, 1.0);
        let pen = ((8.0 - run.ink.left).round(), (8.0 + run.cap_height).round());
        assert!(
            (pen.0 + run.ink.left - 8.0).abs() <= 0.5,
            "{word}: the ink starts at x = 8"
        );
        assert!(
            (pen.1 - run.cap_height - 8.0).abs() <= 0.5,
            "{word}: the capitals start at y = 8"
        );
        let mut canvas = vec![0_u8; 200 * 200 * 4];
        text.draw(&run, &mut canvas, (SIZE, SIZE), pen, marker, None);
        let (_, _, right, bottom) = box_at(&run, pen);
        let (columns, rows) = (
            u32::try_from(crate::ceil_to_i32(right)).expect("on the canvas") + 8,
            u32::try_from(crate::ceil_to_i32(bottom)).expect("on the canvas") + 8,
        );
        let mut lit = 0;
        for y in 0..rows {
            for x in 0..columns {
                let at = usize::try_from(y * SIZE + x).expect("small") * 4;
                let expected = [canvas[at], canvas[at + 1], canvas[at + 2], canvas[at + 3]];
                assert_eq!(
                    pixel_at(&raster, x, y),
                    expected,
                    "{word}: pixel ({x}, {y})"
                );
                lit += usize::from(expected[3] != 0);
            }
        }
        assert!(lit >= word.len() * 4, "{word}: the glyphs lit {lit} px");
    }
}

/// A marker tip behind the camera draws no tick and no label; only the caption remains.
///
/// The eye is `1.5` out on `+X`, the tip `1.25 * sqrt(2)` out: behind the camera plane, so its
/// projection is refused and the origin-to-tip line cannot be drawn. Fails when the tip is
/// projected anyway (a long stray line), or when the missing tick takes the caption with it.
#[test]
fn a_marker_tip_behind_the_camera_draws_neither_tick_nor_label() {
    const SIZE: u32 = 64;
    let camera = [std::f32::consts::FRAC_PI_2, -std::f32::consts::FRAC_PI_2]
        .into_iter()
        .map(|yaw| Camera::new(yaw, 0.0, 1.5, 42.0).expect("a fixed pose is a valid camera"))
        .find(|camera| camera.origin.x > 1.0)
        .expect("one of the two yaws puts the eye on +X");
    let radius = CachedMesh::from_mesh(unit_box_mesh())
        .expect("a test mesh is tiny")
        .marker_radius();
    let tip = DVec3::new(radius * 1.25, 0.0, 0.0);
    assert!(
        geometry::view_space(&camera, tip).z <= 0.0,
        "fixture: the tip is behind the eye"
    );
    assert!(
        geometry::view_space(&camera, DVec3::ZERO).z > 0.0,
        "fixture: the centre is not"
    );

    let with = fresh_frame(
        &unit_box_mesh(),
        &camera,
        (SIZE, SIZE),
        &SolidStyle::default(),
    );
    let without = fresh_frame(&unit_box_mesh(), &camera, (SIZE, SIZE), &no_marker());
    let mut text = Typesetter::new().expect("the fonts open");
    let run = text.shape("CROWN", TextRole::SideCaption, 1.0);
    let pen = ((8.0 - run.ink.left).round(), (8.0 + run.cap_height).round());
    let (left, top, right, bottom) = box_at(&run, pen);
    let columns = u32::try_from(crate::floor_to_i32(left)).expect("on the canvas")
        ..u32::try_from(crate::ceil_to_i32(right)).expect("on the canvas");
    let rows = u32::try_from(crate::floor_to_i32(top)).expect("on the canvas")
        ..u32::try_from(crate::ceil_to_i32(bottom)).expect("on the canvas");
    let mut differing = 0;
    for y in 0..SIZE {
        for x in 0..SIZE {
            if pixel_at(&with, x, y) == pixel_at(&without, x, y) {
                continue;
            }
            differing += 1;
            assert!(
                columns.contains(&x) && rows.contains(&y),
                "pixel ({x}, {y}) is outside the caption"
            );
        }
    }
    assert!(differing >= 5, "the caption is still drawn: {differing} px");
}
