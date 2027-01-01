//! The readout of the rough model: every model change sends `RoughJob::Readout` to the planner
//! lane of the Worker; the answer for the current model revision fills the model text, the
//! weight check, the Carat field, the cut rows' removed volumes and the live mesh (kept in
//! `ShapeState` for the 3D view).

use super::{
    super::{steps, with_state},
    carat, clear_input_error,
    cuts::set_row_notes,
    material_choice,
};
use crate::{
    AppWindow, RoughPlanModel,
    app::Ctx,
    planner::{mailbox, view},
};
use pleochroma_cut_core::rough_plan::{
    RoughBase,
    readout::{Readout, ReadoutRequest},
};
use pleochroma_editor::rough_planner::{
    base::{ImpossibleModel, is_blank},
    texts::{format_weight_check, model_text, removed_text, weight_check_lines},
};
use pleochroma_web_core::{
    solve::rough::{RoughAnswer, RoughJob},
    solve_error::SolveError,
};
use slint::{ComponentHandle, TimerMode};
use std::{collections::BTreeSet, time::Duration};

/// A pebble edit waits this long for a further edit before its readout is sent.
const PEBBLE_DEBOUNCE: Duration = Duration::from_millis(60);

/// Evaluates the model after a change: a blank model clears the figures; otherwise a request
/// different from the last one sent goes to the planner lane and bumps the model revision, so an
/// older answer is dropped.
pub(super) fn after_change(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    clear_input_error(&ui);
    let model = ui.global::<RoughPlanModel>();
    if with_state(|state| is_blank(&state.history.model)) {
        with_state(|state| {
            state.history.revision += 1;
            state.shape.readout = None;
            state.shape.last_request = None;
            state.shape.fit_pending = false;
            state.shape.pending_readout = None;
            state.shape.debounce.stop();
        });
        show_blank(&ui, &model);
        view::refresh(ctx);
        return;
    }
    let specific_gravity = material_choice(&model).map_or(0.0, |(_, gravity)| gravity);
    let weighed_text = model.get_weighed_ct().to_string();
    let selected_cut = usize::try_from(model.get_selected_cut()).ok();
    let prepared = with_state(|state| {
        let weighed_ct = carat::typed_carat_of(state.shown_carat.as_deref(), &weighed_text);
        let request = ReadoutRequest {
            model: state.history.model.clone(),
            specific_gravity,
            weighed_ct,
            selected_cut,
        };
        if state
            .shape
            .last_request
            .as_ref()
            .is_some_and(|last| last.same_inputs(&request))
        {
            return None;
        }
        state.shape.last_request = Some(request.clone());
        state.history.revision += 1;
        Some((request, state.history.revision))
    });
    let Some((request, revision)) = prepared else {
        return;
    };
    if matches!(request.model.base, RoughBase::Pebble { .. }) {
        let c = ctx.clone();
        with_state(|state| {
            state.shape.pending_readout = Some((request, revision));
            state
                .shape
                .debounce
                .start(TimerMode::SingleShot, PEBBLE_DEBOUNCE, move || {
                    let pending = with_state(|state| state.shape.pending_readout.take());
                    if let Some((request, revision)) = pending {
                        send(&c, request, revision);
                    }
                });
        });
    } else {
        with_state(|state| {
            state.shape.pending_readout = None;
            state.shape.debounce.stop();
        });
        send(ctx, request, revision);
    }
}

/// Sends a readout request; its answer is applied only while the model is still at `revision`.
fn send(ctx: &Ctx, request: ReadoutRequest, revision: u64) {
    mailbox::send(ctx, RoughJob::Readout(request), None, move |ctx, answer| {
        apply(ctx, revision, answer);
    });
}

/// Clears everything the readout fills, for a model that has no size yet.
fn show_blank(ui: &AppWindow, model: &RoughPlanModel<'_>) {
    model.set_model_text("".into());
    let shown = with_state(|state| state.shown_carat.clone());
    let typed = carat::typed_text(shown.as_deref(), model);
    let (text, level) = weight_check_lines(&typed, String::new(), 0);
    model.set_weight_check_text(text.into());
    model.set_weight_check_level(level);
    model.set_model_error("".into());
    let typing = typing_rows();
    set_row_notes(model, None, "", None, &typing);
    steps::push_steps(ui);
}

