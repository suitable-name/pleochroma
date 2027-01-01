//! The window's state on the UI thread: the services, the open session, the kept analysis and the
//! writes into `PathBuilderModel`.

use std::{
    cell::RefCell,
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

use pleochroma::{geometry::meet_solver::SolvedTier, optics::materials::GemMaterial};
use pleochroma_cut_core::{Design, explore::BaseAnalysis};
use pleochroma_editor::{
    HistoryDesignId,
    material_lookup::{design_stone_material, selection_specific_gravity},
    optimize_view::prepare_optimize_material,
    stone_preview::PreviewOwner,
};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use super::{
    types::{
        Choices, Command, Inputs, Outcome, Ready, STATUS_IDLE, STATUS_READY, STATUS_REFUSED,
        Verdict, to_i32, to_usize,
    },
    worker::UpdateWorker,
};
use crate::{
    EditorModel, MainWindow, PathBuilderModel,
    bridge::render_thread::RenderContext,
    gui::{
        editor::{
            state::EditorState,
            stone_preview::{self, PreviewStatus},
            view::SolidLastSolved,
        },
        solid_preview::preview_state::SolidPreviewState,
    },
};

/// Bumped by every request and every close; a result whose serial differs is dropped.
pub(super) static SERIAL: AtomicU64 = AtomicU64::new(0);

/// Bumped by every merge probe; a probe result whose serial differs is dropped.
pub(super) static PROBE_SERIAL: AtomicU64 = AtomicU64::new(0);

/// The editor's shared state, found again on the UI thread by a worker's continuation.
#[derive(Clone)]
pub(super) struct Services {
    pub(super) state: Rc<RefCell<EditorState>>,
    pub(super) render_ctx: Arc<Mutex<RenderContext>>,
    pub(super) preview_state: Arc<SolidPreviewState>,
    pub(super) solid_last_solved: SolidLastSolved,
}

/// What the open window was made for.
pub(super) struct Session {
    pub(super) command: Command,
    pub(super) tier: usize,
    /// The design the stone was read from.
    pub(super) design_id: HistoryDesignId,
    pub(super) base: Arc<BaseAnalysis>,
    pub(super) choices: Arc<Choices>,
    /// The inputs of the build asked for last.
    pub(super) shown: Inputs,
    /// The stone of the inputs last built, when it can be cut.
    pub(super) ready: Option<(Inputs, Ready)>,
    /// "Add" was pressed while the stone of these inputs was still being built (it
    /// commits those inputs and no others).
    pub(super) wants_apply: Option<Inputs>,
    /// The window's one build worker, started by the first edit; dropping the session ends it.
    pub(super) worker: Option<UpdateWorker>,
}

crate::gui::window_local::window_local! {
    static SERVICES: Option<Services>, holds: Option::is_some;

    pub(super) static SESSION: Option<Session>, holds: Option::is_some;

    static BASE_CACHE: Option<(BaseKey, Arc<BaseAnalysis>)>, holds: Option::is_some;
}

/// The editor's shared state, once the callbacks are set up.
pub(super) fn services() -> Option<Services> {
    SERVICES.with(Clone::clone)
}

/// Invalidates results still on their way from the closing window.
pub(in crate::gui::editor) fn release_window_state() {
    SERIAL.fetch_add(1, Ordering::SeqCst);
    super::probe::retire_probe();
}

/// Keeps the editor's shared state for the workers' continuations.
pub(super) fn install_services(services: Services) {
    SERVICES.set(Some(services));
}

/// What a kept analysis was made for: the document (a replaced document
/// is a new epoch even at the same generation number), its generation and the resolved material
/// (a material edit outside the design, such as a custom material, changes the analysis).
#[derive(Clone)]
pub(super) struct BaseKey {
    pub(super) epoch: Arc<crate::gui::editor::native_io::recovery::DocumentEpoch>,
    pub(super) generation: u64,
    pub(super) material: GemMaterial,
}

impl BaseKey {
    /// Whether `other` names the same document, generation and material.
    pub(super) fn matches(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.epoch, &other.epoch)
            && self.generation == other.generation
            && self.material == other.material
    }
}

/// The key of the open design now, `None` while the editor state is borrowed.
pub(super) fn base_key(
    services: &Services,
    generation: u64,
    material: &GemMaterial,
) -> Option<BaseKey> {
    let state = services.state.try_borrow().ok()?;
    Some(BaseKey {
        epoch: Arc::clone(state.document_epoch()),
        generation,
        material: material.clone(),
    })
}

