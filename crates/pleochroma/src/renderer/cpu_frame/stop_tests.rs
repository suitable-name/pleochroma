//! The cached fixed-sample pass stops between pixels when its stop check answers true.

use std::cell::Cell;

use glam::Vec3;

use super::{STOP_POLL_PIXELS, trace_pixels_interleaved_surface_cached_until};
use crate::{
    geometry::cuts::StandardGemCuts,
    optics::{
        materials::GemMaterial,
        raytracer::{Camera, LightingPreset, build_plane_soa},
    },
    renderer::frame_scene::{FrameScene, PixelPartition, SampleRange, StoneExtras},
};

/// A superseded live pass stops at the next poll instead of tracing
/// the whole frame. The stop check is polled once per `STOP_POLL_PIXELS` pixels, a pass whose
/// check never fires is the whole frame, and a fired check drops the pass (`None`) after at
/// most one more block of pixels.
#[test]
fn a_stopped_cached_pass_ends_at_the_next_poll_and_an_unstopped_one_is_whole() {
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("fixed camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let (width, height) = (32_u32, 32_u32);
    let scene = FrameScene {
        camera: &camera,
        width,
        height,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 2,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
    };
    let soa = build_plane_soa(&planes);
    let whole = PixelPartition {
        first_pixel: 0,
        stride: 1,
    };
    let samples = SampleRange::new(0, 1);
    let pixels = (width * height) as usize;

    let polls = Cell::new(0_usize);
    let full = trace_pixels_interleaved_surface_cached_until(
        &scene,
        StoneExtras::plain(),
        &soa,
        whole,
        samples,
        None,
        || {
            polls.set(polls.get() + 1);
            false
        },
    )
    .expect("the scene is valid")
    .expect("a check that never fires drops nothing");
    assert_eq!(full.len(), pixels);
    assert_eq!(polls.get(), pixels.div_ceil(STOP_POLL_PIXELS));
    assert!(full.iter().any(|sum| *sum != Vec3::ZERO));

    // The check fires on its third poll: no pixel past the third block was traced.
    polls.set(0);
    let stopped = trace_pixels_interleaved_surface_cached_until(
        &scene,
        StoneExtras::plain(),
        &soa,
        whole,
        samples,
        None,
        || {
            polls.set(polls.get() + 1);
            polls.get() >= 3
        },
    )
    .expect("the scene is valid");
    assert!(stopped.is_none(), "a stopped pass is dropped");
    assert_eq!(polls.get(), 3, "the pass ended at the poll that fired");
}
