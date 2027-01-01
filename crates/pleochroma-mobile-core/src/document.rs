//! The open document: where the design came from, its display name, what a save needs
//! to write it back the way the desktop would, opening and creating designs, and the
//! autosave.
//!
//! Everything here works on bytes and names. The front end asks the platform for files
//! ([`crate::platform::Platform`]) and hands the bytes to [`open_picked`]; it asks for
//! the bytes of a save ([`save_bytes`], [`asc_bytes`]) and hands them to the platform.
//! The logic is a port of the web app's `io::load`, `io::save`, `app::persist` and
//! `editor::new_design` over the same shared crates, so a design opened or saved here is
//! the design the desktop and the browser open and save.
//!
//! | Module | What it does |
//! |---|---|
//! | `open` | [`open_picked`]: classify, pair, convert, load, install |
//! | `create` | [`new_from_template`], [`new_from_form`], [`template_cards`] |
//! | `save` | [`save_bytes`], [`asc_bytes`], [`mark_saved`] |
//! | `autosave` | [`autosave`], [`restore`] |
//! | `library` | [`open_library`], [`save_to_library`], [`record_library_recent`] |
//!
//! A design opened from the library database (or saved to it) has the origin
//! [`DocumentOrigin::Library`]; "Save" then writes it back to its entry.

mod autosave;
#[cfg(test)]
mod carried_tests;
mod create;
mod library;
#[cfg(test)]
mod library_tests;
mod open;
mod save;
mod stamp;
#[cfg(test)]
mod tests;

use std::sync::Arc;

use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::{
    Design,
    crystal_axis::ColorPresetMemo,
    native::{AttachmentBlob, CompatColorMemo, CustomMaterialSnapshot, DesignMetadata},
};
use pleochroma_editor::{
    EditorSession,
    embedded_material::{EmbeddedMaterial, held_with},
    files::suggested_asc_file_name,
};
use pleochroma_web_core::{
    custom_material::builtin_name_conflict,
    document_material::{CarriedMaterial, carry_file_material},
};
use serde::{Deserialize, Serialize};

use crate::app_state::AppState;

pub use autosave::{RestoreReport, autosave, restore};
pub use create::{
    GEAR_CHOICES, NewDesignForm, PreformShapeChoice, RawNewDesignForm, SYMMETRY_CHOICES,
    TemplateCard, gear_fits, gear_for_symmetry, new_from_form, new_from_spec, new_from_template,
    symmetry_for_gear, template_cards, warm_template_cards,
};
pub use library::{
    LibrarySavePlan, finish_library_save, library_handle, open_library, plan_library_save,
    record_library_recent, save_to_library, write_library_save,
};
pub use open::{OpenError, OpenReport, open_picked};
pub use save::{SaveError, SavedFile, asc_bytes, mark_saved, save_bytes};

/// The title shown for a design with no title line and no file name.
const UNTITLED: &str = "Untitled Design";

/// Stamps an unsaved document with a metadata id, the family its color variants are kept under.
///
/// Later saves reuse that id. No catalogue entry is added just to hold variants.
pub fn ensure_document_id(state: &mut AppState) {
    if state.document.metadata.id.trim().is_empty() {
        state.document.metadata = stamp::stamped(&state.document.metadata);
        state.session.mark_unsaved();
        state.operations.invalidate();
    }
}

/// Where the current design came from.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum DocumentOrigin {
    /// The start-up design nobody has touched or replaced yet.
    #[default]
    Startup,
    /// A design created from the Empty form.
    New,
    /// A design created from a template card (`index` is the session template index:
    /// `0` is Empty, `n >= 1` is `TEMPLATES[n - 1]`).
    Template {
        /// The template's session index.
        index: usize,
    },
    /// A design read from a file, or saved to one.
    Document {
        /// The file name the user saw.
        display_name: String,
    },
    /// A design opened from a library entry, or saved to one; "Save" overwrites the entry.
    Library {
        /// The entry's id in the library database.
        entry_id: i64,
    },
}

