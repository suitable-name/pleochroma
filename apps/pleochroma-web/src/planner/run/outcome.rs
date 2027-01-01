//! A running plan's progress, cancel and result.

use super::{
    CANCELLED_NOTE, CANCELLING_STAGE, FinishInfo, LANE_SPAWN_MESSAGE, MAX_LIMIT_SECS,
    nothing_found_message, plan_with, stop_note,
};
use crate::{
    AppWindow, RoughPlanModel,
    app::Ctx,
    planner::{
        RunState,
        results::{self, ShownPlan},
        view, with_state,
    },
    storage::library as store,
};
use pleochroma_cut_core::rough_plan::{
    job::JobRun,
    measure::DesignMeasure,
    saved::{
        dto::DesignShape,
        format::{CarriedSections, design_shape},
    },
};
use pleochroma_editor::{
    guide::viewing_events::ROUGH_PLAN_FINISHED,
    rough_planner::{
        inputs::more_time,
        texts::{ScanNotes, SearchFacts, plan_note, search_summary},
    },
};
use pleochroma_vault::model::solid_extents::SOLID_EXTENTS_VERSION;
use pleochroma_web_core::{
    host::SolveProgress, jobs::JobKey, library_record::PlannerMeasureRecord,
    solve::rough::RoughAnswer, solve_error::SolveError,
};
use slint::ComponentHandle;
use std::collections::BTreeMap;

/// The progress sink of one run: writes the Worker's stage line and fraction into the model
/// while the run is still the current one; "Cancelling..." stays on screen once Cancel was
/// pressed.
pub(super) fn progress_hook(ctx: &Ctx, epoch: u64) -> impl Fn(SolveProgress) + 'static {
    let weak = ctx.ui.clone();
    move |progress| {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        let (current, cancelling) =
            with_state(|state| (state.epoch == epoch, state.run.is_cancelling()));
        if !current {
            return;
        }
        let model = ui.global::<RoughPlanModel>();
        if cancelling {
            model.set_stage(CANCELLING_STAGE.into());
            return;
        }
        model.set_stage(progress.message.into());
        if let Some(fraction) = progress.fraction {
            model.set_progress_fraction(fraction.clamp(0.0, 1.0));
        }
    }
}

/// The Cancel button and Escape while a plan runs: asks the planner lane to stop gracefully
/// and shows "Cancelling..." until the answer arrives.
pub(in crate::planner) fn cancel(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    // A plan still preparing has no job yet: it ends here, and what it is reading is dropped.
    let preparing = with_state(|state| {
        let preparing = state.run == RunState::Preparing;
        if preparing {
            state.epoch = state.epoch.wrapping_add(1);
            // Idle before `cancelled`: the earlier rows return only when no plan runs.
            state.run = RunState::Idle;
        }
        preparing
    });
    if preparing {
        cancelled(ctx, &ui);
        return;
    }
    let started = with_state(|state| {
        if state.run == RunState::Running {
            state.run = RunState::Cancelling;
            true
        } else {
            false
        }
    });
    if !started {
        return;
    }
    if let Some(pool) = crate::workers::existing() {
        pool.cancel_job(JobKey::RoughPlan);
    }
    let model = ui.global::<RoughPlanModel>();
    model.set_stage(CANCELLING_STAGE.into());
    model.set_best_so_far_text("".into());
}

/// Plan Again with More Time: plans again with twice the limit that stopped the shown plan.
/// Does nothing while a plan runs, for results that were not stopped and at the largest limit.
pub(in crate::planner) fn plan_more_time(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<RoughPlanModel>();
    if model.get_running() {
        return;
    }
    let wanted = with_state(|state| {
        state
            .shown
            .as_ref()
            .and_then(|plan| plan.stopped_at_limit)
    })
    .and_then(|secs| more_time(secs, MAX_LIMIT_SECS));
    if let Some(limit) = wanted {
        plan_with(ctx, Some(limit));
    }
}

/// The answer of the planner lane: drops stale answers, then applies the run's ending.
pub(super) fn finish(
    ctx: &Ctx,
    epoch: u64,
    info: FinishInfo,
    answer: Result<RoughAnswer, SolveError>,
) {
    let (current, was_cancelled) =
        with_state(|state| (state.epoch == epoch, state.run.is_cancelling()));
    if !current {
        return;
    }
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    // Idle before the ending is applied: the rows are written only when no plan runs.
    with_state(|state| {
        state.run = RunState::Idle;
    });
    let model = ui.global::<RoughPlanModel>();
    model.set_running(false);
    model.set_best_so_far_text("".into());
    match answer {
        Ok(RoughAnswer::Planned {
            run: Ok(run),
            elapsed_ms,
            fresh,
        }) => {
            store_fresh(&info, fresh);
            handle_run(ctx, &ui, info, run, elapsed_ms, was_cancelled);
        }
        Ok(RoughAnswer::Planned {
            run: Err(message), ..
        }) => fail(ctx, &ui, &message),
        Ok(_) => fail(ctx, &ui, "The planner worker answered a different request."),
        Err(SolveError::Cancelled) => cancelled(ctx, &ui),
        Err(SolveError::Superseded) => {}
        Err(error) => fail(ctx, &ui, &error.to_string()),
    }
}

