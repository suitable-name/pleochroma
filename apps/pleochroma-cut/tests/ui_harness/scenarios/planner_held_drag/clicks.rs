//! Pointer selection and clearing in a live layout of the Rough Planner.

use super::{PLAN_WAIT, click, fit_image};
use crate::support::{Ctx, app::wait_until};
use pleochroma_cut::{RoughPlanModel, RoughPlannerWindow, harness_support};
use pleochroma_editor::guide::viewing_events::ROUGH_DESIGN_SELECTED;
use slint::{ComponentHandle, LogicalPosition, platform::WindowEvent};

fn selections_reported() -> usize {
    harness_support::tutorial_events()
        .iter()
        .filter(|name| *name == ROUGH_DESIGN_SELECTED)
        .count()
}

fn names_stone(window: &RoughPlannerWindow, at: LogicalPosition) -> bool {
    let model = window.global::<RoughPlanModel>();
    window.window().dispatch_event(WindowEvent::PointerMoved { position: at });
    model.get_hover_tip_visible() && !model.get_view_hint().is_empty()
}

/// Uses the live hit buffer to look for background inside the image. Stay in the middle rows
/// of the image, away from the controls along the top and bottom.
fn background(ctx: &mut Ctx<'_>, window: &RoughPlannerWindow, stone: LogicalPosition) -> Option<LogicalPosition> {
    let model = window.global::<RoughPlanModel>();
    if !ctx.wait_for("the selected layout redraws", PLAN_WAIT, || {
        model.get_view_mode() == 1
            && model.get_selected_group() == 0
            && harness_support::rough_planner_view_unsettled().is_none()
    }) {
        return None;
    }
    let image = fit_image(ctx)?;
    let (origin, size) = (image.absolute_position(), image.size());
    for across in [0.07_f32, 0.93, 0.15, 0.85] {
        for down in [0.5_f32, 0.28, 0.72] {
            let at = LogicalPosition::new(
                size.width.mul_add(across, origin.x),
                size.height.mul_add(down, origin.y),
            );
            if names_stone(window, stone)
                && !names_stone(window, at)
                && model.get_view_hint().is_empty()
                && harness_support::rough_planner_view_unsettled().is_none()
            {
                return Some(at);
            }
        }
    }
    ctx.expect(false, "layout-background", "no point inside the settled layout missed the stone");
    None
}

pub(super) fn stone_clicks(ctx: &mut Ctx<'_>, window: &RoughPlannerWindow) {
    let Some(image) = fit_image(ctx) else {
        return;
    };
    let (origin, size) = (image.absolute_position(), image.size());
    let stone = LogicalPosition::new(origin.x + size.width / 2.0, origin.y + size.height / 2.0);
    let model = window.global::<RoughPlanModel>();
    let mut visit = 0.0;
    let named = wait_until(PLAN_WAIT, || {
        visit = 1.0 - visit;
        names_stone(window, LogicalPosition::new(stone.x + visit, stone.y))
    });
    if !ctx.expect(named, "stone-under-pointer", "the view names no stone under its middle") {
        return;
    }
    let before = selections_reported();
    click(window, stone);
    ctx.expect(
        model.get_selected_group() == 0 && selections_reported() == before + 1,
        "stone-click-reports-the-design",
        format!("row {}, {} report(s)", model.get_selected_group(), selections_reported() - before),
    );
    click(window, stone);
    ctx.expect(
        model.get_selected_group() == 0 && selections_reported() == before + 1,
        "a-selected-design-is-not-reported-again",
        "a second click cleared or reported the design",
    );
    let Some(beside) = background(ctx, window, stone) else {
        return;
    };
    click(window, beside);
    ctx.expect(
        model.get_selected_result() == 0
            && model.get_selected_group() == -1
            && selections_reported() == before + 1,
        "clearing-is-not-reported",
        format!("row {}, {} report(s)", model.get_selected_group(), selections_reported() - before),
    );
}
