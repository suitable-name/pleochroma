//! Admission of the sky axis: a studio description built by hand with an unusable axis is
//! refused before either tracer prepares it.

use glam::Vec3;

use crate::{
    optics::raytracer::{
        DEFAULT_HEAD_SHADOW_DEG, EnvironmentSource, LightingPreset, build_plane_soa,
    },
    renderer::{
        cpu_frame::trace_pixels_interleaved_surface,
        frame_scene::{FrameScene, SceneError, StoneExtras},
    },
};

use super::Stone;

/// A studio description written out field by field, so no builder can repair the axis.
const fn literal(preset: LightingPreset, sky_axis: Vec3) -> EnvironmentSource<'static> {
    EnvironmentSource::Studio {
        preset,
        exposure: 1.0,
        light_yaw: 0.4,
        light_pitch: 0.35,
        backdrop: 0.0,
        surface_glare: 1.0,
        head_shadow_deg: DEFAULT_HEAD_SHADOW_DEG,
        sky_axis,
        tray_shadow: None,
        tray_mirror: None,
    }
}

/// Axes no frame may be traced with: zero, a non-finite value in each component, and lengths
/// outside `1 +- 1e-4` (by much, and by twice the tolerance on either side).
fn refused_axes() -> Vec<Vec3> {
    let mut axes = vec![
        Vec3::ZERO,
        Vec3::new(0.0, 2.0, 0.0),
        Vec3::new(0.0, 0.5, 0.0),
        Vec3::new(1.0, 1.0, 0.0),
        Vec3::new(0.0, 1.0002, 0.0),
        Vec3::new(0.0, 0.9998, 0.0),
    ];
    for lane in 0..3 {
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let mut components = Vec3::Y.to_array();
            components[lane] = bad;
            axes.push(Vec3::from_array(components));
        }
    }
    axes
}

/// Axes a frame is traced with: over the table, tilted, under the table, and lengths half the
/// tolerance from 1 on either side.
const ACCEPTED_AXES: [Vec3; 6] = [
    Vec3::Y,
    Vec3::NEG_Y,
    Vec3::new(0.6, 0.8, 0.0),
    Vec3::new(-2.0 / 7.0, -3.0 / 7.0, -6.0 / 7.0),
    Vec3::new(0.0, 1.000_05, 0.0),
    Vec3::new(0.0, 0.999_95, 0.0),
];

/// The CPU admission refuses a raw literal with an unusable axis, under a viewer lighting
/// and under one that never reads the axis. Fails if `validate_environment` does not look at
/// the axis (the refused rows are then traced), or applies another length rule.
#[test]
fn the_cpu_entries_refuse_an_unusable_sky_axis() {
    let stone = Stone::new();
    let soa = build_plane_soa(&stone.planes);
    let refused = refused_axes();
    assert_eq!(refused.len(), 15);
    for preset in [LightingPreset::IsoHemisphere, LightingPreset::LightTent] {
        let trace = |axis| {
            let scene = FrameScene {
                environment: literal(preset, axis),
                ..stone.scene()
            };
            let extras = StoneExtras::plain();
            (
                scene.validate(extras),
                trace_pixels_interleaved_surface(&scene, extras, &soa, 0, 1, 0, 1).err(),
            )
        };
        for &axis in &refused {
            assert_eq!(
                trace(axis),
                (Err(SceneError::Environment), Some(SceneError::Environment)),
                "{preset:?} {axis}"
            );
        }
        for axis in ACCEPTED_AXES {
            assert_eq!(trace(axis), (Ok(()), None), "{preset:?} {axis}");
        }
    }
}

/// The GPU admission, the prepared picture and the routed entry refuse the same axes,
/// before an adapter is needed. Fails if a GPU path prepares a frame without the check.
#[cfg(all(feature = "gpu", not(target_arch = "wasm32")))]
#[test]
fn the_gpu_admission_refuses_an_unusable_sky_axis() {
    use crate::{
        optics::raytracer::surface::SurfaceScene,
        renderer::{
            gpu::frame::PreparedPicture,
            gpu_backend::{GpuBackend, GpuSceneDecline, GpuSceneRef, admission},
        },
    };

    let stone = Stone::new();
    let backend = GpuBackend::disabled();
    let reason = GpuSceneDecline::Invalid(SceneError::Environment);
    let admit = |axis| {
        let scene = FrameScene {
            environment: literal(LightingPreset::IsoHemisphere, axis),
            ..stone.scene()
        };
        let route = GpuSceneRef {
            camera: scene.camera,
            width: scene.width,
            height: scene.height,
            planes: scene.planes,
            facet_finishes: scene.facet_finishes,
            material: scene.material,
            max_bounces: scene.max_bounces,
            environment: scene.environment,
            estimator: None,
            interior_extent: None,
        };
        let admitted = admission::admit(&scene, &[], SurfaceScene::IDEAL, None).err();
        let prepared = PreparedPicture::build(&route, &[], SurfaceScene::IDEAL)
            .err()
            .map(|error| error.0);
        let sentinel = Vec3::new(7.0, 8.0, 9.0);
        let mut accum = [sentinel; 4];
        let routed = backend
            .try_accumulate_cancellable(
                &route,
                3,
                2,
                &mut accum,
                &std::sync::atomic::AtomicBool::new(false),
            )
            .decline_reason();
        assert_eq!(accum, [sentinel; 4]);
        (admitted, prepared, routed)
    };
    for axis in refused_axes() {
        let (admitted, prepared, routed) = admit(axis);
        assert_eq!(admitted, Some(reason), "{axis}");
        assert_eq!(prepared, Some(reason.message()), "{axis}");
        assert_eq!(routed, Some(reason.message()), "{axis}");
    }
    for axis in ACCEPTED_AXES {
        let (admitted, prepared, _) = admit(axis);
        assert_eq!((admitted, prepared), (None, None), "{axis}");
    }
}
