//! [`EditorState`] itself: its fields, construction (`fresh`/`fresh_from_template`),
//! wholesale replacement, and the pending-action/pending-remap payload types its
//! fields hold.

use crate::{
    gui::editor::{
        baseline::{self, Origin},
        deep_solve,
        native_io::{
            CatalogueSource,
            recovery::{ContentRevision, DocumentEpoch},
        },
        optimize_solve, retarget, trials,
    },
    settings::SettingsPersister,
};
use pleochroma_cut_core::{
    Design, FreshDesignError, FreshDesignSpec, OptimizeOutcome, RemapRounding,
    native::{DesignMetadata, RiRangeChoice},
};
use pleochroma_editor::{
    EditorSession, HistoryDesignId, ResultBasis, material::MaterialComboCache,
    scratch::PushedScratch, session::SavePoint,
};
use slint::ComponentHandle;
use std::{
    cell::RefCell,
    ops::{Deref, DerefMut},
    path::{Path, PathBuf},
    rc::{Rc, Weak},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU64, Ordering as AtomicOrdering},
    },
};
use tracing::warn;

use super::file_extras::DesignFileExtras;
use pleochroma_editor::material_pick::CustomRiQuestion;

/// The `AppSettings::suppressed_confirmations` key the anchor explainer card's
/// "Don't show again" persists.
const ANCHOR_EXPLAINER_SUPPRESS_KEY: &str = "anchor_explainer";

crate::gui::window_local::window_local! {
    /// Whether this session has already decided to open the anchor explainer (shown it, or
    /// found it suppressed). A design that stays `MissingAnchor` then neither reopens the card
    /// nor rereads the settings on every refresh. The permanent "Don't show again" lives in
    /// `AppSettings` (see [`ANCHOR_EXPLAINER_SUPPRESS_KEY`]).
    static ANCHOR_EXPLAINER_DECIDED_THIS_SESSION: bool, holds: |_| false;
}

/// Whether the anchor explainer's "Don't show again" has been recorded. Read from the
/// application's [`SettingsPersister`], so a choice made earlier in this session counts.
/// With no persister installed, nothing is suppressed.
///
/// Follows the pattern of `native_io::confirm`'s suppressions, which are private to that
/// module.
fn anchor_explainer_is_suppressed() -> bool {
    SettingsPersister::installed_for_this_thread().is_some_and(|persister| {
        persister
            .snapshot()
            .settings
            .is_confirm_suppressed(ANCHOR_EXPLAINER_SUPPRESS_KEY)
    })
}

/// Records the anchor explainer's "Don't show again", the write half of
/// [`anchor_explainer_is_suppressed`]. Writes through the [`SettingsPersister`], never to
/// the file: every close flushes its in-memory snapshot over the file, so a write around it
/// would be erased on exit.
pub(in crate::gui::editor) fn anchor_explainer_suppress_permanently() {
    let Some(persister) = SettingsPersister::installed_for_this_thread() else {
        warn!("No settings persister is installed; not suppressing the anchor explainer");
        return;
    };
    persister.update(|file| {
        file.settings
            .suppress_confirm(ANCHOR_EXPLAINER_SUPPRESS_KEY);
    });
}

/// Whether the anchor explainer card should open now. `design_has_missing_anchor` is `true`
/// when this refresh's solve returned `Err(MissingAnchor)`. The decision is made once per
/// session (see [`ANCHOR_EXPLAINER_DECIDED_THIS_SESSION`]) and a permanent "Don't show
/// again" also stops it (see [`anchor_explainer_is_suppressed`]). The session flag is set on
/// the first decision, open or not, so later refreshes use the window's flag.
#[must_use]
pub(in crate::gui::editor) fn should_open_anchor_explainer(
    design_has_missing_anchor: bool,
) -> bool {
    if !design_has_missing_anchor {
        return false;
    }
    if ANCHOR_EXPLAINER_DECIDED_THIS_SESSION.with(|decided| *decided) {
        return false;
    }
    ANCHOR_EXPLAINER_DECIDED_THIS_SESSION.set(true);
    !anchor_explainer_is_suppressed()
}