/// Where the current design came from and everything a save needs besides the design
/// itself. See the module docs.
#[derive(Debug, Default)]
pub struct DocumentState {
    /// Where the design came from.
    pub origin: DocumentOrigin,
    /// The file name the user saw when the design was opened or last saved.
    pub display_name: Option<String>,
    /// The `.asc` name the design is recorded under (`round.asc`), so a save proposes the
    /// same stem. `None` for a design never saved or opened.
    pub asc_filename: Option<String>,
    /// The opened `.asc`'s exact text, kept to regenerate the catalogue `.asc` on save.
    pub original_asc_text: Option<String>,
    /// The custom materials this document holds under selection names of their own, listed
    /// with the session's materials while it is open: the opened file's, and those variants
    /// brought in. Empty when every material is a built-in or one the session holds with the
    /// same data.
    pub carried: Vec<EmbeddedMaterial>,
    /// The `[meta]` table a design file carried (empty for any other source), written
    /// back on the next save with a fresh `modified_at`; unknown keys included.
    pub metadata: DesignMetadata,
    /// The attachments a design file carried, kept byte for byte and written back.
    pub attachments: Vec<AttachmentBlob>,
    /// What the autosave last wrote, see the `autosave` module.
    pub(crate) autosaved: autosave::Mark,
    /// The legacy color triple of the document's color variant, solved once for the saves
    /// and autosaves of this document.
    pub compat_color: CompatColorMemo,
    /// The color-named Crystal Axis presets of the document's material, worked out once for
    /// the preset buttons and a tap on one.
    pub color_presets: ColorPresetMemo,
}

impl DocumentState {
    /// The `.asc` name a save proposes for `design`
    /// ([`pleochroma_editor::files::suggested_asc_file_name`]).
    #[must_use]
    pub fn save_asc_name(&self, design: &Design) -> String {
        suggested_asc_file_name(self.asc_filename.as_deref(), &design.meta.headers)
    }

    /// Whether the Design page has a design to show: the design has tiers, or the user
    /// opened or created one (an Empty design is a design too).
    #[must_use]
    pub fn has_design(&self, design: &Design) -> bool {
        !design.tiers.is_empty() || self.origin != DocumentOrigin::Startup
    }
}

/// The title to show for the open design: its title line, else the name of the file it
/// was opened from or saved to (without extension), else "Untitled Design".
#[must_use]
pub fn display_title(state: &AppState) -> String {
    let title = state.design_title();
    if title != UNTITLED {
        return title;
    }
    state
        .document
        .display_name
        .as_deref()
        .map(|name| name.rsplit_once('.').map_or(name, |(stem, _)| stem))
        .filter(|stem| !stem.is_empty())
        .map_or(title, str::to_owned)
}

/// The custom-material snapshot a native save of `state`'s design carries.
///
/// Resolved by name from the session catalogue, which holds the material the opened file
/// carries and the ones made in the Stone tab. Carried data this build cannot use is in no
/// catalogue and is written back as it was read.
#[must_use]
pub fn save_snapshot(state: &AppState) -> Option<CustomMaterialSnapshot> {
    let design = &state.session.design;
    let name = design.material.name.as_deref()?;
    if builtin_name_conflict(name).is_some() {
        return None;
    }
    snapshot_named(state, name)
}

/// The data of the material selected as `name`: the session's, else the document's own.
#[must_use]
pub(crate) fn snapshot_named(state: &AppState, name: &str) -> Option<CustomMaterialSnapshot> {
    state
        .props
        .snapshot_for(name)
        .cloned()
        .or_else(|| carried_named(state, name).map(|carried| carried.snapshot.as_ref().clone()))
}

/// The document's own material selected as `name`.
fn carried_named<'a>(state: &'a AppState, name: &str) -> Option<&'a EmbeddedMaterial> {
    state
        .document
        .carried
        .iter()
        .find(|carried| carried.selection_name == name)
}

/// The carried material the open design is cut from, with its data as the session holds it now
/// (the material form may have changed it since the file was opened).
#[must_use]
pub(crate) fn selected_carried(state: &AppState) -> Option<EmbeddedMaterial> {
    let carried = carried_named(state, state.session.design.material.name.as_deref()?)?;
    let mut current = carried.clone();
    if let Some(snapshot) = state.props.snapshot_for(&current.selection_name) {
        current.snapshot = Arc::new(snapshot.clone());
    }
    Some(current)
}

/// The open design with its material under the name files and sheets state.
#[must_use]
pub(crate) fn native_named_design(state: &AppState) -> Design {
    native_named(state, state.session.design.clone())
}

/// `design`, the open one or a variant of it, with its material under the name files state.
#[must_use]
pub(crate) fn native_named(state: &AppState, mut design: Design) -> Design {
    for carried in &state.document.carried {
        carried.restore_native_name(&mut design);
    }
    design
}

