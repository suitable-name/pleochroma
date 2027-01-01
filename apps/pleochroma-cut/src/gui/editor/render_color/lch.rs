//! The Design settings color editor of [`super`]: its callbacks, the rows of the design, the
//! dialog and the view-only color, and "Apply Color" for every target.

use std::{
    borrow::Cow,
    cell::RefCell,
    rc::Rc,
    sync::{Arc, Mutex, PoisonError},
};

use pleochroma::optics::materials::variants::{TensorRank, host_rank};
use pleochroma_cut_core::MaterialSelection;
use pleochroma_editor::lch_color::{self, LchSolve};
use slint::{ComponentHandle, ModelRc, VecModel};

use super::{
    AxesStart, AxisState, ColorTicket, LastSolve, LchStart, MaterialEdit, SharedAxes, SizeOf,
    StoneSize, TARGET_DIALOG, TARGET_VIEW, ViewTicket, apply_keeps_stored, axes_start_solver,
    clear_axis_rows, color_variants, design_has_stored_color,
    dialog_rows::{apply_dialog_rows, follow_character, single_color},
    has_axis_rows,
    hosts::{Hosts, press_answer},
    invalidate_active_solve, is_design_target, lch_start_solver, lock_axes, matching,
    path_target_uses_render_width, push_edited_color, push_families, push_sliders, string_model,
};
use crate::{
    BodyColorEditorModel, ColorEditorHost, MainWindow, PhysicscolorModel,
    bridge::render_thread::{RenderContext, ViewColor},
    gui::{
        background::Question,
        editor::{body_color_combo::host_material, state::EditorState},
        latest_worker::LatestWorker,
        messages::MessageKind,
        optics::draft_session::DraftSession,
        render::render_body_color::{
            DesignColorPort, apply_view_choice, apply_view_color, view_color_selection, view_host,
        },
        show_toast,
    },
};

mod hosting;

use hosting::{close_editor, open_editor};

/// The Design settings color editor (the combo's "Custom..." entry). The Tone / Saturation /
/// Hue sliders and the picker feed ONE solver ([`lch_color::solve_lch`]) that runs on a
/// background thread for the design's reference path. A newer request cancels and supersedes
/// one still running. Nothing reaches the design until "Apply color", which stores the last
/// finished solve as ONE undoable edit through `edit`.
///
/// For the open design the editor has one color row per direction of the stone (one for a
/// material that looks the same in every direction, two for a uniaxial and three for a biaxial
/// one). The sliders edit the chosen row, and "Apply Color" stores all rows together as one
/// Custom Color whose tensor has the host's rank. The view-only color has the same rows, and so
/// has the dialog for a uniaxial or biaxial material.
///
/// The callbacks read the editor state only with `try_borrow` and write Slint properties, so
/// no `changed` handler here re-enters a borrow of it.
pub(super) fn setup_lch_editor(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    edit: MaterialEdit,
    port: Rc<DesignColorPort>,
    drafts: &DraftSession,
) {
    let question = Question::default();
    // Withdrawn by each opening of the editor, so an older save closes nothing.
    let opening = Question::default();
    // Withdrawn by each opening too, so a late suggestion opens no name row in another editor.
    let naming = Question::default();
    let last: LastSolve = Arc::default();
    let axes: SharedAxes = Arc::new(Mutex::new(AxisState::closed()));

    // The dialog and the view-only color use the render's stone width; the design targets use
    // the open design's girdle width.
    let state_size = Rc::clone(state);
    let ctx_size = Arc::clone(render_ctx);
    let size_of: Rc<SizeOf> = Rc::new(move |target: i32| {
        if path_target_uses_render_width(target) {
            let width = RenderContext::lock(&ctx_size).stone_width_mm;
            return StoneSize::of_girdle(Some(f64::from(width)));
        }
        let girdle = state_size
            .try_borrow()
            .ok()
            .and_then(|st| st.design.girdle_diameter_mm);
        StoneSize::of_girdle(girdle)
    });

    // One worker thread for every solve of this editor, not a thread per slider event.
    let worker = Rc::new(matching::window_worker(ui, &axes, &last));
    let start_axes = axes_start_solver(question.clone(), Arc::clone(&axes), Rc::clone(&worker));
    let start = lch_start_solver(
        question.clone(),
        Arc::clone(&last),
        Rc::clone(&size_of),
        Rc::clone(&worker),
    );

    let open = Rc::new(LchOpenPorts {
        state: Rc::clone(state),
        render_ctx: Arc::clone(render_ctx),
        start: Rc::clone(&start),
        start_axes: Rc::clone(&start_axes),
        last: Arc::clone(&last),
        size_of,
        axes: Arc::clone(&axes),
        drafts: drafts.clone(),
        opening: opening.clone(),
        naming: naming.clone(),
        hosts: RefCell::default(),
        matching: question,
        worker,
    });
    register_lch_open(ui, &open);
    register_lch_edits(ui, &start, &start_axes, &axes);
    register_axis_selected(ui, &axes);

    // "Save as Variant...", the suggested name, "Update" and "Nearest Variant".
    color_variants::setup(ui, state, render_ctx, &edit, &axes, opening, naming);

    register_lch_apply(ui, LchApplyPorts { open, edit, port }, last);
}