/// Makes the session decide about the anchor explainer card again, for the UI harness.
#[cfg(feature = "ui-harness")]
pub(in crate::gui::editor) fn forget_anchor_card() {
    ANCHOR_EXPLAINER_DECIDED_THIS_SESSION.set(false);
}

/// A gear-change the design settings panel has previewed but not yet confirmed --
/// `setup_gear_apply_callback` fills this in and
/// `setup_gear_remap_confirm_callback`/`setup_gear_remap_cancel_callback` are the only
/// two consumers (apply, or discard). `symmetry_order`/`mirror` are the design's own
/// current values at preview time, carried here so confirming needs no second read of
/// `design.meta`.
pub(in crate::gui::editor) struct PendingGearRemap {
    pub(in crate::gui::editor) from_gear: i32,
    pub(in crate::gui::editor) to_gear: i32,
    pub(in crate::gui::editor) symmetry_order: u32,
    pub(in crate::gui::editor) mirror: bool,
    pub(in crate::gui::editor) rounding: RemapRounding,
}

/// A destructive action (New, Load Selected or Open) that would replace [`EditorState`]
/// while the design has unsaved edits. The action's callback stores it here when
/// [`EditorState::is_dirty`] is true. The Save/Discard/Cancel dialog resolves it
/// (`callbacks::tier_actions::lifecycle::setup_unsaved_guard_dispatch`). Cancel clears it.
///
/// `New` carries the parsed spec from the form. `LoadSelected` carries the row chosen
/// when the guard opened. `OpenNative` shows the file picker when resumed.
#[derive(Clone)]
pub(in crate::gui) enum PendingUnsavedAction {
    /// Resume by building this spec into a fresh design (see
    /// `callbacks::tier_actions::new_design::do_new_design_create`).
    ///
    /// `template_index` is the "Start from" choice, kept here because the dialog is already
    /// closed when the guard resolves.
    New {
        spec: Box<FreshDesignSpec>,
        template_index: i32,
    },
    /// Resume opening the catalogue row chosen before the unsaved-changes guard.
    LoadSelected {
        target: crate::gui::library::detail::target::CommittedDetail,
        source: crate::bridge::library::source::LibrarySource,
    },
    /// The question that comes before the Open dialog: resume by showing the dialog (see
    /// `native_io::open_native::do_open_native`).
    OpenNative,
    /// Resume by opening this file: chosen in the Open dialog, from Open Recent, or named at
    /// start-up.
    OpenFile { path: PathBuf, show_edit: bool },
}

/// The continuation handed synchronously to a specific save by a dialog's Save button.
/// Every asynchronous stage carries that save's own copy, including the final disk receipt.
pub(in crate::gui) enum AfterSave {
    /// `gui::window_close`'s close-confirm guard: hide the window once the save lands.
    CloseWindow(u64),
    /// The New/Load Selected/Open unsaved-changes guard: resume this
    /// action once the save actually lands.
    Resume(PendingUnsavedAction),
}

