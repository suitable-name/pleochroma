//! Converts a full-axis tilt curve into an SVG path-data string for `Path::commands` in
//! `performance_graph_dialog.slint`.
//!
//! The function and its tests live in `pleochroma_editor::view_model::curve_path`, shared
//! with the browser app's tilt chart; this module re-exports it for the desktop.

pub use pleochroma_editor::view_model::curve_path::full_axis_curve_path;
