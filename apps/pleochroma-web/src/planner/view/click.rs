//! Clicks on the 3D view picture: selecting a cut face, adding the cut a pick asked for after
//! the double-click interval (or at once on a double-click), the double-click reset, and the
//! selection of results and their design groups.

use super::{
    super::{rough, settle::settle_or_say, with_state},
    CLICK_DELAY, axis_gizmo,
    hover::pick_at,
    now_ms,
    pointer::reset_view,
    redraw, revision, with_view,
};
use crate::{RoughPlanModel, app::Ctx};
use pleochroma_cut_core::rough_plan::RoughCut;
use pleochroma_editor::{
    guide::viewing_events::{ROUGH_CUT_FROM_VIEW, ROUGH_DESIGN_SELECTED},
    rough_planner::{
        cut_faces::{canonical_normal, default_face},
        results::{design_click, legend_group, newly_selected_result},
        view::{
            camera::{
                ClickAction, ClickContext, Picked, ViewMode, click_action, double_click_resets,
            },
            renderer::Hover,
            scene::SceneKind,
        },
    },
};
use pleochroma_web_core::planner_place::ListPlace;
use slint::{ComponentHandle, TimerMode};

/// A click on the image: in the model view it adds the cut under the pointer after the
/// double-click interval, or selects the cut face it landed on. A click a tool used, and the
/// second click of its gesture, do neither.
pub(super) fn click_at(ctx: &Ctx, x: f32, y: f32) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let now = now_ms();
    // The axis pick is asked first; only a click it leaves can be the second of its gesture.
    let used = axis_gizmo::click(ctx, &ui, x, y)
        || with_view(|page| page.tool_click.is_continued_by((x, y), now));
    if used {
        with_view(|page| {
            page.tool_click.note((x, y), now);
            page.rehover = true;
        });
        return;
    }
    let model = ui.global::<RoughPlanModel>();
    let armed = model.get_face_from_view_armed();
    let (picked, model_shown, building) = with_view(|page| {
        (
            pick_at(page, (x, y), armed),
            page.model_shown(),
            page.pending_result.is_some(),
        )
    });
    let context = ClickContext {
        picked,
        editable: !model.get_running(),
        building,
        mode: if model.get_view_mode() == 1 {
            ViewMode::Result
        } else {
            ViewMode::Model
        },
        group_selected: model.get_selected_group() >= 0,
    };
    match click_action(&context) {
        ClickAction::AddBoxCut(_) | ClickAction::AddFaceCut(_) if model_shown => {
            queue_add(ctx, picked, (x, y));
        }
        ClickAction::SelectCut(cut) => {
            model.set_selected_cut(i32::try_from(cut).unwrap_or(i32::MAX));
            rough::cut_selected(ctx);
        }
        // A stone is picked in a result scene: the design row of its design group is picked.
        // What is typed into the rule of the design that is left is applied first.
        ClickAction::SelectStone(stone) => {
            if settle_or_say(ctx) {
                select_stone(ctx, stone);
            }
        }
        ClickAction::ClearGroup => {
            if settle_or_say(ctx) {
                model.set_selected_group(-1);
                redraw(&ui);
            }
        }
        ClickAction::Nothing | ClickAction::AddBoxCut(_) | ClickAction::AddFaceCut(_) => {}
    }
    with_view(|page| {
        page.rehover = true;
    });
}

/// A click that asks for a cut waits for the double-click interval: an earlier click that this
/// one does not continue is added now, and this one waits out the interval.
fn queue_add(ctx: &Ctx, picked: Picked, at: (f32, f32)) {
    let now = now_ms();
    let earlier = with_view(|page| page.adds.settle(at, now, revision()));
    if let Some(earlier) = earlier {
        perform_add(ctx, earlier);
    }
    // The earlier cut may have moved the revision on; this click saw the model as it is now.
    let now = now_ms();
    let revision = revision();
    let c = ctx.clone();
    with_view(|page| {
        page.adds.click(picked, at, now, revision);
        page.add_timer
            .start(TimerMode::SingleShot, CLICK_DELAY, move || add_due(&c));
    });
}

/// The double-click interval after a click ran out: the click is added if nothing replaced or
/// cancelled it, the model is the one it saw, and the rough is still shown and editable.
fn add_due(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let running = ui.global::<RoughPlanModel>().get_running();
    let may_edit =
        !running && with_view(|page| page.model_shown() && page.pending_result.is_none());
    let due = with_view(|page| page.adds.due(revision(), may_edit));
    if let Some(picked) = due {
        perform_add(ctx, picked);
    }
}