/// The editor's live state: the shared [`EditorSession`] (design, undo/redo history,
/// multi-selection, generations; every mutation goes through it, so the desktop and the web
/// app edit identically) plus desktop-only bookkeeping (Deep Solve and Optimize handles, the
/// paired `.asc`, the catalogue row, the unsaved-changes guard). It derefs to the session, so
/// `state.design`, `state.generation`, Undo, Redo and History jumps read straight through.
/// Every change of the design goes through the session, which records it in the history; the
/// one exception is [`Self::replace_wholesale`], which installs another design. See `mod.rs`.
///
/// Shared as `Rc<RefCell<..>>` because every callback that touches it runs on the UI thread.
/// A lock would add no safety here and would trip clippy's `significant_drop_tightening` lint.
pub(in crate::gui) struct EditorState {
    /// The design, its history, the multi-selection and the generation counters --
    /// see [`EditorSession`]'s own field docs (`generation` is an `Arc<AtomicU64>`
    /// so a Deep Solve/Optimize completion handler on a worker thread can notice the
    /// design changed without capturing this non-`Send` state).
    pub(in crate::gui::editor) session: EditorSession,
    /// Bumped only by [`Self::replace_wholesale`], so exactly when New, Load Selected or Open
    /// swap in a different design.
    ///
    /// `generation` counts edits and replacements alike and cannot tell them apart. After an
    /// edit, a finished background run still describes this design, so it may be shown with a
    /// caveat. After a replacement it describes a different stone, so its completion must stay
    /// silent.
    ///
    /// The `Arc` is carried across a replacement rather than replaced, so every clone a
    /// background closure captured observes the bump.
    pub(in crate::gui::editor) design_epoch: Arc<AtomicU64>,
    /// The color combo's list as this window last showed it, so an Apply of the combo resolves
    /// its row against the list the cutter saw (see `body_color_combo`).
    pub(in crate::gui::editor) body_color_list: crate::gui::editor::body_color_combo::ShownList,
    pub(in crate::gui::editor) document: DocumentVersion,
    /// See [`PendingUnsavedAction`]. `None` whenever the Save/Discard/Cancel dialog
    /// is closed (the common state).
    pub(in crate::gui::editor) pending_unsaved_action: Option<PendingUnsavedAction>,
    /// Synchronous handoff from a guard's Save button to the Save callback.
    pub(in crate::gui::editor) after_save: Option<AfterSave>,
    /// What this window's Cutting Instructions tab asked of the load in flight. A landing
    /// replaces the whole state, which drops an action no load claimed.
    pub(in crate::gui::editor) after_landing: crate::gui::editor::landing::AfterLandingState,
    /// The Deep Solve handle, so `setup_deep_solve_cancel_callback` can reach it. `None` when
    /// none has run. Whether one is running is tracked by the `editor_deep_solve_running`
    /// property, not by this field. A finished run's handle stays until the next run replaces it.
    pub(in crate::gui::editor) deep_solve: Option<deep_solve::DeepSolveHandle>,
    /// The in-flight Optimize run's handle -- same role as `deep_solve` above.
    pub(in crate::gui::editor) optimize: Option<optimize_solve::OptimizeSolveHandle>,
    /// The latest completed or cancelled Optimize result. It is never applied automatically.
    /// `setup_optimize_apply_callback` commits it through [`Self::apply_optimize_outcome`], and
    /// a new run replaces it. It is paired with the design `generation` the search ran
    /// against, so an Apply after the design changed is refused instead of using stale tier
    /// indices. The completion handler runs on a worker thread, hence the `Arc`. The `Mutex`
    /// is needed because the whole [`OptimizeOutcome`] is not atomic.
    pub(in crate::gui::editor) pending_optimize: Arc<Mutex<Option<(OptimizeOutcome, ResultBasis)>>>,
    /// The designs the displayed Deep Solve verdict describes, if a run has completed.
    pub(in crate::gui::editor) deep_solve_result_basis: Option<ResultBasis>,
    /// The design the end of the last Deep Solve was told for; `None` before a run and while
    /// one goes.
    pub(in crate::gui::editor) deep_solve_end: Option<ResultBasis>,
    /// The paired `.asc`'s bare file name and exact original text, when this design's
    /// schedule came from a real `.asc` file on disk (a catalogue attachment, or a
    /// previous save/open). `None` for a brand-new design or one reconstructed
    /// from the angle-table placeholder. Fed to [`pleochroma_cut_core::catalogue_asc`]'s
    /// `original_asc_text` parameter, which lets a Save leave the catalogue `.asc`
    /// byte-for-byte untouched instead of regenerating it.
    pub(in crate::gui::editor) asc_filename: Option<String>,
    pub(in crate::gui::editor) original_asc_text: Option<String>,
    /// The catalogue row this design belongs to, once it has one.
    ///
    /// Set when Load Selected opens a local row, when an opened design file is bound to the
    /// entry that holds its bytes, and by the first Save of a design that had none (that Save
    /// inserts a row). Later saves update the same row, so export and
    /// reimport do not add near-duplicate entries. `None` for a design never in the catalogue,
    /// and for a remote library: remote and local row ids are separate id spaces.
    ///
    /// A plain edit does not reset it. Only a wholesale replacement does.
    pub(in crate::gui::editor) source_entry_id: Option<i64>,
    /// Whether the masts came from the angle-table reconstruction fallback (no attached `.asc`
    /// was found, so every mast is a placeholder `0.0`). Save and Export then stamp
    /// `pleochroma_formats::asc::mark_reconstructed` into the file header.
    pub(in crate::gui::editor) used_placeholder: bool,
    /// The `[meta]` table and attachments of the `.psdd` file this design came
    /// from, so a Save writes them back unchanged -- see [`DesignFileExtras`].
    pub(in crate::gui::editor) file_extras: DesignFileExtras,
    /// See [`PendingGearRemap`]. `None` whenever the gear remap confirmation panel is
    /// closed (the common state).
    pub(in crate::gui::editor) pending_gear_remap: Option<PendingGearRemap>,
    /// The last-built "Retarget for material" proposal, paired with the design `generation` it
    /// was built against. Cleared by `setup_retarget_apply_callback` after applying and by
    /// `setup_retarget_close_callback` on cancel.
    pub(in crate::gui::editor) pending_retarget: Option<(retarget::RetargetProposal, ResultBasis)>,
    /// The values the design-settings, preform and yield scratch fields last received from
    /// `design`. Refreshes write those fields only when the design value changed, so an
    /// unrelated edit does not overwrite what the user is typing. See
    /// `pleochroma_editor::scratch::ScratchGroups`.
    ///
    /// It is a `RefCell` so the `view` refresh functions, which only receive `&EditorState`,
    /// can update it.
    pub(in crate::gui::editor) last_pushed_scratch: RefCell<PushedScratch>,
    /// Cache for the material combo's options. See [`Self::material_combo_options`]. It is a
    /// `RefCell` for the same reason as `last_pushed_scratch`.
    pub(in crate::gui::editor) material_combo_cache: RefCell<MaterialComboCache>,
    /// The material name that Load Selected applied from the library entry because the design
    /// named none (`pleochroma_editor::loading::apply_library_material`). `None` otherwise. It
    /// only drives the "inferred" badge (`material_lookup::applied_material_guess`), which
    /// goes away once the design's material is changed. Never saved.
    pub(in crate::gui::editor) applied_library_material: Option<String>,
    /// Whether this is a real design (created, loaded or opened), rather than the startup
    /// placeholder of [`Self::fresh`]. Mirrored into `EditorModel.has_design` by
    /// `view::push_has_design`, which gates the empty-state card grid. A real design with zero
    /// tiers must stay visible.
    pub(in crate::gui::editor) has_design: bool,
    /// The design last announced to the listeners (`design_moved`); `None` before the first
    /// announcement, also of a replaced document.
    pub(in crate::gui::editor) announced_design: RefCell<Option<HistoryDesignId>>,
    /// The open question "Custom RI..." of the Material list; see [`Self::custom_ri_pending`].
    pub(in crate::gui::editor) custom_ri_question: CustomRiQuestion,
}

