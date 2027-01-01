//! Workers and replies for background jobs.
//!
//! | Job | Helper |
//! | --- | --- |
//! | One job with a result for a window | `run_in_background` |
//! | Many requests where only the newest matters | `super::latest_worker::LatestWorker` |
//! | Many jobs that must run in order | `OrderedWorker` |
//! | One run with progress and cancellation, polled by a timer | `PolledJob` |
//! | Split one calculation over the cores and wait | `run_parts` |
//! | many small parts, with progress on the calling thread | `background::run_parts_reporting` |
//! | One helper that borrows within a scope | `super::thread_start::start_scoped` |
//! | One independent thread | `super::thread_start::start_thread` |

mod guard;
mod job;
mod ordered;
mod parts;
mod polled;
mod question;
mod reply;

#[cfg(any(test, feature = "ui-harness"))]
pub use guard::panic_words;
pub use guard::{guarded, panic_text};
#[cfg(test)]
pub use guard::panic_in_next_guard;
pub use job::{run_in_background, run_in_view_background, settled};
#[cfg(test)]
pub use job::run;
pub use ordered::OrderedWorker;
pub use parts::{run_parts, run_parts_reporting};
pub use polled::{CancelOnDrop, JobControl, JobPoll, PolledJob};
pub use question::{Asked, Question};
pub use reply::{Lost, Reply, for_window};
pub(in crate::gui) use reply::{Poster, event_loop_poster};
#[cfg(test)]
pub use reply::Posted;
