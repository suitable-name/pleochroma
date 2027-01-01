//! Imports `.asc`, `.gem`, `.gcs` and `.psdd` files into the local database, optionally including
//! subfolders. The work runs off the UI thread, and each file is panic-isolated.
//!
//! Nothing here touches the network or parses HTML or PDF. It works only on files the user
//! hands the app (`import_plan`) and on rows already in the local catalogue. The parsing
//! and reconstruction live in `pleochroma_vault::local`.
//!
//! [`scan`] finds candidate files and [`listing`] pairs those of one folder, [`foreign`] converts `.gem`/`.gcs` designs to `.asc`,
//! [`measure`] derives proportions and shape, [`pipeline`] runs the per-file steps and the
//! batch loop, [`approval`] checks that the answer still covers what is written,
//! [`confirm`] handles filename collisions, [`report`] keeps what a pick has done over its
//! runs, [`file_read`] reads within the size limit of a file's kind,
//! and [`folder_memory`] remembers the import folder. [`importer`] leads one pick from
//! the click to the last answer; [`wiring`] connects it to the UI.

mod approval;
mod confirm;
mod file_read;
mod folder_memory;
mod foreign;
mod importer;
mod listing;
mod measure;
mod pipeline;
mod plan;
mod report;
mod scan;
#[cfg(test)]
mod tests;
mod wiring;

#[cfg(test)]
pub use foreign::test_gem;
pub use foreign::{ForeignFormat, convert_foreign_design, converted_asc_file_name};
// The library repair words its tool rows with the import's own rule.
pub(in crate::gui::library) use measure::apply_concave_rows;
pub use measure::apply_measured_metadata;
#[cfg(test)]
pub use pipeline::{import_folder_for_test, import_native_for_test};
pub use wiring::setup_import_callback;