#[derive(Default)]
pub(in crate::gui::editor) struct DocumentVersion {
    epoch: Arc<DocumentEpoch>,
    metadata_revision: u64,
    saved_metadata_revision: u64,
    last_save_order: Option<u64>,
    load_request: u64,
    native_path: Option<PathBuf>,
    /// The `.asc`, `.gem` or `.gcs` file the design was opened from; a restart opens it again
    /// while the design has no design file.
    opened_from: Option<PathBuf>,
    compare_snapshot: Option<Arc<pleochroma_cut_core::Design>>,
    suggested_save_dir: Option<PathBuf>,
    save_decision: Weak<AfterSave>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::gui::editor) struct LoadRequest {
    sequence: u64,
    revision: ContentRevision,
}

impl LoadRequest {
    pub(in crate::gui::editor) fn has_new_dirty_edits(self, state: &EditorState) -> bool {
        self.revision != state.content_revision() && state.is_dirty()
    }
}

static NEXT_LOAD_REQUEST: AtomicU64 = AtomicU64::new(1);

impl EditorState {
    /// A brand-new design: a generously sized cylindrical preform and an empty schedule, so the
    /// viewport starts with a real, closed stone (see [`EditorSession::fresh`]). Its history
    /// uses [`pleochroma_editor::session::ANGLE_NUDGE_COALESCE_WINDOW`], so a slow scroll-wheel
    /// nudge merges into one undo step. This is the startup placeholder, so [`Self::has_design`]
    /// is `false`.
    pub(in crate::gui::editor) fn fresh() -> Self {
        // The startup placeholder is not a design the user asked for.
        Self::wrapping(EditorSession::fresh(), false)
    }

