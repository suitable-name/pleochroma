//! The live-viewport render thread.
//!
//! It consists of `RenderContext` (the render configuration the GUI
//! writes into while the viewport is live), the progressive-accumulation loop that reads a
//! per-frame snapshot of it, and what that loop dispatches to: the CPU scanline tracer, the
//! GPU backend wrapper and the gemological metrics worker.
//!
//! The modules, by what they do:
//!
//! - what the window writes and the snapshot of one frame: `context`;
//! - the loop, one step per file: `worker`; what it decides per frame: `local_preview`,
//!   `interactive`, `live_split`, `remote_lane`, `pacing`, `posed_stone`; how a pass ends:
//!   `pass_end`;
//! - the two image engines and their split between processor and card: `engine`, `gpu_backend`,
//!   `scanline`, `whitted_scanline`, `rows`;
//! - what speeds up a still view: `viewport_cache`, `reshade_view`, `adaptive_view` (the
//!   `adaptive-sampling` feature);
//! - the workers beside the loop: `metrics_worker` (with `metrics`), `tray_shadow_worker`;
//!   how their results are handed over: `handover`;
//! - the way to the window: `display_thread`, `denoise`, `redraw_gate` (also used by
//!   `gui::remote::orchestrator`), `frame_helpers`, `trace_state`, `progress`;
//! - measuring it all: `benchmark` (the `render-bench` feature).
//!
//! Each module's own doc has the details.
//!
//! # Local+Remote combined live rendering
//!
//! Once the camera settles, `LiveComputeTarget::Both` (the default) keeps this thread's
//! local tracing running alongside a dispatched remote render; both contribute to the same
//! displayed image. `LiveComputeTarget::RemoteOnly` instead suspends local tracing for the
//! image's whole lifetime.
//!
//! **The two engines never write one buffer.** `accum_buffer` stays a plain `Vec<Vec3>`
//! owned outright by this thread, touched under no lock. The remote side's radiance
//! lives in `RenderContext::live_epoch` (`bridge::sample_cursor::live::LiveEpoch`): one
//! merged sum of finished chunks plus the in-flight chunk's own `Accumulator`, which
//! the remote connection thread sums `FRAME` deltas into. This thread only reads them,
//! and only at the display cadence (`pacing::DENOISE_MIN_INTERVAL`, not per traced sample):
//! a short lock, a full-buffer read, an elementwise add into a scratch buffer for that
//! cycle alone. Neither engine's buffer is ever discarded or overwritten by the other.
//!
//! **Disjoint sample ranges.** The epoch owns one shared cursor over `[0, target_samples)`.
//! The remote lane claims chunks sized to a second or two of the worker's measured rate,
//! and every frame this loop claims its own `spp`-sample range from the same cursor
//! ([`live_split::local_frame_claim`]) and traces it at that absolute offset. The combined
//! display divides the local sum plus the remote sum plus the in-flight chunk's buffer by
//! the matching total count, and is denoised once. Tracing stops once that total reaches
//! `target_samples`, the single global target.
//!
//! **Suspension while remote owns the image.** `remote.active` and
//! `resolve_remote_ownership` decide it. For `RemoteOnly`, a resolved `remote.active ==
//! true` suspends tracing outright once the coordinator has answered (`remote.answered`),
//! because local racing back in over a finished remote
//! image is a live risk there. For `Both` that cannot happen (local only adds into a
//! display-time sum), so `remote.active` gates `should_combine_remote` instead. The release
//! condition of `resolve_remote_ownership` drives both effects.

#[cfg(any(test, feature = "adaptive-sampling"))]
mod adaptive_view;
#[cfg(any(test, feature = "render-bench"))]
pub mod benchmark;
mod context;
mod denoise;
mod engine;
pub use engine::{ray_approximation_note, remote_allowed};
mod display_thread;
mod frame_helpers;
#[cfg(feature = "ui-harness")]
pub use frame_helpers::TraceFrame;
#[cfg(feature = "ui-harness")]
pub use frame_helpers::{TRACE_TOTAL_CAP, TraceWatch, accepted_live_frame};
mod gpu_backend;
mod handover;
mod interactive;
mod live_split;
mod local_preview;
mod metrics;
mod metrics_worker;
mod pass_end;
pub use pass_end::material_refusal;
#[cfg(test)]
pub use pass_end::test_materials;
mod posed_stone;
mod redraw_gate;
mod remote_lane;
mod reshade_view;
mod rows;
mod scanline;
mod tray_shadow_worker;
mod viewport_cache;
mod whitted_scanline;

pub use context::{
    ColorTarget, DesignFileMaterial, DesignNames, Holds, JobStone, LightStamp, MaterialOverrides,
    PhysicsColors, PlanesOwner, PoseHolds, RenderContext, RowMaterial, ViewColor,
    apply_material_overrides, apply_optics_overrides, effective_live_target, faceting_machine_of,
    load_env_map,
};
/// The switch groups of [`RenderContext`], named by the tests that build a context literal.
#[cfg(test)]
pub use context::{PictureSwitches, Suspension, ViewFollows};
pub use denoise::{DenoiseScratch, FirstHitSnapshot, tonemap_running_average};
pub use gpu_backend::PREPARING_STATUS as GPU_PREPARING_STATUS;
pub use metrics::hash_planes;
#[cfg(any(test, feature = "ui-harness"))]
pub use metrics_worker::{ViewScoredUnder, held_stone_key};
pub use metrics_worker::{ViewFigures, newest_only, stone_key_of};
pub use redraw_gate::{EnqueueError, RedrawGate, retry_in_background};

mod pacing;
pub mod progress;
mod trace_state;
mod worker;
pub use worker::spawn_render_thread;