/// Adds the cut a click on `picked` asked for to the model as one committed edit and raises
/// [`ROUGH_CUT_FROM_VIEW`].
fn perform_add(ctx: &Ctx, picked: Picked) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<RoughPlanModel>();
    if model.get_running() {
        return;
    }
    // A text typed but not committed yet is part of the rough being cut.
    if !settle_or_say(ctx) {
        return;
    }
    let cut = match picked {
        Picked::Box(target) => {
            let extents = with_state(|state| state.history.model.base.bounding_box_extents());
            Some(target.default_cut(extents))
        }
        Picked::Facet(facet) => cut_from_facet(facet),
        _ => None,
    };
    let Some(cut) = cut else {
        return;
    };
    if matches!(picked, Picked::Facet(_)) {
        model.set_face_from_view_armed(false);
    }
    with_view(|page| {
        page.hover = Hover::None;
        page.shown_tip = None;
    });
    model.set_view_hint("".into());
    model.set_hover_tip_visible(false);
    rough::add_committed_cut(ctx, cut);
    with_view(|page| page.rehover = true);
    // A tutorial step may wait for a cut made by clicking the picture.
    crate::editor::guide::raise(ctx, ROUGH_CUT_FROM_VIEW);
}

/// The Face cut of model facet `facet`: the facet's plane pushed in by the default depth.
fn cut_from_facet(facet: usize) -> Option<RoughCut> {
    let normal = with_view(|page| page.model()?.facet_normal(facet))?;
    let base = with_state(|state| state.history.model.base);
    Some(default_face(
        &base,
        canonical_normal([normal.x, normal.y, normal.z]),
    ))
}

/// A double-click on the image at `(x, y)`.
///
/// A click waiting to add a cut is added now rather than after the interval, and the camera
/// stays where it is. Without a waiting click, a double-click on empty space resets the view.
/// The double-click of a gesture a tool used does nothing.
pub(super) fn double_click(ctx: &Ctx, x: f32, y: f32) {
    if with_view(|page| page.tool_click.is_continued_by((x, y), now_ms())) {
        return;
    }
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<RoughPlanModel>();
    let running = model.get_running();
    let armed = model.get_face_from_view_armed();
    let may_edit =
        !running && with_view(|page| page.model_shown() && page.pending_result.is_none());
    let pending = with_view(|page| {
        page.add_timer.stop();
        page.adds.due(revision(), may_edit)
    });
    if let Some(picked) = pending {
        perform_add(ctx, picked);
        return;
    }
    let picked = with_view(|page| pick_at(page, (x, y), armed));
    if double_click_resets(picked) {
        reset_view(ctx);
    }
}

/// A result is selected in the window: its scene is shown, or the model for `-1`.
///
/// The fit scene of a result is built by the results view; `show_result` is its hook and keeps
/// the model on screen meanwhile, as the planner window does while a scene is being built.
/// Returns whether a result was newly selected: an index the shown results do not have
/// changes nothing.
pub(super) fn select_result(ctx: &Ctx, index: i32) -> bool {
    if index < 0 {
        deselect_result(ctx);
        super::super::axis::selection_changed(ctx);
        return false;
    }
    let count = with_state(|state| state.shown.as_ref().map_or(0, |plan| plan.layouts.len()));
    let Ok(result) = usize::try_from(index) else {
        return false;
    };
    if result >= count {
        return false;
    }
    let Some(ui) = ctx.ui.upgrade() else {
        return false;
    };
    let model = ui.global::<RoughPlanModel>();
    let newly = newly_selected_result(count, model.get_selected_result(), index);
    if model.get_selected_result() != index {
        model.set_selected_group(-1);
    }
    model.set_selected_result(index);
    show_result(ctx, result);
    super::super::axis::selection_changed(ctx);
    newly
}

/// Selects the layout and design row of `place` in a list that came back; the rough stays for
/// a place without a layout.
pub(in crate::planner) fn show_place(ctx: &Ctx, place: ListPlace) {
    select_result(ctx, place.result);
    if place.group < 0 {
        return;
    }
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    ui.global::<RoughPlanModel>()
        .set_selected_group(place.group);
    redraw(&ui);
    super::super::axis::selection_changed(ctx);
}

