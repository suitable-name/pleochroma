//! The geometry of a posed stone: turning it with the pointer, facing the camera, and the framing
//! of a Product Shot. No window, no lock.

use crate::gui::solid_preview::preview_state::CameraPose;
use glam::{Mat3, Vec3};
use pleochroma::{
    geometry::{
        plane::GpuFacetPlane,
        stone_metrics::{SolidStatus, build_solid_mesh_geom},
        tool::ToolPrimitive,
    },
    optics::raytracer::{Camera, DEFAULT_FOV_DEG},
    render_setup::StonePose,
};
use pleochroma_solid::preview::camera::{
    fit_distance_for_view, orbit_distance_bounds, pan_pose, unroll_drag_delta,
};

/// Degrees of tilt or turn per logical pixel of a pose drag: the orbit's 0.008 radians per pixel.
const DEGREES_PER_PIXEL: f32 = 0.458_366_24;

/// The camera elevation Product Shot sets, in degrees.
pub(super) const PRODUCT_SHOT_PITCH_DEG: f32 = 15.0;

/// Passes of the Product Shot's pose and pan, which depend on each other through the eye the pan
/// moves: the pan places the contact point of the posed stone, the pose faces the panned eye.
const PRODUCT_SHOT_PASSES: usize = 4;

/// The pose after a drag of `(dx, dy)` logical pixels in the picture, relative to the camera at
/// `yaw`: the stone turns exactly as it appears to turn under an orbit drag of the same pixels
/// (`orbit_step`), with the camera and the lights staying put. Vertical tips the posed stone
/// about the camera's right axis (down rolls its top towards the viewer, from whatever side the
/// camera looks), horizontal turns it about the world vertical (right turns its front to the
/// right), at the orbit's degrees per pixel.
///
/// The deltas are first mapped through the camera `roll`, as an orbit drag's are, so a rolled
/// view drags along the picture. The result is read back into tilt, turn and spin
/// ([`StonePose::from_rotation`]), so there is no stop: a tip past table up or table down
/// carries on smoothly, like the orbit over the pole. A non-finite delta changes nothing.
#[must_use]
pub fn pose_drag_step(pose: StonePose, yaw: f32, roll: f32, dx: f32, dy: f32) -> StonePose {
    if !dx.is_finite() || !dy.is_finite() {
        return pose;
    }
    let (dx, dy) = unroll_drag_delta(roll, dx, dy);
    // The camera at `yaw` has the right axis `(cos yaw, 0, -sin yaw)` at every pitch, over the
    // pole too (`Camera::new`); turning about it moves the top towards the eye.
    let tipped = if dy == 0.0 {
        pose
    } else {
        let right = Vec3::new(yaw.cos(), 0.0, -yaw.sin());
        let tip = Mat3::from_axis_angle(right, (dy * DEGREES_PER_PIXEL).to_radians());
        StonePose::from_rotation(tip * pose.rotation(), pose)
    };
    // A turn about the world vertical adds to the turn exactly: `Ry(a) * Ry(turn) = Ry(turn + a)`.
    StonePose {
        turn_deg: dx.mul_add(DEGREES_PER_PIXEL, tipped.turn_deg),
        ..tipped
    }
    .clamped()
}

/// The unit direction from the model origin to the eye of the camera `yaw`, `pitch` (radians),
/// `roll` and `pan`: the eye after the roll and the pan, not the orbit angles alone. `None` when
/// the angles do not make a camera.
#[must_use]
pub(super) fn eye_direction(yaw: f32, pitch: f32, roll: f32, pan: [f32; 2]) -> Option<Vec3> {
    Some(
        Camera::new(yaw, pitch, 1.0, DEFAULT_FOV_DEG)
            .ok()?
            .with_roll(roll)
            .with_pan(pan)
            .origin
            .normalize_or_zero(),
    )
}

/// What Face the Camera sets: the pose that turns the table to the eye of the camera, with the
/// current `spin_deg` kept. `None` when the angles do not make a camera.
#[must_use]
pub fn face_camera_pose(
    yaw: f32,
    pitch: f32,
    roll: f32,
    pan: [f32; 2],
    spin_deg: f32,
) -> Option<StonePose> {
    Some(StonePose::facing(
        eye_direction(yaw, pitch, roll, pan)?,
        spin_deg,
    ))
}

/// What Product Shot sets: the camera and the pose of a stone standing on the tray with room for
/// its mirror image below.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProductShot {
    /// The pose: the table faces the camera, the spin is kept.
    pub pose: StonePose,
    /// The camera yaw in radians: unchanged.
    pub yaw: f32,
    /// The camera elevation in radians: `PRODUCT_SHOT_PITCH_DEG`.
    pub pitch: f32,
    /// The camera roll in radians: `0`.
    pub roll: f32,
    /// The orbit distance: Fit for a stone of twice the bounding radius.
    pub distance: f32,
    /// The pan that puts the contact point of the posed stone at the picture's centre.
    pub pan: [f32; 2],
}

