//! The Rough card and Shape Cuts controls of the browser's Rough Planner: the base shapes and
//! sizes, the material, Carat and Fit to Weight, the 3D Scan import, the inclusions and the
//! shape cuts, with undo and redo.
//!
//! The rules are the shared ones in `pleochroma_editor::rough_planner` (`base`, `cuts`, `carat`,
//! `inputs`, `texts`); the heavy work runs on the planner lane of the Worker as `solve::rough`
//! jobs: a `Readout` for every model change, `Scale` for Fit to Weight, `ImportMesh` for a scan
//! and `EditInclusion` for an inclusion. This module keeps the page state beside the model
//! history (`ShapeState`) and the window glue:
//!
//! - [`readout`]: the readout requests and their answers (the model text, weight check, the
//!   cut rows' removed volumes and the mesh);
//! - [`cuts`]: adding, removing and editing the cuts;
//! - [`carat`]: the Carat field and Fit to Weight;
//! - [`scan`]: the 3D Scan card, its import report, refused files and unit changes;
//! - [`inclusions`]: Add Inclusion (a mesh file or a typed shape) and Remove.
//!
//! Every committed edit is one undo step in `ModelHistory`; typing in a field is committed
//! only on Enter or focus-out, and the actions that work on the model apply what is typed
//! first (`planner::settle`).

mod carat;
mod cuts;
mod inclusions;
mod readout;
mod scan;

use super::{push_history_flags, settle::settle_or_say, steps, with_state};
use crate::{AppWindow, RoughCutRow, RoughPlanModel, app::Ctx};
use pleochroma_cut_core::rough_plan::{
    RoughBase, RoughCut, RoughMeasure,
    mesh_io::ScanLayers,
    readout::{Readout, ReadoutRequest},
};
use pleochroma_editor::{
    guide::viewing_events::{ROUGH_MODEL_UNDONE, ROUGH_SHAPE_CHOSEN},
    rough_planner::{
        base::{
            BaseFields, ImpossibleModel, axis_number, kind_of, parse_base, pending_base,
            plan_refusal, size_string, switch_base_kind,
        },
        cuts::{CutRowText, cut_rows},
        inputs::{PICK_MATERIAL_MESSAGE, is_input_message, parse_weighed},
        scan_reports::ScanReports,
    },
};
use pleochroma_web_core::host::SolveProgress;
use slint::{ComponentHandle, ModelRc, VecModel};
use std::{
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};

/// What a mesh job of the planner Worker does.
#[derive(Clone, Copy, PartialEq, Eq)]
enum MeshJob {
    /// A scan file is read.
    ReadScan,
    /// An inclusion is added or removed.
    Inclusion,
    /// The rough is scaled.
    Scale,
}

/// What the Rough card keeps between calls.
#[derive(Default)]
pub(super) struct ShapeState {
    /// The last readout answer and the model revision it was evaluated for.
    readout: Option<(u64, Readout)>,
    /// The readout request sent last; an identical repeat is not sent.
    last_request: Option<ReadoutRequest>,
    /// Typed face azimuths, by cut row: shown while a face is vertical.
    face_azimuths: BTreeMap<usize, f64>,
    /// Cut fields (row, field number) holding text that is not a number yet.
    bad_fields: BTreeSet<(usize, i32)>,
    /// A Fit to Weight waiting for the readout of the current model.
    fit_pending: bool,
    /// The last model the Worker could make no solid of.
    impossible: Option<ImpossibleModel>,
    /// The scans read on this page, so that the card follows the rough through Undo and Redo,
    /// and the file that was refused.
    scans: ScanReports<scan::ScanFile>,
    /// Bumped at each mesh job: answers of older jobs are dropped.
    mesh_epoch: u64,
    /// The mesh job that runs, `None` when none does.
    mesh_job: Option<MeshJob>,
    /// A pebble edit waits for a further edit before its readout is sent.
    debounce: slint::Timer,
    /// The debounced readout request and its model revision, not sent yet.
    pending_readout: Option<(ReadoutRequest, u64)>,
}

