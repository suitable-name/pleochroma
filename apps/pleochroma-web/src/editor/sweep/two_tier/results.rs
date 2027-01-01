//! The answered map: the pointer, keys and figure over it, its cells, refine and CSV.

use super::{check_two_tier, request_run};
use crate::{
    SweepModel,
    app::{
        Ctx,
        push::{MessageKind, show_message},
    },
    editor::{
        edit::{Dirty, finish_edit, with_app},
        sweep::{RUNTIME, cells_are_old, current_design, push2d},
        trials::record_after_apply,
    },
};
use pleochroma_editor::{
    ResultBasis,
    guide::solving_events as events,
    retarget::plan::tier_display_name,
    sweep::{
        CSV_COPIED, DESIGN_MOVED_ON, NO_CHANGE, REFINE_TIMES_FINER, apply_sweep_angles,
        axis_fields, cell_at, csv_file_name_2d, pair_used_text, refine_around, refine_combos,
        refusal_text, sweep2d_csv,
    },
    trials::TrialOrigin,
};
use pleochroma_web_core::rows::with_followers;
use slint::ComponentHandle;
use std::collections::BTreeSet;

/// The pointer over the map (`kind` 0 a move, 1 a click, 2 it left) at `(x, y)`, each a
/// fraction of the image.
pub(in crate::editor::sweep) fn heat_pointer(ctx: &Ctx, x: f32, y: f32, kind: i32) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let changed = RUNTIME.with(|cell| {
        let mut rt = cell.borrow_mut();
        let cell_pos = rt
            .two
            .outcome
            .as_ref()
            .map(|outcome| (outcome.plan.columns(), outcome.plan.rows()))
            .filter(|_| kind != 2)
            .and_then(|(columns, rows)| cell_at(columns, rows, x, y));
        if kind == 1 {
            let selected = cell_pos.is_some_and(|(col, row)| rt.two.select(col, row));
            let hovered = rt.two.hover_at(cell_pos);
            selected || hovered
        } else {
            rt.two.hover_at(cell_pos)
        }
    });
    if changed {
        let old = cells_are_old(ctx);
        RUNTIME.with(|cell| push2d::push_marks(&ui, &cell.borrow().two, old));
    }
}

/// A key on the map: the arrows move the selection, Enter uses the pair.
pub(in crate::editor::sweep) fn heat_key(ctx: &Ctx, key: i32) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let (dcol, drow) = match key {
        0 => (-1, 0),
        1 => (1, 0),
        2 => (0, -1),
        3 => (0, 1),
        4 => {
            use_cells(ctx);
            return;
        }
        _ => return,
    };
    let moved = RUNTIME.with(|cell| cell.borrow_mut().two.step_selection(dcol, drow));
    if moved {
        let old = cells_are_old(ctx);
        RUNTIME.with(|cell| push2d::push_marks(&ui, &cell.borrow().two, old));
    }
}

/// The figure combo changed: the map is drawn again for that figure.
pub(in crate::editor::sweep) fn heat_figure_changed(ctx: &Ctx, index: i32) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let changed = usize::try_from(index)
        .is_ok_and(|index| RUNTIME.with(|cell| cell.borrow_mut().two.set_figure_index(index)));
    if changed {
        let old = cells_are_old(ctx);
        RUNTIME.with(|cell| push2d::push_results(&ui, &cell.borrow().two, old));
    }
}

/// The outline checkbox changed: the map is drawn again.
pub(in crate::editor::sweep) fn contour_changed(ctx: &Ctx, contour: bool) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    RUNTIME.with(|cell| cell.borrow_mut().two.contour = contour);
    let old = cells_are_old(ctx);
    RUNTIME.with(|cell| push2d::push_results(&ui, &cell.borrow().two, old));
}

/// Whether the shown cells describe the design now, so that the swept positions still hold the
/// swept tiers.
fn still_swept(ctx: &Ctx) -> bool {
    current_design(ctx)
        .is_some_and(|now| RUNTIME.with(|cell| !cell.borrow().two.is_old(&now)))
}

