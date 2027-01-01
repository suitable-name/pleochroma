//! The browser's queue of still pictures: what is stored, what each command does and what the
//! job list shows.
//!
//! Everything here is pure: no clock, no storage and no DOM. The job states, the row commands,
//! the queue order and the row texts are the desktop queue's
//! ([`pleochroma_render_jobs`]).
//!
//! The app's part is a loop:
//!
//! 1. Read the stores and call [`queue::StillQueue::load`]; run the commit it returns.
//! 2. For an action, call [`queue::StillQueue::plan`]. It changes nothing.
//! 3. Run the returned [`commit::Commit`] in one readwrite transaction over the four stores,
//!    after [`commit::Commit::check`] against what the stores hold.
//! 4. On success call [`queue::StillQueue::apply`]; on failure
//!    [`queue::StillQueue::commit_failed`] and tell the person why.
//!
//! - [`record`]: the stored records and the store names;
//! - [`commit`]: what one transaction has to do;
//! - [`queue`]: the queue in memory;
//! - [`plan`]: the commands;
//! - [`view`]: the rows, the queue line, the header chip and the notice.

pub mod commit;
pub mod plan;
pub mod queue;
pub mod record;
pub mod view;

#[cfg(test)]
mod tests;
