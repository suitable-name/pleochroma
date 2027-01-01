//! The design detail panel: builds the detail model for a local or remote design, edits
//! metadata, exports attachments and reconstructs the 3D viewport's planes.
//!
//! [`local_load`] and [`remote_load`] build the model from each source. [`planes`] holds
//! the plane and material reconstruction both share, [`shared`] the formatting and angle
//! helpers, and [`loader`] the window's load workers that both run on. [`metadata`]
//! and [`attachments`] hold the edit and export callbacks.

#[cfg(test)]
mod attachment_export_tests;
mod attachments;
mod loader;
mod local_load;
mod metadata;
mod planes;
mod remote_load;
mod row_cursor;
mod shared;
pub(in crate::gui) mod target;
#[cfg(test)]
mod tests;

pub(in crate::gui::library) use attachments::export_attachment;
pub use attachments::export_diagram_file_via_source;
pub use metadata::setup_save_metadata_callback;
pub use planes::reconstruct_planes;
pub(in crate::gui) use planes::table_frosted_planes;
// A change of the material list, or the end of a job's view, resolves the row on view again.
pub(in crate::gui) use planes::{refresh_row_material, show_row_in_its_material};
pub(in crate::gui) use row_cursor::setup_cutting_table_callbacks;
pub use shared::clear_current_detail_display;
use shared::{clear_detail, settle_rename_before};

// The window's detail-load state, made once by the library setup and handed to every load.
pub(in crate::gui::library) use loader::{DetailLoader, new_detail_loader};
// A remote design is opened from the record the detail pane draws.
pub(in crate::gui::library) use remote_load::full_record;

use crate::{
    MainWindow,
    bridge::{library::source::LibrarySource, render_thread::RenderContext},
    gui::solid_preview::preview_state::SolidPreviewState,
};
use pleochroma_vault::db::sqlite::Database;
use std::sync::{Arc, Mutex};

/// Loads a design's detail from the active library: the local database
/// ([`local_load::load_diagram_detail`]) or the remote server
/// ([`remote_load::load_diagram_detail_remote`]).
///
/// Call sites use this rather than either loader. A remote entry id and a local row id are
/// independent id spaces (see `bridge::library::mirror`'s module doc on identity), so this
/// keeps a remote id from being looked up in the local database.
///
/// Both branches redraw the picture's solid layer with `preview_state` once the planes of the
/// design land. Both hand their load to the window's loader.
pub(in crate::gui::library) fn load_diagram_detail_via_source(
    ui: &MainWindow,
    loader: &DetailLoader,
    db_mutex: &Arc<Mutex<Database>>,
    source: &Arc<Mutex<LibrarySource>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    entry_id: i64,
    preview_state: &Arc<SolidPreviewState>,
) {
    let current = source
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    match current {
        LibrarySource::Local => {
            local_load::load_diagram_detail(
                ui,
                loader,
                db_mutex,
                render_ctx,
                preview_state,
                entry_id,
            );
        }
        LibrarySource::Remote(worker) => {
            remote_load::load_diagram_detail_remote(
                ui,
                loader,
                worker,
                render_ctx,
                preview_state,
                Arc::clone(source),
                entry_id,
            );
        }
    }
}