/// Registers the sliders and the picker: both edit the chosen row of the stone (or the single
/// color of the other targets) and start a solve.
fn register_lch_edits(
    ui: &MainWindow,
    start: &Rc<LchStart>,
    start_axes: &Rc<AxesStart>,
    axes: &SharedAxes,
) {
    let model = ui.global::<BodyColorEditorModel>();
    let (start_edit, start_axes_edit, ui_weak, axes_edit) = (
        Rc::clone(start),
        Rc::clone(start_axes),
        ui.as_weak(),
        Arc::clone(axes),
    );
    model.on_lch_edited(move |tone, chroma, hue| {
        if let Some(ui) = ui_weak.upgrade() {
            let lch = [f64::from(tone), f64::from(chroma), f64::from(hue)];
            // The sliders own their values during a drag; only their color follows.
            push_edited_color(&ui.global::<BodyColorEditorModel>(), lch);
            let target = ui.global::<BodyColorEditorModel>().get_target();
            if rows_active(target, &axes_edit) {
                edit_active_row(&ui, &axes_edit, lch);
                start_axes_edit(&ui);
            } else {
                start_edit(&ui, lch);
            }
        }
    });

    let (start, start_axes, axes_pick, ui_weak) = (
        Rc::clone(start),
        Rc::clone(start_axes),
        Arc::clone(axes),
        ui.as_weak(),
    );
    model.on_picker_picked(move |picked| {
        let Some(ui) = ui_weak.upgrade() else {
            return;
        };
        let [l, c, h] = lch_color::lch_from_srgb([
            f64::from(picked.red()) / 255.0,
            f64::from(picked.green()) / 255.0,
            f64::from(picked.blue()) / 255.0,
        ]);
        let model = ui.global::<BodyColorEditorModel>();
        push_sliders(&model, [l, c, h]);
        if rows_active(model.get_target(), &axes_pick) {
            edit_active_row(&ui, &axes_pick, [l, c, h]);
            start_axes(&ui);
        } else {
            start(&ui, [l, c, h]);
        }
    });
}

/// Registers the row chips ("Along", "Across", ...): the sliders move to the chosen row's color.
fn register_axis_selected(ui: &MainWindow, axes: &SharedAxes) {
    let model = ui.global::<BodyColorEditorModel>();
    let (axes_select, ui_weak) = (Arc::clone(axes), ui.as_weak());
    model.on_axis_selected(move |row| {
        let Some(ui) = ui_weak.upgrade() else {
            return;
        };
        let Ok(row) = usize::try_from(row) else {
            return;
        };
        let lch = {
            let mut state = lock_axes(&axes_select);
            let Some(lch) = state.lch.get(row).copied() else {
                return;
            };
            state.active = row;
            lch
        };
        let model = ui.global::<BodyColorEditorModel>();
        model.set_axis_active(i32::try_from(row).unwrap_or(0));
        push_sliders(&model, lch);
    });
}

/// Stores `lch` as the typed color of the chosen row (the sliders or the picker moved). Clears
/// `opened`, the untouched-open guard, and refreshes the row color names.
fn edit_active_row(ui: &MainWindow, axes: &SharedAxes, lch: [f64; 3]) {
    let mut state = lock_axes(axes);
    let active = state.active;
    if let Some(row) = state.lch.get_mut(active) {
        *row = lch;
    }
    // The row's finished solve belongs to its old color: Apply waits for the new one.
    invalidate_active_solve(&mut state);
    state.opened = None;
    push_families(&ui.global::<BodyColorEditorModel>(), &state.lch);
}

