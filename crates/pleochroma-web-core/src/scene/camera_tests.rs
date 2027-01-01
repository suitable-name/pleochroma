//! Tests of [`CameraSpec::camera`]: the one place a render camera is built from a scene spec.

use super::*;
use pleochroma::geometry::cuts::StandardGemCuts;

/// `a` and `b` are the same camera, bit for bit.
fn assert_same_camera(a: &Camera, b: &Camera) {
    assert_eq!(
        a.origin.to_array().map(f32::to_bits),
        b.origin.to_array().map(f32::to_bits),
        "origin"
    );
    assert_eq!(
        a.forward.to_array().map(f32::to_bits),
        b.forward.to_array().map(f32::to_bits),
        "forward"
    );
    assert_eq!(
        a.right.to_array().map(f32::to_bits),
        b.right.to_array().map(f32::to_bits),
        "right"
    );
    assert_eq!(
        a.up.to_array().map(f32::to_bits),
        b.up.to_array().map(f32::to_bits),
        "up"
    );
    assert_eq!(a.fov_tan.to_bits(), b.fov_tan.to_bits(), "field of view");
}

#[test]
fn the_scene_camera_is_the_specs_camera() {
    let spec = CameraSpec {
        yaw: 0.6,
        pitch: 0.35,
        distance: 4.2,
    };
    let camera = spec.camera().expect("a valid spec makes a camera");
    let expected = Camera::new(spec.yaw, spec.pitch, spec.distance, DEFAULT_FOV_DEG)
        .expect("a valid spec makes a camera");
    assert_same_camera(&camera, &expected);
    // A spec that makes no camera reports the same refusal.
    let refused = CameraSpec {
        distance: 0.0,
        ..spec
    };
    assert_eq!(
        refused.camera().err(),
        Camera::new(
            refused.yaw,
            refused.pitch,
            refused.distance,
            DEFAULT_FOV_DEG
        )
        .err()
    );
    // A scene built from the spec carries that camera.
    let planes = StandardGemCuts::standard_round_brilliant();
    let scene_spec = SceneSpec {
        planes: planes_to_data(&planes),
        finishes: FinishSpec::AllPolished,
        material: MaterialSpec::catalogue("Diamond"),
        camera: spec,
        lighting: LightingSpec::new(
            LightingPreset::LightTent,
            1.0,
            0.4,
            0.35,
            Backdrop::Grey,
            16.0,
        ),
        max_bounces: 4,
        width: 4,
        height: 4,
        hdr_id: None,
    };
    let scene = OwnedScene::build(&scene_spec, None).expect("the scene builds");
    assert_same_camera(scene.camera(), &camera);
}
