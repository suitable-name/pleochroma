//! The editor's side of the picture toolbar's "Color" control.
//!
//! The control is `gui::render::render_body_color`. This module reads and edits the open
//! design's body-color override while the view shows that design with the render material
//! linked to it.
//!
//! A pick is the same edit the Stone tab's color box makes ([`Edit::SetMaterial`] with the
//! design's material and a new `body_color_override`): one undo step, and the side panel
//! follows through the usual panel refresh. Unlike the color box, it applies only the color,
//! never a half-typed material or refractive index.
//!
//! The Design settings color editor ("Custom...") sets one color per direction of the stone
//! (see [`AxisState`]). The design is stored as a Custom Color variant whose tensor has the
//! host's rank, so a pleochroic stone never becomes isotropic. The material editor dialog
//! has the same rows for a uniaxial or biaxial material ([`dialog_rows`]), held as per-ray band
//! rows until Save. The color editor's callbacks and rows are in [`lch`]; which place shows the
//! editor is decided in [`hosts`]. "Save as Variant...", "Update" and "Nearest Variant" live in
//! [`color_variants`].

use std::{
    cell::RefCell,
    collections::BTreeSet,
    rc::Rc,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use pleochroma::optics::materials::variants::{ColorVariant, TensorRank};
use pleochroma_cut_core::{Edit, MaterialSelection};
use pleochroma_editor::{
    color_pattern::colors::lch_to_rgb,
    lch_color::{self, LchSolve},
};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

mod color_variants;
mod dialog_rows;
mod hosts;
mod lch;
mod matching;
mod ticket;

pub(super) use hosts::design_moved;

use matching::{Match, Request};
use ticket::{ColorTicket, ViewTicket};

use super::{
    state::EditorState,
    view::{refresh_editor_panel_finish_only, submit_preview_replan},
};
use crate::{
    BodyColorEditorModel, MainWindow,
    bridge::render_thread::RenderContext,
    gui::{
        background::Question,
        editor::BUSY_EDIT_TEXT,
        latest_worker::LatestWorker,
        optics::{color_variant_store::saved_variants, draft_session::DraftSession},
        render::render_body_color::{
            ColorChange, DesignColorPort, setup_render_body_color_callbacks,
        },
        solid_preview::preview_state::{SolidLastSolved, SolidPreviewState},
    },
};

/// The selection the design would have with `change` applied: a legacy body-color override
/// (which drops its L*C*h band form), or a color variant that replaces every legacy field.
/// `None` when the design already has exactly that color, so no undo step is added. A plain
/// color replaces the stone's pattern.
fn recoloured(material: &MaterialSelection, change: &ColorChange) -> Option<MaterialSelection> {
    match change {
        ColorChange::Legacy(color) => {
            let next = material
                .clone()
                .with_color_pattern(None)
                .with_body_color(*color);
            (next != *material).then_some(next)
        }
        ColorChange::Variant(choice) => lch_color::recoloured_with_choice(material, choice.clone()),
    }
}

/// Changes the open design's material: `change` maps the current selection to the new one
/// (`None`: nothing to change). One undo step, panel and preview refreshed.
pub(super) type MaterialEdit =
    Rc<dyn Fn(&dyn Fn(&MaterialSelection) -> Option<MaterialSelection>) -> Result<(), String>>;

/// Applies one edit of the open design's material or look (a batch is one undo step), panel
/// and preview refreshed.
pub(super) type DesignEdit = Rc<dyn Fn(Edit) -> Result<(), String>>;

/// The saved variants the window holds for `material`: none without a window, and none for a list
/// that was not read yet (the control is refreshed when it lands).
fn listed_variants_of(ui: &slint::Weak<MainWindow>, material: &str) -> Vec<ColorVariant> {
    ui.upgrade().map_or_else(Vec::new, |ui| {
        saved_variants(&ui, material).list.to_vec()
    })
}

/// Registers the toolbar's "Color" control against the open design.
pub(super) fn setup_render_color_callbacks(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &SolidLastSolved,
    drafts: &DraftSession,
) {
    // `try_borrow`: the control refreshes from Slint `changed` handlers, which can run
    // while a writer elsewhere holds the editor state (a dialog pumping the event loop).
    // It then keeps what it shows and refreshes on the next change.
    let state_read = Rc::clone(state);
    let current = Box::new(move || {
        state_read
            .try_borrow()
            .ok()
            .map(|st| st.design.material.clone())
    });

    let state_edit = Rc::clone(state);
    let render_ctx_edit = Arc::clone(render_ctx);
    let preview_state = Arc::clone(preview_state);
    let solid_last_solved = Arc::clone(solid_last_solved);
    let ui_weak = ui.as_weak();
    let design_edit: DesignEdit = Rc::new(move |edit: Edit| -> Result<(), String> {
        let Some(ui) = ui_weak.upgrade() else {
            return Ok(());
        };
        let mut st = state_edit
            .try_borrow_mut()
            .map_err(|_| BUSY_EDIT_TEXT.to_string())?;
        st.apply(edit).map_err(|error| error.to_string())?;
        // A material change never moves a mast: a solved design stays solved.
        refresh_editor_panel_finish_only(&ui, &render_ctx_edit, &mut st);
        submit_preview_replan(
            &ui,
            &render_ctx_edit,
            &preview_state,
            &solid_last_solved,
            &st,
            BTreeSet::new(),
            false,
        );
        Ok(())
    });

    let material_state = Rc::clone(state);
    let material_design_edit = Rc::clone(&design_edit);
    let edit: MaterialEdit = Rc::new(move |change: &dyn Fn(
        &MaterialSelection,
    ) -> Option<MaterialSelection>|
          -> Result<(), String> {
        // The borrow ends before the edit takes its own.
        let material = {
            let st = material_state
                .try_borrow()
                .map_err(|_| BUSY_EDIT_TEXT.to_string())?;
            change(&st.design.material)
        };
        material.map_or(Ok(()), |material| {
            material_design_edit(Edit::SetMaterial {
                material: Box::new(material),
            })
        })
    });

    let edit_color = Rc::clone(&edit);
    let variants_ui = ui.as_weak();
    let port = Rc::new(DesignColorPort {
        current,
        apply: Box::new(move |change| edit_color(&|material| recoloured(material, &change))),
        saved_variants: Box::new(move |name| listed_variants_of(&variants_ui, name)),
    });
    lch::setup_lch_editor(
        ui,
        state,
        render_ctx,
        Rc::clone(&edit),
        Rc::clone(&port),
        drafts,
    );
    super::stone_pattern::setup(ui, state, render_ctx, design_edit, drafts);
    setup_render_body_color_callbacks(ui, render_ctx, &port);
}

/// Pushes a finished solve (or the solves of every direction) to the editor: the swatches
/// with their captions, the badge, `busy` off.
fn push_state(
    model: &BodyColorEditorModel<'_>,
    swatches: &[[f32; 3]],
    labels: Vec<String>,
    delta_e: f64,
    reachable: bool,
) {
    let colours: Vec<slint::Color> = swatches.iter().map(|rgb| swatch_color(*rgb)).collect();
    let labels: Vec<SharedString> = labels.into_iter().map(SharedString::from).collect();
    model.set_swatches(ModelRc::new(VecModel::from(colours)));
    model.set_swatch_labels(ModelRc::new(VecModel::from(labels)));
    model.set_badge_text(lch_color::badge_text(delta_e, reachable).into());
    model.set_reachable(reachable);
    model.set_has_solution(true);
    model.set_busy(false);
}

/// What the badge reads when the newest solve came to nothing.
const UNMATCHED_TEXT: &str = "This color could not be matched. Change it to try again.";

/// The newest solve failed: nothing is on offer. The badge says so instead of keeping the
/// figures of the color that was matched before.
fn push_unmatched(model: &BodyColorEditorModel<'_>, text: &str) {
    model.set_has_solution(false);
    model.set_badge_text(text.into());
    model.set_reachable(false);
    model.set_busy(false);
}

/// An sRGB swatch (0..1) as the color Slint paints.
fn swatch_color(rgb: [f32; 3]) -> slint::Color {
    let [r, g, b] = lch_color::swatch_bytes(rgb);
    slint::Color::from_rgb_u8(r, g, b)
}

/// Pushes a finished single-color solve: its swatches in stones 3, 5 and 10 mm wide and in
/// `stone`, the one it was solved for.
fn push_solve(model: &BodyColorEditorModel<'_>, solve: &LchSolve, stone: StoneSize) {
    push_state(
        model,
        &solve.swatches,
        lch_color::swatch_labels(stone.width_mm),
        solve.delta_e,
        solve.reachable,
    );
}

/// Starts one solve for `[L*, C*, h]` (the callback every slider and the picker share).
type LchStart = dyn Fn(&MainWindow, [f64; 3]);

/// Starts a match of every color row of the editor (see [`AxisState`]).
type AxesStart = dyn Fn(&MainWindow);

/// The stone a color editor target is solved for: its width, and the solver's face-up path
/// (`lch_color::face_up_path_mm`, the render's face-up path for that width), both in millimetres.
///
/// A Custom Color stores the width (`custom_choice`). The solver and the swatches use the path.
#[derive(Debug, Clone, Copy, PartialEq)]
struct StoneSize {
    /// The stone's width (mm).
    width_mm: f64,
    /// The reference path (mm) the rows are solved for.
    path_mm: f64,
}

impl StoneSize {
    /// The size of a stone whose girdle is `girdle_diameter_mm` wide (`None` or zero: the default
    /// stone).
    fn of_girdle(girdle_diameter_mm: Option<f64>) -> Self {
        Self {
            width_mm: lch_color::stone_width_mm(girdle_diameter_mm),
            path_mm: lch_color::face_up_path_mm(girdle_diameter_mm),
        }
    }
}

/// The stone-size callback of the color editor for the editor's `BodyColorEditorModel.target`
/// (one of the `TARGET_*` constants).
type SizeOf = dyn Fn(i32) -> StoneSize;

// `BodyColorEditorModel.target` 0 (anything not below) is the open design's material: Design
// settings, and the picture's color popup while it targets the design.

/// `BodyColorEditorModel.target`: "Apply color" sets the material editor dialog's color.
const TARGET_DIALOG: i32 = 1;
/// `BodyColorEditorModel.target`: "Apply color" sets the picture's color popup's view-only color
/// (the legacy triple plus the seven-band rows, see
/// [`ViewColor`](crate::bridge::render_thread::ViewColor)).
const TARGET_VIEW: i32 = 2;

/// Whether the editor edits the open design's color rather than the dialog's or the view-only
/// color.
///
/// Any other number is the design's.
const fn is_design_target(target: i32) -> bool {
    !matches!(target, TARGET_DIALOG | TARGET_VIEW)
}

/// Whether `target` always shows one row per direction of the stone.
///
/// The open design's color and the view-only color always have one row per direction. The
/// material editor dialog has them while its material is uniaxial or biaxial (`rows_active` in
/// `lch`); for an isotropic material it edits one single color, the only case `lch_start_solver`
/// serves.
const fn has_axis_rows(target: i32) -> bool {
    is_design_target(target) || target == TARGET_VIEW
}

/// Whether the editor solves `target` for the render's stone width (the material editor
/// dialog and the view-only color: both colored for the stone the Live Render shows, whose width
/// the library preview sets) rather than for the open design's girdle.
const fn path_target_uses_render_width(target: i32) -> bool {
    !is_design_target(target)
}

/// Whether "Apply color" on the design keeps the stored color instead of storing the fresh
/// solve: the editor was opened on exactly `current` (the seed, untouched since) and the design
/// already has a stored color. The seed is a lossy reconstruction of that color, so an untouched
/// open must not replace it with a refit.
fn apply_keeps_stored(opened: Option<&[[f64; 3]]>, current: &[[f64; 3]], has_stored: bool) -> bool {
    has_stored && opened == Some(current)
}

/// Whether the design's selection already stores a color the editor reads back: a color
/// variant (a picked one or an earlier Custom Color) or, on a one-color host, the L*C*h band
/// rows.
///
/// On a pleochroic host those band rows are a LEGACY single color (no pleochroism): "Convert"
/// opens the editor seeded from it and an untouched Apply must store the per-axis Custom Color,
/// so they do not count there.
fn design_has_stored_color(material: &MaterialSelection, rank: TensorRank) -> bool {
    material.color_variant_override.is_some()
        || (rank == TensorRank::Isotropic
            && material
                .body_color_bands_override
                .as_ref()
                .is_some_and(|rows| !rows.is_empty()))
}

/// The color rows of the editor: one `[L*, C*, h]` and its solve per direction of the stone.
///
/// The solves arrive from a worker thread and are read on the Slint thread, so the state sits
/// behind a `Mutex`.
#[derive(Clone)]
struct AxisState {
    /// The design's material resolved, so [`Self::rank`] is the host's. `false` (a design that
    /// names no material) keeps a single legacy color; nothing is traced.
    host_known: bool,
    /// The host's rank: one, two or three rows.
    rank: TensorRank,
    /// The reference path (mm) every row is solved for: the design's.
    path_mm: f64,
    /// The stone's width (mm): what a Custom Color stores as its `reference_path_mm`.
    stone_width_mm: f64,
    /// The name of the material the rows were opened and solved for (`None`: the dialog's rows,
    /// or a stone that names no material). "Apply Color" and "Save as Variant" refuse rows that
    /// belong to another material than the design's now.
    material_name: Option<String>,
    /// The stone the rows were opened for: design, material, girdle width and absorption unit.
    /// "Apply Color" and "Save as Variant" refuse when the open design is another stone now
    /// (`None`: rows that belong to no design).
    ticket: Option<ColorTicket>,
    /// The previewed stone the view-only color's rows were opened for (`None`: other rows, or
    /// the picture showed the linked open design).
    view_ticket: Option<ViewTicket>,
    /// The typed target of each row.
    lch: Vec<[f64; 3]>,
    /// The solve of each row, `None` until it finished.
    solves: Vec<Option<LchSolve>>,
    /// The row the sliders edit.
    active: usize,
    /// The seed the editor opened at (`None` once a slider or the picker moved, and for a design
    /// with no stored color).
    opened: Option<Vec<[f64; 3]>>,
}

impl AxisState {
    /// The state of a closed editor: no rows.
    fn closed() -> Self {
        Self {
            host_known: false,
            rank: TensorRank::Isotropic,
            path_mm: StoneSize::of_girdle(None).path_mm,
            stone_width_mm: StoneSize::of_girdle(None).width_mm,
            material_name: None,
            ticket: None,
            view_ticket: None,
            lch: Vec::new(),
            solves: Vec::new(),
            active: 0,
            opened: None,
        }
    }
}

/// The shared [`AxisState`].
type SharedAxes = Arc<Mutex<AxisState>>;

/// Locks `axes`, ignoring a poisoned lock (a panicked solve thread leaves valid data behind).
fn lock_axes(axes: &SharedAxes) -> MutexGuard<'_, AxisState> {
    axes.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A Slint string model of `items`.
fn string_model<'a>(items: impl IntoIterator<Item = &'a str>) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(
        items
            .into_iter()
            .map(SharedString::from)
            .collect::<Vec<_>>(),
    ))
}