/// "Use These Angles": the selected pair becomes the two tiers' angles, as one undo step.
pub(in crate::editor::sweep) fn use_cells(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let (pick, running) = RUNTIME.with(|cell| {
        let rt = cell.borrow();
        (rt.two.pick(), rt.running)
    });
    if running {
        return;
    }
    let Some(pick) = pick else {
        return;
    };
    if !still_swept(ctx) {
        show_message(ctx, MessageKind::Error, DESIGN_MOVED_ON);
        return;
    }
    let (name_a, name_b) = {
        let app = ctx.state.borrow();
        let Some(state) = app.design.as_ref() else {
            show_message(ctx, MessageKind::Error, DESIGN_MOVED_ON);
            return;
        };
        (
            tier_display_name(&state.session.design, pick.tier_a),
            tier_display_name(&state.session.design, pick.tier_b),
        )
    };
    let applied = with_app(ctx, |app| {
        let state = app.design.as_mut()?;
        Some(apply_sweep_angles(
            &mut state.session,
            (pick.tier_a, pick.angle_a),
            (pick.tier_b, pick.angle_b),
        ))
    });
    match applied {
        None => show_message(ctx, MessageKind::Error, DESIGN_MOVED_ON),
        Some(Ok(Some(_))) => {
            let dirty = ctx.state.borrow().design.as_ref().map_or_else(
                || BTreeSet::from([pick.tier_a, pick.tier_b]),
                |state| with_followers(&state.session.design, [pick.tier_a, pick.tier_b]),
            );
            finish_edit(ctx, Dirty::Tiers(dirty));
            record_after_apply(ctx, TrialOrigin::TwoTierSweep);
            let after = ctx
                .state
                .borrow()
                .design
                .as_ref()
                .map(|state| ResultBasis::of(&state.session));
            if let Some(after) = after {
                RUNTIME.with(|cell| {
                    cell.borrow_mut()
                        .two
                        .mark_applied(pick.col, pick.row, after);
                });
            }
            RUNTIME.with(|cell| push2d::push_marks(&ui, &cell.borrow().two, false));
            ui.global::<SweepModel>().set_stale_text_2d("".into());
            show_message(
                ctx,
                MessageKind::Success,
                &pair_used_text(&name_a, pick.angle_a, &name_b, pick.angle_b),
            );
            crate::editor::guide::raise(ctx, events::TWO_TIER_APPLIED);
        }
        Some(Ok(None)) => show_message(ctx, MessageKind::Info, NO_CHANGE),
        Some(Err(error)) => show_message(ctx, MessageKind::Error, &error.to_string()),
    }
}

/// "Refine Around This": a finer grid around the selected pair, run at once. The form shows
/// the new ranges.
pub(in crate::editor::sweep) fn refine(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let (plan, cell) = RUNTIME.with(|cell| {
        let rt = cell.borrow();
        if rt.running {
            return (None, None);
        }
        let (Some(outcome), Some(selected)) = (&rt.two.outcome, rt.two.selected) else {
            return (None, None);
        };
        (Some(outcome.plan.clone()), Some(selected))
    });
    let (Some(plan), Some(cell)) = (plan, cell) else {
        return;
    };
    if !still_swept(ctx) {
        show_message(ctx, MessageKind::Error, DESIGN_MOVED_ON);
        return;
    }
    let tiers = RUNTIME.with(|cell| cell.borrow().dialog.tiers());
    let Some((across_choice, down_choice)) = refine_combos(&tiers, plan.tier_a, plan.tier_b) else {
        show_message(ctx, MessageKind::Error, DESIGN_MOVED_ON);
        return;
    };
    let model = ui.global::<SweepModel>();
    model.set_tier_index(across_choice);
    model.set_tier_b_index(down_choice);
    let refined = {
        let app = ctx.state.borrow();
        let Some(state) = app.design.as_ref() else {
            return;
        };
        refine_around(&plan, &state.session.design, cell, REFINE_TIMES_FINER)
    };
    let refined = match refined {
        Ok(refined) => refined,
        Err(error) => {
            show_message(ctx, MessageKind::Error, &refusal_text(&error));
            return;
        }
    };
    let across = axis_fields(&refined.angles_a, model.get_step_text().as_str());
    let down = axis_fields(&refined.angles_b, model.get_step_b_text().as_str());
    push2d::push_fields_2d(&ui, &across, &down);
    check_two_tier(ctx, &ui);
    request_run(ctx, &ui, refined, model.get_tilt_average());
}

/// The shown cells as CSV text; `None` before a sweep has answered.
fn csv_text_2d() -> Option<String> {
    RUNTIME.with(|cell| cell.borrow().two.outcome.as_ref().map(sweep2d_csv))
}

/// Copy CSV: the shown cells' CSV text goes to the page's clipboard.
pub(in crate::editor::sweep) fn copy_csv_2d(ctx: &Ctx) {
    let Some(csv) = csv_text_2d() else {
        return;
    };
    let ctx = ctx.clone();
    crate::io::clipboard::copy_text(&csv, move |result| match result {
        Ok(()) => show_message(&ctx, MessageKind::Success, CSV_COPIED),
        Err(message) => show_message(&ctx, MessageKind::Error, &message),
    });
}

/// Save CSV...: downloads the cells as a `.csv` file named after the design and the two tiers.
pub(in crate::editor::sweep) fn save_csv_2d(ctx: &Ctx) {
    let Some((csv, name_a, name_b)) = RUNTIME.with(|cell| {
        let rt = cell.borrow();
        let outcome = rt.two.outcome.as_ref()?;
        Some((
            sweep2d_csv(outcome),
            outcome.plan.tier_a_name.clone(),
            outcome.plan.tier_b_name.clone(),
        ))
    }) else {
        return;
    };
    let design_title = {
        let app = ctx.state.borrow();
        let Some(state) = app.design.as_ref() else {
            return;
        };
        state.save_asc_name()
    };
    let file_name = csv_file_name_2d(&design_title, &name_a, &name_b);
    match crate::platform::out::download(&file_name, "text/csv", csv.as_bytes()) {
        Ok(()) => show_message(
            ctx,
            MessageKind::Success,
            &format!("Downloaded {file_name}."),
        ),
        Err(message) => show_message(ctx, MessageKind::Error, &message),
    }
}