/// What "Apply color" writes through: what the editor opened on, the open design (`edit`) and the
/// view-only color (`port`).
struct LchApplyPorts {
    open: Rc<LchOpenPorts>,
    edit: MaterialEdit,
    port: Rc<DesignColorPort>,
}

/// Registers "Apply color": stores the last finished solve through the target's own path, and
/// closes the editor when that was carried out. A press of a host that does not show the editor
/// does nothing.
fn register_lch_apply(ui: &MainWindow, ports: LchApplyPorts, last: LastSolve) {
    let model = ui.global::<BodyColorEditorModel>();
    let ui_weak = ui.as_weak();
    model.on_apply_requested(move |host| {
        let Some(ui) = ui_weak.upgrade() else {
            return;
        };
        let LchApplyPorts { open, edit, port } = &ports;
        if open.shown_host() != Some(host) {
            return;
        }
        let target = ui.global::<BodyColorEditorModel>().get_target();
        let done = if is_design_target(target) {
            apply_design_color(&ui, (&open.state, &open.render_ctx), edit, &open.axes)
        } else if target == TARGET_VIEW {
            apply_view_rows(&ui, &open.render_ctx, port, &open.axes)
        } else if rows_active(target, &open.axes) {
            apply_dialog_rows(&ui, &open.drafts, &open.axes)
        } else {
            apply_single(&ui, &open.drafts, &last)
        };
        if done {
            close_editor(&ui, open, host);
        }
    });
}

/// "Apply Color" of the dialog's single color: the bands wait in the dialog until Save, the
/// triple goes through the same path as the old picker's result (fantasy color, preset
/// selection). `false` without a finished solve.
fn apply_single(ui: &MainWindow, drafts: &DraftSession, last: &LastSolve) -> bool {
    let solve = last.lock().unwrap_or_else(PoisonError::into_inner).clone();
    let Some(solve) = solve else {
        return false;
    };
    let [r, g, b] = solve.legacy_triple();
    drafts.hold_pick(single_color(&solve));
    ui.global::<PhysicscolorModel>()
        .invoke_fixed_color_picked(r, g, b);
    true
}

/// The rows "Apply Color" stores, as the editor holds them.
struct AppliedRows<'a> {
    /// The design's material is known (see [`AxisState::host_known`]).
    host_known: bool,
    /// The host's rank.
    rank: TensorRank,
    /// The stone's width (mm), stored as the Custom Color's `reference_path_mm`.
    stone_width_mm: f64,
    /// The typed target of each row.
    lch: &'a [[f64; 3]],
    /// The finished solve of each row.
    solves: &'a [LchSolve],
    /// The seed the editor opened at, while no slider or picker has moved ([`AxisState::opened`]).
    opened: Option<&'a [[f64; 3]]>,
}

/// The selection "Apply Color" makes of `material`. `None` when there is nothing to store: the
/// editor was opened on a stored color and left alone, or the design already has exactly that.
///
/// A design whose material is known gets a Custom Color with the host's rank
/// (`lch_color::custom_choice`) that replaces the legacy fields and the pattern. One without
/// a known material keeps a single legacy color. An untouched open keeps a stored color
/// ([`apply_keeps_stored`]), but not a legacy single color on a pleochroic host: "Convert"
/// starts from it, and an untouched Apply stores the per-axis color
/// ([`design_has_stored_color`]).
fn applied_selection(
    material: &MaterialSelection,
    rows: &AppliedRows<'_>,
) -> Option<MaterialSelection> {
    if apply_keeps_stored(
        rows.opened,
        rows.lch,
        design_has_stored_color(material, rows.rank),
    ) {
        return None;
    }
    let base = material.clone().with_color_pattern(None);
    let stored = if rows.host_known {
        lch_color::custom_choice(rows.rank, rows.solves, rows.stone_width_mm)
            .and_then(|choice| lch_color::recoloured_with_choice(&base, choice))
    } else {
        rows.solves
            .first()
            .and_then(|solve| lch_color::recoloured_with_solve(&base, solve))
    };
    let next = stored.unwrap_or(base);
    (next != *material).then_some(next)
}

