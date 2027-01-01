//! The orchestrator's timer tick and remote-render dispatch.
//!
//! [`state`] holds the `Orchestrator`, [`poll`] the timer tick, [`dispatch`] starts a remote
//! render for a settled pose, and [`update`] handles what comes back and redraws. `poll`,
//! `dispatch` and `update` call each other in a cycle: together they form one state machine
//! (`bridge::remote::handoff::HandoffMachine`), not a one-way pipeline.
//!
//! [`ui`] is what the tick reaches outside its own state: the window and the connection start.
//! [`settle`] decides whether a settled view asks the coordinator, and reads its scene.
//! [`health`] keeps how the coordinator of the current endpoint did in this session.
//! [`lane_view`] is the stone and the camera of one epoch.
//! [`wording`] holds the sentences the cutter reads about the coordinator.
//!
//! # Suspending the live remote lane
//!
//! Every tick also gates whether the live remote lane may transmit (`poll::live_remote_allowed`:
//! tab visible, not paused, no export or batch job), and reacts as soon as that turns false
//! (`poll::update_live_remote_suspension`, `poll::suspend_live_remote`). A display-only lane
//! whose request is still running is abandoned, since that request cannot resume mid-stream;
//! a finished lane of either kind keeps its picture. An accumulating lane has its
//! in-flight chunk cancelled and stays idle, and its valid prefix is merged on the confirmed
//! cancellation (`update::on_chunk_paused`). `poll::resume_idle_lane` and `poll::maybe_redispatch`
//! (via `decisions::RedispatchCondition::Suspended`) start nothing new while this holds, so a
//! scene change while paused never sends a fresh epoch to the worker.

mod backoff;
mod decisions;
mod denoise;
mod dispatch;
mod display_frame;
mod health;
#[cfg(test)]
mod inclusion_tests;
pub(super) mod lane_view;
mod poll;
mod preview;
mod progress;
mod redraw;
mod settle;
mod state;
mod target;
#[cfg(test)]
mod testing;
mod ui;
mod update;
mod wording;

#[cfg(feature = "ui-harness")]
pub use dispatch::probe_live_dispatch;
pub use poll::{RemoteOrchestratorHandle, setup_remote_rendering};
