//! The export side of [`crate::design::Design`]: the [`pleochroma_formats::asc::AscSchedule`], the
//! full plane arrangement, and the meshed solid with its measurements.
//!
//! Each has an "already solved" variant next to the wrapper that solves first; see
//! [`crate::design::Design::to_asc_schedule_from_solved`] for why.

mod concave;
pub mod concave_frame;
mod planes;
mod provenance;
mod refractive;
mod schedule;

#[cfg(test)]
mod concave_frame_tests;
#[cfg(test)]
mod concave_mismatch_tests;
#[cfg(test)]
mod concave_tests;
#[cfg(test)]
mod tests;

pub use concave::{ConcaveResolveError, FlatAndTools, ToolPlacements, resolve_tiers_on_planes_in};
pub use concave_frame::ConcaveFrame;
pub use provenance::{AlignedMasts, CutPlane, DesignPlanes, PlaneSource, ProvenancedPlane};
pub use schedule::{
    CONCAVE_FOOTNOTE_MARKER, concave_facet_footnote, concave_tool_footnote, meet_name_is_asc_safe,
    strip_generated_concave_footnotes,
};
