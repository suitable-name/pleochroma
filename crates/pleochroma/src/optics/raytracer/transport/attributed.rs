//! The attributed trace entry point: the plain stone trace plus a [`PathEvents`] record.

use super::{PathEvents, PathTermination, TraceRequest, inner};
use crate::optics::{
    materials::GemMaterial,
    raytracer::{
        MAX_TRACER_BOUNCES, camera::HitRecord, environment::environment_supports_nee,
        intersect_stone::intersect_stone_soa_side, surface::SurfaceScene,
    },
};
use glam::Vec3;
use inner::{TraceExtras, TraceSwitches};

/// Ends the record `events` of a path traced for `request` that stopped for `termination`.
pub(super) fn end_record(
    events: &mut PathEvents,
    termination: PathTermination,
    request: &TraceRequest<'_>,
) {
    events.stopped(termination, |ray| {
        intersect_stone_soa_side(
            ray,
            request.plane_soa,
            request.geom.planes.len(),
            request.prepared_tools,
        )
        .is_some()
    });
}

/// [`trace_spectral_ray_with_finish_soa_geom`](super::trace_spectral_ray_with_finish_soa_geom)
/// that also returns what the path did.
///
/// The `Vec3` is that function's result bit for bit (the same switches, the same loop; the
/// recorder is only written to), and the [`PathEvents`] carry the labelling data of the
/// hero path: its first facet event, first exit, flags and the reason the loop stopped.
#[must_use]
pub fn trace_spectral_ray_attributed_soa_geom(
    request: TraceRequest<'_>,
    material: &GemMaterial,
    primary_hit_out: Option<&mut Option<HitRecord>>,
) -> (Vec3, PathEvents) {
    trace_spectral_ray_attributed_soa_geom_surface(
        request,
        material,
        primary_hit_out,
        SurfaceScene::IDEAL,
    )
}

/// [`trace_spectral_ray_attributed_soa_geom`] with the surface finish of the facets and edges
/// (`surface`). With [`SurfaceScene::IDEAL`] it is that function, bit for bit.
#[must_use]
pub fn trace_spectral_ray_attributed_soa_geom_surface(
    request: TraceRequest<'_>,
    material: &GemMaterial,
    primary_hit_out: Option<&mut Option<HitRecord>>,
    surface: SurfaceScene<'_>,
) -> (Vec3, PathEvents) {
    let mut events = PathEvents::default();
    let mut termination = (
        request.ray.max_bounces.min(MAX_TRACER_BOUNCES),
        PathTermination::HitCap,
    );
    let xyz = inner::trace_spectral_ray_inner_geom_events_surface_prepared(
        request,
        material,
        TraceSwitches::branching(
            true,
            true,
            environment_supports_nee(request.ray.environment),
        ),
        TraceExtras {
            surface,
            ..TraceExtras::IDEAL
        },
        (primary_hit_out, Some(&mut termination), Some(&mut events)),
    );
    end_record(&mut events, termination.1, &request);
    (xyz, events)
}