/// "Apply Color" of the picture's color popup's view-only color: every row's last finished solve as
/// one Custom Color of the viewed material (`apply_view_choice`). A material that cannot be
/// resolved keeps a single legacy color. An untouched open keeps the stored color
/// ([`apply_keeps_stored`]). It never edits the design: rows whose stone changed since they were
/// opened ([`ViewTicket`]) are refused with a message. `false` when nothing was carried out.
fn apply_view_rows(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    port: &DesignColorPort,
    axes: &SharedAxes,
) -> bool {
    let (host_known, rank, width, lch, solves, opened, bound) = {
        let state = lock_axes(axes);
        (
            state.host_known,
            state.rank,
            state.stone_width_mm,
            state.lch.clone(),
            state.solves.clone(),
            state.opened.clone(),
            state.view_ticket.clone(),
        )
    };
    let solves: Vec<LchSolve> = solves.into_iter().flatten().collect();
    if solves.is_empty() || solves.len() != lch.len() {
        return false;
    }
    // The lock ends with this statement.
    let now = ViewTicket::now(&RenderContext::lock(render_ctx));
    if let Some(message) = ViewTicket::refusal(bound.as_ref(), now.as_ref()) {
        show_toast(ui, message, MessageKind::Error);
        return false;
    }
    if apply_keeps_stored(
        opened.as_deref(),
        &lch,
        design_has_stored_color(&view_color_selection(render_ctx), rank),
    ) {
        return true;
    }
    let applied = host_known
        .then(|| lch_color::custom_choice(rank, &solves, width))
        .flatten()
        .map_or_else(
            || {
                apply_view_color(
                    ui,
                    render_ctx,
                    port,
                    ViewColor {
                        triple: solves[0].legacy_triple(),
                        bands: (!solves[0].bands.is_empty()).then(|| solves[0].bands.clone()),
                        variant: None,
                    },
                )
            },
            |choice| apply_view_choice(ui, render_ctx, port, choice),
        );
    if let Err(message) = applied {
        show_toast(ui, message, MessageKind::Error);
        return false;
    }
    true
}

/// "Apply Color" on the open design: every row's last finished solve as ONE undoable edit
/// ([`applied_selection`]). `false` when the press was refused.
fn apply_design_color(
    ui: &MainWindow,
    (state, render_ctx): (&Rc<RefCell<EditorState>>, &Arc<Mutex<RenderContext>>),
    edit: &MaterialEdit,
    axes: &SharedAxes,
) -> bool {
    if !crate::gui::editor::drain_pending_edits(ui) {
        return false;
    }
    let (host_known, rank, width, lch, solves, opened, owner, bound) = {
        let state = lock_axes(axes);
        (
            state.host_known,
            state.rank,
            state.stone_width_mm,
            state.lch.clone(),
            state.solves.clone(),
            state.opened.clone(),
            state.material_name.clone(),
            state.ticket.clone(),
        )
    };
    let solves: Vec<LchSolve> = solves.into_iter().flatten().collect();
    if solves.is_empty() || solves.len() != lch.len() {
        return false;
    }
    // The rows were matched for one stone: another design, width or unit refuses.
    if let Err(message) = ColorTicket::check(bound.as_ref(), state, render_ctx) {
        show_toast(ui, &message, MessageKind::Error);
        return false;
    }
    let rows = AppliedRows {
        host_known,
        rank,
        stone_width_mm: width,
        lch: &lch,
        solves: &solves,
        opened: opened.as_deref(),
    };
    let foreign = std::cell::Cell::new(false);
    let result = edit(&|material| {
        if !rows_belong_to(owner.as_deref(), material) {
            foreign.set(true);
            return None;
        }
        applied_selection(material, &rows)
    });
    if let Err(message) = press_answer(foreign.get(), result) {
        show_toast(ui, &message, MessageKind::Error);
        return false;
    }
    true
}

/// Whether rows opened for the material called `owner` still belong to `material`: the same
/// name (a row count alone proves nothing, since two materials can share a rank).
pub(super) fn rows_belong_to(owner: Option<&str>, material: &MaterialSelection) -> bool {
    owner == material.name.as_deref()
}

