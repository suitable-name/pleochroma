//! Facts compare values stated in a page with the values supplied by code.
//!
//! Read stated values with `values_after`, `Page::table`, or `words_with_prefix`. A row that
//! reads no values fails. The code side comes from constants, enum values, or a function.
//! A table of keys is compared both ways so missing and extra keys fail.
//! Facts about private code use `include_str!` in tests beside that code.

// areas: one mod line per area below this line
mod alpha;
mod batches;
mod color_editor;
mod color_pattern;
mod critical_angle;
mod design_file;
mod editor;
mod fields;
mod library_import;
mod manual_authoring;
mod material_editor;
mod material_reference;
mod native_io;
mod optics;
mod packaging;
mod paths_view;
mod readme;
mod remote;
mod render_jobs;
mod render_thread;
mod rough_color;
mod rough_planner;
mod settings;
mod sweep_and_gallery;
mod ui_readme;
