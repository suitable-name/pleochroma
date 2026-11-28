//! Frames: the rigid map that carries the zones of the rough into a planned stone's own frame.
//!
//! The three frames (rough, caliper, stone), the pose axes `A`, the caliper turn `Rc` and the
//! exact map `stone = Rc^T * (A^T * (rough - center) + s * c)` are explained in
//! [`crate::rough_plan::placement`], together with [`DesignPlacement`] and the box-symmetric
//! poses ([`pose_variant`], [`POSE_COUNT`]). They live there so the editor's preform can use
//! them without the zoned planner; this module re-exports them.
//!
//! This module only turns that map into the renderer's [`ZoneFrame`] and applies it to a
//! [`ZonedAbsorption`].

pub use crate::rough_plan::placement::{DesignPlacement, POSE_COUNT, pose_variant};
use crate::rough_plan::{fit::StonePose, placement::rough_to_stone_map};
use glam::DQuat;
use pleochroma::optics::zoning::{ZoneFrame, ZonedAbsorption};

/// The rigid map from the rough frame (mm) to the stone frame (mm) of a stone placed with
/// `pose`, for a design placed by `design`.
///
/// `None` when the pose is not a proper rotation, the scale is not positive, or `design` is
/// not valid.
#[must_use]
pub(crate) fn rough_to_stone_frame(
    pose: &StonePose,
    design: &DesignPlacement,
) -> Option<ZoneFrame> {
    let map = rough_to_stone_map(pose, design)?;
    let rotation = DQuat::from_mat3(&map.rotation).normalize();
    rotation.is_finite().then_some(ZoneFrame {
        rotation,
        translation: map.translation,
    })
}

/// The zones of the rough, expressed in the frame of a stone placed with `pose`: the geometry
/// of `rough_zoned` (mm, rough frame) composed with [`rough_to_stone_frame`].
///
/// Only the geometry moves: the absorptions, the zone count and the softness are kept, and the
/// rigid map keeps every length. A zoning placed by a pose does not follow the crystal axis
/// (the renderer would replace the stone frame by the axis frame), so `follows_axis` is cleared.
#[must_use]
pub(crate) fn zones_in_stone_frame(
    rough_zoned: &ZonedAbsorption,
    pose: &StonePose,
    design: &DesignPlacement,
) -> Option<ZonedAbsorption> {
    let frame = rough_to_stone_frame(pose, design)?;
    let mut zoned = rough_zoned.transformed(&frame);
    zoned.follows_axis = false;
    Some(zoned)
}
