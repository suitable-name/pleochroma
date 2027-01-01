//! The Angle Sweep dialog's Two Tiers mode: the browser's answers to its callbacks.
//!
//! The mode pills, the across and down tier forms, Run and Cancel, the tilt question, the heat
//! map with its figure choice and outline, the readout, Use These Angles, Refine Around This
//! and the two CSV buttons. The rules, the views and the sentences come from
//! `pleochroma_editor::sweep::dialog2d`; this file keeps the dialog's state beside the One
//! Tier dialog's (`super::RUNTIME`) and runs `SolveRequest::TwoTierSweep` on the analysis
//! Worker.

mod results;

use super::{RUNTIME, SWEEP_WORKERS, push2d};
use crate::{
    AppWindow, SweepModel,
    app::{
        Ctx,
        push::{MessageKind, show_message},
    },
    workers,
};
use pleochroma_editor::{
    ResultBasis,
    guide::solving_events as events,
    solve_policy::SolveCostEstimate,
    sweep::{
        Checked2d, Fields, SavedForm, Sweep2dPlan, check_2d, default_b_choice, default_fields_2d,
        dialog2d::{finished_status, running_status},
        estimate_seconds_2d, needs_tilt_confirm, tilt_question,
    },
};
use pleochroma_web_core::{
    host::Job,
    jobs::{JobKey, refusal},
    solve::{SolveRequest, SolveResponse, Sweep2dParams, design_to_toml},
    solve_error::SolveError,
};
pub(super) use results::{
    contour_changed, copy_csv_2d, heat_figure_changed, heat_key, heat_pointer, refine, save_csv_2d,
    use_cells,
};
use slint::ComponentHandle;

/// Starts a new dialog session or ends one: Two Tiers starts from scratch and One Tier is
/// shown again.
pub(super) fn reset(ui: &AppWindow) {
    RUNTIME.with(|cell| cell.borrow_mut().two.reset());
    let model = ui.global::<SweepModel>();
    model.set_mode(0);
    model.set_confirm_tilt_text("".into());
    model.set_cells_summary("".into());
    model.set_form_ok_2d(false);
    RUNTIME.with(|cell| {
        let rt = cell.borrow();
        push2d::push_results(ui, &rt.two, false);
        super::push::push_status(ui, &rt.dialog, &rt.two);
    });
}

/// Pair With (the Tune view): opens the dialog in Two Tiers mode with `tier_a` across and
/// `tier_b` down, each over its own default range (two degrees either side of its angle).
///
/// Does nothing when a sweep is running, or when either tier is not one a sweep can take.
pub fn open_two_tier_prefilled(ctx: &Ctx, tier_a: usize, tier_b: usize) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<SweepModel>();
    if model.get_running() {
        return;
    }
    if !model.get_dialog_open() {
        super::open(ctx);
    }
    if !model.get_dialog_open() {
        return;
    }
    let (across, down) = RUNTIME.with(|cell| {
        let rt = cell.borrow();
        (rt.dialog.entry_of(tier_a), rt.dialog.entry_of(tier_b))
    });
    let (Some(across), Some(down)) = (across, down) else {
        return;
    };
    if model.get_mode() != 1 {
        model.set_mode(1);
        mode_changed(ctx, 1);
    }
    model.set_tier_index(across);
    model.set_tier_b_index(down);
    tier_a_changed(ctx, across);
    tier_b_changed(ctx, down);
}

// The Tune view's Pair With calls the entry point above with this signature.
const _: fn(&Ctx, usize, usize) = open_two_tier_prefilled;

/// A mode pill was clicked (`mode` is the new mode, 0 One Tier or 1 Two Tiers).
pub(super) fn mode_changed(ctx: &Ctx, mode: i32) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let mode = i32::from(mode == 1);
    let model = ui.global::<SweepModel>();
    if model.get_mode() != mode {
        model.set_mode(mode);
    }
    if mode == 1 {
        enter_two_tier(ctx, &ui);
    } else {
        leave_two_tier(ctx, &ui);
    }
    RUNTIME.with(|cell| {
        let rt = cell.borrow();
        super::push::push_status(&ui, &rt.dialog, &rt.two);
    });
}

