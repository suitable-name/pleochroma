//! Management of the user's own local designs: import, organize and export.
//!
//! These are the "Organize", "Import" and "Export" actions in the UI (see
//! `apps/pleochroma-cut/ui/components/{import_dialog,detail_header}.slint`).
//!
//! Nothing here talks to the network or parses HTML/PDF; it operates only on files
//! the user handed the app directly (`import_plan`) or on rows already in the local
//! SQLite catalogue. See `pleochroma_vault::local`'s doc comment for the underlying
//! parse/reconstruct logic this module wires up to the UI.
//!
//! Split into [`import`], [`organize`] (ignore, planner exclusion, rename, shape, delete) and
//! [`export`], with [`export_write`] writing the exported file. The first two write to the
//! library and end with [`helpers`]'s `refresh_after_library_change`; an export writes nothing
//! there.

mod export;
mod export_turn;
mod export_write;
mod helpers;
mod import;
mod organize;

/// The file names of exports and the wiring of the export buttons.
pub use export::{export_file_name, setup_export_asc_callback};
/// Saving an attached file shares the one export of the window.
pub(in crate::gui::library) use export_turn::{ExportTurn, begin as begin_export};
/// Why a header export is unavailable, which the detail pane says.
pub(in crate::gui::library) use export::stored::export_reason;
/// The wiring of the Import dialog.
pub use import::setup_import_callback;
/// The wiring of the Organize actions and the choices of the shape picker.
pub use organize::{
    build_shape_picker_options, setup_add_tag_callback, setup_delete_callback,
    setup_ignore_toggle_callback, setup_planner_exclusion_toggle_callback,
    setup_remove_tag_callback, setup_rename_callback, setup_set_shape_callback,
};

pub(in crate::gui::library) use organize::refused as refuse_row_action;

/// The refresh after a write to the library, also after the editor's catalogue write-back.
pub use helpers::refresh_after_library_change;
/// Test-only: the synthetic `.gem` encoder the editor's record-loader tests share
/// with the import tests.
#[cfg(test)]
pub use import::test_gem;
/// Test-only: a folder import and one native import, for the tests outside the import.
#[cfg(test)]
pub use import::{import_folder_for_test, import_native_for_test};
/// The concave tool rows of a design file, which the library repair words the import's way.
pub(in crate::gui::library) use import::apply_concave_rows;
/// Re-exported for `gui::editor::native_io`'s Open...: a picked `.gem`/`.gcs` file is
/// converted to `.asc` cutting instructions exactly the way Import converts one.
pub use import::{ForeignFormat, convert_foreign_design, converted_asc_file_name};
/// The measuring of the import, for `gui::editor::native_io`'s "Save": it measures a new row
/// under the same rules as a `.asc` re-import.
pub use import::apply_measured_metadata;
