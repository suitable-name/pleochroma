//! Mouse-driven direct manipulation of the selected facet: the GUI-free math behind the
//! three drag handles and the Slice tool, and all their wording.
//!
//! # The pick frame
//!
//! Everything here works in the **pick frame**: physical pixels of the solid raster
//! (which is also its pick buffer), origin top-left of the letterboxed raster. A caller
//! converts pointer coordinates into it, and back out to draw handles. The projection
//! ([`projection`]) mirrors the rasterizer's own `project` and `Camera::generate_ray`
//! op for op, and takes the camera and frame size the raster used for that frame, so a
//! handle lands exactly where the facet is drawn.
//!
//! # The three handles
//!
//! A selected facet ([`FacetFrame`]) grows three handles from its centroid
//! ([`handle_layout`]), each dragging the WHOLE tier through the normal edit path:
//!
//! - **Angle**: along `d normal / d theta`; tilts the tier (degrees, snapped to 0.1, or
//!   0.01 with Shift).
//! - **Depth**: along the facet normal; moves the tier in or out (its mast, snapped to
//!   0.01 or 0.001), which pins it with a scale reference.
//! - **Index**: along `d normal / d phi`; turns the tier around the index wheel in whole
//!   teeth.
//!
//! [`drag_value`] turns pointer travel along a handle into a [`DragValue`];
//! `EditorSession::{set_tier_angle, pin_tier_mast, rotate_tier_indices}` apply it as
//! coalescing edits keyed by [`drag_coalesce_key`], so a whole gesture is one undo step.
//! [`dependents`] names the tiers that follow a drag; [`text`] holds the hint and toast
//! wording; [`slice`] turns a dragged screen line into a snapped cutting plane and the
//! provisional tier it becomes; [`meet_pick`] places the corner rings of pick mode (the
//! corner a tier is cut to) and holds its wording; [`pick_mode`] is pick mode's state machine
//! (exits, the parked Cut slider, the lit ring, the accept rules), shared by the desktop and
//! the browser; [`crystal_axis`] draws the Crystal Axis overlay over a view's picture and the
//! Diagram's profile panel and holds its handle hit test and drag.
//!
//! # What both apps share around them
//!
//! - [`target`]: which facet carries the handles, the alignment checks that hide them
//!   rather than land them on the wrong facet, and the hit-test.
//! - [`gesture`]: one drag as pure decisions -- what a press captured, which edit each
//!   throttled pointer value asks for, the live feedback and the closing toast.
//! - [`provisional`]: the Slice tool's provisional tier, edited in place until Keep or
//!   Discard; while it is at exact tangency its handles anchor on the contact of its
//!   plane with the stone (`contact`).
//! - [`selection_hint`]: the hint a newly selected facet gets -- what the three handles do
//!   with Larger Handles on, or why a tier whose angle follows a relation has no angle
//!   handle: whether it is due and its wording.
//! - [`diagram2d`]: the same three handles on the 2D Diagram view's orthographic panels
//!   -- which panel offers which handle, where the tips go, and the index handle's turn
//!   about the panel centre. Its [`PanelHandles`] carries the ordinary [`HandleLayout`], so
//!   [`drag_value`], snapping and the edit path are shared.
//!
//! The pointer <-> pick-frame mapping for a view that letterboxes its raster lives in
//! `pleochroma_solid::preview::view::ContainFit`.

mod contact;
pub mod crystal_axis;
pub mod dependents;
pub mod diagram2d;
pub mod drag;
pub mod frame;
pub mod gesture;
pub mod handles;
pub mod meet_pick;
pub mod pick_mode;
pub mod projection;
pub mod provisional;
pub mod selection_hint;
pub mod slice;
pub mod target;
pub mod text;

#[cfg(test)]
mod crystal_axis_tests;
#[cfg(test)]
mod diagram2d_index_tests;
#[cfg(test)]
mod diagram2d_tests;
#[cfg(test)]
mod draggable_tests;
#[cfg(test)]
mod frame_tests;
#[cfg(test)]
mod gesture_tests;
#[cfg(test)]
mod handle_tests;
#[cfg(test)]
mod meet_pick_tests;
#[cfg(test)]
mod pick_mode_tests;
#[cfg(test)]
mod slice_tests;
#[cfg(test)]
mod test_support;
#[cfg(test)]
mod tests;

pub use dependents::{moved_tiers, tiers_meeting, tiers_naming};
pub use diagram2d::{
    IndexRotation, PanelHandles, candidate_facets, facet_frame, panel_handles, place_handles,
    zoomed_hit_radius,
};
pub use drag::{
    DragStart, DragValue, POINTER_DEAD_ZONE_PX, SnapMode, TOUCH_DEAD_ZONE_PX, drag_coalesce_key,
    drag_value, snap_to_step,
};
pub use frame::FacetFrame;
pub use gesture::{
    ActiveDrag, AppliedEdit, DesignChange, DragHost, DragProgress, GestureAnchor, GestureEnd,
    GestureInputs, GestureSamples, GestureUndo, Step, cancel_gesture_edit, drain_value, value_fits,
};
pub use handles::{
    HANDLE_HIT_RADIUS_PX, HandleAvailability, HandleKind, HandleLayout, handle_hit_radius,
    handle_layout, hit_test,
};
pub use meet_pick::{
    CORNER_MATCH_FRACTION, PickRing, PickRingKind, RING_HIT_RADIUS_PX, VISIBLE_RADIUS_PX, hit_ring,
    pick_rings, step_ring,
};
pub use projection::{ScreenPoint, ScreenSize, project, unproject};
pub use provisional::{DiscardReason, ProvisionalSlice, SliceLine, Snapshot};
pub use slice::{
    SliceSide, SnappedFacet, flipped_mast, name_like_its_code, slice_indices, slice_normal,
    slice_tier, snap_to_gear, tangency_mast,
};
pub use target::{DrawnFrame, HandleTarget, handle_map, target_for};
