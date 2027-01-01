//! The Baseline's shared rules: what the strip shows and when its figures are worked out.
//!
//! The Baseline is the copy of the design that every later change is read against. A front
//! end holds the Baseline snapshot in its own store and runs the scoring; the rules that
//! decide what to score, when the figures are out of date, what the strip shows and which
//! sentence stands under it live here, so every front end behaves the same:
//!
//! - [`present`]: the label with its age, the figure cells, the figures card, the origin
//!   words and the sentences, with no UI toolkit types.
//! - [`book`]: [`book::BaselineBook`], the rule of the Baseline figures. The front end
//!   feeds it the solved masts and the scored figures with its own millisecond clock, asks
//!   it for the next scoring job ([`book::BaselineBook::next_job`]) and for the view
//!   ([`book::BaselineBook::view`]).
//!
//! The book keeps no clock, no store and no worker: every time is a `u64` millisecond
//! value the caller passes in, and scoring is the caller's call.

pub mod book;
pub mod present;
pub mod request;

#[cfg(test)]
mod identity_tests;
#[cfg(test)]
mod sentence_tests;
#[cfg(test)]
mod tests;

pub use book::{
    BaselineBook, BaselineFigures, Fed, FeedOutcome, Optics, ScoreJob, ScoredPart, Side,
    baseline_subject, displayed_figures, feed_is_outdated,
};
pub use present::{CellView, Origin, Status, View, set_text};
pub use request::{SET_BASELINE_EDITED, SetFate, SetRequest};