    /// The state of a design that was opened from a file or the library, with every desktop-only
    /// field at its default (see [`EditorSession::opened`]).
    pub(in crate::gui::editor) fn opened(design: Design) -> Self {
        Self::wrapping(EditorSession::opened(design), true)
    }

    /// A brand-new design from the New Design dialog's [`FreshDesignSpec`] (preform, gear,
    /// symmetry, mirror, starting material), seeded with template `template_index`'s tiers
    /// (`0` is "Empty"). See [`EditorSession::try_from_template`].
    ///
    /// # Errors
    /// [`FreshDesignError`] when `spec` cannot start a design.
    pub(in crate::gui::editor) fn fresh_from_template(
        spec: FreshDesignSpec,
        template_index: i32,
    ) -> Result<Self, FreshDesignError> {
        Ok(Self::wrapping(
            EditorSession::try_from_template(spec, template_index)?,
            true,
        ))
    }

    /// A brand-new design around an already-built `session`. The template path builds it with
    /// `pleochroma_editor::templates::create_from_template`, which remaps the gear, sets the
    /// stone width and adapts the facet angles before any history exists.
    pub(in crate::gui::editor) fn fresh_from_session(session: EditorSession) -> Self {
        Self::wrapping(session, true)
    }

    /// `session` with every desktop-only field at its "nothing pending" default.
    fn wrapping(session: EditorSession, has_design: bool) -> Self {
        Self {
            session,
            design_epoch: Arc::new(AtomicU64::new(0)),
            body_color_list: crate::gui::editor::body_color_combo::ShownList::default(),
            document: DocumentVersion::default(),
            pending_unsaved_action: None,
            after_save: None,
            after_landing: crate::gui::editor::landing::AfterLandingState::default(),
            deep_solve: None,
            optimize: None,
            pending_optimize: Arc::new(Mutex::new(None)),
            deep_solve_result_basis: None,
            deep_solve_end: None,
            asc_filename: None,
            original_asc_text: None,
            pending_gear_remap: None,
            pending_retarget: None,
            source_entry_id: None,
            used_placeholder: false,
            // A new design, and the startup placeholder, get a fresh UUID at once (see
            // `state::design_identity`).
            file_extras: DesignFileExtras::default().with_design_uuid_assigned(None),
            last_pushed_scratch: RefCell::new(PushedScratch::default()),
            material_combo_cache: RefCell::new(MaterialComboCache::default()),
            applied_library_material: None,
            announced_design: RefCell::new(None),
            custom_ri_question: CustomRiQuestion::default(),
            has_design,
        }
    }

    pub(in crate::gui::editor) const fn document_epoch(&self) -> &Arc<DocumentEpoch> {
        &self.document.epoch
    }

