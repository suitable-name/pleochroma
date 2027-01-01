//! Everything specific to dispatching an export's remote lane against an
//! `pleochroma-worker`: whether remote is even available and within its advertised
//! limits ([`capability`]), how big a chunk to claim next given the rate observed so
//! far ([`rate`]), and running the dispatch loop for the whole concurrent phase
//! ([`dispatch`]).
//!
//! # Where disjointness comes from
//!
//! Nothing here hands out sample ranges itself: every chunk comes from
//! `SampleCursor::claim`, the single shared atomic claim point local and remote both
//! draw from. This module only decides how much to claim next
//! ([`rate::remote_claim_samples`]: a target duration for the peer's kind, held to
//! what one request may carry and to the remote lane's share of what is left) and runs each claimed chunk to completion or failure
//! ([`dispatch::run_remote_batch`]).
//!
//! # Partial completion, not failure
//!
//! A chunk that comes back short (dropped connection, worker-side error, early
//! `DONE`) is not automatically an export failure: [`dispatch::run_remote_lane`]
//! merges whatever prefix completed and hands the remainder back to
//! `SampleCursor::return_to_local` for the local lane, as long as one exists
//! (`ComputeTarget::Both`). With `ComputeTarget::RemoteOnly` there is no local lane, so
//! the lane keeps the remainder and sends it again; `REMOTE_ONLY_ATTEMPTS` failures in
//! a row, or a refusal that cannot change, make a fatal [`dispatch::RemoteLaneOutcome`].
//!
//! # Live passes
//!
//! `live_pass` (the `adaptive-sampling` feature and unit test builds) is the client of the live
//! passes: an adaptive render gives a joined worker a share of one pass's live tiles. Without
//! the feature a shipped build has no such client, and no live pass is sent.
//!
//! # Final picture only
//!
//! [`final_image`] is the other transfer: one `FinalImageRequest` per image, the remote
//! renders AND tone-maps, the viewer receives one PNG. No sample cursor; the local lanes trace
//! at most a reserved tail (`worker::final_picture`).
mod capability;
mod dispatch;
mod final_image;
#[cfg(test)]
mod lane_peer_tests;
#[cfg(any(test, feature = "adaptive-sampling"))]
mod live_pass;
#[cfg(test)]
mod oversize_tests;
mod rate;
mod reply_watch;
#[cfg(test)]
mod test_updates;

pub(in crate::bridge::export_thread) use capability::{REMOTE_MIN_SPP, exceeds_pixel_cap};
pub use capability::{RemoteCapability, RemoteUnavailable, probe_remote};
pub(in crate::bridge::export_thread) use dispatch::{
    RemoteLaneJob, RemoteLaneOutcome, RemoteProgress, outcome_of_join, run_remote_lane,
    scene_state_from_snapshot, scene_state_from_snapshot_with,
};
pub use final_image::forget_final_picture_refusals;
pub(in crate::bridge::export_thread) use final_image::{
    Decline, FinalPictureFollowUp, FinalPictureOutcome, FinalPictureStamp, LocalShare,
    MEASURED_SAMPLES, TransferPlan, cancellable_pause, final_picture_follow_up,
    final_picture_refused, picture_with_retries, plan_export_transfer, planned_viewer_share,
    record_share_arrival, record_split_rates, remember_final_picture_refused,
    run_final_image_request, split_rates, stamp_final_picture, wants_measuring,
};
#[cfg(test)]
pub(in crate::bridge::export_thread) use final_image::share_limit;
#[cfg(any(test, feature = "adaptive-sampling"))]
pub(in crate::bridge::export_thread) use live_pass::{LivePassClient, LivePassFailure, LiveStream};
pub(in crate::bridge::export_thread) use rate::{
    REMOTE_CALIBRATION_SAMPLES, RemoteCalibration, UNMEASURED_RATE, calibrate_remote_rate,
};