/// Pushes the rows' coarse color names ("Blue") for their typed `lch`.
fn push_families(model: &BodyColorEditorModel<'_>, lch: &[[f64; 3]]) {
    model.set_axis_families(string_model(
        lch.iter()
            .map(|row| lch_color::color_family(*row).unwrap_or_default()),
    ));
}

/// Pushes the screen color of the edited `lch`.
fn push_edited_color(model: &BodyColorEditorModel<'_>, lch: [f64; 3]) {
    let [r, g, b] = lch_to_rgb(lch);
    model.set_edited_color(slint::Color::from_rgb_u8(r, g, b));
}

/// Moves the three sliders to `lch` and pushes its screen color.
fn push_sliders(model: &BodyColorEditorModel<'_>, lch: [f64; 3]) {
    let [tone, chroma, hue] = lch.map(pleochroma::cast::f64_to_f32);
    model.set_tone(tone);
    model.set_chroma(chroma);
    model.set_hue(hue);
    push_edited_color(model, lch);
}

/// Empties the color rows, for the dialog's single color.
fn clear_axis_rows(model: &BodyColorEditorModel<'_>) {
    model.set_axis_labels(string_model([]));
    model.set_axis_hints(string_model([]));
    model.set_axis_families(string_model([]));
    model.set_axis_swatches(ModelRc::new(VecModel::from(Vec::<slint::Color>::new())));
    model.set_axis_active(0);
}

