//! The live overlay and the exports keep the viewed lighting of their classes.

use super::*;
use crate::bridge::{optical_overlay::snapshot::OpticalSnapshot, render_thread::RenderContext};
use pleochroma::{
    optics::raytracer::LightingPreset,
    renderer::{env_map::EnvironmentMap, optical_overlay::OpticalPresentation},
};
use std::sync::Arc;

/// The classes of the default stone at `pose` under `environment`, over a white picture.
fn class_picture(
    scene: &SceneSnapshot,
    pose: [f32; 2],
    environment: EnvironmentSource<'_>,
) -> Vec<u8> {
    let style = scene.optical_diagnostics.expect("the scene asks for them");
    let camera = Camera::new(pose[0], pose[1], scene.distance, DEFAULT_FOV_DEG)
        .expect("a valid camera")
        .with_roll(scene.camera_roll)
        .with_pan(scene.camera_pan);
    let request = OpticalImageRequest {
        camera: &camera,
        width: 32,
        height: 32,
        samples: 4,
        projection_size: Some([32, 32]),
        tile_origin: Some([0, 0]),
        geometry: StoneGeometry {
            planes: &scene.active_planes,
            tools: &scene.tools,
        },
        finishes: &scene.facet_finishes,
        material: &scene.material,
        environment,
        want_fire: style.layers[3],
        want_scintillation: style.scintillation,
        pose: Some([pose[0], pose[1], scene.distance]),
    };
    let map = evaluate_optical_image(&request, || false).expect("measured");
    let mut bytes = vec![255; 32 * 32 * 4];
    compose_tile_rows(&mut bytes, &map, style, ColorSpace::Srgb);
    bytes
}

/// The live overlay and the exports score their classes under the viewed lighting,
/// never under the standard of the hover preview. Fails when either reads the standard.
#[test]
fn the_live_overlay_keeps_the_viewed_environment() {
    let mut ctx = RenderContext {
        lighting_preset: LightingPreset::DarkSpotlight,
        head_shadow_deg: 35.0,
        ..RenderContext::default()
    };
    let live = OpticalSnapshot::capture(&mut ctx).unwrap();
    let ctx = Mutex::new(ctx);
    let mut scene = SceneSnapshot::capture(&ctx).unwrap();
    scene.optical_diagnostics = Some(OpticalPresentation {
        layers: [true; 4],
        opacity: 1.0,
        ..OpticalPresentation::default()
    });
    let pose = [0.3, 1.0];
    let viewed = LightingPreset::DarkSpotlight
        .studio(1.0, scene.light_yaw, scene.light_pitch)
        .with_head_shadow(35.0);
    let expected = class_picture(&scene, pose, viewed);
    assert!(
        expected.iter().any(|&byte| byte != 255),
        "classes are drawn"
    );
    assert_ne!(
        expected,
        class_picture(&scene, pose, canonical_environment()),
        "control: the two lights give other classes"
    );
    assert_eq!(class_picture(&scene, pose, live.environment()), expected);
    let mut exported = vec![255; 32 * 32 * 4];
    let picture = Picture {
        width: 32,
        height: 32,
        color_space: ColorSpace::Srgb,
        rgba: &mut exported,
    };
    apply(&scene, pose, picture, &AtomicBool::new(false), &mut |_| {}).unwrap();
    assert_eq!(exported, expected, "the export");
}

/// A map that follows the camera is turned for the viewed classes of the export and of
/// the live overlay alike; the standard has no map.
#[test]
fn the_viewed_classes_keep_the_turned_map() {
    let mut ctx = RenderContext {
        env_map: Some(Arc::new(EnvironmentMap::uniform(2, 2, [1.0, 1.0, 1.0]))),
        hdr_yaw: 0.2,
        yaw: 0.7,
        ..RenderContext::default()
    };
    ctx.follows.hdr_follows_camera = true;
    let live = OpticalSnapshot::capture(&mut ctx).unwrap();
    let scene = SceneSnapshot::capture(&Mutex::new(ctx)).unwrap();
    let turned = scene.hdr_orientation.rotation_for(0.7);
    assert!(!turned.is_identity(), "test premise");
    let viewed = diagnostic_environment(&scene, 0.7, ClassLight::Viewed);
    assert_eq!(viewed.hdr_rotation(), turned);
    assert_eq!(live.environment().hdr_rotation(), turned);
    assert!(viewed.hdr_map().is_some());
    let standard = diagnostic_environment(&scene, 0.7, ClassLight::Standard);
    assert!(standard.hdr_map().is_none());
}
