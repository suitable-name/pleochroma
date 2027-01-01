//! The remembered status, the last closed build, the derived points of a closed stone and the
//! pixel identity of the prepared render.

use super::*;

#[test]
fn non_closed_status_yields_none_and_is_remembered() {
    let mut cache = MeshCache::default();
    assert!(cache.get_or_build(&unbounded_planes()).is_none());
    assert_eq!(
        unbounded_sentence(&[]),
        "The planes do not close the stone."
    );
    assert_eq!(cache.status_message(), unbounded_sentence(&[]));

    assert!(cache.get_or_build(&box_planes(0.6)).is_some());
    assert_eq!(cache.status_message(), "");
}

#[test]
fn incomplete_rebuild_has_a_reason_and_no_display_mesh() {
    let mut cache = MeshCache::default();
    assert!(cache.get_or_build(&box_planes(0.6)).is_some());
    let reason = SolidIncompleteReason::ResourceLimit;
    let current = cache.lookup_or_build(0, std::iter::empty(), || {
        Outcome::Other(SolidStatus::Incomplete { reason })
    });
    assert!(current.is_none() && cache.last_closed().is_none());
    assert!(matches!(
        cache.status(),
        Some(SolidStatus::Incomplete { .. })
    ));
    assert_eq!(cache.status_message(), incomplete_sentence(reason));
    assert!(cache.get_or_build(&box_planes(0.4)).is_some());
}

/// The last closed build stays available across ordinary invalid edits.
#[test]
fn last_closed_survives_a_failing_rebuild() {
    let mut cache = MeshCache::default();
    assert!(cache.last_closed().is_none());

    let closed_vertex_count = cache
        .get_or_build(&box_planes(0.6))
        .unwrap()
        .mesh
        .positions
        .len();
    assert!(cache.get_or_build(&unbounded_planes()).is_none());
    assert!(cache.status().is_some(), "the failure must be remembered");
    let last_closed = cache
        .last_closed()
        .expect("the earlier closed build must still be available");
    assert_eq!(last_closed.mesh.positions.len(), closed_vertex_count);

    // A second, DIFFERENT failing arrangement must not clear `last_closed` --
    // only a fresh Closed build should ever replace it.
    let other_unbounded_planes = vec![(Vec3::Y, 1.0), (Vec3::NEG_Y, 1.0)];
    assert!(cache.get_or_build(&other_unbounded_planes).is_none());
    assert_eq!(
        cache
            .last_closed()
            .expect("still available after a second failure")
            .mesh
            .positions
            .len(),
        closed_vertex_count
    );
}

/// A unit cube's own farthest vertex is at `(1,1,1)`, radius `sqrt(3)` --
/// confirms `bounding_radius` measures from the origin against every vertex,
/// not just one axis's own half-extent.
#[test]
fn bounding_radius_is_the_farthest_vertex_from_the_origin() {
    let mut cache = MeshCache::default();
    let cached = cache.get_or_build(&box_planes(1.0)).unwrap();
    assert!((cached.bounding_radius() - 3.0_f64.sqrt()).abs() < 1e-9);
}

/// A unit cube's eight corners are each shared by three facets, so the merged
/// corner list must hold exactly eight points; every face centre sits on its axis.
#[test]
fn a_cube_has_eight_corner_points_and_six_face_centroids() {
    let mut cache = MeshCache::default();
    let planes = box_planes(1.0);
    let cached = cache.get_or_build(&planes).unwrap();
    assert_eq!(cached.corner_points.len(), 8);
    for corner in cached.corner_points.iter() {
        assert!(
            (corner.abs() - Vec3::ONE).abs().max_element() < 1e-5,
            "every cube corner is (+-1, +-1, +-1), got {corner:?}"
        );
    }
    assert_eq!(cached.facet_centroids.iter().flatten().count(), 6);
    for (facet_id, &(normal, offset)) in planes.iter().enumerate() {
        let centroid = cached.facet_centroids[facet_id].expect("every cube face has a ring");
        assert!(
            (centroid - normal * offset).length() < 1e-5,
            "facet {facet_id} centroid {centroid:?}"
        );
    }
}

