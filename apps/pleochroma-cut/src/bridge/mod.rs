/// The tiles of the adaptive CPU passes and the buffers they hold.
#[cfg(any(test, feature = "adaptive-sampling"))]
pub mod adaptive_tiles;
pub mod center_card;
pub mod export_thread;
pub mod frame_cache;
#[cfg(test)]
mod gpu_test_support;
pub mod library;
/// Shared pixel buffer used to pass rendered frames to the UI.
pub mod pixel_buffer;
pub mod preview_render;
pub mod preview_wait;
pub mod progress_note;
pub mod remote;
pub mod render_effects;
pub mod render_thread;
pub mod sample_cursor;
/// The GPU shader cache, built in the background at startup.
pub mod shader_cache;
pub mod solve_note;

pub mod optical_overlay;

/// What a CPU tracing loop asks between two pieces of work: `true` ends it.
///
/// The callers pass a read of their cancel flag; a test also counts the questions.
pub type StopCheck<'a> = &'a (dyn Fn() -> bool + Sync);