impl ShapeState {
    /// The last readout answer, if any: its mesh and inclusion layer are what the 3D view
    /// draws.
    pub(super) fn readout(&self) -> Option<&Readout> {
        self.readout.as_ref().map(|(_, readout)| readout)
    }

    /// The measurement of the last readout answer, if any (the step cards' carat).
    pub(super) fn measure(&self) -> Option<&RoughMeasure> {
        self.readout().map(|readout| &readout.measure)
    }

    /// The view layers of the scan `base` is made of, if any (the 3D view draws its outline
    /// and problem lines).
    pub(super) fn scan_layers(&self, base: &RoughBase) -> Option<&ScanLayers> {
        self.scans
            .record_of(base)
            .map(|record| record.layers.as_ref())
    }

    /// Forgets the live state of a model that was just emptied.
    fn clear(&mut self) {
        self.readout = None;
        self.last_request = None;
        self.face_azimuths.clear();
        self.bad_fields.clear();
        self.fit_pending = false;
        self.scans.dismiss();
        self.mesh_epoch = self.mesh_epoch.wrapping_add(1);
        self.mesh_job = None;
        self.pending_readout = None;
        self.debounce.stop();
    }
}

/// Whether a plan runs or a mesh job is under way: every model edit is ignored then.
fn busy() -> bool {
    with_state(|state| state.run.is_running() || state.shape.mesh_job.is_some())
}

/// The picked material's name and specific gravity, `None` when the list has no such row.
fn material_choice(model: &RoughPlanModel<'_>) -> Option<(String, f64)> {
    let index = usize::try_from(model.get_material_index()).ok()?;
    with_state(|state| {
        state
            .choices
            .get(index)
            .map(|choice| (choice.name.clone(), choice.specific_gravity))
    })
}

/// Registers the Rough card and Shape Cuts callbacks. Called from `planner::wire`.
pub(super) fn wire(ui: &AppWindow, ctx: &Ctx) {
    let model = ui.global::<RoughPlanModel>();
    let c = ctx.clone();
    model.on_set_base(move |kind| set_base(&c, kind));
    let c = ctx.clone();
    model.on_import_obj(move || scan::import_obj(&c));
    let c = ctx.clone();
    model.on_base_field_committed(move || base_field_committed(&c));
    let c = ctx.clone();
    model.on_fit_to_weight(move || carat::fit_to_weight(&c));
    let c = ctx.clone();
    model.on_add_cut(move |kind| cuts::add_cut(&c, kind));
    let c = ctx.clone();
    model.on_remove_cut(move |row| cuts::remove_cut(&c, row));
    let c = ctx.clone();
    model.on_cut_field_edited(move |row, field, text| {
        cuts::cut_field_edited(&c, row, field, text.as_str());
    });
    let c = ctx.clone();
    model.on_cut_field_committed(move |row| cuts::cut_field_committed(&c, row));
    let c = ctx.clone();
    model.on_cut_faces_changed(move |row, index| cuts::cut_faces_changed(&c, row, index));
    let c = ctx.clone();
    model.on_cut_selected(move |_row| cuts::cut_selected(&c));
    let c = ctx.clone();
    model.on_add_inclusion(move || inclusions::add_inclusion(&c));
    let c = ctx.clone();
    model.on_remove_inclusion(move |row| inclusions::remove_inclusion(&c, row));
    let c = ctx.clone();
    model.on_rescan_units(move |unit| scan::rescan_units(&c, unit));
    let weak = ui.as_weak();
    model.on_dismiss_scan_refusal(move || {
        if let Some(ui) = weak.upgrade() {
            scan::dismiss_refusal(&ui);
        }
    });
    let c = ctx.clone();
    model.on_undo_shape(move || undo_shape(&c));
    let c = ctx.clone();
    model.on_redo_shape(move || redo_shape(&c));
    push_all(ui);
}

/// Pushes the model's base fields, cut rows, inclusions and scan card into the window.
fn push_all(ui: &AppWindow) {
    let base = with_state(|state| state.history.model.base);
    push_base(ui, &base);
    let model = ui.global::<RoughPlanModel>();
    push_cuts(&model);
    inclusions::push(ui);
    scan::push(ui);
}

