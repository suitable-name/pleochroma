//! Tests for `stream_emit`, one topic per file.
//!
//! [`pending_delta`] covers delta coalescing, [`batch_sizing`] the adaptive sub-batch size,
//! [`downsample`] the reduced-resolution `PREVIEW`, [`cadence`] the effective cadence,
//! [`emit_tick`] one cadence-tick emission, [`liveness`] stream-timeout classification and
//! the heartbeat, [`in_flight`] what a streaming connection answers to other messages and
//! the write bound it leaves behind, [`pacing`] the tick and heartbeat clocks of the main loop, [`stall`] the
//! producer-stall watchdog and the bounded wind-down end to end, [`ray_failures`] declined
//! ray ranges and [`adaptive_link`] adaptive compression on a throttled or fast wire.
//! [`probe_cancel`] covers a calibration probe cancelled during its CPU sample.
//! [`final_ended`] checks the last cancellation check before each final payload and `DONE`.
//! [`viewer_light`] the light of a tilted streamed frame.
//! [`fixtures`] holds the scene, state and request builders shared by them.

mod adaptive_link;
mod batch_sizing;
mod cadence;
mod cancel_hook;
mod downsample;
mod emit_final;
mod emit_tick;
mod end_to_end;
mod final_ended;
mod fixtures;
#[cfg(feature = "gpu")]
mod hybrid_split;
mod in_flight;
mod liveness;
mod pacing;
mod pass_folding;
mod pending_delta;
mod probe_cancel;
mod ray_failures;
mod source_rules;
mod stall;
mod trace_panic;
mod viewer_light;
