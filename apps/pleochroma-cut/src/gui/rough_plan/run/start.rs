//! The Plan, Cancel and keep-toggle buttons: validating the inputs, choosing the
//! candidate id source, asking before unsaved results are replaced and handing the work
//! to the background thread. The inputs are read once, when the plan really starts.

use super::{
    CANCELLING_STAGE, IdSource, PlanJob, ResultsSource, RunEnd, Screen, end_run,
    results::{push_list_facts, show_again},
    spawn_worker,
};
use crate::{
    RoughPlanModel,
    gui::library::search::FilterSnapshot,
    gui::long_jobs::{self, JobSpec},
    gui::rough_plan::{
        axis,
        counts::{is_remote, refresh_counts},
        format::to_i32,
        host::{Host, on_host},
        inputs::current_settings,
        mesh_task::{self, BUSY_MESSAGE},
        saved::{convert::CandidateSource, show_error, show_status},
        session::REMOTE_MESSAGE,
        settle,
        view,
    },
    plan_limit::{MAX_LIMIT_SECS, parse_limit, store_limit_secs, stored_limit_secs},
};
use pleochroma_cut_core::{
    rough_plan::{PlacedStone, PlanSettings, RoughModel, job::obeys_time_limit},
    yield_metrics::carat_weight,
};
use pleochroma_editor::{
    long_jobs::LongJob,
    rough_planner::{
        base::plan_refusal,
        inputs::{check_skin, more_time},
        saved_texts::rules_for_search,
    },
};
use slint::{ComponentHandle, Model};
use std::{
    collections::BTreeMap,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use tracing::warn;

/// Shown when the library window that holds the filter is gone.
const NO_MAIN_WINDOW: &str = "The library window is closed, so its filter cannot be read.";

/// Where a run gets its candidate design ids. Always resolved afresh by the worker when
/// the run starts, never from the counts the window showed earlier, so a library that
/// changed since then is planned as it is now. The worker also subtracts the designs
/// excluded from the planner ([`IdSource::resolve`]).
///
/// # Errors
///
/// Returns the message for `error_text` when the library filter is wanted but the window
/// that holds it no longer exists.
fn id_source(host: &Host, use_filter: bool) -> Result<IdSource, String> {
    if !use_filter {
        return Ok(IdSource::Library);
    }
    let main = host.main.upgrade().ok_or(NO_MAIN_WINDOW)?;
    Ok(IdSource::Filter(Box::new(FilterSnapshot::try_capture(&main)?)))
}

/// What the Plan button plans: a snapshot of the model and the form.
struct Request {
    model: RoughModel,
    settings: PlanSettings,
    material_name: String,
    weighed_ct: Option<f64>,
    /// The scan plan time limit in seconds, `0` for none.
    time_limit_secs: u32,
}

/// Whether the next plan obeys the scan plan time limit (the core's rule).
fn limit_applies(host: &Host) -> bool {
    let keeps = axis::keeps_stones(host);
    obeys_time_limit(&host.session.borrow().history.model, keeps)
}

/// Mirrors [`limit_applies`] into the window, which shows the limit field by it.
pub(in crate::gui::rough_plan) fn push_limit_field(host: &Host) {
    let applies = limit_applies(host);
    host.window
        .global::<RoughPlanModel>()
        .set_time_limit_applies(applies);
}

/// The time limit of a plan: the field's when the limit applies (the field is on screen then), else
/// the stored one, so a hidden field never refuses a plan.
///
/// # Errors
///
/// Returns the message for `error_text` when the field applies and is not whole seconds.
fn limit_from(applies: bool, field: &str, stored: u32) -> Result<u32, String> {
    if applies { parse_limit(field) } else { Ok(stored) }
}

/// The time limit the next plan runs with (see [`limit_from`]).
///
/// # Errors
///
/// Returns the message for `error_text` when the shown field is not whole seconds.
fn read_time_limit(host: &Host) -> Result<u32, String> {
    let applies = limit_applies(host);
    let field = host.window.global::<RoughPlanModel>().get_time_limit_secs();
    limit_from(applies, field.as_str(), stored_limit_secs())
}

/// `RoughPlanModel.plan_more_time`: plans again with twice the limit that stopped the shown
/// plan. The field and the settings keep the new limit once that plan has started. Does nothing
/// while a plan runs, for a list that was not stopped and at the largest limit.
pub(super) fn plan_more_time(host: &Rc<Host>) {
    if host.window.global::<RoughPlanModel>().get_running() {
        return;
    }
    let wanted = host
        .session
        .borrow()
        .run
        .shown
        .stopped_at_limit
        .and_then(|secs| more_time(secs, MAX_LIMIT_SECS));
    if let Some(limit) = wanted {
        start_plan_with(host, Some(limit));
    }
}

/// Fails when one kerf plus the allowance on both sides of a stone is more than the
/// smallest side of a rough with these `extents`: no piece could be sawn from it.
///
/// # Errors
///
/// Returns the message for `error_text`.
fn check_kerf_and_allowance(settings: &PlanSettings, extents: [f64; 3]) -> Result<(), String> {
    let needed = 2.0f64.mul_add(settings.allowance_mm, settings.kerf_mm);
    let smallest = extents.into_iter().fold(f64::INFINITY, f64::min);
    if needed <= smallest {
        Ok(())
    } else {
        Err(format!(
            "The kerf ({:.2} mm) and the allowance on both sides of a stone ({:.2} mm) need \
             {needed:.2} mm, more than the rough's smallest side ({smallest:.2} mm).",
            settings.kerf_mm,
            2.0 * settings.allowance_mm,
        ))
    }
}

/// Reads the model and the form. A rough without a size, with a cut field that is not a number,
/// or the very model the shape worker found no solid of is refused here, before anything is asked
/// of the cutter. `more_time` is the limit in seconds that takes the place of the field's.
///
/// # Errors
///
/// Returns the message for `error_text`.
fn read_request(host: &Rc<Host>, more_time: Option<u32>) -> Result<Request, String> {
    let (model, refusal) = {
        let session = host.session.borrow();
        let refusal = plan_refusal(
            &session.history.model,
            !session.bad_fields.is_empty(),
            session.impossible.as_ref(),
        );
        (session.history.model.clone(), refusal)
    };
    if let Some(why) = refusal {
        return Err(why);
    }
    let (settings, material_name, weighed_ct) = current_settings(host).map_err(|problem| {
        settle::refuse(host, problem.field, &problem.message);
        problem.message
    })?;
    let extents = model.base.bounding_box_extents();
    check_skin(&settings, extents)?;
    check_kerf_and_allowance(&settings, extents)?;
    let time_limit_secs = match more_time {
        Some(secs) => secs,
        None => read_time_limit(host)
            .inspect_err(|message| settle::refuse(host, "time-limit", message))?,
    };
    Ok(Request {
        model,
        settings,
        material_name,
        weighed_ct,
        time_limit_secs,
    })
}

/// Empties the window's result outputs for a new run and drops what belongs to the
/// results that were on screen: the loaded-plan banner, the save-name row, the replace
/// question, the armed "face from view" pick, the note under the tabs.
pub(super) fn clear_outputs(host: &Rc<Host>) {
    let model = host.window.global::<RoughPlanModel>();
    host.result_rows.set_vec(Vec::new());
    push_list_facts(host);
    show_status(host, "");
    model.set_expanded_index(-1);
    model.set_selected_result(-1);
    model.set_selected_group(-1);
    model.set_loaded_banner("".into());
    model.set_save_name_open(false);
    model.set_confirm_replace_open(false);
    model.set_confirm_overwrite_open(false);
    model.set_face_from_view_armed(false);
    model.set_best_so_far_text("".into());
    model.set_progress_fraction(0.0);
    model.set_stage("Preparing...".into());
    model.set_running(true);
    // The view now says that editing is locked and marks nothing.
    view::click_meaning_changed(host);
}

/// The first of `candidates` that is not blank, or an empty string.
fn first_message<'a>(candidates: impl IntoIterator<Item = &'a str>) -> String {
    candidates
        .into_iter()
        .find(|text| !text.trim().is_empty())
        .unwrap_or_default()
        .to_string()
}