/// Empties every Rough card field for the empty model of New Rough.
pub(super) fn reset_fields(ui: &AppWindow) {
    with_state(|state| state.shape.clear());
    let model = ui.global::<RoughPlanModel>();
    model.set_base_kind(0);
    model.set_rough_x("".into());
    model.set_rough_y("".into());
    model.set_rough_z("".into());
    model.set_cyl_diameter("".into());
    model.set_cyl_length("".into());
    model.set_cyl_axis(1);
    model.set_cuts(ModelRc::new(VecModel::from(Vec::<RoughCutRow>::new())));
    model.set_selected_cut(-1);
    model.set_focus_cut_row(-1);
    model.set_model_text("".into());
    model.set_weight_check_text("".into());
    model.set_weight_check_level(0);
    model.set_model_error("".into());
    model.set_status_text("".into());
    model.set_status_level(0);
    model.set_mesh_busy(false);
    model.set_mesh_busy_text("".into());
    model.set_scan_progress(-1.0);
    model.set_show_problems(true);
    model.set_show_outline(false);
    inclusions::push(ui);
    scan::sync(ui);
}

/// Clears the Rough card's live state of the previous rough (its readout, pending fields,
/// remembered scan file and report, progress lines) before a saved plan's model is shown:
/// [`resync`] then mirrors the model itself into the card.
pub(super) fn prepare_for_open(ui: &AppWindow) {
    with_state(|state| state.shape.clear());
    let model = ui.global::<RoughPlanModel>();
    model.set_selected_cut(-1);
    model.set_focus_cut_row(-1);
    model.set_model_text("".into());
    model.set_weight_check_text("".into());
    model.set_weight_check_level(0);
    model.set_model_error("".into());
    model.set_mesh_busy(false);
    model.set_mesh_busy_text("".into());
    model.set_scan_progress(-1.0);
    scan::push_state(ui);
}

/// Writes `base` into the window: the kind and its size fields.
fn push_base(ui: &AppWindow, base: &RoughBase) {
    let model = ui.global::<RoughPlanModel>();
    model.set_base_kind(kind_of(base));
    match *base {
        RoughBase::Block { x_mm, y_mm, z_mm }
        | RoughBase::Pebble { x_mm, y_mm, z_mm }
        | RoughBase::Hull {
            x_mm, y_mm, z_mm, ..
        } => {
            model.set_rough_x(size_string(x_mm).into());
            model.set_rough_y(size_string(y_mm).into());
            model.set_rough_z(size_string(z_mm).into());
        }
        RoughBase::Cylinder {
            diameter_mm,
            length_mm,
            axis,
        } => {
            model.set_cyl_diameter(size_string(diameter_mm).into());
            model.set_cyl_length(size_string(length_mm).into());
            model.set_cyl_axis(axis_number(axis));
        }
    }
}

/// The window row of a plain cut row.
fn to_slint(text: &CutRowText) -> RoughCutRow {
    RoughCutRow {
        kind: text.kind,
        title: text.title.as_str().into(),
        hint: text.hint.as_str().into(),
        a: text.a.as_str().into(),
        b: text.b.as_str().into(),
        c: text.c.as_str().into(),
        azimuth: text.azimuth.as_str().into(),
        elevation: text.elevation.as_str().into(),
        depth: text.depth.as_str().into(),
        removed_text: text.removed_text.as_str().into(),
        error: text.error.as_str().into(),
        face_index: text.face_index,
        revision: 0,
    }
}

/// Pushes every cut row of the model into the window, clearing a selection past the last row.
fn push_cuts(model: &RoughPlanModel<'_>) {
    let (rows, count) = with_state(|state| {
        let rough = &state.history.model;
        let rows: Vec<RoughCutRow> = cut_rows(rough, &state.shape.face_azimuths)
            .iter()
            .map(to_slint)
            .collect();
        (rows, rough.cuts.len())
    });
    model.set_cuts(ModelRc::new(VecModel::from(rows)));
    if usize::try_from(model.get_selected_cut()).is_ok_and(|row| row >= count) {
        model.set_selected_cut(-1);
    }
}

