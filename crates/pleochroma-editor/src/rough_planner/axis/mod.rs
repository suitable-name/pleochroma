//! The Crystal Axis screen logic of the Rough Planner.
//!
//! Shared by the desktop window and the browser screen: the orientation rule editor's form,
//! the stone rows and the cut plan's axis lines, the stone menu's choices and note texts,
//! and the axis state that is not part of the undoable model.
//!
//! - [`panel`]: the crystal-axis fields: a typed angle, the fit's note and the warning that
//!   the axis or the rules changed since planning.
//! - [`rules`]: the plan's rule and the rule of one design (Material Default, Ignore the
//!   Axis, or a rule of your own with a tolerance and Preferred or Required).
//! - [`rows`]: the stones of the selected result with the angle of their crystal axis to
//!   the table and whether they follow the rule, and the same lines in the cut plan text.
//! - [`state`]: what a window keeps that is not undoable: the material lookups, the pick
//!   under way, the stone being turned by hand and the shown layouts.
//! - [`stone`]: the stone menu's choices (box poses, Lock, Reason, after a re-fit), the
//!   action numbers and the note texts of Re-Fit This Piece and Free Orientation.
//! - [`notes`]: the answers to the buttons of the stone rows, one note per stone.

pub mod landing;
pub mod notes;
pub mod panel;
pub mod rows;
pub mod rules;
pub mod state;
pub mod stone;
