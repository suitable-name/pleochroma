//! Tests of the native design file, split by topic.
//!
//! The topics, one module each:
//!
//! - the whole file and its meta table: `design_file`, `design_file_meta`, `field_round_trips`,
//!   `history_and_notes`, `preform_offset_and_full_design`, `printed_proportions_and_version`,
//!   `refractive_index`;
//! - what a file holds that this build reads differently or not at all:
//!   `damaged_and_future_values`, `unknown_kinds`;
//! - what the loader and the checked writer refuse or repair: `loader_and_writer_checks`;
//! - tiers: `imported_meet_and_drafts`, `meet_pick`, `relations`;
//! - the catalogue `.asc`: `save_preserve_regenerate`, `untouched_notes`;
//! - material and color: `color_variant`, `pattern`, `custom_material`, `axis_dispersion`,
//!   `dispersion_model`;
//! - the crystal axis plan: `crystal_axis_plan`.

mod fixtures;

mod axis_dispersion;
mod color_variant;
mod crystal_axis_plan;
mod custom_material;
mod damaged_and_future_values;
mod design_file;
mod design_file_meta;
mod dispersion_model;
mod field_round_trips;
mod history_and_notes;
mod imported_meet_and_drafts;
mod loader_and_writer_checks;
mod meet_pick;
mod pattern;
mod preform_offset_and_full_design;
mod printed_proportions_and_version;
mod refractive_index;
mod relations;
mod save_preserve_regenerate;
mod unknown_kinds;
mod untouched_notes;