/// The text for `error_text` when committing the typed form refused Plan: the message the
/// commit returned, else the model error or the weight check the window shows for the
/// field that failed.
fn blocking_message(model: &RoughPlanModel<'_>, message: &str) -> String {
    first_message([
        message,
        model.get_model_error().as_str(),
        model.get_weight_check_text().as_str(),
    ])
}

/// A plan that can start: every input was read at one moment.
struct Ready {
    job: PlanJob,
    /// The Reasons of the locked stones the plan keeps, in the order of the stones.
    kept_reasons: Vec<String>,
}

/// The stones locked in the selected result, weighed for a material of `specific_gravity`, and
/// their Reasons.
fn kept_stones(
    host: &Host,
    specific_gravity: f64,
) -> Result<(Vec<PlacedStone>, Vec<String>), String> {
    let mut locked = axis::locked_for_plan(host)?;
    for stone in &mut locked {
        stone.carat = carat_weight(stone.volume_mm3, specific_gravity);
    }
    Ok((locked, axis::locked_reasons_for_plan(host)))
}

/// Checks and reads everything a plan needs, with `more_time` as the time limit when set.
/// `Err` is the message for `error_text`.
fn prepare(host: &Rc<Host>, more_time: Option<u32>) -> Result<Ready, String> {
    // The model is not final while a mesh is being read or scaled in the background.
    if mesh_task::is_busy(host) {
        return Err(BUSY_MESSAGE.to_string());
    }
    // A long run on the design has the processor.
    if let Some(reason) = long_jobs::refusal(LongJob::RoughPlan) {
        return Err(reason);
    }
    // A plan reads the excluded designs from the library: it waits for a write that is still
    // being saved.
    if let Some(message) = plan_blocked_by_saving(host.exclusions.writes_pending()) {
        return Err(message.to_string());
    }
    let model = host.window.global::<RoughPlanModel>();
    // Whatever the user typed but did not leave yet is part of the model being planned.
    // An invalid text has shown its own error.
    if let Err(message) = settle::settle_inputs(host) {
        return Err(blocking_message(&model, &message));
    }
    // An unfinished drag becomes an undo step, so the locked stones are read after it.
    axis::finish_turn(host);
    let request = read_request(host, more_time)?;
    if is_remote(&host.source) {
        return Err(REMOTE_MESSAGE.to_string());
    }
    let use_filter = model.get_use_filter();
    let ids = id_source(host, use_filter)?;
    let (locked, kept_reasons) = kept_stones(host, request.settings.specific_gravity)?;
    let (overrides, source_frame) = {
        let session = host.session.borrow();
        // Only the results of a loaded plan name their designs by ids of their own.
        let unmapped = BTreeMap::new();
        let statuses = if session.run.shown.source == ResultsSource::Planned {
            &unmapped
        } else {
            &session.run.shown.statuses
        };
        (
            rules_for_search(&session.history.overrides, statuses),
            session.history.source_frame,
        )
    };
    let job = PlanJob {
        ids,
        source_frame,
        job: pleochroma_cut_core::rough_plan::job::PlanJob {
            ids: Vec::new(),
            model: request.model,
            settings: request.settings,
            material_name: request.material_name,
            overrides,
            locked,
        },
        weighed_ct: request.weighed_ct,
        candidate_source: CandidateSource::from_use_filter(use_filter),
        time_limit_secs: request.time_limit_secs,
    };
    Ok(Ready { job, kept_reasons })
}

