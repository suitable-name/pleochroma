//! One route per lesson step that waits for something only a person can do.
//!
//! A route presses, types and drags the app's visible, enabled controls through an
//! [`operator::Operator`]; it writes no property and invokes no callback. The UI harness
//! (`tests/ui_harness`) and the tutorial video harness (`tests/tutorial_videos`) each implement
//! the operator and call the same routes. What is only filming (pacing, zoom, captions, picture
//! checks) stays in the video harness.
//!
//! Each group of routes is one module with a `ROUTES` list, all of which [`table::GROUPS`]
//! names, so a group is filled by editing its own file only. A route is an entry of the table and
//! serves a step without a recipe; the other public functions of the groups are the hands of the
//! videos. The tests in `harness_routes/tests.rs` hold the table against the guide catalogue, in
//! both directions.
//!
//! The steps that only advance with Next have their routes in `reading`, named by
//! `harness_lessons::reading`.

pub mod clear_area;
pub mod control;
pub mod lists;
pub mod menu_bar;
pub mod operator;
pub mod scroll;
pub mod table;

mod receipt;
mod slider;

pub mod cutting;
pub mod files;
pub mod library;
pub mod lighting;
pub mod materials;
pub mod planner;
pub mod preferences;
pub mod reading;
pub mod render;
pub mod solving;
pub mod stone;

#[cfg(test)]
mod tests;