    pub(in crate::gui::editor) fn begin_load_request(
        &mut self,
        ui: &crate::MainWindow,
    ) -> LoadRequest {
        let request = self.issue_load_request();
        self.pending_unsaved_action = None;
        ui.global::<crate::EditorModel>()
            .set_unsaved_dialog_open(false);
        request
    }

    pub(in crate::gui::editor) fn issue_load_request(&mut self) -> LoadRequest {
        self.document.load_request = NEXT_LOAD_REQUEST.fetch_add(1, AtomicOrdering::Relaxed);
        LoadRequest {
            sequence: self.document.load_request,
            revision: self.content_revision(),
        }
    }

    pub(in crate::gui::editor) const fn owns_load_request(&self, request: LoadRequest) -> bool {
        self.document.load_request == request.sequence
    }

    pub(in crate::gui::editor) fn take_save_decision(&mut self) -> Option<(Rc<AfterSave>, u64)> {
        let action = Rc::new(self.after_save.take()?);
        self.document.save_decision = Rc::downgrade(&action);
        Some((action, self.document.load_request))
    }

    pub(in crate::gui::editor) fn take_native_save_decision(
        &mut self,
    ) -> Option<(Rc<AfterSave>, u64)> {
        let decision = self.take_save_decision();
        if decision.is_none() {
            self.invalidate_close_save_decision();
        }
        decision
    }

    pub(in crate::gui::editor) fn invalidate_close_save_decision(&mut self) {
        if matches!(
            self.document.save_decision.upgrade().as_deref(),
            Some(AfterSave::CloseWindow(_))
        ) {
            self.document.save_decision = std::rc::Weak::new();
        }
    }

    pub(in crate::gui::editor) fn has_resume_save_decision(&self) -> bool {
        matches!(
            self.document.save_decision.upgrade().as_deref(),
            Some(AfterSave::Resume(_))
        )
    }

    pub(in crate::gui::editor) fn allows_save_decision(
        &self,
        action: &Rc<AfterSave>,
        load_request: u64,
        revision: ContentRevision,
    ) -> bool {
        self.document.load_request == load_request
            && self.document.save_decision.ptr_eq(&Rc::downgrade(action))
            && self.content_revision() == revision
            && !self.is_dirty()
    }

    /// The selection names of every private material of the open document.
    pub(in crate::gui::editor) fn embedded_material_selection_names(&self) -> Vec<String> {
        self.file_extras
            .embedded_materials()
            .iter()
            .map(|material| material.selection_name.clone())
            .collect()
    }

    pub(in crate::gui::editor) fn native_path(&self) -> Option<&Path> {
        self.document.native_path.as_deref()
    }

    /// The file a design without a design file was opened from.
    pub(in crate::gui::editor) fn opened_from(&self) -> Option<&Path> {
        self.document.opened_from.as_deref()
    }

    /// Records the `.asc`, `.gem` or `.gcs` file the design was opened from.
    pub(in crate::gui::editor) fn set_opened_from(&mut self, path: PathBuf) {
        self.document.opened_from = Some(path);
    }

    pub(in crate::gui::editor) fn compare_snapshot(
        &self,
    ) -> Option<Arc<pleochroma_cut_core::Design>> {
        self.document.compare_snapshot.clone()
    }

    pub(in crate::gui::editor) fn set_compare_snapshot(
        &mut self,
        snapshot: Arc<pleochroma_cut_core::Design>,
    ) {
        self.document.compare_snapshot = Some(snapshot);
    }

    pub(in crate::gui::editor) fn suggested_save_dir(&self) -> Option<&Path> {
        self.document.suggested_save_dir.as_deref()
    }

    /// Binds an opened design file to the library entry that holds its bytes, unless the
    /// design has an entry already or a save has begun.
    pub(in crate::gui::editor) fn bind_opened_entry(
        &mut self,
        source: CatalogueSource,
        loaded: Option<ContentRevision>,
    ) -> bool {
        if self.source_entry_id.is_some() {
            return false;
        }
        let id = source.row.id;
        let bound = self
            .document
            .epoch
            .seed_catalogue_source_if_unbound(source, loaded);
        if bound {
            self.source_entry_id = Some(id);
        }
        bound
    }

