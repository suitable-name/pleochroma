//! The planes a frame brings ready for the tracer.

use super::super::super::{
    MeshCache, SolidRasterizer,
    render::{render_request, tracer_planes},
    request::RedrawRequest,
    state::WorkerMemory,
};
use super::super::replan::planned_request;
use super::CAMERA;
use glam::Vec3;
use pleochroma::geometry::plane::GpuFacetPlane;
use pleochroma_solid::preview::{
    StoneGeometryBuf, ViewMode, ViewSerial, test_pins::pin_design,
};
use std::sync::Arc;

/// Fails when a frame of the worker lacks the converted planes, or holds only part of them.
#[test]
fn a_frame_brings_its_planes_ready_for_the_tracer() {
    let draw = |request| {
        render_request(
            &mut MeshCache::default(),
            &mut SolidRasterizer::one_pixel(),
            &mut SolidRasterizer::one_pixel(),
            &mut WorkerMemory::default(),
            request,
        )
        .expect("the request resolves")
    };

    let planned = draw(planned_request(pin_design(), 0, (16, 16), 1));
    let converted = planned.tracer_planes.as_ref().expect("no plane refused");
    assert_ne!(planned.planes.len(), 0, "the premise: a stone");
    assert_eq!(converted.len(), planned.planes.len());
    for (plane, &(normal, offset)) in converted.iter().zip(&planned.planes) {
        let expected = GpuFacetPlane::try_new(normal, -offset).expect("a valid plane");
        assert_eq!((plane.normal, plane.d), (expected.normal, expected.d));
    }

    let empty = draw(RedrawRequest::Reproject {
        geometry: Arc::new(StoneGeometryBuf::from_halfspaces(&[])),
        stone_generation: 0,
        camera: CAMERA,
        size: (16, 16),
        view_mode: ViewMode::Solid,
        gear: None,
        view_serial: ViewSerial::next(),
        overlay: None,
        echo: false,
    });
    assert_eq!(empty.planes.len(), 0);
    assert_eq!(empty.tracer_planes.as_deref().map(Vec::len), Some(0));
}

/// A frame with one degenerate plane converts to nothing (all or none), never to a list holding
/// a plane with a NaN normal.
#[test]
fn a_degenerate_frame_plane_converts_to_no_planes_at_all() {
    let good = (Vec3::Y, 0.5_f32);
    assert_eq!(tracer_planes(&[good]).map(|planes| planes.len()), Some(1));
    assert!(tracer_planes(&[good, (Vec3::ZERO, 0.5)]).is_none());
    assert!(tracer_planes(&[good, (Vec3::NAN, 0.5)]).is_none());
    assert!(tracer_planes(&[good, (Vec3::Y, f32::INFINITY)]).is_none());
    assert_eq!(tracer_planes(&[]).map(|planes| planes.len()), Some(0));
}