/// Going to Two Tiers: the form as it was left, else the starting form.
fn enter_two_tier(ctx: &Ctx, ui: &AppWindow) {
    let model = ui.global::<SweepModel>();
    let saved = RUNTIME.with(|cell| cell.borrow().two.saved.clone());
    if let Some(saved) = saved {
        model.set_tier_index(saved.a_index);
        model.set_tier_b_index(saved.b_index);
        push2d::push_fields_2d(ui, &saved.a, &saved.b);
    } else {
        let (tiers, a_choice) = RUNTIME.with(|cell| {
            (
                cell.borrow().dialog.tiers(),
                usize::try_from(model.get_tier_index()).unwrap_or(0),
            )
        });
        let Some(&a_tier) = tiers.get(a_choice) else {
            return;
        };
        let (across, b_choice, down) = {
            let app = ctx.state.borrow();
            let Some(state) = app.design.as_ref() else {
                return;
            };
            let design = &state.session.design;
            let b_choice = default_b_choice(design, &tiers, a_choice);
            let angle = |tier: usize| design.tiers.get(tier).map_or(0.0, |found| found.angle_deg);
            let b_tier = tiers.get(b_choice).copied().unwrap_or(a_tier);
            (
                default_fields_2d(angle(a_tier)),
                b_choice,
                default_fields_2d(angle(b_tier)),
            )
        };
        model.set_tier_b_index(i32::try_from(b_choice).unwrap_or(0));
        push2d::push_fields_2d(ui, &across, &down);
    }
    check_two_tier(ctx, ui);
}

/// Going back to One Tier: the Two Tiers form is kept, and One Tier starts again from its
/// tier's own range.
fn leave_two_tier(ctx: &Ctx, ui: &AppWindow) {
    let model = ui.global::<SweepModel>();
    let saved = SavedForm {
        a_index: model.get_tier_index(),
        b_index: model.get_tier_b_index(),
        a: Fields {
            from: model.get_from_text().to_string(),
            to: model.get_to_text().to_string(),
            step: model.get_step_text().to_string(),
        },
        b: Fields {
            from: model.get_from_b_text().to_string(),
            to: model.get_to_b_text().to_string(),
            step: model.get_step_b_text().to_string(),
        },
    };
    RUNTIME.with(|cell| cell.borrow_mut().two.saved = Some(saved));
    let index = model.get_tier_index();
    super::tier_changed(ctx, index);
}

/// What the two-tier form reads: the across tier and its fields, the down tier and its
/// fields, and the tilt choice.
type FormRead = (usize, Fields, usize, Fields, bool);

/// The two-tier form as the model holds it now; `None` when a combo names no tier.
fn read_form_2d(ui: &AppWindow) -> Option<FormRead> {
    let model = ui.global::<SweepModel>();
    let (across_entry, down_entry) = (model.get_tier_index(), model.get_tier_b_index());
    let (across, down) = RUNTIME.with(|cell| {
        let rt = cell.borrow();
        (
            rt.dialog.tier_at(across_entry),
            rt.dialog.tier_at(down_entry),
        )
    });
    let (across, down) = (across?, down?);
    let fields_a = Fields {
        from: model.get_from_text().to_string(),
        to: model.get_to_text().to_string(),
        step: model.get_step_text().to_string(),
    };
    let fields_b = Fields {
        from: model.get_from_b_text().to_string(),
        to: model.get_to_b_text().to_string(),
        step: model.get_step_b_text().to_string(),
    };
    Some((across, fields_a, down, fields_b, model.get_tilt_average()))
}

/// Says what the form comes to, and drops a question the form no longer matches.
pub(super) fn check_two_tier(ctx: &Ctx, ui: &AppWindow) {
    let model = ui.global::<SweepModel>();
    model.set_confirm_tilt_text("".into());
    RUNTIME.with(|cell| cell.borrow_mut().two.pending = None);
    let Some((across, fields_a, down, fields_b, tilt_average)) = read_form_2d(ui) else {
        return;
    };
    let checked = {
        let app = ctx.state.borrow();
        let Some(state) = app.design.as_ref() else {
            return;
        };
        check_2d(
            &state.session.design,
            (across, &fields_a),
            (down, &fields_b),
            tilt_average,
            SWEEP_WORKERS,
        )
    };
    push2d::push_check_2d(ui, &checked);
}

/// A number field or the tilt option changed: say what the form comes to.
pub(super) fn form_changed_2d(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    check_two_tier(ctx, &ui);
}

