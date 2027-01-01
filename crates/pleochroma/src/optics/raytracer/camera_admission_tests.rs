//! What [`Camera::new`] accepts, scene admission accepts: the frame at tiny distances and
//! the projection scale of a narrow or a wide field of view.

use std::{f32::consts::FRAC_PI_2, hint::black_box};

use glam::Vec3;

use super::{Camera, CameraError, LightingPreset};
use crate::{
    optics::materials::GemMaterial,
    renderer::frame_scene::{FrameScene, SceneError, StoneExtras},
};

/// The verdict of scene admission on a frame seen through `camera`.
fn admit(camera: &Camera) -> Result<(), SceneError> {
    let material = GemMaterial::diamond();
    FrameScene {
        camera,
        width: 100,
        height: 100,
        planes: &[],
        facet_finishes: &[],
        material: &material,
        max_bounces: 8,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
    }
    .validate(StoneExtras::plain())
}

fn camera(yaw: f32, pitch: f32, distance: f32) -> Camera {
    Camera::new(yaw, pitch, distance, 42.0).expect("a positive finite distance is a camera")
}

/// The direction of an off-centre primary ray of a 100 by 100 image.
fn off_centre(camera: &Camera) -> Vec3 {
    camera.generate_ray(80.0, 20.0, 100.0, 100.0, 0.0, 0.0).dir
}

fn assert_orthonormal(camera: &Camera, what: &str) {
    for axis in [camera.forward, camera.right, camera.up] {
        assert!((axis.length() - 1.0).abs() < 1e-6, "{what}: {axis:?}");
    }
    for (a, b) in [
        (camera.forward, camera.right),
        (camera.forward, camera.up),
        (camera.right, camera.up),
    ] {
        assert!(a.dot(b).abs() < 1e-6, "{what}: {a:?} . {b:?}");
    }
}

/// A distance whose squared length is a positive subnormal keeps a unit
/// frame. Normalizing by that squared length gives a forward axis of length 0.80 (straight
/// on), 1.01 (oblique) or the like, which admission refuses.
#[test]
fn a_subnormal_squared_distance_keeps_an_orthonormal_admitted_frame() {
    // (yaw, pitch, tiny distance, forward by hand)
    let cases = [
        (0.0, 0.0, 3.0e-23, Vec3::NEG_Z),
        // -(cos 0.45 sin 0.6, sin 0.45, cos 0.45 cos 0.6).
        (
            0.6,
            0.45,
            1.0e-22,
            Vec3::new(-0.508_431, -0.434_966, -0.743_171),
        ),
        (0.7, FRAC_PI_2, 3.0e-23, Vec3::NEG_Y),
        (0.7, -FRAC_PI_2, 3.0e-23, Vec3::Y),
    ];
    for (yaw, pitch, distance, forward) in cases {
        let what = format!("yaw {yaw} pitch {pitch} distance {distance}");
        let tiny = camera(yaw, pitch, black_box(distance));
        // The case must run on gradual underflow: a target that flushes to zero fails here.
        assert!(
            tiny.origin.length_squared().is_subnormal(),
            "{what}: the squared length is not subnormal"
        );
        assert!(
            tiny.forward.abs_diff_eq(forward, 1e-5),
            "{what}: {:?}",
            tiny.forward
        );
        assert_orthonormal(&tiny, &what);
        assert_eq!(admit(&tiny), Ok(()), "{what}");

        // Control: the same angles at distance one, the ordinary path.
        let unit = camera(yaw, pitch, 1.0);
        assert_eq!(admit(&unit), Ok(()), "{what}");
        assert!(tiny.right.abs_diff_eq(unit.right, 1e-6), "{what}");
        assert!(tiny.up.abs_diff_eq(unit.up, 1e-6), "{what}");
        assert!(
            off_centre(&tiny).abs_diff_eq(off_centre(&unit), 1e-6),
            "{what}: {:?} vs {:?}",
            off_centre(&tiny),
            off_centre(&unit)
        );
    }
    // Straight on, pixel (80, 20) lies 0.6 tan 21 deg right of and above the axis.
    let expected = Vec3::new(0.230_318_42, 0.230_318_42, -1.0).normalize();
    assert!(off_centre(&camera(0.0, 0.0, 3.0e-23)).abs_diff_eq(expected, 1e-6));
}

/// A positive field of view whose half-angle tangent rounds to zero is
/// refused with its own bits. Testing only the degree interval accepts it, and admission
/// then refuses the camera.
#[test]
fn a_field_of_view_without_a_projection_scale_is_refused_at_construction() {
    let build = |fov: f32| Camera::new(0.6, 0.45, 2.4, fov);
    // `bits * pi/180` rounds to one subnormal step up to 85 (its half ties to zero) and to
    // two steps from 86 on.
    let refused = [
        0.0,
        -0.0,
        f32::from_bits(1),
        f32::from_bits(85),
        -10.0,
        180.0,
        200.0,
        f32::NAN,
        f32::INFINITY,
    ];
    for fov in refused {
        match build(fov) {
            Err(CameraError::FieldOfView(v)) => assert_eq!(v.to_bits(), fov.to_bits()),
            other => panic!("field of view {fov:e}: {:?}", other.map(|c| c.fov_tan)),
        }
    }

    let narrowest = build(f32::from_bits(86)).expect("one step of projection scale is left");
    assert_eq!(narrowest.fov_tan.to_bits(), 1);
    // The largest `f32` below 180: a huge but finite scale.
    let widest = build(f32::from_bits(180.0_f32.to_bits() - 1)).expect("below 180 degrees");
    assert!(widest.fov_tan.is_finite() && widest.fov_tan > 1.0e6);
    let small = build(1.0e-30).expect("a small representable field of view");
    assert!(small.fov_tan.is_finite() && small.fov_tan > 0.0);
    let ordinary = build(42.0).expect("the default field of view");
    assert!((ordinary.fov_tan - 0.383_864).abs() < 1e-6);
    for accepted in [narrowest, widest, small, ordinary] {
        assert_eq!(admit(&accepted), Ok(()), "{:e}", accepted.fov_tan);
        assert!(off_centre(&accepted).is_finite(), "{:e}", accepted.fov_tan);
    }

    // Admission applies the same rule to a camera assembled by hand.
    let mut flat = build(42.0).expect("the default field of view");
    flat.fov_tan = 0.0;
    assert_eq!(admit(&flat), Err(SceneError::Camera));
}