/// What stops a plan while exclusion marks are still being written to the library: a plan
/// that read the library now would plan with the marks as they were.
const fn plan_blocked_by_saving(writes_pending: bool) -> Option<&'static str> {
    if writes_pending {
        Some(super::super::exclusions::SAVING_MESSAGE)
    } else {
        None
    }
}

/// `RoughPlanModel.plan` (and "Re-plan"): validates, asks before unsaved results are
/// replaced, then sets the results aside, marks the window running and hands the work to
/// a background thread.
pub(in crate::gui::rough_plan) fn start_plan(host: &Rc<Host>) {
    start_plan_with(host, None);
}

/// [`start_plan`], with `more_time` as the time limit when set. The same checks run before the
/// question, so the cutter is not asked about a plan that cannot start.
fn start_plan_with(host: &Rc<Host>, more_time: Option<u32>) {
    if host.window.global::<RoughPlanModel>().get_running() {
        return;
    }
    show_error(host, "");
    match prepare(host, more_time) {
        Err(message) => show_error(host, &message),
        Ok(ready) if results_at_risk(host) == 0 => launch(host, ready),
        // What was read here is dropped: the plan is made of what is on screen at the answer.
        Ok(_) => guard_unsaved_results(host, move |host| plan_now(host, more_time)),
    }
}

