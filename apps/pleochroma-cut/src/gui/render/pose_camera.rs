//! The Solid view and the crystal-axis marker of both tabs with a Stone Pose.
//!
//! The traced picture shows the stone turned by the pose `R` in front of a fixed camera. The Solid
//! raster has no tray and always draws the stone as designed, so it shows the same picture by
//! drawing the unrotated stone with the camera turned by `R^-1` about the stone's origin: the
//! eye, the right axis and the up axis of the camera all turn, and the view of the stone is the
//! same. Any orientation that looks at the origin is a yaw, a pitch and a roll, so no new camera
//! type is needed; the pan is in picture axes and carries over unchanged.
//!
//! The render context holds the WORLD camera ([`world_camera`]), which every orbit, roll, pan,
//! zoom, Fit and view preset changes and the settings store. The turned camera
//! ([`solid_camera`]) is derived from it for drawing only: every Solid redraw and replan of both
//! tabs asks for it, and nothing writes it back. Whatever maps between the screen and the drawn
//! stone (picking, handles, slice lines) reads the camera of the drawn frame
//! (`FrameGeometry::camera`), which is this one.

use crate::{bridge::render_thread::RenderContext, gui::solid_preview::preview_state::CameraPose};
use pleochroma::{
    optics::raytracer::{Camera, DEFAULT_FOV_DEG},
    render_setup::StonePose,
};

/// Below this horizontal length of the unit eye direction the eye is at a pole of the orbit and
/// its yaw is arbitrary; the camera's own yaw is kept there and the roll takes up the rest.
const POLE_HORIZONTAL: f32 = 1e-4;

/// The world camera of `ctx`: its orbit, roll, distance and pan, as the drags change them.
///
/// Orbit, roll, pan, zoom, Fit, the view presets and the settings read and write this one; the
/// Solid raster draws with [`solid_camera`] instead, which also adds the app's framing shift
/// ([`RenderContext::frame_shift`]) to the pan.
#[must_use]
pub const fn world_camera(ctx: &RenderContext) -> CameraPose {
    CameraPose {
        yaw: ctx.yaw,
        pitch: ctx.pitch,
        roll: ctx.camera_roll,
        distance: ctx.distance,
        pan: ctx.camera_pan,
    }
}

/// The camera the Solid raster draws with: [`world_camera`] of `ctx` turned by the inverse of its
/// clamped Stone Pose ([`inverse_pose_camera`]), the world camera untouched for the identity.
///
/// The one camera of every Solid redraw and replan on the Design picture, so the
/// Solid layer lies on the traced picture of a posed stone. Derived for drawing only: it is never
/// written back into the context or the settings.
#[must_use]
pub fn solid_camera(ctx: &RenderContext) -> CameraPose {
    // The picture, and everything projected onto it, carries the app's framing shift too
    // ([`RenderContext::view_pan`]); the world camera stays the cutter's own.
    let world = CameraPose {
        pan: ctx.view_pan(),
        ..world_camera(ctx)
    };
    inverse_pose_camera(ctx.effective_stone_pose(), world)
}