#[test]
fn cube_corners_name_only_the_three_faces_meeting_there() {
    let mut cache = MeshCache::default();
    let cached = cache.get_or_build(&box_planes(1.0)).unwrap();
    assert_eq!(cached.corner_facets.len(), cached.corner_points.len());
    // box_planes lists +X, -X, +Y, -Y, +Z, -Z, in that order.
    for (index, point) in cached.corner_points.iter().enumerate() {
        let expected = [
            u32::from(point.x < 0.0),
            2 + u32::from(point.y < 0.0),
            4 + u32::from(point.z < 0.0),
        ];
        assert_eq!(cached.corner_facets[index], expected, "corner {point:?}");
    }
}

#[test]
fn merging_ring_vertices_keeps_each_facet_once_and_nearby_corners_separate() {
    let step = DVec3::X * (0.75 * CORNER_MERGE_EPS);
    let rings = [
        (7, vec![DVec3::ZERO, DVec3::Y, DVec3::Z]),
        (7, vec![step, DVec3::Z, DVec3::NEG_Y]),
        (3, vec![step, DVec3::NEG_Y, DVec3::NEG_Z]),
        (9, vec![step * 2.0, DVec3::Y, DVec3::NEG_Z]),
    ];
    // The middle vertex merges into the origin. It cannot then bridge the gap
    // to the last vertex, which lies outside the origin's merge distance.
    let (points, facets) = distinct_corners(&rings);
    let origin = points.iter().position(|&p| p == Vec3::ZERO).unwrap();
    assert_eq!(facets[origin], [3, 7]);
    assert_eq!(points.last(), Some(&(step * 2.0).as_vec3()));
    assert_eq!(facets.last().unwrap(), &[9]);
}

/// `facet_centroids` is indexed by plane, so its length is the plane count; a
/// plane that never touches the solid has no ring and no centroid.
#[test]
fn a_plane_cut_away_entirely_has_no_centroid() {
    let mut cache = MeshCache::default();
    let mut planes = box_planes(1.0);
    planes.push((Vec3::X, 5.0));
    let cached = cache.get_or_build(&planes).unwrap();
    assert_eq!(cached.facet_centroids.len(), planes.len());
    assert_eq!(cached.facet_centroids.len(), 7);
    assert!(cached.facet_centroids[6].is_none());
    assert!(cached.facet_centroids[..6].iter().all(Option::is_some));
    assert_eq!(cached.corner_points.len(), 8);
}

fn rbc_planes_f64() -> Vec<(DVec3, f64)> {
    use pleochroma::geometry::{cuts::StandardGemCuts, plane::GpuFacetPlane};
    StandardGemCuts::standard_round_brilliant()
        .into_iter()
        .map(GpuFacetPlane::to_halfspace_f64)
        .collect()
}

#[test]
fn render_prepared_is_pixel_identical_to_render_on_rbc_445() {
    let planes = rbc_planes_f64();
    let mesh = match build_solid_mesh(&planes) {
        SolidStatus::Closed(mesh) => mesh,
        other => panic!("RBC-445 must close: {other:?}"),
    };
    let prepared = CachedMesh::build(mesh.clone(), planes.len()).expect("a test mesh is tiny");
    let camera = Camera::new(0.6, 0.35, 3.0, 42.0).expect("a fixed pose is a valid camera");
    let style = SolidStyle::default();

    let mut rasterizer_render = SolidRasterizer::new(200, 150);
    rasterizer_render.render(&mesh, &camera, &style);

    let mut rasterizer_prepared = SolidRasterizer::new(200, 150);
    rasterizer_prepared.render_prepared(&prepared, &camera, &style);

    assert_eq!(
        rasterizer_render.color(),
        rasterizer_prepared.color(),
        "render_prepared must produce the exact same pixels as render"
    );
    assert_eq!(rasterizer_render.pick(), rasterizer_prepared.pick());
}
