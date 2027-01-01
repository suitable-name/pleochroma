//! Commits a loaded design file / `.asc` design into `EditorState`, wholesale.
//!
//! It also pushes the result into the panel/viewport -- the shared tail every "Open" path
//! (a `.psdd` design file, a bare `.asc`, or a converted `.gem`/`.gcs`) funnels
//! through. The design arrives finished: reading, parsing and measuring run on the worker of
//! `super::open_picker`.

mod restore_material;
#[cfg(test)]
mod tests;

use crate::gui::messages::MessageKind;
use super::{
    CatalogueSource,
    autosave::record_recent_native_file,
    design_paths::{is_autosave_design_path, schedule_name_for_design_path},
    open_picker::ConvertedPick,
    recovery::{AdoptedRecovery, ContentRevision, DocumentEpoch},
};
use crate::{
    EditorModel, MainWindow,
    bridge::render_thread::RenderContext,
    gui::{
        background::{Asked, Lost},
        editor::{
            callbacks::clear_analysis_results,
            loading::LoadedDesign,
            state::{
                DesignFileExtras, EditorState, PendingUnsavedAction,
            },
            view::{push_has_design, refresh_all},
        },
        show_toast,
        vault_desk,
        vault_write::VaultIdentity,
    },
};
use pleochroma_cut_core::{
    native::{AttachmentBlob, DesignMetadata, LoadedDesign as DesignFileLoaded},
};
use pleochroma_editor::{
    embedded_material::EmbeddedMaterial, material_lookup::with_pattern_notice,
};
pub(in crate::gui::editor) use restore_material::{
    RestoredMaterial, data_the_library_lacks, data_to_restore, install_restored,
    remove_embedded_material, restore_custom_material,
};
use slint::ComponentHandle;
use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{Arc, Mutex},
};

/// What an open path knew about the design it is about to replace when the cutter last
/// decided about that design's unsaved changes (the dirty check, or the Save/Discard
/// answer that resumed the open).
///
/// The open itself is asynchronous -- a file picker, a file read -- and the editor
/// stays interactive meanwhile, so edits can land after the decision. Replacing the
/// design at completion without asking again would discard them silently;
/// [`Self::allows_replace`] is the commit-time re-check.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ReplaceGuard {
    /// `EditorState::current_generation` when the decision was made.
    revision: ContentRevision,
}

impl ReplaceGuard {
    /// Captures the design's generation as of now.
    pub(super) fn capture(state: &EditorState) -> Self {
        Self {
            revision: state.content_revision(),
        }
    }

    /// Whether replacing the design now would throw away edits made since the guard
    /// was captured: the generation moved AND the design is unsaved. A generation that
    /// did not move means the cutter already answered for exactly this design (a
    /// "Discard" that resumed the open leaves it dirty by choice).
    #[must_use]
    pub(super) fn discards_new_edits(self, state: &EditorState) -> bool {
        state.content_revision() != self.revision && state.is_dirty()
    }

    /// `true` when the open may replace the design. Otherwise nothing has been
    /// replaced and the unsaved-changes dialog asks about the newer edits.
    pub(super) fn allows_replace(
        self,
        ui: &MainWindow,
        state: &Rc<RefCell<EditorState>>,
        action: PendingUnsavedAction,
    ) -> bool {
        if !crate::gui::editor::drain_pending_edits(ui) {
            return false;
        }
        if !self.discards_new_edits(&state.borrow()) {
            return true;
        }
        state.borrow_mut().pending_unsaved_action = Some(action);
        crate::gui::editor::ask_unsaved(
            ui,
            "The design was edited while opening a file. Opening it will discard those unsaved changes.",
            true,
        );
        false
    }
}

/// The load result [`open_design_file`] takes; bundled to keep its argument count within
/// clippy's limit.
pub(super) struct DesignFileLoad {
    pub(super) native_path: PathBuf,
    pub(super) loaded: DesignFileLoaded,
    /// The file as it was when it was read.
    pub(super) version: Option<crate::publish::FileVersion>,
    /// The SHA-256 of the file's bytes, as they were read.
    pub(super) file_digest: [u8; 32],
    /// The leftover recovery file this design is, when this instance has taken it over.
    pub(super) recovery: Option<Box<AdoptedRecovery>>,
}

/// Ties the design just installed to the file it came from. A design file is where Save
/// writes. A recovered snapshot is unsaved work whose leftover file belongs to the new document.
fn tie_to_file(
    state: &RefCell<EditorState>,
    native_path: &Path,
    recovered: bool,
    version: Option<crate::publish::FileVersion>,
    leftover: Option<Box<AdoptedRecovery>>,
) {
    let mut st = state.borrow_mut();
    if recovered {
        let snapshot = Arc::new(st.design.clone());
        st.set_compare_snapshot(snapshot);
        st.session.mark_unsaved_without_edit();
        if let Some(leftover) = leftover {
            st.document_epoch().adopt(*leftover, st.content_revision());
        }
    } else {
        st.set_native_location(Some(native_path.to_path_buf()), None);
        if let Some(version) = version {
            st.document_epoch().remember_file(native_path, version);
        }
    }
}

