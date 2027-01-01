//! The compare window's shared, toolkit-free logic: what every front end needs to show two
//! stones side by side.
//!
//! The module holds no GUI toolkit types, no clock, no file system and no threads: every
//! time is a caller-supplied `u64` millisecond value, and workers run wherever the front end
//! runs them.
//!
//! - [`session`]: the two solved sides ([`session::CompareSession`]), the shared orbit pose
//!   and its arithmetic, the status line, the traced sample rules and the frame book that
//!   drops stale renders.
//! - [`overlay`]: the difference overlay ([`overlay::difference_overlay`]) and its tints.
//! - [`strip`]: the optical figures strip -- [`strip::SessionMetrics`], its text
//!   ([`strip::StripText`]), the tilt and pattern run states and the pattern maps.
//! - [`origins`]: the "Compare against" reference picker's rules.
//! - [`sizes`]: the pure image sizes and styles ([`sizes::traced_size`],
//!   [`sizes::pixel_size`], [`sizes::placeholder_rgba`], [`sizes::solid_style`]).
//! - `tests`: the shared logic's tests.

pub mod origins;
pub mod overlay;
pub mod ray_notes;
pub mod session;
pub mod sizes;
pub mod strip;

#[cfg(test)]
mod tests;
