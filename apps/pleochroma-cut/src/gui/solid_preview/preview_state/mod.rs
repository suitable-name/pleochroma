//! The editor-side controller for the solid preview.
//!
//! [`SolidPreviewState`] coalesces a burst of redraw requests (an orbit drag, a fast-typed
//! edit) down to the last one, under the same [`RedrawGate`] contract as the path-traced
//! view. Finished frames go to a [`PreviewSink`], which the Slint side implements.
//!
//! # Threads
//!
//! Requests are submitted from the UI thread and return at once. Two worker threads, spawned
//! lazily, do the work:
//!
//! - The **plan worker** ([`plan_worker`]) alone runs the expensive solve. It has its own
//!   [`RedrawGate`], so a burst of edits runs as the current solve, then the latest queued one.
//! - The **render worker** ([`render`]) owns the mesh cache and the rasterizer, neither of
//!   which is `Sync`. It handles `Reproject`, `UpdateFacetOverlay` and the plan worker's
//!   `Planned` frame. It never solves, so a camera drag is not blocked by a slow solve.
//!
//! The plan worker hands its frame over through [`SolidPreviewState::submit`], using the
//! `Weak` handle back to this state (`self_weak`).
//!
//! Every queued request carries its picture token through planning, drawing and delivery.
//! The sink shows only the current picture. A plan for a different picture of the same
//! document can still publish its solved design without drawing.
//!
//! Whether the planes close a stone is found out by the render worker, which builds the mesh
//! (`resolve_planned` in `pleochroma_solid`); the planner builds none.
//!
//! A panic of either worker costs one picture and not the thread. The failure is remembered
//! (`health`), and the picture is dimmed and named until a good one has been drawn.
//!
//! # Where `last_solved` lives
//!
//! `EditorState` is `Rc<RefCell<..>>`, which the worker thread cannot reach, and
//! [`PreviewSink`] must stay `Send + Sync`. So [`PreviewSink::apply`] receives the solved
//! tiers as plain `Send` data, and the wiring layer keeps them in a shared `Arc<Mutex<..>>`
//! for the editor to read when it builds the next [`request::ReplanRequest`].
//!
//! # `PreviewSink`
//!
//! [`SolidPreviewState`] is written against the [`PreviewSink`] trait, not a
//! `slint::Weak<MainWindow>`, so a synchronous fake (`tests::FakeSink`) can drive its tests.

//!
//! # The pipeline lives in `pleochroma_solid::preview`
//!
//! The planner, the request types, the render worker's state machine and its draw step
//! live in `pleochroma_solid::preview`, shared with the web app. This module keeps the
//! threads, the gates and the Slint pixel-buffer conversion, and re-exports the shared items.
//! The byte-identity pins of the rendered output live in the crate
//! (`pleochroma_solid::preview::test_pins`); `tests::pins` checks this app's frame path against
//! them.

use super::{
    mesh_cache::MeshCache, raster::SolidRasterizer, to_diagram_pixel_buffer, to_pixel_buffer,
};

use crate::bridge::render_thread::RedrawGate;

mod controller;
mod draw_state;
mod health;
mod picture;
mod plan_worker;
mod render;
mod request;
mod sink;
mod state;
#[cfg(test)]
mod tests;
mod types;

pub use controller::{SolidPreviewState, StoneRedraw};
pub use health::{PICTURE_FAILED_TEXT, PictureFailure};
pub use picture::{PictureSubject, PictureToken, Verdict};
pub use request::{ReplanRequest, StampedPlan};
pub use sink::{DEFAULT_MESH_BOUNDING_RADIUS, FiledPlan, LateFindings, PreviewFrame, PreviewSink};
#[cfg(test)]
pub(in crate::gui) use render::tracer_planes;
#[cfg(test)]
pub(in crate::gui) use sink::NullSink;
pub use types::{
    CameraPose, FacetOverlay, FacetOwners, FrameGeometry, LastSolved, PickBuffer, SolidLastSolved,
    SolidPickState,
};