/// The editor state of an opened design file: a fresh session over `design` with an empty
/// history, recorded under `<stem>.asc` of `native_path` and carrying the file's `file_extras`.
fn design_file_state(
    design: pleochroma_cut_core::Design,
    printed_proportions: Option<pleochroma::geometry::stone_metrics::ExternalProportions>,
    file_extras: DesignFileExtras,
    native_path: &Path,
    used_placeholder: bool,
) -> EditorState {
    let mut next = EditorState::opened(design);
    next.session.seed_printed_proportions(printed_proportions);
    next.asc_filename = Some(schedule_name_for_design_path(native_path));
    next.used_placeholder = used_placeholder;
    next.file_extras = file_extras;
    next
}

/// The editor state of a design loaded from a bare `.asc`, `.gem` or `.gcs` file at
/// `source_path`: the loader's texts and `[meta]`, and no library entry, since such a file
/// states no design id.
fn plain_design_state(loaded: LoadedDesign, source_path: &Path) -> EditorState {
    let used_placeholder = crate::gui::editor::loading::is_reconstructed(&loaded.design);
    let mut next = EditorState::opened(loaded.design);
    next.asc_filename = loaded.asc_filename;
    next.original_asc_text = loaded.original_asc_text;
    next.used_placeholder = used_placeholder;
    // The `[meta]` the loader built: empty for a bare `.asc`, the stated RI range for a
    // `.gcs` ([`open_converted_design`]).
    next.file_extras = DesignFileExtras::new(loaded.metadata, Vec::new())
        .with_design_uuid_assigned_for_file(source_path);
    next
}

/// Opens a `.psdd` design file: its tiers are the design, so there is no paired `.asc`,
/// fingerprint or tier-overlay question. Restores the file's custom material and records
/// the file as the save location. A recovery snapshot is never a save location: its next
/// Save asks for a name.
///
/// The design is recorded under `<stem>.asc` ([`schedule_name_for_design_path`]), the name
/// the window title, catalogue write-back and export defaults use, though no `.asc` exists.
pub(super) fn open_design_file(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    load: DesignFileLoad,
) {
    let DesignFileLoad {
        native_path,
        mut loaded,
        version,
        file_digest,
        recovery,
    } = load;
    let native_path_display = native_path.display().to_string();
    #[cfg(feature = "ui-harness")]
    crate::harness_support::note_design_opened(&native_path);
    let recovered = is_autosave_design_path(&native_path);
    if !recovered {
        record_recent_native_file(ui, &native_path);
    }
    let previous = state.borrow().embedded_material_selection_names();
    for name in &previous {
        remove_embedded_material(render_ctx, Some(name));
    }
    let (embedded, material_note, material_unresolved) = restore_custom_material(
        ui,
        render_ctx,
        &mut loaded.design,
        loaded.restorable_custom_material,
        loaded.material_resolution,
    );
    let draft_note = loaded
        .draft
        .then_some(" It was saved as a draft, because it did not solve at that time.");
    // What the loader set aside or repaired (an effect it did not know, a pick that no longer
    // applies) is told in the toast, which then is a warning.
    let load_notes = crate::gui::editor::loading::load_notes_suffix(&loaded.load_notes);
    let printed_proportions = loaded.printed_proportions;
    // Read before the design moves into the session: a pattern that cannot apply says so.
    let (status_text, pattern_problem) = with_pattern_notice("", &loaded.design);
    let recovery_notice = crate::gui::editor::loading::recovery_notice(&loaded.design)
        .map(crate::gui::editor::loading::RecoveryNotice::sentence);
    let used_placeholder = crate::gui::editor::loading::is_reconstructed(&loaded.design);
    // The design file's own `[meta]` and attachments, kept for the next Save.
    let file_extras =
        opened_file_extras(loaded.metadata, loaded.attachments, embedded, &native_path);
    state.borrow_mut().replace_wholesale(design_file_state(
        loaded.design,
        printed_proportions,
        file_extras,
        &native_path,
        used_placeholder,
    ));
    tie_to_file(state, &native_path, recovered, version, recovery);
    finish_state_replace(ui, render_ctx, state);
    if let Some(name) = native_path.file_name() {
        ui.set_loaded_design_name(name.to_string_lossy().into_owned().into());
    }
    let status_lead = if recovered {
        format!(
            "Recovered '{native_path_display}' from an autosave snapshot. Save writes it to a \
             new .psdd file."
        )
    } else {
        format!("Loaded '{native_path_display}'.")
    };
    let (said, kind) = opened_message(
        &status_lead,
        [
            material_note.as_deref().unwrap_or_default(),
            draft_note.unwrap_or_default(),
            &load_notes,
            &status_text,
        ],
        recovery_notice.as_deref(),
        material_unresolved || loaded.draft || pattern_problem || !load_notes.is_empty(),
    );
    show_toast(ui, &said, kind);
    if !recovered {
        bind_to_library(ui, state, file_digest);
    }
}

