//! The log lines of the batch router.
//!
//! One `info` line per viewer batch served and per lane lost; lanes coming and going with the
//! two-second linger, and every placement run, stay at `debug`.

use crate::coordinator::{LaneKey, job::machines_text};
use std::{collections::BTreeMap, time::Duration};

/// Logs how a viewer batch ended, once, at its `BATCH_DONE`.
///
/// `on` counts the items each machine traced, in the format of the render-request line (for
/// example `a6000 x7 + own x3`).
pub(super) fn log_batch_served(
    request_id: u32,
    items: usize,
    failed: u32,
    cancelled: bool,
    on: &BTreeMap<LaneKey, u32>,
    elapsed: Duration,
) {
    tracing::info!(
        request_id,
        items,
        failed,
        cancelled,
        on = %machines_text(on),
        ?elapsed,
        "coordinator: served a batch"
    );
}

/// Logs that a batch lane was lost, with the machine and the reason.
pub(super) fn log_lane_lost(key: &LaneKey, why: &str) {
    tracing::info!(machine = %key, %why, "coordinator: a batch lane was lost");
}

/// Logs that a batch lane was released or stopped and left the router.
pub(super) fn log_lane_released(key: &LaneKey) {
    tracing::debug!(machine = %key, "coordinator: a batch lane was released");
}

/// Logs that a batch lane started.
pub(super) fn log_lane_acquired(key: &LaneKey, window: u16) {
    tracing::debug!(machine = %key, window, "coordinator: a batch lane was acquired");
}

/// Logs one placement run: the lane, its items, the estimated finish (seconds) on the best lane
/// and on the chosen one, and how long the head item waited.
pub(super) fn log_placement(
    lane: &LaneKey,
    items: usize,
    best_secs: Option<f64>,
    chosen_secs: Option<f64>,
    waited: Duration,
) {
    tracing::debug!(
        %lane,
        items,
        ?best_secs,
        ?chosen_secs,
        ?waited,
        "coordinator: placed batch items"
    );
}
