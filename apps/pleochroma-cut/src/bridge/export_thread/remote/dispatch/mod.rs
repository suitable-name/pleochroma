//! Dispatching against a remote worker: one `RenderRequest` ([`run_batch::run_remote_batch`]),
//! building its `SceneState` ([`scene_state::scene_state_from_snapshot`]), the
//! cross-thread progress state a running lane publishes ([`progress::RemoteProgress`]),
//! and the lane itself that repeatedly claims and dispatches chunks for the whole
//! concurrent phase ([`lane::run_remote_lane`]).

mod lane;
mod progress;
mod run_batch;
mod scene_state;
#[cfg(test)]
mod tests;

pub(in crate::bridge::export_thread) use lane::{
    RemoteLaneJob, RemoteLaneOutcome, outcome_of_join, run_remote_lane,
};
pub(in crate::bridge::export_thread::remote) use lane::{
    REMOTE_ONLY_ATTEMPTS, pause_remote_lane, remote_retry_backoff, retry_note,
};
pub(in crate::bridge::export_thread) use progress::RemoteProgress;
pub(in crate::bridge::export_thread) use run_batch::{
    BatchEnd, RemoteBatchOutcome, run_remote_batch,
};
pub(in crate::bridge::export_thread) use scene_state::{
    scene_state_from_snapshot, scene_state_from_snapshot_with,
};
