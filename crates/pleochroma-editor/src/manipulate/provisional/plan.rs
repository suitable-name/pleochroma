//! Plan a provisional tier from the line drawn on the stone.

use super::SLICE_ANGLE_STEP_DEG;
use crate::manipulate::{
    projection::{ScreenPoint, ScreenSize},
    slice::{
        SliceSide, SnappedFacet, can_append_tier, planned_slice_tier, slice_normal, snap_to_gear,
        tangency_mast,
    },
    target::camera_for_pose,
};
use glam::Vec3;
use pleochroma_cut_core::{ConstraintTier, Design, Edit};
use pleochroma_solid::preview::{CameraPose, FrameGeometry};

/// The dragged line and the camera it was drawn against, so Flip can recompute the
/// plane later even if the camera has moved since.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SliceLine {
    /// Where the drag started (pick frame).
    pub a: ScreenPoint,
    /// Where the drag ended (pick frame).
    pub b: ScreenPoint,
    /// The pick frame's size.
    pub size: ScreenSize,
    /// The camera pose of that frame.
    pub pose: CameraPose,
}

impl SliceLine {
    /// The line `a -> b` drawn on the frame `geometry` describes.
    #[must_use]
    pub const fn new(a: ScreenPoint, b: ScreenPoint, geometry: &FrameGeometry) -> Self {
        Self {
            a,
            b,
            size: ScreenSize::new(geometry.size.0 as f32, geometry.size.1 as f32),
            pose: geometry.camera,
        }
    }

    /// The cutting-plane normal for the cut `side`; `None` for a line too short to
    /// define one.
    #[must_use]
    pub fn normal(&self, side: SliceSide) -> Option<Vec3> {
        let camera = camera_for_pose(self.pose)?;
        slice_normal(&camera, self.a, self.b, self.size, side)
    }
}

/// What a slice line turns into before it becomes a session.
#[derive(Debug, Clone)]
pub struct SlicePlan {
    /// The plane snapped to the gear.
    pub snapped: SnappedFacet,
    /// The tier at tangency with its final name.
    pub tier: ConstraintTier,
}

/// The snapped facet and provisional tier for `line` on `design`'s stone.
///
/// The gear offset determines the snapped azimuth. The initial cut touches the stone
/// at tangency. The tier takes its cutting-order code if free, otherwise the next
/// free block name. Degenerate lines, exhausted IDs or changed meet targets give `None`.
#[must_use]
pub fn plan_slice(
    line: &SliceLine,
    side: SliceSide,
    corners: &[Vec3],
    design: &Design,
    symmetric: bool,
) -> Option<SlicePlan> {
    let normal = line.normal(side)?;
    let gear = design.meta.gear_teeth_abs();
    let offset = design.meta.gear_index_offset;
    let snapped = snap_to_gear(normal, gear, offset, SLICE_ANGLE_STEP_DEG);
    let mast = tangency_mast(snapped.normal(gear, offset), corners);
    let tier = planned_slice_tier(design, &snapped, mast, symmetric)?;
    Some(SlicePlan { snapped, tier })
}

/// Append the supplied tier verbatim to a copy and return its index.
///
/// [`plan_slice`] has already named generated tiers. Authored names are equally valid here.
/// Returns `None` if IDs run out or an existing live or stored meet would change.
#[must_use]
pub fn with_provisional_tier(design: &Design, tier: ConstraintTier) -> Option<(Design, usize)> {
    if !can_append_tier(design, &tier) {
        return None;
    }
    let mut provisional = design.clone();
    let index = provisional.tiers.len();
    provisional.apply_edit(Edit::AddTier { index, tier }).ok()?;
    Some((provisional, index))
}