/// The rows whose fields hold text that is not a number yet.
fn typing_rows() -> BTreeSet<usize> {
    with_state(|state| state.shape.bad_fields.iter().map(|&(row, _)| row).collect())
}

/// The answer of a readout request: dropped when the model changed since; otherwise its figures
/// are applied.
fn apply(ctx: &Ctx, revision: u64, answer: Result<RoughAnswer, SolveError>) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    if with_state(|state| state.history.revision != revision) {
        return;
    }
    let model = ui.global::<RoughPlanModel>();
    match answer {
        Ok(RoughAnswer::Readout(Ok(readout))) => apply_ok(ctx, &ui, &model, revision, readout),
        Ok(RoughAnswer::Readout(Err(message))) => {
            // The model itself gives no solid: it is refused until it changes.
            with_state(|state| {
                let judged = state.history.model.clone();
                state.shape.impossible = Some(ImpossibleModel::new(judged, message.clone()));
            });
            apply_err(ctx, &ui, &model, &message);
        }
        Ok(_) => apply_err(
            ctx,
            &ui,
            &model,
            "The planner worker answered a different request.",
        ),
        Err(error) => apply_err(ctx, &ui, &model, &error.to_string()),
    }
}

/// Applies a finished evaluation of a valid model: the model text, the weight check, the Carat
/// field, the removed volume of the selected cut and a queued Fit to Weight.
fn apply_ok(
    ctx: &Ctx,
    ui: &AppWindow,
    model: &RoughPlanModel<'_>,
    revision: u64,
    readout: Readout,
) {
    let shown = with_state(|state| state.shown_carat.clone());
    let (material_name, specific_gravity) = material_choice(model).unwrap_or_default();
    let weighed_text = model.get_weighed_ct().to_string();
    let typed = carat::typed_text(shown.as_deref(), model);
    let weighed_ct = carat::typed_carat_of(shown.as_deref(), &weighed_text);
    let volume_mm3 = readout.measure.volume_mm3;
    let model_readout = model_text(&readout.measure, specific_gravity, &material_name);
    let (check_text, check_level) = format_weight_check(volume_mm3, specific_gravity, weighed_ct);
    let (check_text, check_level) = weight_check_lines(&typed, check_text, check_level);
    let removed = readout
        .removed_mm3
        .zip(readout.selected_cut)
        .map(|(mm3, row)| (row, removed_text(mm3, readout.specific_gravity)));
    with_state(|state| {
        state.shape.readout = Some((revision, readout));
        state.shape.impossible = None;
    });
    model.set_model_text(model_readout.into());
    model.set_weight_check_text(check_text.into());
    model.set_weight_check_level(check_level);
    model.set_model_error("".into());
    carat::show_field(model, volume_mm3, specific_gravity);
    let typing = typing_rows();
    set_row_notes(model, None, "", removed.as_ref(), &typing);
    steps::push_steps(ui);
    // A Fit to Weight that waited for this measurement runs against it now.
    let fit = with_state(|state| std::mem::take(&mut state.shape.fit_pending));
    if fit {
        carat::fit_to_weight(ctx);
    }
    // The 3D view draws the rough of this readout.
    view::refresh(ctx);
}

/// Applies a failed evaluation: no model text, the weight check of the typed carat, the error
/// line and no removed volume.
fn apply_err(ctx: &Ctx, ui: &AppWindow, model: &RoughPlanModel<'_>, message: &str) {
    with_state(|state| {
        state.shape.readout = None;
        state.shape.fit_pending = false;
    });
    model.set_model_text("".into());
    let shown = with_state(|state| state.shown_carat.clone());
    let typed = carat::typed_text(shown.as_deref(), model);
    let (text, level) = weight_check_lines(&typed, String::new(), 0);
    model.set_weight_check_text(text.into());
    model.set_weight_check_level(level);
    model.set_model_error(message.into());
    let typing = typing_rows();
    set_row_notes(model, None, "", None, &typing);
    steps::push_steps(ui);
    // There is no solid to draw: the view empties its picture.
    view::refresh(ctx);
}