/// Applies a finished core run: a cancel or a refused planner thread ends the plan; a stop
/// at the time limit keeps its layouts (or says why none were found); otherwise the layouts
/// are shown.
fn handle_run(
    ctx: &Ctx,
    ui: &AppWindow,
    info: FinishInfo,
    run: JobRun,
    elapsed_ms: f64,
    was_cancelled: bool,
) {
    let time_limited = info.time_limit_secs > 0;
    if run.stopped {
        if was_cancelled {
            cancelled(ctx, ui);
            return;
        }
        if !time_limited {
            fail(ctx, ui, LANE_SPAWN_MESSAGE);
            return;
        }
    }
    let stopped_at_limit = run.stopped && time_limited && !was_cancelled;
    if stopped_at_limit && run.layouts.is_empty() {
        fail(
            ctx,
            ui,
            &nothing_found_message(u64::from(info.time_limit_secs)),
        );
        return;
    }
    install(ctx, ui, info, run, elapsed_ms, stopped_at_limit);
}

/// Shows a finished run: builds the result rows, stores the shown plan and raises the
/// lesson event.
fn install(
    ctx: &Ctx,
    ui: &AppWindow,
    info: FinishInfo,
    run: JobRun,
    elapsed_ms: f64,
    stopped_at_limit: bool,
) {
    let note = plan_note(info.excluded, &run.skipped, &ScanNotes::default());
    let stop = stopped_at_limit.then(|| stop_note(u64::from(info.time_limit_secs)));
    let summary = search_summary(&SearchFacts {
        run: &run,
        selected: info.candidates,
        elapsed_secs: elapsed_ms / 1000.0,
        note: &note,
        stop_note: stop.as_deref(),
    });
    let JobRun {
        layouts,
        labels,
        skipped,
        ..
    } = run;
    // The shapes the designs had when they were planned: a save records these, and a saved
    // plan compares the library with them.
    let (shapes, colour) = with_state(|state| {
        let shapes: BTreeMap<i64, DesignShape> = info
            .targets
            .iter()
            .filter_map(|(id, _, _)| {
                let extents = state.measures.get(*id)?.stored.extents.as_ref()?;
                Some((*id, design_shape(extents)))
            })
            .collect();
        let colour = state
            .rough_colour
            .as_ref()
            .filter(|(base, _)| *base == info.model.base)
            .map(|(_, colour)| colour.clone());
        (shapes, colour)
    });
    let revisions = info
        .targets
        .iter()
        .map(|(id, design_id, updated_ms)| (*id, (design_id.clone(), *updated_ms)))
        .collect();
    let plan = ShownPlan {
        labels,
        extents_mm: info.extents_mm,
        specific_gravity: info.specific_gravity,
        kerf_mm: info.kerf_mm,
        weighed_ct: info.weighed_ct,
        titles: info.titles,
        shapes,
        carried: CarriedSections {
            colour,
            wizard_pose_choices: Vec::new(),
            wizard_best_color: false,
        },
        revisions,
        statuses: BTreeMap::new(),
        stopped_at_limit: stopped_at_limit.then_some(info.time_limit_secs),
        summary,
        skipped: skipped.excluded,
        model: info.model,
        settings: info.settings,
        material_name: info.material_name,
        candidate_source: info.candidate_source,
        overrides: info.overrides,
        source_frame: info.source_frame,
        keep: vec![false; layouts.len()],
        layouts,
        geometry: None,
    };
    let model = ui.global::<RoughPlanModel>();
    model.set_stage("".into());
    model.set_progress_fraction(1.0);
    model.set_error_text("".into());
    results::install_plan(ctx, ui, plan);
    // Editing is free again: the hint at a pointer that stood still says so.
    view::click_meaning_changed(ui);
    crate::editor::guide::raise(ctx, ROUGH_PLAN_FINISHED);
}

/// Stores the measurements the Worker made fresh from the files sent into the library's
/// measurement cache, with the measuring rule and entry stamp they were made under.
fn store_fresh(info: &FinishInfo, fresh: Vec<(i64, DesignMeasure)>) {
    with_state(|state| {
        for (entry_id, measure) in &fresh {
            let target = info.targets.iter().find(|(id, _, _)| id == entry_id);
            if let Some((_, design_id, updated_ms)) = target {
                state
                    .measures
                    .insert(*entry_id, design_id, *updated_ms, measure.clone());
            }
        }
    });
    let mut records = Vec::new();
    for (entry_id, measure) in fresh {
        let target = info.targets.iter().find(|(id, _, _)| *id == entry_id);
        let Some((_, design_id, updated_ms)) = target else {
            continue;
        };
        records.push((
            design_id.clone(),
            PlannerMeasureRecord {
                rule_version: SOLID_EXTENTS_VERSION,
                entry_updated_ms: *updated_ms,
                measure,
            },
        ));
    }
    if records.is_empty() {
        return;
    }
    store::store_planner_measures(records, |_| {});
}

/// A cancelled plan: the results set aside at the launch come back and the status line says so.
fn cancelled(ctx: &Ctx, ui: &AppWindow) {
    let model = ui.global::<RoughPlanModel>();
    model.set_running(false);
    model.set_stage("".into());
    model.set_best_so_far_text("".into());
    model.set_progress_fraction(0.0);
    results::restore_previous(ctx);
    model.set_status_text(CANCELLED_NOTE.into());
    model.set_status_level(0);
    view::click_meaning_changed(ui);
}

/// A failed plan: the results set aside at the launch come back and `error-text` says why.
pub(super) fn fail(ctx: &Ctx, ui: &AppWindow, message: &str) {
    let model = ui.global::<RoughPlanModel>();
    model.set_running(false);
    model.set_stage("".into());
    model.set_best_so_far_text("".into());
    model.set_progress_fraction(0.0);
    results::restore_previous(ctx);
    model.set_error_text(message.into());
    view::click_meaning_changed(ui);
}
