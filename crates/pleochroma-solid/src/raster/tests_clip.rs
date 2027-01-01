//! The near-plane clip and the stone scale, seen in the rendered frame: a
//! facet cut by the camera plane agrees with an independent ray cast, the edge the clip creates
//! is never stroked, and the edges are the same pixels whatever the size of the design.

use super::{
    tests::unit_box_mesh,
    tests_exact::{assert_matches_cast, cast_grid, edge_mask, no_marker},
    tests_fixes::render_square,
    *,
};
use glam::DVec3;
use pleochroma::{
    geometry::stone_metrics::{SolidMesh, SolidStatus, build_solid_mesh},
    optics::raytracer::Camera,
};

/// The box seen from a camera whose plane cuts the `+Z` facet (the eye is at `(0.9, 0, 1.05)`,
/// outside the box, and the facet's corner `(1, y, 1)` lies behind the camera plane) matches
/// the ray cast on every pixel: the facet, and the depth of the clipped facet's plane, which
/// the fit anchors on corners that the clip left a tiny depth from the camera.
///
/// Fails when the clipped facet is dropped, takes another facet's id, or has a depth plane
/// that is off from the analytic depth by more than the rounding of `f32` (an ill-conditioned
/// fit anchored on a clipped corner).
#[test]
fn a_facet_cut_by_the_camera_plane_matches_the_ray_cast_in_facet_and_depth() {
    let distance = 0.9_f32.hypot(1.05);
    let camera = Camera::new(0.9_f32.atan2(1.05), 0.0, distance, 42.0)
        .expect("a fixed pose is a valid camera");
    assert!(
        geometry::view_space(&camera, DVec3::new(1.0, 0.0, 1.0)).z < 0.0,
        "fixture: the corner is behind the camera plane"
    );
    let raster = render_square(&unit_box_mesh(), &camera, 128, &no_marker());
    let grid = cast_grid(&camera, 128, 128);
    let (certain, _mixed) = assert_matches_cast(&raster, &grid);
    let on_cut_facet = raster.pick().iter().filter(|&&tag| tag == 5).count();
    assert!(
        on_cut_facet > 500,
        "the clipped +Z facet fills much of the frame, got {on_cut_facet} px"
    );
    assert!(
        certain > 500,
        "the ray cast is sure of {certain} pixels: the comparison has pixels to check"
    );
}

/// A facet in a plane that passes `0.0003` in front of the eye, tilted `80` degrees: the clip
/// at the near plane leaves an edge that crosses the picture. The quad `x` in `-10..10` runs
/// from the plane's point on the eye's level out to a far edge `1.5` below it.
fn near_plane_slab() -> (SolidMesh, f64, f64) {
    let (h, t, far) = (0.0003_f64, 5.7_f64, 1.5_f64);
    let near_z = 1.0 - h;
    let far_z = 1.0 - (t.mul_add(far, h));
    let corners = vec![
        DVec3::new(-10.0, 0.0, near_z),
        DVec3::new(10.0, 0.0, near_z),
        DVec3::new(10.0, -far, far_z),
        DVec3::new(-10.0, -far, far_z),
    ];
    let normal = DVec3::new(0.0, -t, 1.0).normalize();
    let mut mesh = SolidMesh::default();
    for &corner in &corners {
        mesh.positions.push(corner);
        mesh.normals.push(normal);
        mesh.facet_id.push(0);
    }
    mesh.indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
    mesh.rings.push((0, corners));
    (mesh, h, t)
}