/// Shows the rough model again, leaving the shown result.
pub(super) fn deselect(ctx: &Ctx) {
    deselect_result(ctx);
    super::super::axis::selection_changed(ctx);
}

/// No result is selected any more: the rough model is shown.
fn deselect_result(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<RoughPlanModel>();
    model.set_selected_result(-1);
    model.set_selected_group(-1);
    model.set_view_mode(0);
    with_view(|page| {
        page.pending_result = None;
        page.fit_result = None;
        page.scene = page.model_scene.clone();
        page.shown = None;
        page.hover = Hover::None;
        page.rehover = true;
    });
    redraw(&ui);
}

/// Shows the fit scene of result `index`: the layout's stones, the rough outline and the saw
/// pieces, built from the result meshes. While the meshes are not there yet the rough stays on
/// screen and the result waits (`pending_result`), so the scene is built once they arrive.
pub(super) fn show_result(ctx: &Ctx, index: usize) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let shown_fit = with_view(|page| {
        if page.fit_result == Some(index) && page.pending_result.is_none() {
            // The scene on screen is already this result's: only draw it again.
            return true;
        }
        if !page.meshes_ready {
            page.pending_result = Some(index);
            return false;
        }
        let built = with_state(|state| {
            let plan = state.shown.as_ref()?;
            let layout = super::super::axis::effective_layout_at(state, index)?;
            let (titles, statuses) = (plan.titles.clone(), plan.statuses.clone());
            page.build_fit(&layout, &titles, &statuses)
        });
        if let Some(scene) = built {
            page.scene = Some(scene);
            page.fit_result = Some(index);
            page.pending_result = None;
            page.shown = None;
            page.hover = Hover::None;
            true
        } else {
            page.pending_result = None;
            false
        }
    });
    if shown_fit {
        ui.global::<RoughPlanModel>().set_view_mode(1);
        redraw(&ui);
    }
}

/// A stone of the shown result was clicked in the view: the design row of its design group is
/// picked, and the design event is raised as a click on a design row does.
fn select_stone(ctx: &Ctx, stone: usize) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let group = with_view(|page| {
        if page.pending_result.is_some() {
            return None;
        }
        let scene = page.scene.as_deref()?;
        let SceneKind::Fit(fit) = &scene.kind else {
            return None;
        };
        fit.stone_group
            .get(stone)
            .copied()
            .and_then(|group| i32::try_from(group).ok())
    });
    let Some(group) = group else {
        return;
    };
    let model = ui.global::<RoughPlanModel>();
    let newly = model.get_selected_group() != group;
    model.set_selected_group(group);
    redraw(&ui);
    super::super::axis::selection_changed(ctx);
    if newly {
        crate::editor::guide::raise(ctx, ROUGH_DESIGN_SELECTED);
    }
}

/// A design row of a result is clicked: its stones are outlined, and a second click on the same
/// row clears the outline. A row the shown results do not have changes nothing. Returns
/// whether a design row was newly selected.
pub(super) fn select_group(ctx: &Ctx, result: i32, group: i32) -> bool {
    let Some(ui) = ctx.ui.upgrade() else {
        return false;
    };
    let model = ui.global::<RoughPlanModel>();
    let selected = (model.get_selected_result(), model.get_selected_group());
    let next = with_state(|state| {
        let plan = state.shown.as_ref()?;
        design_click(&plan.layouts, selected, result, group)
    });
    let Some(next) = next else {
        return false;
    };
    select_result(ctx, result);
    let model = ui.global::<RoughPlanModel>();
    model.set_selected_group(next);
    redraw(&ui);
    super::super::axis::selection_changed(ctx);
    next >= 0
}

/// A click on design `group` in the view's legend: the design row of the selected result is
/// picked (a second click clears it), and the legend follows.
pub(super) fn legend_picked(ctx: &Ctx, group: i32) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<RoughPlanModel>();
    let result = model.get_selected_result();
    if result < 0 || group < 0 {
        return;
    }
    if select_group(ctx, result, group) {
        crate::editor::guide::raise(ctx, ROUGH_DESIGN_SELECTED);
    }
    let model = ui.global::<RoughPlanModel>();
    let wanted = legend_group(model.get_selected_result(), model.get_selected_group());
    if model.get_legend_selected() != wanted {
        model.set_legend_selected(wanted);
    }
}