/// Mirrors the whole model into the window after a programmatic change (undo, redo, a new or
/// removed cut, a face change, an inclusion edit, an import): new cut rows, history flags, the
/// inclusions, the scan card, the step cards and a fresh readout. `rewrite_base` also rewrites
/// the size fields; `keep_azimuths` keeps the azimuths typed for face rows when the cut numbers
/// did not change. The marks of bad cut texts are dropped: this runs only after the fields were
/// settled, or for a rough that was replaced as a whole.
pub(super) fn rebuild(ctx: &Ctx, ui: &AppWindow, rewrite_base: bool, keep_azimuths: bool) {
    let base = with_state(|state| {
        state.shape.bad_fields.clear();
        if !keep_azimuths {
            state.shape.face_azimuths.clear();
        }
        state.history.model.base
    });
    if rewrite_base {
        push_base(ui, &base);
    }
    let model = ui.global::<RoughPlanModel>();
    push_cuts(&model);
    inclusions::push(ui);
    scan::sync(ui);
    push_history_flags(ui);
    steps::push_steps(ui);
    super::axis::sync(ctx, ui);
    invalidate_readout();
    readout::after_change(ctx);
}

/// [`rebuild`] for a change that may have renumbered or replaced the cuts.
pub(super) fn resync(ctx: &Ctx, ui: &AppWindow, rewrite_base: bool) {
    rebuild(ctx, ui, rewrite_base, false);
}

/// Reads the base fields off the window.
fn read_base_fields(model: &RoughPlanModel<'_>) -> BaseFields {
    BaseFields {
        kind: model.get_base_kind(),
        x: model.get_rough_x().to_string(),
        y: model.get_rough_y().to_string(),
        z: model.get_rough_z().to_string(),
        diameter: model.get_cyl_diameter().to_string(),
        length: model.get_cyl_length().to_string(),
        axis: model.get_cyl_axis(),
    }
}

/// The new base for a shape tile, from the size the fields show right now, as one undo step.
fn set_base(ctx: &Ctx, kind: i32) {
    if busy() || !settle_or_say(ctx) {
        return;
    }
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<RoughPlanModel>();
    let fields = read_base_fields(&model);
    let current =
        parse_base(&fields).unwrap_or_else(|_| with_state(|state| state.history.model.base));
    let base = switch_base_kind(&current, kind);
    let changed = with_state(|state| state.history.replace_base(base));
    resync(ctx, &ui, true);
    if changed {
        crate::editor::guide::raise(ctx, ROUGH_SHAPE_CHOSEN);
    }
}

/// What committing the typed size fields did.
enum BaseCommit {
    /// A field is not a number; this message is shown as the model error.
    Invalid(String),
    /// The fields show the model's base already.
    Unchanged,
    /// The typed base is the model's base now (one undo step).
    Changed,
}

/// Shows `message` as the model error and makes earlier readouts stale.
fn input_error(ui: &AppWindow, message: &str) {
    with_state(|state| {
        state.history.revision += 1;
        state.shape.readout = None;
        state.shape.last_request = None;
        state.shape.fit_pending = false;
        state.shape.pending_readout = None;
        state.shape.debounce.stop();
    });
    let model = ui.global::<RoughPlanModel>();
    model.set_model_error(message.into());
    steps::push_steps(ui);
}

/// Clears the error line when it holds a message about the inputs (see
/// [`is_input_message`]) or the reason an impossible rough was refused: it is out of date once
/// an input changes.
fn clear_input_error(ui: &AppWindow) {
    let model = ui.global::<RoughPlanModel>();
    let text = model.get_error_text();
    let judged = with_state(|state| {
        state
            .shape
            .impossible
            .as_ref()
            .is_some_and(|found| found.why() == text.as_str())
    });
    if judged || is_input_message(text.as_str()) {
        model.set_error_text("".into());
    }
}