/// The across tier was chosen: its own range goes into its fields.
pub(super) fn tier_a_changed(ctx: &Ctx, index: i32) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<SweepModel>();
    if model.get_tier_index() != index {
        model.set_tier_index(index);
    }
    let Some((across, _, _, fields_b, _)) = read_form_2d(&ui) else {
        return;
    };
    let fields_a = starting_fields(ctx, across);
    push2d::push_fields_2d(&ui, &fields_a, &fields_b);
    check_two_tier(ctx, &ui);
}

/// The down tier was chosen: its own range goes into its fields.
pub(super) fn tier_b_changed(ctx: &Ctx, index: i32) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<SweepModel>();
    if model.get_tier_b_index() != index {
        model.set_tier_b_index(index);
    }
    let Some((_, fields_a, down, _, _)) = read_form_2d(&ui) else {
        return;
    };
    let fields_b = starting_fields(ctx, down);
    push2d::push_fields_2d(&ui, &fields_a, &fields_b);
    check_two_tier(ctx, &ui);
}

/// The range `tier` starts with in Two Tiers.
fn starting_fields(ctx: &Ctx, tier: usize) -> Fields {
    let angle = ctx.state.borrow().design.as_ref().map_or(0.0, |state| {
        state
            .session
            .design
            .tiers
            .get(tier)
            .map_or(0.0, |found| found.angle_deg)
    });
    default_fields_2d(angle)
}

/// Run: reads the form and starts the sweep, after the one question a long tilt sweep asks.
pub(super) fn run_2d(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    if RUNTIME.with(|cell| cell.borrow().running) {
        return;
    }
    let Some((across, fields_a, down, fields_b, tilt_average)) = read_form_2d(&ui) else {
        return;
    };
    let checked = {
        let app = ctx.state.borrow();
        let Some(state) = app.design.as_ref() else {
            return;
        };
        check_2d(
            &state.session.design,
            (across, &fields_a),
            (down, &fields_b),
            tilt_average,
            SWEEP_WORKERS,
        )
    };
    match checked {
        Checked2d::Ready { plan, .. } => request_run(ctx, &ui, plan, tilt_average),
        Checked2d::Refused(message) => show_message(ctx, MessageKind::Error, &message),
    }
}

/// Starts the sweep of `plan`, or, for a long one with tilt averages that has not been
/// confirmed in this dialog session, shows the question and waits for the answer.
fn request_run(ctx: &Ctx, ui: &AppWindow, plan: Sweep2dPlan, tilt_average: bool) {
    let confirmed = RUNTIME.with(|cell| cell.borrow().two.tilt_confirmed);
    if needs_tilt_confirm(plan.len(), tilt_average) && !confirmed {
        let (seconds, asked_on) = {
            let app = ctx.state.borrow();
            let Some(state) = app.design.as_ref() else {
                return;
            };
            let seconds = estimate_seconds_2d(
                plan.len(),
                tilt_average,
                SWEEP_WORKERS,
                SolveCostEstimate::of(&state.session.design),
            );
            (seconds, state.session.current_design_id())
        };
        RUNTIME.with(|cell| cell.borrow_mut().two.pending = Some((plan, asked_on)));
        ui.global::<SweepModel>()
            .set_confirm_tilt_text(tilt_question(seconds).into());
        return;
    }
    begin_2d(ctx, ui, &plan, tilt_average);
}

/// The answer to the tilt question: "Run Anyway" runs the waiting sweep (and the question
/// is not asked again in this dialog session); "Cancel" drops it.
pub(super) fn confirm_tilt(ctx: &Ctx, yes: bool) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<SweepModel>();
    model.set_confirm_tilt_text("".into());
    let pending = RUNTIME.with(|cell| cell.borrow_mut().two.pending.take());
    if !yes {
        return;
    }
    RUNTIME.with(|cell| cell.borrow_mut().two.tilt_confirmed = true);
    let Some((plan, asked_on)) = pending else {
        return;
    };
    if super::current_design(ctx) == Some(asked_on) {
        begin_2d(ctx, &ui, &plan, model.get_tilt_average());
    } else {
        // The design moved on: plan from the form as it is now.
        run_2d(ctx);
    }
}

