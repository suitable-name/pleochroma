//! The three steps `serve_tilt`, `serve_ri_range` and `serve_pattern_score` share when they forward
//! a request whole to one idle joined worker: arming the worker socket and writing the request, and waiting for an idle
//! worker to check out.

use super::{
    Registry, WorkerConn, WorkerHandle,
    lanes::{POLL, WRITE_TIMEOUT},
};
use pleochroma_net::messages::ClientMessage;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

/// Arms the worker socket's deadlines and writes `message` to it.
pub(super) fn send_request(
    mut conn: &mut dyn WorkerConn,
    message: &ClientMessage,
) -> Result<(), String> {
    conn.set_timeouts(Some(POLL), Some(WRITE_TIMEOUT))
        .map_err(|e| e.to_string())?;
    pleochroma_net::messages::write_message(&mut conn, message).map_err(|e| e.to_string())
}

/// Checks out any idle worker, waiting up to `wait`.
pub(super) fn wait_for_idle_worker(
    registry: &Arc<Registry>,
    wait: Duration,
) -> Option<WorkerHandle> {
    let deadline = Instant::now() + wait;
    loop {
        if let Some(handle) = Registry::checkout(registry, |_| true) {
            return Some(handle);
        }
        if Instant::now() >= deadline {
            return None;
        }
        std::thread::sleep(POLL);
    }
}