/// The answer to the question was Replace: plans what is on screen now.
fn plan_now(host: &Rc<Host>, more_time: Option<u32>) {
    if let Some(ready) = ready_now(host, more_time) {
        launch(host, ready);
    }
}

/// The plan of what is on screen now. `None` while a plan runs, and when nothing can be
/// planned: the window says why then.
fn ready_now(host: &Rc<Host>, more_time: Option<u32>) -> Option<Ready> {
    if host.window.global::<RoughPlanModel>().get_running() {
        return None;
    }
    show_error(host, "");
    prepare(host, more_time)
        .map_err(|message| show_error(host, &message))
        .ok()
}

/// The number of layouts a new plan would lose: those of a list that no save has covered.
fn results_at_risk(host: &Host) -> usize {
    let session = host.session.borrow();
    if session.run.results_unsaved {
        session.run.shown.layouts.len()
    } else {
        0
    }
}

/// Runs `proceed` at once when no results that were not saved are on screen. Otherwise
/// opens the window's replace question (`RoughPlanModel.confirm_replace_open`, with the
/// number of layouts that would be lost) and runs `proceed` only when the answer is to
/// replace them; asking again replaces the request that was waiting. Asking drops a saved
/// plan that is still being read, so it cannot replace the list under the question. The answer
/// holds for the list on screen, also when a stone of it was changed meanwhile. A request that
/// waits holds no copy of the form.
pub(in crate::gui::rough_plan) fn guard_unsaved_results(
    host: &Rc<Host>,
    proceed: impl FnOnce(&Rc<Host>) + 'static,
) {
    let unsaved = results_at_risk(host);
    if unsaved == 0 {
        proceed(host);
        return;
    }
    {
        let mut session = host.session.borrow_mut();
        session.retire_open();
        session.run.pending = Some(Box::new(proceed));
    }
    let model = host.window.global::<RoughPlanModel>();
    model.set_confirm_replace_count(to_i32(unsaved));
    model.set_confirm_replace_open(true);
}

/// `RoughPlanModel.confirm_replace`: the answer to the replace question. `true` runs the
/// waiting request; `false` drops it and keeps the results.
pub(super) fn answer_replace(host: &Rc<Host>, replace: bool) {
    let pending = host.session.borrow_mut().run.pending.take();
    host.window
        .global::<RoughPlanModel>()
        .set_confirm_replace_open(false);
    if let (true, Some(proceed)) = (replace, pending) {
        proceed(host);
    }
}

/// Enters the run in the list of long jobs, with its row on the status strip. The replace
/// question may have waited meanwhile, so the rule is asked again; `false`: another run stands
/// in the way, which `error_text` says.
fn hold_plan_job(host: &Rc<Host>) -> bool {
    if let Some(reason) = long_jobs::refusal(LongJob::RoughPlan) {
        host.window
            .global::<RoughPlanModel>()
            .set_error_text(reason.into());
        return false;
    }
    // Without the library window there is no list to enter.
    if let Some(main) = host.main.upgrade() {
        let cancel = Box::new(|| on_host(cancel_plan));
        let spec = JobSpec::with_chip(LongJob::RoughPlan, "Rough Plan", cancel);
        let ticket = long_jobs::enter(&main, spec);
        host.plan_ticket.replace(Some(ticket));
    }
    true
}