/// Starts the sweep of `plan` on the analysis Worker and shows the dialog as running.
fn begin_2d(ctx: &Ctx, ui: &AppWindow, plan: &Sweep2dPlan, tilt_average: bool) {
    let (design, basis, custom_materials) = {
        let app = ctx.state.borrow();
        let Some(state) = app.design.as_ref() else {
            return;
        };
        (
            state.session.design.clone(),
            ResultBasis::of(&state.session),
            app.custom_materials.clone(),
        )
    };
    let design_toml = match design_to_toml(&design) {
        Ok(toml) => toml,
        Err(message) => {
            show_message(ctx, MessageKind::Error, &message);
            return;
        }
    };
    let pool = match workers::pool() {
        Ok(pool) => pool,
        Err(message) => {
            show_message(ctx, MessageKind::Error, &message);
            return;
        }
    };
    let total = plan.len();
    let epoch = RUNTIME.with(|cell| {
        let mut rt = cell.borrow_mut();
        rt.epoch = rt.epoch.wrapping_add(1);
        rt.epoch
    });
    let on_progress = super::run::progress_hook(ctx, epoch);
    let future = match pool.submit_job(Job {
        key: JobKey::AngleSweep,
        design_toml,
        request: SolveRequest::TwoTierSweep {
            params: Sweep2dParams {
                plan: plan.into(),
                tilt_average,
            },
            custom_materials,
        },
        progress: Some(on_progress),
    }) {
        Ok(future) => future,
        Err(holder) => {
            show_message(ctx, MessageKind::Error, &refusal(holder));
            return;
        }
    };
    begin(ui, basis, total);
    crate::editor::paths::holder_changed(ctx);
    let ctx = ctx.clone();
    crate::platform::spawn_local(async move {
        let result = future.await;
        finish(&ctx, epoch, result);
    });
}

/// Shows the dialog as running: clears the old map, records the design the sweep started on
/// (`basis`), and resets the progress bar and the status line.
fn begin(ui: &AppWindow, basis: ResultBasis, total: usize) {
    RUNTIME.with(|cell| {
        let mut rt = cell.borrow_mut();
        rt.two.clear_results();
        rt.two.basis = Some(basis);
        rt.running = true;
        rt.cancelling = false;
        rt.two.pending = None;
    });
    let model = ui.global::<SweepModel>();
    model.set_confirm_tilt_text("".into());
    model.set_running(true);
    model.set_cancelling(false);
    model.set_progress(0.0);
    super::say(ui, true, running_status(0, total));
    RUNTIME.with(|cell| push2d::push_results(ui, &cell.borrow().two, false));
}

/// A sweep's answer arrived: shows its cells (finished or stopped) and the status line, or
/// says why the sweep could not run. An answer for an older epoch is ignored.
fn finish(ctx: &Ctx, epoch: u64, result: Result<SolveResponse, SolveError>) {
    if RUNTIME.with(|cell| cell.borrow().epoch) != epoch {
        return;
    }
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let (outcome, status, failure) = match result {
        Ok(SolveResponse::TwoTierSwept(data)) => {
            let outcome = data.to_editor();
            let status = finished_status(&outcome);
            (Some(outcome), status, None)
        }
        Ok(SolveResponse::Cancelled) | Err(SolveError::Cancelled) => {
            (None, "Stopped before any pair finished.".to_string(), None)
        }
        Ok(SolveResponse::AnalysisFailed { message, .. }) => {
            let status = format!("The sweep could not run: {message}");
            (None, status.clone(), Some(status))
        }
        Ok(_) => {
            let status = "The analysis worker answered a different request.".to_string();
            (None, status.clone(), Some(status))
        }
        Err(error) => {
            crate::app::diagnostics::console_warn(&format!("two-tier sweep failed: {error}"));
            let status = format!("The sweep failed: {error}");
            (None, status.clone(), Some(status))
        }
    };
    RUNTIME.with(|cell| {
        let mut rt = cell.borrow_mut();
        rt.running = false;
        rt.cancelling = false;
        rt.two.clear_results();
        // A sweep stopped before its first pair has nothing to show.
        rt.two.outcome = outcome.filter(|outcome| !outcome.cells.is_empty());
    });
    let model = ui.global::<SweepModel>();
    model.set_running(false);
    model.set_cancelling(false);
    model.set_progress(1.0);
    super::say(&ui, true, status);
    let old = super::cells_are_old(ctx);
    RUNTIME.with(|cell| push2d::push_results(&ui, &cell.borrow().two, old));
    if let Some(message) = failure {
        show_message(ctx, MessageKind::Error, &message);
    }
    let has_cells = RUNTIME.with(|cell| cell.borrow().two.outcome.is_some());
    // The Two Tiers lesson waits for a finished sweep of the design on screen.
    if has_cells && !old {
        crate::editor::guide::raise(ctx, events::TWO_TIER_SWEEP_RUN);
    }
}