/// The pan, in image half-heights, that puts the world point `point` at the centre of the picture
/// of the unpanned camera `yaw`, `pitch` at `distance` in a picture of `aspect` (width over
/// height), through the pan clamp of a drag (`pan_pose`): the stone's centre stays inside the
/// picture. `None` when the pose does not make a camera.
#[must_use]
pub(super) fn pan_for_point(
    point: Vec3,
    yaw: f32,
    pitch: f32,
    distance: f32,
    aspect: f32,
) -> Option<[f32; 2]> {
    let camera = Camera::new(yaw, pitch, distance, DEFAULT_FOV_DEG).ok()?;
    let scale = distance * camera.fov_tan;
    let x = -point.dot(camera.right) / scale;
    let y = -point.dot(camera.up) / scale;
    // `pan_pose` moves the pan by `2 * dx / height` and `-2 * dy / height`: a picture of height 1
    // turns the wanted pan into the drag that makes it, clamped as the drag is.
    Some(
        pan_pose(
            CameraPose {
                roll: 0.0,
                yaw,
                pitch,
                distance,
                pan: [0.0, 0.0],
            },
            x / 2.0,
            -y / 2.0,
            aspect,
            1.0,
        )
        .pan,
    )
}

/// The lowest vertex of `vertices` after the pose `pose`: where the stone touches the tray.
fn contact_point(vertices: &[Vec3], pose: StonePose) -> Vec3 {
    let rotation = pose.rotation();
    vertices
        .iter()
        .map(|v| rotation * *v)
        .min_by(|a, b| a.y.total_cmp(&b.y))
        .unwrap_or(Vec3::ZERO)
}

/// Product Shot for a stone with the given `vertices` (the solid's corners as designed), the
/// camera's current `yaw`, the current `spin_deg` and a picture of `aspect` (width over height).
/// The live view (`with_corners`) and the export (`StoneMeasures`) measure the vertices.
///
/// The camera drops to `PRODUCT_SHOT_PITCH_DEG` with no roll and its yaw kept; the stone faces
/// it (Face the Camera: the eye after the pan, so pose and pan are settled together over a few
/// passes); the distance is Fit for twice the bounding radius, which leaves room for the mirror
/// image; and the pan puts the contact point at the picture's centre, stone above, mirror image
/// below. `None` when there are no vertices or the yaw does not make a camera.
#[must_use]
pub fn product_shot(
    vertices: &[Vec3],
    yaw: f32,
    spin_deg: f32,
    aspect: f32,
) -> Option<ProductShot> {
    let radius = vertices
        .iter()
        .copied()
        .map(Vec3::length)
        .fold(0.0_f32, f32::max);
    if !radius.is_finite() || radius <= 0.0 {
        return None;
    }
    let aspect = if aspect.is_finite() && aspect > 0.0 {
        aspect
    } else {
        1.0
    };
    let pitch = PRODUCT_SHOT_PITCH_DEG.to_radians();
    let (min_distance, _) = orbit_distance_bounds(f64::from(radius));
    let distance = fit_distance_for_view(f64::from(2.0 * radius), aspect).max(min_distance);
    let mut pan = [0.0_f32, 0.0];
    let mut pose = StonePose::IDENTITY;
    for _ in 0..PRODUCT_SHOT_PASSES {
        pose = face_camera_pose(yaw, pitch, 0.0, pan, spin_deg)?;
        pan = pan_for_point(contact_point(vertices, pose), yaw, pitch, distance, aspect)?;
    }
    Some(ProductShot {
        pose,
        yaw,
        pitch,
        roll: 0.0,
        distance,
        pan,
    })
}

/// The corners of the solid the planes and tools bound, as designed; empty when they close no
/// solid.
pub(in crate::gui::render) fn solid_vertices(
    planes: &[GpuFacetPlane],
    tools: &[ToolPrimitive],
) -> Vec<Vec3> {
    crate::gui::window_thread::note_blocking("the solid of the stone");
    let halfspaces: Vec<_> = planes
        .iter()
        .copied()
        .map(GpuFacetPlane::to_halfspace_f64)
        .collect();
    match build_solid_mesh_geom(&halfspaces, tools) {
        SolidStatus::Closed(mesh) => mesh.positions.iter().map(|p| p.as_vec3()).collect(),
        _ => Vec::new(),
    }
}

#[cfg(test)]
pub(super) mod tests;