/// Ends the job of the plan that ran, however it ended.
pub(super) fn end_plan_job(host: &Rc<Host>) {
    let ticket = host.plan_ticket.borrow_mut().take();
    if let (Some(ticket), Some(main)) = (ticket, host.main.upgrade()) {
        ticket.finish(&main);
    }
}

/// Starts the run of `ready`: the shown results are set aside (a run that ends without
/// results gives them back), the outputs are cleared and the worker thread starts.
fn launch(host: &Rc<Host>, ready: Ready) {
    let model = host.window.global::<RoughPlanModel>();
    let Ready { job, kept_reasons } = ready;
    if !hold_plan_job(host) {
        return;
    }
    let cancel = Arc::new(AtomicBool::new(false));
    let screen = Screen::capture(&model);
    {
        let mut session = host.session.borrow_mut();
        session.kept_reasons = kept_reasons;
        session.cancel = Some(Arc::clone(&cancel));
        #[cfg(feature = "ui-harness")]
        {
            session.plan_action = Some(crate::harness_support::note_plan_dispatched());
        }
        session.begin_result_run(screen);
    }
    clear_outputs(host);
    view::results_changed(host, -1);
    // The library may have changed since the window counted it.
    if let Some(main) = host.main.upgrade() {
        refresh_counts(&main, host);
    }

    // Read from the job: the list with the locked stones is set aside by now.
    let (limit, obeyed) = (
        job.time_limit_secs,
        obeys_time_limit(&job.job.model, !job.job.locked.is_empty()),
    );
    match spawn_worker(host.window.as_weak(), Arc::clone(&host.db), job, cancel) {
        Ok(()) => keep_limit(host, limit, obeyed),
        Err(e) => {
            warn!("Rough planner: could not start the worker thread: {e}");
            end_run(
                host,
                RunEnd::Failed(format!("Could not start the planner: {e}")),
            );
        }
    }
}

/// The plan that just started runs with `secs`: the field says so when the plan obeys the
/// limit, and the settings keep it.
fn keep_limit(host: &Host, secs: u32, obeyed: bool) {
    if !obeyed {
        return;
    }
    let model = host.window.global::<RoughPlanModel>();
    if parse_limit(model.get_time_limit_secs().as_str()) != Ok(secs) {
        model.set_time_limit_secs(secs.to_string().into());
    }
    if stored_limit_secs() != secs {
        store_limit_secs(secs);
    }
}

/// Puts back the results a run that ended without results pushed off the screen. Returns
/// whether there was anything to put back (`false`: the run had published its own, or none
/// was set aside).
pub(in crate::gui::rough_plan) fn restore_previous(host: &Rc<Host>) -> bool {
    let Some(screen) = host.session.borrow_mut().run.restore_replaced() else {
        return false;
    };
    show_again(host, screen);
    true
}

/// `RoughPlanModel.cancel`: asks the running plan to stop.
pub(super) fn cancel_plan(host: &Rc<Host>) {
    if let Some(flag) = &host.session.borrow().cancel {
        flag.store(true, Ordering::Relaxed);
    }
    let model = host.window.global::<RoughPlanModel>();
    if model.get_running() {
        model.set_stage(CANCELLING_STAGE.into());
    }
}

/// Mirrors the number of results with their keep box ticked into the window.
fn push_keep_count(host: &Rc<Host>) {
    let kept = host.session.borrow().run.kept();
    host.window
        .global::<RoughPlanModel>()
        .set_keep_count(to_i32(kept));
}

/// `RoughPlanModel.toggle_keep`: flips the keep flag of result `index`, in the state and
/// in the row.
pub(super) fn toggle_keep(host: &Rc<Host>, index: i32) {
    let Ok(row_index) = usize::try_from(index) else {
        return;
    };
    let now_kept = {
        let mut session = host.session.borrow_mut();
        let Some(flag) = session.run.keep.get_mut(row_index) else {
            return;
        };
        *flag = !*flag;
        *flag
    };
    let results = host.window.global::<RoughPlanModel>().get_results();
    if let Some(mut row) = results.row_data(row_index) {
        row.keep = now_kept;
        results.set_row_data(row_index, row);
    }
    push_keep_count(host);
}

#[cfg(test)]
mod tests;
