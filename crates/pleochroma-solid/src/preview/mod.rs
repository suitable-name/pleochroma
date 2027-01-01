//! The Solid/Diagram frame pipeline, run by both the desktop app and the web app.
//!
//! A design is planned into a plane arrangement, a facet style and the facet tables, then
//! rasterized (solid, "Both" edges layer, or the 2D diagram) with hover and selection
//! overlays. The desktop runs these on worker threads and the web app on its main thread,
//! through the same functions:
//!
//! - [`build_planned_frame`] (the planner, around [`crate::live_update::plan_preview_limited`]);
//! - [`render_request`] (resolve one [`RedrawRequest`] against [`WorkerMemory`],
//!   rasterize, build the diagram) returning a [`RenderedFrame`];
//! - [`PreviewPipeline`], the two run back to back on one thread;
//! - [`camera`]'s orbit/zoom/pose math and [`view`]'s hit testing, raster sizing,
//!   selection stepping and dirty-tier diff.
//!
//! The desktop keeps its threads, its `RedrawGate` coalescing and the Slint
//! pixel-buffer conversion.
//!
//! The promise to both apps is: same code, same picture within one pixel at edges. The
//! drawing code is shared, but the platform math library (`sin`, `cos`, `tan` and `hypot`,
//! which `wasm32` takes from another library than a desktop target) rounds some arguments
//! differently, so a boundary pixel can move from one target to another. The tests therefore
//! pin the frames of both construction paths on x86_64 Linux with glibc (a failed pin prints
//! what it computed), and check the two paths against each other on every target, where they
//! are meant to agree.

pub mod camera;
mod codes;
mod pipeline;
mod plan;
mod render;
mod request;
mod resolve;
mod state;
mod tables;
#[cfg(any(test, feature = "test-support"))]
pub mod test_pins;
#[cfg(test)]
mod tests;
mod text_status;
mod types;
pub mod view;

pub use codes::{ViewMode, ViewSerial};
pub use pipeline::PreviewPipeline;
pub use plan::{
    build_planned_frame, build_planned_frame_themed, build_planned_frame_with, restyle_for_theme,
};
pub use render::{
    DEFAULT_MESH_BOUNDING_RADIUS, RenderedFrame, forget_document, render_request,
};
pub use request::{PlanJob, PlannedFrame, RedrawRequest, ViewSlot, panel_kind_from_index};
pub use state::{
    Outlines, PROVISIONAL_BASE, SharedOutlines, WorkerMemory, frame_answers_revision,
    is_provisional_generation, provisional_generation, provisional_revision, publish_display_scale,
};
pub use tables::{FacetTables, numbering_of_map};
pub use text_status::size_refused_sentence;
pub use types::{
    CameraPose, FacetOverlay, FrameGeometry, GearWheel, PickBuffer, PickBufferError,
    StoneGeometryBuf,
};
