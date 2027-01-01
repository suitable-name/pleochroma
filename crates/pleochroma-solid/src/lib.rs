//! Pure-CPU solid rasterizer and 2D faceting diagram for a design's
//! [`pleochroma::geometry::stone_metrics::SolidMesh`], independent of the GPU path
//! tracer -- see this crate's own README for the full picture.
//!
//! [`raster`] is a pure-Rust rasterizer with its own unit tests. [`mesh_cache`]
//! caches the `SolidMesh` build plus a one-time ring-simplification pass against
//! the design's plane-set hash. [`facet_map`] maps a rasterized `facet_id` back to
//! its tier/orbit-member for hover/click/selection and the critical-angle overlay;
//! [`live_update`] decides which geometry to draw after an edit (`plan_preview_limited`,
//! a finished solve with a pinned/fresh/failed-tiers/unsolvable outcome and no
//! clock, since `std::time::Instant` panics at runtime on
//! `wasm32-unknown-unknown`); [`edges_layer`] is the "Both"
//! view mode's transparent-fill, opaque-edges render; [`diagram2d`] is the
//! GemCAD-style three-panel (crown/pavilion/profile) 2D faceting diagram, with its
//! own per-pixel facet-picking buffer. [`text`] is the size table and the typesetter every
//! text of [`raster`] and [`diagram2d`] is shaped, measured and drawn with (the fonts of
//! `pleochroma-text`). [`preview`] is the frame pipeline
//! on top of them (plan, resolve, rasterize, with hover/selection overlays), which
//! the desktop's worker threads and the web app's main thread both drive.
//!
//! No GUI toolkit types, no threads, no filesystem access anywhere in this crate --
//! every caller (the desktop editor, the wasm web app) converts the RGBA8 output to
//! its own pixel-buffer type at its own boundary. The desktop's
//! `apps/pleochroma-cut/src/gui/solid_preview` re-exports the modules `diagram2d`,
//! `edges_layer`, `facet_map`, `live_update`, `mesh_cache` and `raster` under the same
//! paths, plus keeps its own `preview_state` (worker thread), `diagram_wiring`
//! (Slint callback wiring), and `to_pixel_buffer`/`to_diagram_pixel_buffer`
//! conversions -- see this crate's README.

pub mod cut_position;
pub mod diagram2d;
#[cfg(test)]
mod doc_facts_tests;
#[cfg(test)]
mod doc_facts_tests_more;
pub mod edge_pass;
pub mod edges_layer;
pub mod facet_map;
pub mod live_update;
pub mod mesh_cache;
pub mod pick;
pub mod preview;
pub mod raster;
pub mod stone;
mod stroke;
pub mod text;

/// The float to pixel conversions, one definition for every caller: no `as` cast from a float
/// is needed to turn a screen position into a pixel. Pixel `p` is centred on the integer
/// coordinate `p`, so a position belongs to pixel [`round_to_i32`] of it. Each conversion
/// saturates at the `i32` range and maps NaN to `0`: [`truncate_to_i32`] toward zero,
/// [`round_to_i32`] to the nearest integer (halves away from zero), [`floor_to_i32`] down,
/// [`ceil_to_i32`] up. [`pixel_index`] and [`pixel_span`] clamp into a buffer in integers.
pub use stroke::{
    ceil_to_i32, floor_to_i32, pixel_index, pixel_span, round_to_i32, truncate_to_i32,
};