/// The analysis kept for exactly `key`, when there is one.
pub(super) fn cached_base(key: Option<&BaseKey>) -> Option<Arc<BaseAnalysis>> {
    let key = key?;
    BASE_CACHE.with(|cell| {
        cell
            .as_ref()
            .filter(|(kept, _)| kept.matches(key))
            .map(|(_, base)| Arc::clone(base))
    })
}

/// Keeps the analysis made for `key`.
pub(super) fn keep_base(key: Option<&BaseKey>, base: &Arc<BaseAnalysis>) {
    if let Some(key) = key {
        BASE_CACHE.set(Some((key.clone(), Arc::clone(base))));
    }
}

/// A list for a Slint `[string]` property.
pub(super) fn strings(items: &[String]) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(
        items
            .iter()
            .map(|item| SharedString::from(item.as_str()))
            .collect::<Vec<_>>(),
    ))
}

/// The inputs the window holds now.
pub(super) fn read_inputs(model: &PathBuilderModel<'_>) -> Inputs {
    Inputs {
        index_set: to_usize(model.get_builder_index_set()),
        side: to_usize(model.get_builder_side()),
        teeth: model.get_builder_teeth().clamp(1, 3),
        angle_text: model.get_builder_angle().to_string(),
        meet: to_usize(model.get_builder_meet()),
        partner: to_usize(model.get_builder_partner()),
    }
}

/// Puts the build `outcome` into the window.
pub(super) fn push_outcome(model: &PathBuilderModel<'_>, outcome: &Outcome) {
    model.set_builder_index_sets(strings(&outcome.index_labels));
    model.set_builder_meets(strings(&outcome.meets));
    model.set_builder_meets_enabled(outcome.meets_enabled);
    model.set_builder_meets_placeholder(outcome.meets_placeholder.as_str().into());
    model.set_builder_meet(to_i32(outcome.inputs.meet));
    model.set_builder_note(outcome.note.as_str().into());
    model.set_builder_angle_hint(outcome.angle_hint.as_str().into());
    if outcome.reset {
        model.set_builder_index_set(to_i32(outcome.inputs.index_set));
        model.set_builder_side(to_i32(outcome.inputs.side));
        model.set_builder_angle(outcome.inputs.angle_text.as_str().into());
    }
    match &outcome.verdict {
        Verdict::Ready(_) => {
            model.set_builder_status(STATUS_READY);
            model.set_builder_refusal(SharedString::new());
            model.set_builder_refusal_on_angle(false);
        }
        Verdict::Refused(refusal) => {
            model.set_builder_status(STATUS_REFUSED);
            model.set_builder_refusal(refusal.text.as_str().into());
            model.set_builder_refusal_on_angle(refusal.on_angle);
        }
    }
}

/// Empties the window's properties and marks it closed. Does not touch the preview. The merge limit
/// text (`builder_merge_reach`) stays: the row menu reads it while no window is open.
pub(super) fn clear_window(model: &PathBuilderModel<'_>) {
    model.set_builder_kind(0);
    model.set_builder_status(STATUS_IDLE);
    model.set_builder_title(SharedString::new());
    model.set_builder_intro(SharedString::new());
    model.set_builder_index_sets(strings(&[]));
    model.set_builder_meets(strings(&[]));
    model.set_builder_partners(strings(&[]));
    model.set_builder_meets_enabled(false);
    model.set_builder_meets_placeholder(SharedString::new());
    model.set_builder_note(SharedString::new());
    model.set_builder_angle_hint(SharedString::new());
    model.set_builder_refusal(SharedString::new());
    model.set_builder_refusal_on_angle(false);
    model.set_builder_index_set(0);
    model.set_builder_meet(0);
    model.set_builder_partner(0);
    model.set_builder_side(0);
    model.set_builder_teeth(1);
    model.set_builder_angle(SharedString::new());
}

/// Closes the window's state: drops the session and every result still on its way, and ends the
/// window's preview when `revert` is set (otherwise the edit that follows ends it).
pub(super) fn close_session(ui: &MainWindow, revert: bool) {
    SERIAL.fetch_add(1, Ordering::SeqCst);
    let session = SESSION.take();
    if revert && session.is_some() {
        stone_preview::end(ui, &PreviewOwner::TierCommand);
    }
    let model = ui.global::<PathBuilderModel>();
    let was_open = window_is_open(model.get_builder_kind());
    clear_window(&model);
    if was_open {
        ui.global::<EditorModel>().invoke_release_temporary_pane();
    }
}