/// The edge the near-plane clip creates is not a facet edge and is not stroked, in the
/// rendered frame; the facet's real far edge is, and the fill carries the analytic depth.
///
/// The eye is at `(0, 0, 1)` looking down `-Z`. The slab's near part lies behind the near
/// plane, so the clip line crosses the picture a few rows above the far edge. Fails when the
/// clip edge is stroked (edge-colored pixels in the first rows of the band), when the far edge
/// is not drawn, or when the band's depth is not `h / (1 + t v)` along the middle column.
#[test]
fn the_edge_the_near_plane_creates_is_not_stroked_in_the_frame() {
    const SIZE: u32 = 128;
    let (mesh, h, t) = near_plane_slab();
    let camera = Camera::new(0.0, 0.0, 1.0, 42.0).expect("a fixed pose is a valid camera");
    let edge = [255, 0, 255];
    let style = SolidStyle {
        edge_color: edge,
        ..no_marker()
    };
    let raster = render_square(&mesh, &camera, SIZE, &style);
    let column = |x: u32| -> Vec<u32> {
        (0..SIZE)
            .map(|y| raster.pick()[(y * SIZE + x) as usize])
            .collect()
    };
    let middle = column(SIZE / 2);
    let top = middle
        .iter()
        .position(|&tag| tag != 0)
        .expect("the slab paints the middle column");
    let bottom = middle
        .iter()
        .rposition(|&tag| tag != 0)
        .expect("the slab paints the middle column");
    assert!(bottom >= top + 6, "the band is rows {top}..={bottom}");
    let is_edge = |x: u32, y: usize| {
        let at = (y * SIZE as usize + x as usize) * 4;
        raster.color()[at..at + 3] == edge
    };
    let in_rows = |from: usize, to: usize| (from..=to).any(|y| (0..SIZE).any(|x| is_edge(x, y)));
    assert!(
        !in_rows(top, top + 2),
        "the clip edge of rows {top}.. must not be stroked"
    );
    assert!(
        in_rows(bottom - 1, bottom + 1),
        "the far edge near row {bottom} is stroked"
    );
    // The depth along the middle column: a ray at view height v meets the plane where
    // a = h / (1 + t v) (the plane is `a = h - t y` and `y = v a`).
    let tan = f64::from(camera.fov_tan);
    for row in top + 2..bottom - 1 {
        let v = (0.5 - f64::from(u32::try_from(row).expect("small")) / f64::from(SIZE)) * 2.0 * tan;
        let analytic = h / t.mul_add(v, 1.0);
        let depth = f64::from(raster.depth()[row * SIZE as usize + (SIZE / 2) as usize]);
        assert!(
            (depth - analytic).abs() <= 2e-3 * analytic,
            "row {row}: depth {depth} against the analytic {analytic}"
        );
    }
}

/// A stone whose facets are all at 45 degrees (a square bipyramid), `scale` times the size
/// with every plane at distance `scale`.
fn bipyramid(scale: f64) -> SolidMesh {
    let h = std::f64::consts::FRAC_1_SQRT_2;
    let mut planes = Vec::new();
    for sign in [1.0, -1.0] {
        planes.push((DVec3::new(h, sign * h, 0.0), scale));
        planes.push((DVec3::new(-h, sign * h, 0.0), scale));
        planes.push((DVec3::new(0.0, sign * h, h), scale));
        planes.push((DVec3::new(0.0, sign * h, -h), scale));
    }
    match build_solid_mesh(&planes) {
        SolidStatus::Closed(mesh) => mesh,
        other => panic!("bipyramid fixture must close: {other:?}"),
    }
}

/// The edge pixels of a stone with 45 degree facets are the same set at a scale of 1, 16 and
/// 1/64 with the camera distance scaled alike (powers of two, so the picture is the same to the
/// last bit), and the set is not empty.
///
/// Fails when the edge depth slack is an absolute world distance: the large stone then shows
/// dotted edges and the small one the edges of the back through its front.
#[test]
fn the_edge_pixels_are_the_same_set_at_every_stone_scale() {
    let style = no_marker();
    let masks: Vec<Vec<bool>> = [1.0_f32, 16.0, 1.0 / 64.0]
        .into_iter()
        .map(|scale| {
            let camera =
                Camera::new(0.6, 0.5, 6.0 * scale, 42.0).expect("a fixed pose is a valid camera");
            edge_mask(&bipyramid(f64::from(scale)), &camera, (192, 192), &style)
        })
        .collect();
    let edge_pixels = masks[0].iter().filter(|&&edge| edge).count();
    assert!(
        edge_pixels > 200,
        "the reference render has {edge_pixels} edge pixels"
    );
    assert_eq!(masks[1], masks[0], "the stone 16 times larger");
    assert_eq!(masks[2], masks[0], "the stone 64 times smaller");
}
