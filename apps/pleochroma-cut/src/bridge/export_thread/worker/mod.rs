//! The render worker of an export. [`render_image_rgba`] renders one finished picture for the
//! still export ([`run_export_tapped`]) and for every frame of the tilt video, by one of the two
//! transfers. `render_accumulation` is the full-data half: it runs the local and remote lanes
//! together and merges every sample exactly once. A video passes one [`AccumulationCarry`]
//! through all its frames; a still starts with a fresh one.

mod core;
mod export;
pub(super) mod export_ray;
mod final_picture;
mod final_picture_note;
#[cfg(test)]
mod lost_light_tests;
mod taps;
#[cfg(test)]
mod tests;
mod types;

// `run_export` is the tests' entry point; the app passes its taps to `run_export_tapped`.
pub use core::RenderSetup;
#[cfg(test)]
pub use export::run_export;
pub use export::{StillExport, run_export_tapped};
pub use final_picture::{RenderedImage, render_image_rgba};
pub use taps::{LinearImage, LinearImageKind, RawTapSink, RenderTaps};
pub use types::AccumulationCarry;
// `render_local_share` is used outside `worker` only by `hybrid_export_tests` (a sibling of
// `worker` under `export_thread`), which needs this re-export to reach it. The other re-exports
// here are test-only too, for that module's cross-check against `render_accumulation`.
#[cfg(test)]
pub(super) use core::render_accumulation;
#[cfg(test)]
pub(in crate::bridge::export_thread) use core::{LocalShareEnd, ShareCarry, render_local_share};
#[cfg(test)]
pub(super) use types::{Accumulation, AccumulationOutcome};
