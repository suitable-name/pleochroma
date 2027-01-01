//! The coordinator's batch router: one queue that feeds every machine through the batch protocol.
//!
//! A viewer sends preview batches to a coordinator exactly as to a plain worker. The router
//! queues them centrally, places each picture on the lane that finishes it first and passes the
//! finished PNGs back unchanged.
//!
//! # Threads
//!
//! A viewer connection thread runs the shared session with a `RouterPipeline`. The pipeline hands
//! each batch to the `Router`, which keeps all state behind one mutex and a condition variable.
//! Lane threads do only I/O. Each remote lane owns one TLS stream, held on a joined computer's
//! connection. The own lane drives an in-process pipeline when the coordinator runs with
//! `--render`. Lane events go through `Router::on_lane_event` into the router state, which
//! forwards the answers into the sessions' channels; no lane writes to a session directly. Sends
//! never block and no lock is held across socket I/O.
//!
//! # Placement
//!
//! `queue` keeps one FIFO per viewer connection and serves the connections round-robin. `place`
//! chooses a lane for the head item: the lane with the smallest finish time (outstanding work plus
//! the item, over its measured rate) wins, ties go to a joined worker over the own lane. A lane
//! that is best but full makes the item wait. An unmeasured lane takes one item to measure itself.
//! A lane too small for a picture is skipped, and a picture no lane can take fails at once.
//!
//! # Ids
//!
//! The viewer's request and item ids stay the viewer's. Each lane request gets its own id, unique
//! per lane, and holds items of one viewer batch only, at most `MAX_BATCH_ITEMS`, so a viewer
//! cancel maps to lane cancels.
//!
//! # Cancel and lost lanes
//!
//! A viewer cancel drops the batch's queued items and cancels its lane requests. When a lane is
//! lost, its unanswered items return to the front of their connection's queue in their original
//! order; an item fails after its lane was lost three times or its request was refused twice. A
//! request a lane ends with unanswered items counts as refused for those items.
//!
//! # Credits
//!
//! Each viewer connection is granted a share of the lane windows at the handshake, never fewer
//! than four, so queued items stay bounded by the grants and pictures in flight by the windows.
//! A lane never has more outstanding items than its window.
//!
//! # Logs
//!
//! Each viewer `BATCH_DONE` logs one `info` line, `coordinator: served a batch`, with the request
//! id, items, failed count, whether it was cancelled, the machines that traced it (`on`, items per
//! machine, in the format of the render-request line) and the elapsed time. A lost lane logs an
//! `info` line with the machine and the reason. A lane acquired or released and each placement run
//! (lane, items, estimated finish on the best and the chosen lane, wait) log at `debug`, as lanes
//! come and go with the two-second linger.

mod lane;
mod manager;
mod own;
mod place;
mod queue;
mod remote;
mod served;
mod session;
mod state;
#[cfg(test)]
mod tests;

pub use manager::{CreditGrant, Router};
pub use session::serve_batches;