    pub(in crate::gui::editor) fn set_native_location(
        &mut self,
        native_path: Option<PathBuf>,
        suggested_save_dir: Option<PathBuf>,
    ) {
        if native_path.is_some() {
            self.document.compare_snapshot = None;
        }
        self.document.native_path = native_path;
        self.document.suggested_save_dir = suggested_save_dir;
    }

    pub(in crate::gui::editor) fn content_revision(&self) -> ContentRevision {
        ContentRevision {
            geometry: self.session.current_generation(),
            metadata: self.document.metadata_revision,
        }
    }

    pub(in crate::gui::editor) const fn mark_metadata_edited(&mut self) {
        self.document.metadata_revision += 1;
    }

    /// The session's unsaved edits, or metadata of the file that was edited since the last save.
    pub(in crate::gui) const fn is_dirty(&self) -> bool {
        self.session.is_dirty()
            || self.document.metadata_revision != self.document.saved_metadata_revision
    }

    /// Apply a save completion only to its installed document and in capture order.
    pub(in crate::gui::editor) fn record_saved_revision(
        &mut self,
        epoch: &Arc<DocumentEpoch>,
        order: u64,
        revision: ContentRevision,
        save_point: SavePoint,
    ) -> bool {
        if !Arc::ptr_eq(self.document_epoch(), epoch)
            || self
                .document
                .last_save_order
                .is_some_and(|landed| landed >= order)
        {
            return false;
        }
        self.document.last_save_order = Some(order);
        self.session.mark_saved_at(save_point);
        self.document.saved_metadata_revision = revision.metadata;
        true
    }

    /// The UUID that names this design in the library database. The vault's per-design tables
    /// (saved variants, cutting progress, lighting choice) are keyed by it.
    ///
    /// It is the design's `[meta].id`, so Save, Save As and autosave keep it, and a copy keeps
    /// its side data. See `state::design_identity` for how it is chosen on open.
    pub(in crate::gui) fn design_uuid(&self) -> &str {
        &self.file_extras.metadata.id
    }

    /// The file extras a write (Save, Save As, autosave, an export) puts into the file.
    ///
    /// The RI range choice lives in `Design::ri_range_choice` while the design is open, so
    /// that Undo and Redo move it; the file keeps it in the `[meta]` table. This is the one way
    /// out: a copy of [`Self::file_extras`] whose `[meta]` states the design's choice. Metadata
    /// that already agrees is left exactly as loaded, so an untouched design writes the same
    /// bytes as before.
    pub(in crate::gui::editor) fn file_extras_for_write(&self) -> DesignFileExtras {
        self.file_extras_for(&self.session.design)
    }

    /// [`Self::file_extras_for_write`] for a write of `design`, which may be an earlier copy
    /// of the open one: the `[meta]` states that design's choice.
    pub(in crate::gui::editor) fn file_extras_for(&self, design: &Design) -> DesignFileExtras {
        let mut extras = self.file_extras.clone();
        extras.metadata = self.file_metadata_for(design.ri_range_choice);
        extras
    }

    pub(in crate::gui::editor) fn file_metadata_for_write(&self) -> DesignMetadata {
        self.file_metadata_for(self.session.design.ri_range_choice)
    }

    /// The `[meta]` table with `choice` as its RI range; untouched when it already agrees.
    fn file_metadata_for(&self, choice: RiRangeChoice) -> DesignMetadata {
        let mut metadata = self.file_extras.metadata.clone();
        if metadata.ri_range_choice() != choice {
            metadata.set_ri_range_choice(choice);
        }
        metadata
    }

