//! The window-free half of installing a catalogue document: the editor state a Load Selected
//! (or a click on a library row) puts in place of the current one.

use std::sync::Arc;

use pleochroma::geometry::stone_metrics::ExternalProportions;
use pleochroma_editor::loading::LoadedDesign;

use crate::gui::editor::state::{DesignFileExtras, EditorState, EmbeddedMaterial};

/// What [`state_for_loaded_document`] builds the state from: the design as it stands after the
/// material was restored and the library material applied, and the facts the load found.
pub(super) struct LoadedDocument<'a> {
    pub(super) loaded: LoadedDesign,
    /// The material the file's attachment embedded, restored under its own identity.
    pub(super) embedded: Option<EmbeddedMaterial>,
    pub(super) applied_library_material: Option<String>,
    /// The catalogue entry's `url` (a local load), which names the design file id.
    pub(super) catalogue_url: Option<&'a str>,
    /// The design is a recovered one: it keeps no catalogue identity and Save writes elsewhere.
    pub(super) recovered: bool,
    pub(super) source_entry_id: Option<i64>,
    pub(super) printed_proportions: Option<ExternalProportions>,
    /// The design came from a native attachment: Compare's snapshot is that design.
    pub(super) native_attachment: bool,
}

/// The editor state of a freshly loaded catalogue document. The embedded material goes into the
/// file extras (so Save writes the same optics back even without a vault row), and a native
/// attachment is the snapshot that catalogue Compare reads.
pub(super) fn state_for_loaded_document(document: LoadedDocument<'_>) -> EditorState {
    let LoadedDocument {
        loaded,
        embedded,
        applied_library_material,
        catalogue_url,
        recovered,
        source_entry_id,
        printed_proportions,
        native_attachment,
    } = document;
    let mut next = EditorState::opened(loaded.design);
    next.file_extras = DesignFileExtras::new(loaded.metadata, loaded.attachments)
        .with_embedded_material(embedded)
        .with_design_uuid_assigned(catalogue_url.filter(|_| !recovered));
    next.used_placeholder = loaded.used_placeholder;
    next.source_entry_id = source_entry_id;
    next.session.seed_printed_proportions(printed_proportions);
    next.asc_filename = loaded.asc_filename;
    next.original_asc_text = loaded.original_asc_text;
    next.applied_library_material = applied_library_material;
    if native_attachment {
        let snapshot = Arc::new(next.design.clone());
        next.set_compare_snapshot(snapshot);
    }
    next
}