/// Pushes a finished solve of every row: for a stone with several directions the face-up swatch
/// and one swatch per direction at the stone's size, else the plain single-color swatches; the
/// rows' own swatches and names; `busy` off.
fn push_axes(model: &BodyColorEditorModel<'_>, axes: &AxisState) {
    let solves: Vec<LchSolve> = axes.solves.iter().flatten().cloned().collect();
    if solves.is_empty() || solves.len() != axes.lch.len() {
        model.set_has_solution(false);
        model.set_busy(false);
        return;
    }
    model.set_axis_swatches(ModelRc::new(VecModel::from(
        solves
            .iter()
            .map(|solve| swatch_color(solve.swatches.last().copied().unwrap_or([1.0; 3])))
            .collect::<Vec<_>>(),
    )));
    push_families(model, &axes.lch);
    let rows = lch_color::axis_rows(axes.rank);
    let tensor = (rows.len() > 1 && axes.host_known)
        .then(|| lch_color::tensor_from_solves(axes.rank, &solves))
        .flatten();
    let Some(tensor) = tensor else {
        let stone = StoneSize {
            width_mm: axes.stone_width_mm,
            path_mm: axes.path_mm,
        };
        push_solve(model, &solves[0], stone);
        return;
    };
    let swatches = lch_color::direction_swatches(&tensor, axes.path_mm);
    let labels = std::iter::once("Face-Up")
        .chain(rows.iter().map(|row| row.short))
        .map(str::to_owned)
        .collect();
    let worst = solves.iter().map(|solve| solve.delta_e).fold(0.0, f64::max);
    let reachable = solves.iter().all(|solve| solve.reachable);
    push_state(model, &swatches, labels, worst, reachable);
}