/// Whether `PathBuilderModel.builder_kind` names an open window.
pub(super) const fn window_is_open(kind: i32) -> bool {
    kind != 0
}

/// Whether the preview of an open window is gone although the window holds a ready stone, so
/// that the window says "shown on the stone" about another picture. `ready` is `None` without a
/// session.
pub(super) const fn lost_its_preview(ready: Option<bool>, status: PreviewStatus) -> bool {
    matches!((ready, status), (Some(true), PreviewStatus::Off))
}

/// Closes the window when something else took its preview off the stone: a library design,
/// another preview, a failed solve. A refused input has no ready stone and keeps its window.
pub(in crate::gui::editor) fn preview_changed(ui: &MainWindow) {
    let ready = SESSION.with(|cell| cell.as_ref().map(|held| held.ready.is_some()));
    let status = stone_preview::status_of(ui, &PreviewOwner::TierCommand);
    if lost_its_preview(ready, status) {
        close_session(ui, true);
    }
}

/// Closes the window, in every state, when the design became another one: all it shows was
/// worked out for the design before the change.
pub(in crate::gui::editor) fn design_moved(ui: &MainWindow) {
    super::probe::retire_probe();
    let model = ui.global::<PathBuilderModel>();
    model.set_builder_probe_tier(-1);
    if window_is_open(model.get_builder_kind()) {
        close_session(ui, true);
    }
}

/// The material of `design` as the tracer sees it: its own selection, at its girdle width and in
/// its orientation.
///
/// With the masts of the design's own solve (`masts`, one per tier) it is sized exactly as
/// Optimize's run sizes it (`prepare_optimize_material`, planes included); without them the
/// girdle width and the render effects size it and the planes are left out.
///
/// # Errors
///
/// The sentence for a selection that cannot be resolved. There is no fallback to another
/// material: the window is refused with that sentence.
pub(super) fn material_of(
    design: &Design,
    custom: &[GemMaterial],
    masts: Option<&[SolvedTier]>,
) -> Result<GemMaterial, String> {
    if let Some(masts) = masts {
        return prepare_optimize_material(design, masts, custom).map(|prepared| prepared.gem);
    }
    let stone = design_stone_material(design, custom).map_err(|error| error.sentence())?;
    Ok(stone.rated_at(
        design.girdle_diameter_mm.unwrap_or_default(),
        &design.render_effects,
        &[],
    ))
}

/// The masts of the solve kept for exactly `generation` and `design`'s tiers, when there is one.
pub(super) fn held_masts(
    services: &Services,
    generation: u64,
    design: &Design,
) -> Option<Vec<SolvedTier>> {
    let kept = services
        .solid_last_solved
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    kept.as_ref()
        .filter(|solved| {
            solved.generation == generation && solved.masts.len() == design.tiers.len()
        })
        .map(|solved| solved.masts.clone())
}


/// The specific gravity a stone of `design` weighs at, the custom materials' recorded figures
/// included.
pub(super) fn gravity_of(services: &Services, design: &Design) -> Option<f64> {
    let custom = Arc::clone(
        &services
            .render_ctx
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .custom_material_specific_gravity,
    );
    selection_specific_gravity(&design.material, &custom)
}

/// The open design as a window reads it.
pub(super) struct OpenDesign {
    pub(super) design: Design,
    /// The generation the solve and the kept analysis are filed under.
    pub(super) generation: u64,
    /// Which design it is; an Undo gives it back.
    pub(super) id: HistoryDesignId,
}

/// The open design, `None` while the editor state is borrowed.
pub(super) fn open_design(services: &Services) -> Option<OpenDesign> {
    let state = services.state.try_borrow().ok()?;
    Some(OpenDesign {
        design: state.design.clone(),
        generation: state.current_generation(),
        id: state.current_design_id(),
    })
}

/// Whether the open design is `id`. `false` while the editor state is in use.
pub(super) fn design_is(services: &Services, id: &HistoryDesignId) -> bool {
    services
        .state
        .try_borrow()
        .is_ok_and(|state| state.current_design_id() == *id)
}