/// What the message after opening a design file says, and how it is shown.
///
/// `notes` are the material, draft, load and pattern notes, each empty or led by a space.
/// `recovery` is the sentence of a design that is not the designer's own file; it closes the
/// message and makes it a warning, as `problem` does.
fn opened_message(
    lead: &str,
    notes: [&str; 4],
    recovery: Option<&str>,
    problem: bool,
) -> (String, MessageKind) {
    let [material, draft, load_note, pattern] = notes;
    let recovered = recovery.map_or_else(String::new, |sentence| format!(" {sentence}"));
    let kind = if problem || recovery.is_some() {
        MessageKind::Warning
    } else {
        MessageKind::Success
    };
    (
        format!("{lead}{material}{draft}{load_note}{pattern}{recovered}"),
        kind,
    )
}

/// The extras of a design file opened from `path`. The id the file states stays, also for a
/// recovery snapshot: it is the design the snapshot was taken of. Without one, a file gets the id
/// of its location and a snapshot, which does not stay where it is, a random one.
fn opened_file_extras(
    metadata: DesignMetadata,
    attachments: Vec<AttachmentBlob>,
    embedded: Option<EmbeddedMaterial>,
    path: &Path,
) -> DesignFileExtras {
    let extras = DesignFileExtras::new(metadata, attachments).with_embedded_material(embedded);
    if is_autosave_design_path(path) {
        extras.with_design_uuid_assigned(None)
    } else {
        extras.with_design_uuid_assigned_for_file(path)
    }
}

/// Binds the open document to the entry the library answered with, when it is still the one
/// that asked. `true` when it was bound. A failed look is only logged: the next Save finds the
/// entry by the design's id.
fn land_binding(
    state: &Rc<RefCell<EditorState>>,
    asked: &(Arc<DocumentEpoch>, ContentRevision),
    vault: &VaultIdentity,
    answer: Result<anyhow::Result<Option<CatalogueSource>>, Lost>,
) -> bool {
    let source = match answer {
        Ok(Ok(Some(source))) => source,
        Ok(Ok(None)) => return false,
        Ok(Err(error)) => {
            tracing::warn!("Open: the library entry of the file was not found: {error:#}");
            return false;
        }
        Err(lost) => {
            tracing::warn!("{}", lost.sentence("Finding the library entry of the file"));
            return false;
        }
    };
    let mut st = state.borrow_mut();
    if !Arc::ptr_eq(st.document_epoch(), &asked.0) || !source.belongs_to(vault) {
        return false;
    }
    let loaded = (!st.used_placeholder).then_some(asked.1);
    st.bind_opened_entry(source, loaded)
}

/// Asks the library for the entry that holds exactly the file just opened, and binds the
/// document to it when the answer lands.
fn bind_to_library(ui: &MainWindow, state: &Rc<RefCell<EditorState>>, file_digest: [u8; 32]) {
    let (asked, schedule_name) = {
        let st = state.borrow();
        (
            (Arc::clone(st.document_epoch()), st.content_revision()),
            st.asc_filename.clone().unwrap_or_default(),
        )
    };
    if schedule_name.is_empty() {
        return;
    }
    let state = Rc::clone(state);
    vault_desk::read(
        ui,
        Asked::always(),
        move |vault| {
            vault.read(|db| CatalogueSource::holding(db, &schedule_name, &file_digest))
        },
        move |_: &MainWindow, answer| match vault_desk::expected_identity() {
            Ok(vault) => {
                land_binding(&state, &asked, &vault, answer);
            }
            Err(error) => tracing::warn!("Open: {error:#}"),
        },
    );
}

/// Opens a bare `.asc`, built the way a catalogue attachment is: no meet-intent overlay,
/// fingerprint or draft flag, since there is no design file. Replaces `state` wholesale, then
/// runs [`finish_state_replace`] like [`open_design_file`] does.
pub(super) fn open_plain_asc(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    asc_path: &Path,
    loaded: LoadedDesign,
) {
    let (pattern_note, pattern_problem) = with_pattern_notice("", &loaded.design);
    commit_plain_design(ui, state, render_ctx, asc_path, loaded);
    show_toast(
        ui,
        &format!(
            "Loaded '{}' (plain .asc -- authored meet constraints and detached \
             facets are not available; open the .psdd design file for those).{pattern_note}",
            asc_path.display()
        ),
        if pattern_problem {
            MessageKind::Warning
        } else {
            MessageKind::Success
        },
    );
}