    /// Carries current Deep Solve, Optimize and Retarget results and the traced RI range over an
    /// edit that moved no geometry and no optics: the RI range choice and the printed
    /// proportions.
    pub(in crate::gui::editor) fn keep_results_current(&mut self, before: &HistoryDesignId) {
        self.keep_deep_solve_current(before);
        crate::gui::editor::ri_range::carry_over(before, &self.session);
        if let Some((_, basis)) = self.pending_retarget.as_mut() {
            basis.carry_over(before, &self.session);
        }
        crate::gui::editor::callbacks::carry_over_retarget_search(before, &self.session);
        crate::gui::editor::stale::carry_over(before, &self.session);
        let mut pending = self
            .pending_optimize
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some((_, basis)) = pending.as_mut() {
            basis.carry_over(before, &self.session);
        }
        drop(pending);
        crate::gui::editor::optimize_panel::with_panel(|panel| {
            if let Some(run) = panel.run.as_mut() {
                run.carry_over(before, &self.session);
            }
        });
    }

    /// Carries a current geometry verdict over a finish-only edit that keeps the masts. A change
    /// of the printed proportions is not carried over: the verdict compares with them.
    pub(in crate::gui::editor) fn keep_deep_solve_current(&mut self, before: &HistoryDesignId) {
        if self.session.printed_proportions_just_changed() {
            return;
        }
        if let Some(basis) = self.deep_solve_result_basis.as_mut() {
            basis.carry_over(before, &self.session);
        }
        if let Some(basis) = self.deep_solve_end.as_mut() {
            basis.carry_over(before, &self.session);
        }
    }

    /// Replaces `self` with `replacement`, a new `New`, `Load Selected` or `Open` state.
    ///
    /// The `generation` and [`Self::design_epoch`] counters are carried over and bumped, not
    /// taken from `replacement`. A background closure that captured the old `Arc` then sees
    /// the bump, so a search started against the old design cannot be applied to the new one.
    /// The incoming session retains its own saved state.
    ///
    /// The recovery snapshot of the replaced document ends here: every path to this method has
    /// asked about unsaved work before.
    pub(in crate::gui::editor) fn replace_wholesale(&mut self, mut replacement: Self) {
        let ended = Arc::clone(&self.document.epoch);
        // Cancel any Deep Solve or Optimize still running for the old design. Dropping the
        // Deep Solve handle would stop its run too; the Optimize search needs its `cancel()`.
        // The completion handlers check `design_epoch`, so they return promptly once cancelled.
        // The busy flags are reset by `callbacks::solve_actions::clear_analysis_results`.
        if let Some(handle) = self.deep_solve.take() {
            handle.cancel();
        }
        if let Some(handle) = self.optimize.take() {
            handle.cancel();
        }
        // A typical zoning being matched was made for the old design too.
        crate::gui::editor::stone_pattern::drop_typical_request();
        replacement.session.continue_generation_from(&self.session);
        // Bumped here, in the one method every replacement path goes through, so New, Load
        // Selected, Open and plain `.asc` open all bump it.
        replacement.design_epoch = Arc::clone(&self.design_epoch);
        replacement
            .design_epoch
            .fetch_add(1, AtomicOrdering::Relaxed);
        *self = replacement;
        crate::gui::editor::native_io::recovery_cleanup::document_ended(&ended);
        // The RI range choice is stored in the file's `[meta]`; the design holds it from here on,
        // so Undo and Redo move it (see `Self::file_extras_for_write` for the way back out).
        self.session.design.ri_range_choice = self.file_extras.metadata.ri_range_choice();
        // The design just opened is the new Baseline, and the figures of the one before it
        // are gone. This also clears the Baseline a previous design left behind.
        baseline::install(Origin::Opened, self);
        // The trials kept for the design before are gone with it.
        trials::clear();
    }
}

impl Deref for EditorState {
    type Target = EditorSession;

    fn deref(&self) -> &EditorSession {
        &self.session
    }
}

impl DerefMut for EditorState {
    fn deref_mut(&mut self) -> &mut EditorSession {
        &mut self.session
    }
}