/// The camera that draws the stone as designed the way `camera` sees it posed by `pose`: the
/// eye, the right axis and the up axis of `camera` (orbit, roll and distance) turned by the
/// inverse of the pose, as a yaw, a pitch within `-90..=90` degrees and a roll. The distance and
/// the pan are kept. The identity pose returns `camera` untouched.
///
/// A camera looking straight down on the table of a stone that faces it (the Face the Camera
/// pose) lands on the pole, where the yaw is `camera.yaw` and the roll carries the turn.
///
/// A `camera` that makes no camera (a non-finite angle) is returned unchanged.
#[must_use]
pub fn inverse_pose_camera(pose: StonePose, camera: CameraPose) -> CameraPose {
    if pose.is_identity() {
        return camera;
    }
    // The rotation is orthonormal, so its transpose is its inverse.
    let to_model = pose.rotation().transpose();
    // The camera's own frame at unit distance, roll included, turned into the stone's frame.
    // A pose that makes no camera is returned as it is: the drawing that builds a camera from it
    // refuses it there.
    let Ok(seen) = Camera::new(camera.yaw, camera.pitch, 1.0, DEFAULT_FOV_DEG) else {
        return camera;
    };
    let seen = seen.with_roll(camera.roll);
    let eye = to_model * seen.origin;
    let right = to_model * seen.right;
    let horizontal = eye.x.hypot(eye.z);
    let pitch = eye.y.atan2(horizontal);
    let yaw = if horizontal < POLE_HORIZONTAL {
        camera.yaw
    } else {
        eye.x.atan2(eye.z)
    };
    // The unrolled camera of that eye; the roll is the angle that turns its right and up axes
    // onto the turned right axis (`Camera::with_roll` turns them clockwise by the roll).
    let Ok(level) = Camera::new(yaw, pitch, 1.0, DEFAULT_FOV_DEG) else {
        return camera;
    };
    let roll = right.dot(level.up).atan2(right.dot(level.right));
    CameraPose {
        yaw,
        pitch,
        roll,
        distance: camera.distance,
        pan: camera.pan,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;
    use std::f32::consts::FRAC_PI_2;

    const POSES: [StonePose; 5] = [
        StonePose {
            tilt_deg: 90.0,
            turn_deg: 0.0,
            spin_deg: 0.0,
        },
        StonePose {
            tilt_deg: 75.0,
            turn_deg: 40.0,
            spin_deg: 0.0,
        },
        StonePose {
            tilt_deg: 30.0,
            turn_deg: 200.0,
            spin_deg: 65.0,
        },
        StonePose {
            tilt_deg: 150.0,
            turn_deg: 310.0,
            spin_deg: 12.0,
        },
        StonePose {
            tilt_deg: 0.0,
            turn_deg: 80.0,
            spin_deg: 0.0,
        },
    ];

    fn cameras() -> Vec<CameraPose> {
        let mut out = Vec::new();
        for (yaw, pitch, roll) in [
            (0.0, 0.0, 0.0),
            (0.6, 0.35, 0.0),
            (-2.1, 0.9, 0.4),
            (3.0, -0.6, -1.2),
            (0.8, 1.9, 0.0),
            (1.0, 0.0, FRAC_PI_2),
        ] {
            out.push(CameraPose {
                yaw,
                pitch,
                roll,
                distance: 2.4,
                pan: [0.2, -0.15],
            });
        }
        out
    }

    fn camera_of(pose: CameraPose) -> Camera {
        Camera::new(pose.yaw, pose.pitch, pose.distance, DEFAULT_FOV_DEG)
            .expect("the test pose is a valid camera")
            .with_roll(pose.roll)
            .with_pan(pose.pan)
    }

    /// The coordinates of `point` in the camera's own frame: what decides where it is drawn.
    fn view_of(camera: &Camera, point: Vec3) -> Vec3 {
        let d = point - camera.origin;
        Vec3::new(d.dot(camera.right), d.dot(camera.up), d.dot(camera.forward))
    }

    fn context_of(camera: CameraPose, stone_pose: StonePose) -> RenderContext {
        RenderContext {
            yaw: camera.yaw,
            pitch: camera.pitch,
            camera_roll: camera.roll,
            distance: camera.distance,
            camera_pan: camera.pan,
            stone_pose,
            ..RenderContext::default()
        }
    }

    /// The Solid camera of a posed stone, whatever the picture shows (the context knows no
    /// view), is the world camera turned by the inverse pose; the world camera itself is
    /// what the context holds and stays as it was.
    #[test]
    fn the_solid_camera_of_a_posed_stone_is_the_world_camera_turned_by_the_inverse_pose() {
        for pose in POSES {
            for camera in cameras() {
                let ctx = context_of(camera, pose);
                assert_eq!(
                    world_camera(&ctx),
                    camera,
                    "the world camera is the context's"
                );
                assert_eq!(
                    solid_camera(&ctx),
                    inverse_pose_camera(pose, camera),
                    "pose {pose:?} camera {camera:?}"
                );
                assert_ne!(
                    solid_camera(&ctx),
                    camera,
                    "a posed stone is drawn with a turned camera"
                );
                assert_eq!(
                    world_camera(&ctx),
                    camera,
                    "deriving the Solid camera writes nothing back"
                );
            }
        }
    }

    /// The app's framing shift moves the drawn camera down the picture (a smaller pan `y`), while
    /// the world camera, which the cutter's gestures and the settings use, stays as it was.
    #[test]
    fn the_solid_camera_carries_the_framing_shift_and_the_world_camera_does_not() {
        let camera = cameras()[1];
        let mut ctx = context_of(camera, StonePose::IDENTITY);
        ctx.frame_shift = 0.25;
        assert_eq!(world_camera(&ctx), camera);
        let drawn = solid_camera(&ctx);
        assert_eq!(drawn.pan, [camera.pan[0], camera.pan[1] - 0.25]);
        assert_eq!((drawn.yaw, drawn.distance), (camera.yaw, camera.distance));
    }

    /// An unposed stone is drawn with the world camera untouched, bit for bit; a pose beyond its
    /// ranges is clamped first, as the traced picture clamps it.
    #[test]
    fn the_solid_camera_of_an_unposed_stone_is_the_world_camera() {
        for camera in cameras() {
            let ctx = context_of(camera, StonePose::IDENTITY);
            assert_eq!(solid_camera(&ctx), camera);
        }
        let camera = cameras()[1];
        let beyond = StonePose {
            tilt_deg: 400.0,
            ..POSES[1]
        };
        assert_eq!(
            solid_camera(&context_of(camera, beyond)),
            inverse_pose_camera(beyond.clamped(), camera)
        );
    }

    // The camera
    // choice is one function, `solid_camera(&RenderContext)`; the behaviour tests above pin what
    // it returns for a posed stone, and `gui/editor/view/viewport/camera_paths_tests.rs` drives
    // both Edit-tab paths (the camera redraw and the replan) with a posed stone and asserts the
    // camera each draws with.

    #[test]
    fn the_identity_pose_leaves_the_camera_alone() {
        for camera in cameras() {
            let same = inverse_pose_camera(StonePose::IDENTITY, camera);
            assert_eq!(
                (same.yaw, same.pitch, same.roll, same.distance, same.pan),
                (
                    camera.yaw,
                    camera.pitch,
                    camera.roll,
                    camera.distance,
                    camera.pan
                )
            );
        }
    }

    /// Drawing the unrotated stone with the returned camera shows every point exactly where the
    /// posed stone shows it from the original camera.
    #[test]
    fn the_inverse_camera_sees_the_unrotated_stone_as_the_camera_sees_the_posed_one() {
        let points = [
            Vec3::new(0.3, 0.9, -0.2),
            Vec3::new(-0.6, -0.4, 0.5),
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.2, 0.8),
        ];
        for pose in POSES {
            let r = pose.rotation();
            for camera in cameras() {
                let inverse = inverse_pose_camera(pose, camera);
                assert!(
                    inverse.pitch.abs() <= FRAC_PI_2 + 1e-6,
                    "the pitch stays within the poles"
                );
                assert_eq!(inverse.distance.to_bits(), camera.distance.to_bits());
                assert_eq!(inverse.pan, camera.pan, "the pan is in picture axes");
                let posed_view = camera_of(camera);
                let model_view = camera_of(inverse);
                for p in points {
                    let posed = view_of(&posed_view, r * p);
                    let model = view_of(&model_view, p);
                    assert!(
                        (posed - model).length() < 5e-4,
                        "pose {pose:?} camera {camera:?} point {p}: {posed} vs {model}"
                    );
                }
            }
        }
    }

    /// The camera frame itself is the old frame turned by the inverse rotation.
    #[test]
    fn the_inverse_camera_is_the_old_frame_turned_by_the_inverse_pose() {
        let pose = POSES[1];
        let to_model = pose.rotation().transpose();
        for camera in cameras() {
            let old = camera_of(camera);
            let new = camera_of(inverse_pose_camera(pose, camera));
            for (turned, got) in [
                (to_model * old.origin, new.origin),
                (to_model * old.forward, new.forward),
                (to_model * old.right, new.right),
                (to_model * old.up, new.up),
            ] {
                assert!((turned - got).length() < 5e-4, "{turned} vs {got}");
            }
        }
    }

    /// A stone that faces the camera (tilt 90, turn 0 for a camera at yaw 0, pitch 0) is seen from
    /// straight above in its own frame: the camera lands on the pole.
    #[test]
    fn a_stone_facing_the_camera_puts_the_camera_over_its_table() {
        let camera = CameraPose {
            yaw: 0.0,
            pitch: 0.0,
            roll: 0.0,
            distance: 2.4,
            pan: [0.0, 0.0],
        };
        let inverse = inverse_pose_camera(POSES[0], camera);
        assert!(
            (inverse.pitch - FRAC_PI_2).abs() < 1e-3,
            "{}",
            inverse.pitch
        );
        let eye = camera_of(inverse).origin;
        assert!((eye - Vec3::new(0.0, 2.4, 0.0)).length() < 5e-3, "{eye}");
    }
}