/// Moves the typed size fields into the model as one undo step.
fn commit_base_fields(ctx: &Ctx) -> BaseCommit {
    let Some(ui) = ctx.ui.upgrade() else {
        return BaseCommit::Unchanged;
    };
    let model = ui.global::<RoughPlanModel>();
    let fields = read_base_fields(&model);
    let current = with_state(|state| state.history.model.base);
    match pending_base(&fields, &current) {
        Err(problem) => {
            input_error(&ui, &problem.message);
            // The last readout is stale: the view drops the scene it drew from it.
            super::view::refresh(ctx);
            BaseCommit::Invalid(problem.message)
        }
        Ok(None) => BaseCommit::Unchanged,
        Ok(Some(base)) => {
            let recorded = with_state(|state| {
                state.history.model.base = base;
                state.history.commit()
            });
            if recorded {
                push_history_flags(&ui);
                // A refused file belongs to the rough it was tried on.
                scan::sync(&ui);
            }
            BaseCommit::Changed
        }
    }
}

/// Commits the typed size fields and re-evaluates the model if they changed it (or if an input
/// error still shows). The error is the message of the first field that is not a number.
pub(super) fn commit_sizes(ctx: &Ctx) -> Result<(), String> {
    let Some(ui) = ctx.ui.upgrade() else {
        return Ok(());
    };
    let stale_error = !ui.global::<RoughPlanModel>().get_model_error().is_empty();
    match commit_base_fields(ctx) {
        BaseCommit::Invalid(message) => Err(message),
        BaseCommit::Changed => {
            readout::after_change(ctx);
            Ok(())
        }
        BaseCommit::Unchanged => {
            if stale_error {
                invalidate_readout();
                readout::after_change(ctx);
            }
            Ok(())
        }
    }
}

/// Checks the weighed carat and that a material is picked. `Err` is the message of the first
/// invalid field, also shown in the window.
pub(super) fn check_weighed_and_material(ui: &AppWindow) -> Result<(), String> {
    let model = ui.global::<RoughPlanModel>();
    let shown = with_state(|state| state.shown_carat.clone());
    if let Err(problem) = parse_weighed(&carat::typed_text(shown.as_deref(), &model)) {
        model.set_weight_check_text(problem.message.clone().into());
        model.set_weight_check_level(3);
        return Err(problem.message);
    }
    if material_choice(&model).is_none() {
        model.set_error_text(PICK_MATERIAL_MESSAGE.into());
        return Err(PICK_MATERIAL_MESSAGE.to_string());
    }
    Ok(())
}

/// Why the rough as it is now cannot be planned or weighed; `None` when it can.
pub(super) fn plan_refusal_now() -> Option<String> {
    with_state(|state| {
        plan_refusal(
            &state.history.model,
            !state.shape.bad_fields.is_empty(),
            state.shape.impossible.as_ref(),
        )
    })
}

/// A base field, the material or the weighed carat was committed.
fn base_field_committed(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    clear_input_error(&ui);
    if !matches!(commit_base_fields(ctx), BaseCommit::Invalid(_)) {
        readout_inputs_changed(ctx, &ui);
        // The inclusion position hint names the rough's centre, which follows its sizes.
        inclusions::push_centre(&ui);
    }
}

/// The screen opened again and the material list may have changed the picked material's
/// specific gravity: evaluates the model afresh.
pub(super) fn refresh_readout(ctx: &Ctx, ui: &AppWindow) {
    readout_inputs_changed(ctx, ui);
}

/// The material or the weighed carat changed: the readout needs a fresh evaluation even though
/// the model did not change.
fn readout_inputs_changed(ctx: &Ctx, ui: &AppWindow) {
    invalidate_readout();
    readout::after_change(ctx);
    steps::push_steps(ui);
    // The material decides whether the rough has a crystal axis and which rules it offers.
    super::axis::sync(ctx, ui);
}