/// What the "open" callback needs: the design, the render context (custom materials, stone
/// width), the solvers and the shared states.
pub(super) struct LchOpenPorts {
    pub(super) state: Rc<RefCell<EditorState>>,
    pub(super) render_ctx: Arc<Mutex<RenderContext>>,
    pub(super) start: Rc<LchStart>,
    pub(super) start_axes: Rc<AxesStart>,
    pub(super) last: LastSolve,
    pub(super) size_of: Rc<SizeOf>,
    pub(super) axes: SharedAxes,
    pub(super) drafts: DraftSession,
    pub(super) opening: Question,
    pub(super) naming: Question,
    /// Which host shows the editor. No borrow is held while a model property is set.
    hosts: RefCell<Hosts<HeldEditor>>,
    /// The question of the match that runs, shared by both starters.
    matching: Question,
    /// The thread both starters hand their matches to.
    worker: Rc<LatestWorker<matching::Request>>,
}

impl LchOpenPorts {
    /// The host that shows the editor now.
    pub(super) fn shown_host(&self) -> Option<ColorEditorHost> {
        self.hosts.borrow().shown()
    }
}

/// What an interrupted editor held.
struct HeldEditor {
    axes: AxisState,
    target: i32,
    sliders: [f64; 3],
}

/// Opens the rows of the design target or the view-only color ([`has_axis_rows`]). Seeds one
/// `[L*, C*, h]` per direction of the host (`lch_color::seed_axis_lch`: the stored color, a
/// legacy color on every row, or the material's own tensor direction by direction), then shows
/// the rows and solves them. The design's host is the design's material. The view's host is the
/// material the Design picture shows with the view-only color it holds.
fn open_design_rows(ui: &MainWindow, ports: &LchOpenPorts, target: i32, size: StoneSize) {
    let model = ui.global::<BodyColorEditorModel>();
    // A ticket binds the rows to the stone they are opened for: the design's, or the previewed
    // one for the view-only color.
    let (material, host, ticket, view_ticket) = if target == TARGET_VIEW {
        (
            view_color_selection(&ports.render_ctx),
            view_host(&ports.render_ctx),
            None,
            ViewTicket::now(&RenderContext::lock(&ports.render_ctx)),
        )
    } else {
        ports.state.try_borrow().ok().map_or_else(
            || (MaterialSelection::none(), None, None, None),
            |st| {
                let ctx = RenderContext::lock(&ports.render_ctx);
                let host = host_material(&st.design, &ctx.custom_materials).map(Cow::into_owned);
                drop(ctx);
                let ticket = Some(ColorTicket::capture(&st, host.as_ref()));
                (st.design.material.clone(), host, ticket, None)
            },
        )
    };
    let (rank, host_known) = host
        .as_ref()
        .map_or((TensorRank::Isotropic, false), |host| {
            (host_rank(host), true)
        });
    let seeded: Vec<[f64; 3]> = host.as_ref().map_or_else(
        || {
            lch_color::lch_from_material(&material, size.width_mm)
                .into_iter()
                .collect()
        },
        |host| lch_color::seed_axis_lch(&material, host, size.width_mm),
    );
    // "Save as Variant..." needs the material the variant belongs to, and belongs to a design.
    model.set_can_save_variant(host_known && is_design_target(target));
    show_rows(
        ui,
        ports,
        RowsOpening {
            rank,
            host_known,
            size,
            seeded,
            material_name: material.name,
            ticket,
            view_ticket,
        },
    );
}

/// What a row editor opens on.
pub(super) struct RowsOpening {
    /// The rank whose rows are shown.
    pub(super) rank: TensorRank,
    /// The material the rows belong to is known (the design's; the dialog's is always known).
    pub(super) host_known: bool,
    /// The stone the rows are solved for.
    pub(super) size: StoneSize,
    /// The seed: one `[L*, C*, h]` per row, or any other length for "none" (every row then starts
    /// at the sliders' own value).
    pub(super) seeded: Vec<[f64; 3]>,
    /// The name of the material the rows belong to ([`AxisState::material_name`]).
    pub(super) material_name: Option<String>,
    /// The stone the rows are opened for ([`AxisState::ticket`]).
    pub(super) ticket: Option<ColorTicket>,
    /// The previewed stone of the view-only color's rows ([`AxisState::view_ticket`]).
    pub(super) view_ticket: Option<ViewTicket>,
}