/// Opens a `.gem`/`.gcs` converted to `.asc` cutting instructions ([`ConvertedPick`]). Its
/// design is committed through [`commit_plain_design`], like a bare `.asc`.
///
/// The design is recorded under `<stem>.asc`, never the source file's name, so Save offers a
/// new `.psdd` file and cannot overwrite the `.gem`/`.gcs`. The window title still names the
/// file opened. Reader and converter warnings go into the toast, which then stays up as a
/// warning.
pub(super) fn open_converted_design(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    picked: ConvertedPick,
) {
    let ConvertedPick {
        source_path,
        asc_file_name,
        loaded,
        warnings,
    } = picked;
    let (pattern_note, pattern_problem) = with_pattern_notice("", &loaded.design);
    commit_plain_design(ui, state, render_ctx, &source_path, loaded);
    if let Some(name) = source_path.file_name() {
        ui.set_loaded_design_name(name.to_string_lossy().into_owned().into());
    }
    let notes = crate::gui::editor::loading::load_notes_suffix(&warnings);
    show_toast(
        ui,
        &format!(
            "Loaded '{}' as .asc cutting instructions. Save writes a new \
             .psdd design file named after '{asc_file_name}'; the original file is \
             never changed.{notes}{pattern_note}",
            source_path.display()
        ),
        if warnings.is_empty() && !pattern_problem {
            MessageKind::Success
        } else {
            MessageKind::Warning
        },
    );
}

/// Replaces `state` wholesale with a design loaded from a bare `.asc` (or a
/// `.gem`/`.gcs` converted to one) and runs [`finish_state_replace`] -- the shared
/// body of [`open_plain_asc`] and [`open_converted_design`]. There is no native
/// design file, so the remembered save location is cleared. `source_path` is the file
/// the cutter actually picked (the `.asc`, or the `.gem`/`.gcs` it was converted from):
/// it names the design for the library database until a Save gives it an id.
fn commit_plain_design(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    source_path: &Path,
    loaded: LoadedDesign,
) {
    // `replace_wholesale` keeps this state's `generation` `Arc` (and bumps it), so a background
    // Deep Solve or Optimize started on the replaced design sees the change. See its doc comment.
    let previous = state.borrow().embedded_material_selection_names();
    for name in &previous {
        remove_embedded_material(render_ctx, Some(name));
    }
    state
        .borrow_mut()
        .replace_wholesale(plain_design_state(loaded, source_path));
    state
        .borrow_mut()
        .set_native_location(None, source_path.parent().map(Path::to_path_buf));
    state
        .borrow_mut()
        .set_opened_from(source_path.to_path_buf());
    finish_state_replace(ui, render_ctx, state);
}

/// The tail shared by the open paths that replace `EditorState` wholesale, once the new state
/// is stored: refresh the viewport and panel, reset the selection (a selected tier index
/// would name an unrelated row) and mark the state clean. Load Selected and New run the same
/// reset.
///
/// The refresh here is not deferred, so the solve that claims the viewport is on its way
/// when this returns. The caller then reports the landing, which shows the Design place
/// unless the file came from the command line (`open_native::dispatch_picked`).
fn finish_state_replace(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    state: &Rc<RefCell<EditorState>>,
) {
    // A Deep Solve or Optimize verdict describes the replaced design, so it is cleared.
    clear_analysis_results(ui);
    super::clear_save_status(ui);
    // The material-suggestion banner describes the replaced design too.
    ui.global::<EditorModel>()
        .set_material_suggestion_name("".into());
    ui.global::<EditorModel>()
        .set_material_suggestion_text("".into());
    let st = state.borrow();
    refresh_all(ui, render_ctx, &st, true);
    // The window title names the design just loaded. It is empty (bare "Pleochroma Cut")
    // only if `asc_filename` is unset, which no caller does.
    ui.set_loaded_design_name(st.asc_filename.clone().unwrap_or_default().into());
    // Every open path (Open, Open Recent, the startup restore) installs a
    // real design -- the empty-state card grid must give way to it.
    push_has_design(ui, &st);
    // The UUID the library database files this design's variants and progress under.
    tracing::debug!("Opened design with UUID {}", st.design_uuid());
    drop(st);
    ui.global::<EditorModel>().set_selected_tier_index(-1);
    let pulse = ui.global::<EditorModel>().get_form_reset_pulse();
    ui.global::<EditorModel>()
        .set_form_reset_pulse(pulse.wrapping_add(1));
    ui.global::<EditorModel>()
        .set_is_dirty(state.borrow().is_dirty());
}
