//! Tests of the stepped evaluations of the rasterizer: the edge depth along a stroke
//! and the fill depth along a row follow the direct plane value, and a second frame builds no
//! table and allocates none of the scratch buffers again.

use super::{
    edge::{DepthStepper, edge_depth_passes, inverse_depth_passes},
    geometry::NORMAL_TABLES,
    *,
};
use crate::mesh_cache::{EXTENT_MEASURES, MeshCache};
use glam::Vec3;
use pleochroma::{geometry::cuts::StandardGemCuts, optics::raytracer::Camera};

/// `f64` of a small pixel coordinate.
fn coordinate(value: i32) -> f64 {
    f64::from(value)
}

/// The stepper's inverse depth equals the plane's own value at every pixel of a 2000 px edge
/// and of the brush around it, and the pass decision of the stepped value equals that of
/// `edge_depth_passes` at every pixel, in both directions (a buffer 0.05 in front of the
/// surface passes, one 0.05 behind it fails, the slack being about 1e-3).
///
/// Fails when the stepping drifts (a wrong decision) or loses the brush offsets.
#[test]
fn the_stepped_edge_depth_agrees_with_the_plane_on_a_long_edge() {
    let plane = (2.0e-5_f32, 1.0e-5_f32, 0.2_f32);
    let direct = |x: i32, y: i32| {
        coordinate(x).mul_add(
            f64::from(plane.0),
            coordinate(y).mul_add(f64::from(plane.1), f64::from(plane.2)),
        )
    };
    let mut walker = DepthStepper::new(plane);
    let (mut passes, mut failures) = (0, 0);
    for x in 0..2000 {
        let y = x / 4;
        // The line pixel, then the plus-shaped brush around it, as the stroke visits them.
        for (px, py) in [(x, y), (x + 1, y), (x, y + 1), (x - 1, y), (x, y - 1)] {
            let stepped = walker.at(px, py);
            let wanted = direct(px, py);
            assert!(
                (f64::from(stepped) - wanted).abs() <= wanted * 1e-6,
                "({px}, {py}): stepped {stepped} against {wanted}"
            );
            let depth = 1.0 / stepped;
            let in_front = (px + py) % 2 == 0;
            let buffered = if in_front { depth + 0.05 } else { depth - 0.05 };
            let stepped_decision = inverse_depth_passes(stepped, (plane.0, plane.1), buffered);
            assert_eq!(
                stepped_decision,
                edge_depth_passes(plane, px, py, buffered),
                "({px}, {py})"
            );
            assert_eq!(stepped_decision, in_front, "({px}, {py})");
            if stepped_decision {
                passes += 1;
            } else {
                failures += 1;
            }
        }
    }
    assert!(passes > 1000 && failures > 1000, "{passes} / {failures}");
}

/// The fill of a 4096 px wide row steps `1 / a` by the gradient per pixel; its depth stays
/// within `1e-6` of the direct plane value at every pixel, far inside the `1e-4` relative
/// slack the edge test has to the very same surface. Fails when the stepping accumulates in
/// `f32` and drifts along the row.
#[test]
fn the_stepped_fill_depth_matches_the_direct_plane_on_a_4096_px_row() {
    let verts = [
        (0.0, 1.0, 1.0),
        (4095.0, 1.0, 3.0),
        (4095.0, 6.0, 3.0),
        (0.0, 6.0, 1.0),
    ];
    let mut raster = SolidRasterizer::new(4096, 8);
    let plane = raster
        .fill_convex_polygon(&verts, 0, [9, 9, 9], &SolidStyle::default())
        .expect("the polygon has an area");
    let mut checked = 0;
    for x in 0..4095_i32 {
        let index = 3 * 4096 + usize::try_from(x).expect("small");
        let depth = raster.depth()[index];
        assert!(depth.is_finite(), "column {x} is filled");
        let direct = 1.0
            / coordinate(x).mul_add(
                f64::from(plane.0),
                coordinate(3).mul_add(f64::from(plane.1), f64::from(plane.2)),
            );
        assert!(
            (f64::from(depth) - direct).abs() <= direct * 1e-6,
            "column {x}: depth {depth} against {direct}"
        );
        checked += 1;
    }
    assert_eq!(checked, 4095);
}

/// A second frame of the same mesh measures no extent and builds no normal table (the entry
/// holds them), and every working buffer of the first frame is still the same allocation
/// afterwards (address and capacity), so the frame allocated none of them anew.
///
/// Fails when a frame calls `facet_normal_table` or measures the mesh again for the marker,
/// or when a scratch buffer is replaced by a fresh one per frame.
#[test]
fn a_second_frame_builds_no_table_and_keeps_every_scratch_buffer() {
    let planes: Vec<(Vec3, f32)> = StandardGemCuts::standard_round_brilliant()
        .into_iter()
        .map(|plane| (Vec3::from(plane.normal), -plane.d))
        .collect();
    let mut cache = MeshCache::default();
    let prepared = cache.get_or_build(&planes).expect("RBC-445 must close");
    let camera = Camera::new(0.6, 0.35, 3.0, 42.0).expect("a fixed pose is a valid camera");
    let style = SolidStyle {
        facet_labels: vec!["7".to_string(); prepared.facet_centroids.len()],
        ..SolidStyle::default()
    };
    let mut raster = SolidRasterizer::new(240, 180);
    raster.render_prepared(prepared, &camera, &style);
    let first = raster.scratch.buffer_identities();
    let rings_of_first = raster.edge_points.as_ptr().addr();
    let (tables, extents) = (NORMAL_TABLES.get(), EXTENT_MEASURES.get());
    assert!(tables > 0 && extents > 0, "the build counted its own work");

    raster.render_prepared(prepared, &camera, &style);
    assert_eq!(raster.scratch.buffer_identities(), first);
    assert_eq!(raster.edge_points.as_ptr().addr(), rings_of_first);
    assert_eq!(NORMAL_TABLES.get(), tables, "no normal table per frame");
    assert_eq!(EXTENT_MEASURES.get(), extents, "no extent walk per frame");
    assert!(
        first[..3].iter().all(|&(_, capacity)| capacity > 0),
        "the ring buffers were really used: {first:?}"
    );
}