/// Gives the open document the material `data` a stored design (a variant) carries, naming
/// `design`'s material as the document selects it. Returns the selection name when the
/// document did not hold that material yet.
pub(crate) fn hold_stored_material(
    state: &mut AppState,
    design: &mut Design,
    data: Option<CustomMaterialSnapshot>,
) -> Option<String> {
    let data = data?;
    let name = design.material.name.clone()?;
    if builtin_name_conflict(&name).is_some() || state.props.snapshot_for(&name) == Some(&data) {
        return None;
    }
    if let Some(held) = held_with(&state.document.carried, &name, &data) {
        design.material.name = Some(held.selection_name.clone());
        return None;
    }
    let catalogue = custom_catalogue(state);
    let width = design.girdle_diameter_mm;
    let carried = carry_file_material(name, data, &[], &catalogue, width, stamp::fresh_id)?;
    let CarriedMaterial { embedded, optics } = carried.material;
    let selected = embedded.selection_name.clone();
    design.material.name = Some(selected.clone());
    register_carried(state, &embedded, optics);
    state.document.carried.push(embedded);
    Some(selected)
}

/// Takes a material [`hold_stored_material`] added out of the document again.
pub(crate) fn release_stored_material(state: &mut AppState, selection_name: &str) {
    state
        .document
        .carried
        .retain(|carried| carried.selection_name != selection_name);
    state.props.forget_custom(selection_name);
}

/// Lists a document's own material in the Stone tab; data this build cannot use is not listed.
fn register_carried(
    state: &mut AppState,
    embedded: &EmbeddedMaterial,
    optics: Option<GemMaterial>,
) {
    if let Some(optics) = optics
        && let Err(message) = state
            .props
            .register_custom(optics, Some(embedded.snapshot.as_ref().clone()))
    {
        tracing::warn!(%message, "a file's material was not offered in the Stone tab");
    }
}

/// Takes the closing document's carried material out of the session and the new file's data
/// in; returns the open message's sentence and whether it is a warning.
///
/// A file whose data equals the session's material of its name uses that material. Any other
/// data is the document's own, selected as "<name> (from design file)".
fn exchange_carried_material(
    state: &mut AppState,
    session: &mut EditorSession,
    document: &mut DocumentState,
    data: Option<CustomMaterialSnapshot>,
) -> Option<(String, bool)> {
    for old in std::mem::take(&mut state.document.carried) {
        if data.is_none() && old.is_selected_by(&session.design) {
            document.carried.push(old);
        } else {
            state.props.forget_custom(&old.selection_name);
        }
    }
    let snapshot = data?;
    let name = session.design.material.name.clone()?;
    if state.props.snapshot_for(&name) == Some(&snapshot) {
        return None;
    }
    let catalogue = custom_catalogue(state);
    let carried = carry_file_material(
        name,
        snapshot,
        &[],
        &catalogue,
        session.design.girdle_diameter_mm,
        stamp::fresh_id,
    )?;
    let CarriedMaterial { embedded, optics } = carried.material;
    session.design.material.name = Some(embedded.selection_name.clone());
    register_carried(state, &embedded, optics);
    document.carried.push(embedded);
    Some((carried.note, carried.problem))
}

/// Every custom material of the session, by name: those made in the Stone tab and the open
/// document's own.
#[must_use]
pub fn custom_catalogue(state: &AppState) -> Vec<GemMaterial> {
    state.props.custom_materials.clone()
}

/// Replaces the open design: continues the generation counter (so any job in flight
/// sees the change), forgets the old solve and the tier selection, and installs
/// `document` with the material data its file carries (`data`). Returns what the open message
/// adds about that data.
pub(crate) fn install(
    state: &mut AppState,
    mut session: EditorSession,
    mut document: DocumentState,
    data: Option<CustomMaterialSnapshot>,
) -> Option<(String, bool)> {
    let said = exchange_carried_material(state, &mut session, &mut document, data);
    state.session.replace_with(session);
    state.operations.replace_document();
    state.document = document;
    // The generation counter continues, so the viewport's raster worker is told the stone
    // changed: it drops the previous design's mesh cache.
    state.viewport.design_replaced();
    // `invalidate` (not `Default`) bumps the solve revision, so a solve still running
    // for the old design is recognised as stale when it lands.
    state.solve.invalidate();
    state.selected_tier = None;
    said
}

/// Closes the open design.
///
/// The session returns to the empty start-up design (its undo history goes with the old
/// one), the document forgets where the design came from, the old solve and tier selection
/// are dropped, and every long operation for the old design is cancelled (the same
/// replacement `install` does for a new design). The autosave is removed so the design does
/// not come back at the next start. Unsaved changes are the caller's question; this discards
/// them.
///
/// Afterwards [`DocumentState::has_design`] is false and the Design page offers
/// "Start a Design" again. Custom materials made in the session stay available; the
/// material the closed design's file carried goes with it.
pub fn close_design(state: &mut AppState) {
    install(
        state,
        EditorSession::fresh(),
        DocumentState::default(),
        None,
    );
    autosave::remove_autosave(state);
}

/// Seconds since the Unix epoch (0 when the clock is before it).
pub(crate) fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| i64::try_from(elapsed.as_secs()).unwrap_or(0))
}
