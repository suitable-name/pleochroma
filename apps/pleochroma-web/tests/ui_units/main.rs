//! Unit tests of single components of the browser app: the windows of
//! `test-support/ui-units/ui`, driven by `pleochroma_web_ui_units`.

#![cfg(not(target_arch = "wasm32"))]

mod color_pattern;
mod controls;
mod lists;
mod cutting;
mod dialogs;
mod inspector;
mod paths;
mod planner;
mod stone;
mod tier_table;
