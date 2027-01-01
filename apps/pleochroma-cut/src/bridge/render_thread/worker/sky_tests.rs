//! The frames of the live loop itself are lit about their camera, read from what
//! `LiveLoop::trace` hands to a claimed pass.

use super::{
    state::PassRecord,
    test_support::{Stepped, context, start},
};
use crate::{bridge::render_thread::RenderContext, settings::model::LocalComputeTarget};
use glam::Vec3;
use pleochroma::{
    optics::raytracer::{DEFAULT_POSE, LightingPreset},
    renderer::engine::{EngineSpec, RayOptions, RenderEngine},
};
use std::sync::{Arc, Mutex};

/// The pixels of the 8 x 8 picture of [`context`].
const PIXELS: usize = 64;

/// What a loop holds after one iteration.
struct Report {
    samples: u32,
    pixels: usize,
    passes: Vec<PassRecord>,
}

/// A driver that reports, and takes, what its loop holds after each iteration.
fn looping(ctx: &Arc<Mutex<RenderContext>>) -> Stepped<Report> {
    start(
        ctx,
        |_| {},
        |live| Report {
            samples: live.accum.accum_samples,
            pixels: live.accum.accum_buffer.len(),
            passes: std::mem::take(&mut live.tracer.passes),
        },
    )
}

/// Makes `edit` and iterates until the full-size picture of it holds its one sample; the
/// passes are those traced since the edit.
fn after(
    driven: &Stepped<Report>,
    ctx: &Mutex<RenderContext>,
    edit: impl FnOnce(&mut RenderContext),
) -> Vec<PassRecord> {
    {
        let mut held = RenderContext::lock(ctx);
        edit(&mut held);
        held.dirty = true;
    }
    let mut passes = Vec::new();
    driven.settle(|mut report: Report| {
        passes.append(&mut report.passes);
        (!passes.is_empty() && report.pixels == PIXELS && report.samples == 1)
            .then(|| std::mem::take(&mut passes))
    })
}

/// Every pass carried the lighting about `expected`, to the engine and to the instant
/// lighting.
fn assert_axis(passes: &[PassRecord], expected: Vec3) {
    for pass in passes {
        assert!(
            (pass.sky_axis - expected).length() < 1e-6,
            "{} against {expected}",
            pass.sky_axis
        );
        assert_eq!(pass.view_sky_axis, pass.sky_axis);
    }
}

/// The direction to the eye of the orbit camera, `(cos p sin y, sin p, cos p cos y)`.
fn eye(yaw: f32, pitch: f32) -> Vec3 {
    Vec3::new(
        pitch.cos() * yaw.sin(),
        pitch.sin(),
        pitch.cos() * yaw.cos(),
    )
}

/// An active view under the Grading tray is turned twice, panned and rolled: each
/// pass of the live loop is lit about that frame's camera, a pan and a roll leave the axis, and
/// the Light Tent keeps `+Y`. Fails when the loop keeps the lighting fixed to the stone or the
/// axis of an earlier camera.
#[test]
fn the_passes_of_a_turned_view_are_lit_about_its_camera() {
    let ctx = context(DEFAULT_POSE.distance, LocalComputeTarget::Cpu);
    {
        let mut held = RenderContext::lock(&ctx);
        held.engine = EngineSpec {
            engine: RenderEngine::RayTraced,
            ray: RayOptions {
                aa_taps: 1,
                fire: true,
            },
        };
        held.target_samples = 1;
    }
    let driven = looping(&ctx);
    let tilted = |degrees: f32| std::f32::consts::FRAC_PI_2 - degrees.to_radians();

    let passes = after(&driven, &ctx, |held| {
        held.lighting_preset = LightingPreset::IsoHemisphere;
        (held.yaw, held.pitch) = (0.35, tilted(30.0));
    });
    assert_axis(&passes, eye(0.35, tilted(30.0)));

    let passes = after(&driven, &ctx, |held| held.pitch = tilted(40.0));
    assert_axis(&passes, eye(0.35, tilted(40.0)));

    let passes = after(&driven, &ctx, |held| held.camera_pan = [0.4, -0.3]);
    assert_axis(&passes, eye(0.35, tilted(40.0)));

    let passes = after(&driven, &ctx, |held| held.camera_roll = 0.7);
    assert_axis(&passes, eye(0.35, tilted(40.0)));

    let passes = after(&driven, &ctx, |held| {
        held.lighting_preset = LightingPreset::LightTent;
    });
    assert_axis(&passes, Vec3::Y);
}
