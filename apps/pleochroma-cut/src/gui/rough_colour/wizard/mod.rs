//! The "Rough Color..." wizard: photos of a mesh rough on a backlit rig become the color of the
//! stone, and of color zones inside it.
//!
//! Eight steps, in a strip like the cutting mode's: [`steps::Step`]. The window is
//! `RoughColourWindow` (`ui/rough_colour_window.slint`), created on the first open and hidden when
//! closed so its photos and results survive.
//!
//! * Window-free logic with tests: [`steps`] (which step can open), [`brush`] (the mask brush),
//!   [`filters`] (the reference filter set file), [`checklist`], [`progress`] (stage weights and
//!   the ETA line), [`raster`] (the pictures), [`compare`] (difference map, tables, color chips),
//!   [`report`] (Markdown and PNG export), [`axis_line`] (the Crystal Axis over the photos),
//!   [`zone_rows`] (the zones panel as data) and [`typed`] (the numbers typed in the window).
//! * Workers: [`work`] (prepare a view, calibrate), [`fitwork`] (fit, refine, suggest, zones
//!   from marks) and [`picture_jobs`] (the Compare pictures and the zone outlines); they run on
//!   threads and return plain data.
//! * The window: [`host`] (creation, jobs), [`state`], [`flow`] (the state changes that must
//!   stay recoverable: undo steps, marks, the start of a job), [`view_model`] (push), [`actions`]
//!   (callbacks), [`context`] (what the planner and the locate window give), [`question`] (what
//!   the window asks before it discards work).
//!
//! It lives outside `gui::rough_plan` on purpose: the planner's host is private to that module, so
//! `gui::rough_plan::colour_link` builds a [`context::PlannerLink`] and hands it to [`open`].

pub mod actions;
pub mod axis_line;
pub mod brush;
pub mod checklist;
pub mod compare;
pub mod context;
pub mod filters;
#[cfg(any(test, feature = "ui-harness"))]
pub mod fit_bound;
pub mod fitwork;
pub mod flow;
#[cfg(feature = "ui-harness")]
pub mod harness_prime;
#[cfg(feature = "ui-harness")]
pub mod harness_synth;
pub mod host;
pub mod picture_jobs;
pub mod progress;
pub mod question;
pub mod raster;
pub mod report;
pub mod state;
pub mod steps;
#[cfg(test)]
pub(in crate::gui) mod test_fixtures;
pub mod typed;
pub mod view_model;
pub mod work;
pub mod zone_rows;

pub use host::{close, locate_changed, open, plan_saved};