/// Builds the "start a solve of every color row" callback of the targets with rows.
///
/// It shares `question` and `worker` with [`lch_start_solver`], so a newer request of either
/// kind replaces an older one. The match runs on the thread "color-solve"
/// ([`matching::worker`]); a row whose target did not change is not solved again
/// (`lch_color::solve_axes`). `busy` stays on until the answer lands ([`matching::land_match`]),
/// which comes also after a panic, or until the thread is refused, which says why in the badge.
/// With no rows the question is withdrawn and `busy` ends at once.
fn axes_start_solver(
    question: Question,
    axes: SharedAxes,
    worker: Rc<LatestWorker<Request>>,
) -> Rc<AxesStart> {
    Rc::new(move |ui: &MainWindow| {
        let model = ui.global::<BodyColorEditorModel>();
        let (lch, previous, path_mm) = {
            let state = lock_axes(&axes);
            (state.lch.clone(), state.solves.clone(), state.path_mm)
        };
        if lch.is_empty() {
            question.withdraw();
            let _ = worker.cancel();
            model.set_busy(false);
            return;
        }
        model.set_busy(true);
        // The rows are being solved anew: nothing finished is on offer until they are.
        model.set_has_solution(false);
        let wanted = Match::Rows {
            lch,
            previous,
            path_mm,
        };
        let asked = question.ask();
        matching::submit(ui, &worker, Request { asked, wanted });
    })
}