/// Forgets the last readout request, so the same inputs are sent again, and drops a debounced
/// one that has not been sent yet.
fn invalidate_readout() {
    with_state(|state| {
        state.shape.last_request = None;
        state.shape.pending_readout = None;
        state.shape.debounce.stop();
    });
}

/// Starts a mesh job: bumps its epoch and shows `text` as the busy line. The answer is taken
/// only while its epoch is still current.
fn begin_mesh_job(ui: &AppWindow, job: MeshJob, text: &str) -> u64 {
    let epoch = with_state(|state| {
        state.shape.mesh_epoch = state.shape.mesh_epoch.wrapping_add(1);
        state.shape.mesh_job = Some(job);
        state.shape.mesh_epoch
    });
    let model = ui.global::<RoughPlanModel>();
    model.set_mesh_busy_text(text.into());
    model.set_mesh_busy(true);
    model.set_scan_progress(-1.0);
    steps::push_steps(ui);
    scan::push_state(ui);
    epoch
}

/// Ends the mesh job of `epoch` when it is still the current one: false when it was replaced.
fn end_mesh_job(ui: &AppWindow, epoch: u64) -> bool {
    let current = with_state(|state| {
        if state.shape.mesh_epoch == epoch && state.shape.mesh_job.is_some() {
            state.shape.mesh_job = None;
            true
        } else {
            false
        }
    });
    if current {
        let model = ui.global::<RoughPlanModel>();
        model.set_mesh_busy_text("".into());
        model.set_mesh_busy(false);
        model.set_scan_progress(-1.0);
        steps::push_steps(ui);
    }
    scan::push_state(ui);
    current
}

/// The header's Undo: one step back in the model history. Texts typed but not committed yet are
/// applied first, so Undo takes them back like any other edit.
fn undo_shape(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    if !settle_or_say(ctx) {
        return;
    }
    let changed = with_state(|state| {
        let changed = state.history.undo_step();
        state.after_history();
        changed
    });
    if changed {
        resync(ctx, &ui, true);
        crate::editor::guide::raise(ctx, ROUGH_MODEL_UNDONE);
    } else {
        push_history_flags(&ui);
    }
}

/// The header's Redo: forward again to the model that was undone. Typed texts count as a new
/// edit, which ends the redo branch.
fn redo_shape(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    if !settle_or_say(ctx) {
        return;
    }
    let changed = with_state(|state| {
        let changed = state.history.redo_step();
        state.after_history();
        changed
    });
    if changed {
        resync(ctx, &ui, true);
    } else {
        push_history_flags(&ui);
    }
}

/// A cut row became the selected one (also when a cut face is clicked in the 3D view): asks for
/// the figures again, so the "removes ..." line moves to that row.
pub(super) fn cut_selected(ctx: &Ctx) {
    cuts::cut_selected(ctx);
}

/// Makes the numbers typed into the cut fields an undo step. `leaving` is a row that is being
/// deleted.
pub(super) fn settle_cut_fields(ctx: &Ctx, leaving: Option<usize>) -> Result<(), String> {
    cuts::settle_cut_fields(ctx, leaving)
}

/// Adds `cut`, picked in the 3D view, as one undo step, selects its row and re-evaluates. The
/// caller has settled what is typed.
pub(super) fn add_committed_cut(ctx: &Ctx, cut: RoughCut) {
    cuts::add_committed_cut(ctx, cut);
}

/// The progress sink of a mesh job: writes the Worker's stage line and fraction into the busy
/// line while the job is still the current one.
fn mesh_progress_hook(ctx: &Ctx, epoch: u64) -> Rc<dyn Fn(SolveProgress)> {
    let weak = ctx.ui.clone();
    Rc::new(move |progress: SolveProgress| {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        let current =
            with_state(|state| state.shape.mesh_epoch == epoch && state.shape.mesh_job.is_some());
        if !current {
            return;
        }
        let model = ui.global::<RoughPlanModel>();
        model.set_mesh_busy_text(progress.message.into());
        model.set_scan_progress(
            progress
                .fraction
                .map_or(-1.0, |fraction| fraction.clamp(0.0, 1.0)),
        );
    })
}