/// The values of the three sliders.
pub(super) fn sliders(model: &BodyColorEditorModel<'_>) -> [f64; 3] {
    [
        f64::from(model.get_tone()),
        f64::from(model.get_chroma()),
        f64::from(model.get_hue()),
    ]
}

/// Shows the row list of `rank`, with no row color matched yet, for the typed rows `lch`.
fn label_rows(model: &BodyColorEditorModel<'_>, rank: TensorRank, lch: &[[f64; 3]]) {
    let rows = lch_color::axis_rows(rank);
    model.set_axis_labels(string_model(rows.iter().map(|row| row.label)));
    model.set_axis_hints(string_model(rows.iter().map(|row| row.hint)));
    model.set_axis_swatches(ModelRc::new(VecModel::from(vec![
        slint::Color::from_argb_u8(
            0, 0, 0, 0
        );
        rows.len()
    ])));
    push_families(model, lch);
}

/// Shows the single color editor on `lch` and solves it (the dialog's color of an isotropic
/// material).
pub(super) fn show_single(ui: &MainWindow, ports: &LchOpenPorts, lch: [f64; 3]) {
    let model = ui.global::<BodyColorEditorModel>();
    *lock_axes(&ports.axes) = AxisState::closed();
    clear_axis_rows(&model);
    push_sliders(&model, lch);
    (ports.start)(ui, lch);
}

/// Shows one color row per direction of `opening.rank`, seeded, and solves them.
pub(super) fn show_rows(ui: &MainWindow, ports: &LchOpenPorts, opening: RowsOpening) {
    let RowsOpening {
        rank,
        host_known,
        size,
        seeded,
        material_name,
        ticket,
        view_ticket,
    } = opening;
    let model = ui.global::<BodyColorEditorModel>();
    let row_count = lch_color::axis_rows(rank).len();
    // The seed this open starts at; a slider or the picker clears it. Without one (a design with
    // no color on a material that cannot be resolved) every row starts at the sliders' own value.
    let (opened, lch) = if seeded.len() == row_count {
        (Some(seeded.clone()), seeded)
    } else {
        (None, vec![sliders(&model); row_count])
    };
    *lock_axes(&ports.axes) = AxisState {
        host_known,
        rank,
        path_mm: size.path_mm,
        stone_width_mm: size.width_mm,
        material_name,
        ticket,
        view_ticket,
        lch: lch.clone(),
        solves: vec![None; row_count],
        active: 0,
        opened,
    };
    label_rows(&model, rank, &lch);
    model.set_axis_active(0);
    push_sliders(&model, lch[0]);
    (ports.start_axes)(ui);
}

/// Whether the sliders and the picker edit one row per direction now: always for the design's
/// color and the view-only color ([`has_axis_rows`]), and for the material editor dialog while its
/// rows are open (a uniaxial or biaxial material).
fn rows_active(target: i32, axes: &SharedAxes) -> bool {
    has_axis_rows(target) || (target == TARGET_DIALOG && !lock_axes(axes).lch.is_empty())
}

/// Registers the callbacks of the hosts: an editor opens, closes, and follows the dialog's
/// optical character.
fn register_lch_open(ui: &MainWindow, ports: &Rc<LchOpenPorts>) {
    let model = ui.global::<BodyColorEditorModel>();
    let (open, ui_weak) = (Rc::clone(ports), ui.as_weak());
    model.on_open_requested(move |host| {
        if let Some(ui) = ui_weak.upgrade() {
            open_editor(&ui, &open, host);
        }
    });
    let (close, ui_weak) = (Rc::clone(ports), ui.as_weak());
    model.on_close_requested(move |host| {
        if let Some(ui) = ui_weak.upgrade() {
            close_editor(&ui, &close, host);
        }
    });
    let (follow, ui_weak) = (Rc::clone(ports), ui.as_weak());
    model.on_dialog_character_changed(move |character_idx| {
        if let Some(ui) = ui_weak.upgrade() {
            follow_character(&ui, &follow, character_idx);
        }
    });
}

#[cfg(test)]
mod tests;