/// Stores `solved` as the rows' solves when they were solved for exactly the typed rows the
/// editor holds now (`input`); otherwise changes nothing and says so. A solve is bound to the
/// input it was made for, so an edit that landed meanwhile can never be applied with the old
/// rows' result.
fn accept_solves(state: &mut AxisState, input: &[[f64; 3]], solved: Vec<LchSolve>) -> bool {
    if state.lch.as_slice() != input || solved.len() != input.len() {
        return false;
    }
    state.solves = solved.into_iter().map(Some).collect();
    true
}

/// Drops the finished solve of the row the sliders edit, since its typed color just changed.
/// "Apply Color" then refuses until the new solve of that row has arrived.
fn invalidate_active_solve(state: &mut AxisState) {
    let active = state.active;
    if let Some(solve) = state.solves.get_mut(active) {
        *solve = None;
    }
}

/// What a color-editor target other than the design's solves into: the last finished solve.
type LastSolve = Arc<Mutex<Option<LchSolve>>>;

/// Builds the shared "start a solve" callback of the color editor for the one target with a
/// single color: the dialog, for an isotropic material.
///
/// Each call replaces the previous one (`question`, the worker's one waiting request), matches
/// on the thread "color-solve" and, when still wanted, pushes the result into the model and
/// `last` ([`matching::land_match`]). `busy` ends with that answer, also after a panic, or at
/// once with a sentence in the badge when the thread is refused.
fn lch_start_solver(
    question: Question,
    last: LastSolve,
    size_of: Rc<SizeOf>,
    worker: Rc<LatestWorker<Request>>,
) -> Rc<LchStart> {
    Rc::new(move |ui: &MainWindow, lch: [f64; 3]| {
        let model = ui.global::<BodyColorEditorModel>();
        let stone = size_of(model.get_target());
        model.set_busy(true);
        // The color changed: the previous solve is no longer the editor's, so it is neither
        // offered nor applicable until this one finishes.
        model.set_has_solution(false);
        *last.lock().unwrap_or_else(PoisonError::into_inner) = None;
        let asked = question.ask();
        let wanted = Match::Single { lch, stone };
        matching::submit(ui, &worker, Request { asked, wanted });
    })
}

#[cfg(test)]
mod tests;
