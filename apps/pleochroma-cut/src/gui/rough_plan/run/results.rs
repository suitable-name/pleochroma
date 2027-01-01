//! Showing a list of layouts: the previews, tilt curves and extents are loaded once per list
//! and the rows that changed are formatted on a worker thread; the UI thread only wraps the
//! finished strings in Slint values, stores the state and tells the view.
//!
//! Fresh plans, loaded plans and refreshes all format through [`render_result`] and land in
//! `push`, so their rows look alike.

mod design_data;
mod window_rows;

pub(super) use self::design_data::ListData;
use self::window_rows::{refresh_rows, to_slint_results};
use super::{
    Host, RunEnd,
    shown::{RowsBasis, ShownPlan},
    state::{Asked, ListKind, PoseSnapshot, ResultsSource, RunState, Screen, ShownLayouts},
};
use crate::{
    RoughPlanModel, RoughPlanResult,
    gui::{
        background::{panic_text, run_in_background, settled},
        rough_plan::{
            axis,
            exclusions::sync_row_flags,
            format::{ResultRow, RowContext, relative_yields, result_row, to_i32},
            host::on_owner,
            metrics::ModelGeometry,
            saved::open::{OpenInstall, show_loaded_banner},
            session::Session,
            view,
        },
    },
};
use crate::plan_limit::MAX_LIMIT_SECS;
use pleochroma_cut_core::rough_plan::RoughLayout;
use pleochroma_editor::rough_planner::inputs::more_time;
use pleochroma_vault::db::sqlite::Database;
use slint::ComponentHandle;
use std::{
    collections::BTreeSet,
    panic::{AssertUnwindSafe, catch_unwind},
    rc::Rc,
    sync::{Arc, Mutex},
};
use tracing::warn;

/// The formatted rows and the data they were made from: plain data that can cross threads.
pub(super) struct Rendered {
    pub(super) rows: Vec<ResultRow>,
    data: Arc<ListData>,
}

/// Shows `state` as the window's result list.
///
/// Loads what the rows need off the UI thread, formats them, then (back on the UI thread)
/// stores the state and pushes it: a new list with its facts and selection, a refresh as rows
/// only. A later call supersedes an earlier one that has not finished. A refused thread and a
/// render that panics end in `push` too, which leaves the screen as it is and says why.
pub(in crate::gui::rough_plan) fn show_layouts(host: &Rc<Host>, state: ShownLayouts) {
    let generation = {
        let mut session = host.session.borrow_mut();
        let generation = begin_rows(&mut session);
        match &state.kind {
            ListKind::Opened(open) => session.run.note_asked(Asked::Opening { seq: open.seq }),
            ListKind::Refreshed => {
                session
                    .run
                    .note_asked(Asked::Refresh(state.plan.basis.clone()));
            }
            ListKind::Planned => {}
        }
        generation
    };
    #[cfg(feature = "ui-harness")]
    crate::harness_support::PLANNER_ROWS.opened(generation);
    let ShownLayouts {
        plan,
        poses,
        rows_were,
        kind,
    } = state;
    let (plan, db, owner) = (Arc::new(plan), Arc::clone(&host.db), host.owner.clone());
    let for_work = Arc::clone(&plan);
    run_in_background(
        "rough-plan-rows",
        &host.window,
        move || render_result(&db, &for_work, poses.as_ref(), rows_were.as_ref()),
        move |_window, answer| {
            let rendered = settled(answer, "The layouts could not be shown");
            on_owner(&owner, |host| {
                let state = ShownLayouts {
                    plan: Arc::unwrap_or_clone(plan),
                    poses: None,
                    rows_were: None,
                    kind,
                };
                land_rows(host, state, rendered, generation);
            });
        },
    );
}

/// A new render means other layouts or other poses: an orientation job for the old ones may not
/// store any more. Returns the generation of the new request.
fn begin_rows(session: &mut Session) -> u64 {
    session.view.pose_jobs.cancel();
    begin_request(&mut session.run)
}

/// The landing of a render on the UI thread, through the harness gate in a harness build.
fn land_rows(
    host: &Rc<Host>,
    state: ShownLayouts,
    rendered: Result<Rendered, String>,
    generation: u64,
) {
    #[cfg(feature = "ui-harness")]
    if let Some(main) = host.main.upgrade() {
        let host = Rc::clone(host);
        crate::harness_support::PLANNER_ROWS.deliver(generation, &main, move |_main| {
            let newest = host.session.borrow().run.generation == generation;
            push(&host, state, rendered, generation);
            newest
        });
        return;
    }
    push(host, state, rendered, generation);
}

/// Shows the plan of the run that just ended and says how the run ended by it: only layouts
/// that are on screen finish a run. Nothing else can ask for rows while a run holds the list
/// aside, so rows that were formatted are always the newest and are published.
pub(super) fn show_run(
    host: &Rc<Host>,
    plan: ShownPlan,
    rendered: Result<Rendered, String>,
) -> RunEnd {
    let generation = host.session.borrow().run.generation;
    let error = rendered.as_ref().err().cloned();
    let state = ShownLayouts {
        plan,
        poses: None,
        rows_were: None,
        kind: ListKind::Planned,
    };
    push(host, state, rendered, generation);
    error.map_or(RunEnd::Finished, RunEnd::Failed)
}

/// Starts a results request: moves the run's generation on and returns the new generation, so
/// every render still in flight is superseded.
const fn begin_request(run: &mut RunState) -> u64 {
    run.generation += 1;
    run.generation
}

/// Formats the rows of `plan` on a worker thread; a panic is reported as an error message
/// so the UI thread still hears that the render ended. `rows_were` is what `plan.rows` were
/// worked out with: only the layouts that differ from it are formatted again; `None` formats
/// every row.
pub(super) fn render_result(
    db: &Mutex<Database>,
    plan: &ShownPlan,
    poses: Option<&PoseSnapshot>,
    rows_were: Option<&RowsBasis>,
) -> Result<Rendered, String> {
    caught_render(|| render(db, plan, poses, rows_were))
}

/// Runs the formatting work `work`; a panic in it becomes the render's error message.
fn caught_render(work: impl FnOnce() -> Rendered) -> Result<Rendered, String> {
    catch_unwind(AssertUnwindSafe(work)).map_err(|_| "Could not format the layouts.".to_string())
}

/// The rough's bounding box for the saw work: the measured solid's, else the base's.
fn rough_extents(plan: &ShownPlan, geometry: Option<&ModelGeometry>) -> Option<[f64; 3]> {
    geometry.map(|g| g.extents_mm).or_else(|| {
        plan.plan_model
            .as_ref()
            .map(|model| model.base.bounding_box_extents())
    })
}

/// One row per layout: `format` makes the rows of `changed`, the others are taken from `kept`.
/// A layout is formatted when `changed` is `None`, holds its index, or `kept` has no row for it.
fn rows_for(
    layouts: &[RoughLayout],
    kept: &[ResultRow],
    changed: Option<&BTreeSet<usize>>,
    mut format: impl FnMut(usize, &RoughLayout) -> ResultRow,
) -> Vec<ResultRow> {
    layouts
        .iter()
        .enumerate()
        .map(|(index, layout)| match (changed, kept.get(index)) {
            (Some(changed), Some(row)) if !changed.contains(&index) => row.clone(),
            _ => format(index, layout),
        })
        .collect()
}

/// Formats the rows of `plan` from its data, which is loaded when the list has none yet.
fn render(
    db: &Mutex<Database>,
    plan: &ShownPlan,
    poses: Option<&PoseSnapshot>,
    rows_were: Option<&RowsBasis>,
) -> Rendered {
    let data = plan
        .data
        .as_ref()
        .map_or_else(|| Arc::new(ListData::load(db, plan)), Arc::clone);
    let geometry = data.geometry.as_ref();
    let settings = plan.plan_settings.unwrap_or_default();
    let ctx = RowContext {
        titles: &plan.titles,
        statuses: &plan.statuses,
        shapes: &plan.shapes,
        settings: &settings,
        weighed_ct: plan.weighed_ct,
        model: geometry,
        rough_extents: rough_extents(plan, geometry),
        designs: &data.designs,
    };
    // The figures of a row (the orientation line) are those of the stones in the pose they
    // are cut in, the layout the view draws and the editor opens.
    let effective: Vec<RoughLayout> = poses.map_or_else(
        || plan.layouts.clone(),
        |poses| poses.effective(&plan.layouts),
    );
    let changed = rows_were.map(|were| were.changed_layouts(&plan.basis));
    let rows = rows_for(&effective, &plan.rows, changed.as_ref(), |index, layout| {
        catch_unwind(AssertUnwindSafe(|| result_row(index + 1, layout, &ctx))).unwrap_or_else(
            |payload| {
                warn!(
                    "Rough planner: could not format result {}: {}",
                    index + 1,
                    panic_text(&*payload)
                );
                fallback_row(index + 1, layout)
            },
        )
    });
    Rendered { rows, data }
}

/// The row of a layout whose formatting failed: its headline figures and a note in place of
/// the details, so the other rows and the row numbering are untouched.
fn fallback_row(rank: usize, layout: &RoughLayout) -> ResultRow {
    ResultRow {
        rank: to_i32(rank),
        total_ct: format!("{:.2} ct", layout.total_carat),
        yield_pct: format!("{:.1} %", layout.yield_fraction * 100.0),
        yield_weight_text: String::new(),
        saw_text: String::new(),
        stone_count: to_i32(layout.stone_count()),
        groups: Vec::new(),
        cut_plan: "This layout could not be formatted.".to_string(),
    }
}

/// The window rows of `rendered` for the list in `session`, with its labels, yield bars and
/// stars.
fn slint_rows(session: &Session, rendered: Rendered) -> Vec<RoughPlanResult> {
    let shown = &session.run.shown;
    to_slint_results(
        rendered.rows,
        &shown.labels,
        &relative_yields(&shown.layouts),
        &rendered.data.previews,
        &session.run.keep,
    )
}

/// What a finished render does on the UI thread.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PushAction {
    /// The rows are the newest: they are shown.
    Publish,
    /// Formatting failed for the newest request: the error is shown.
    Fail,
    /// A newer request took over: nothing is shown.
    Superseded,
}

/// What to do with a render of request `generation` when the session is at
/// `session_generation`: only the newest request shows anything.
const fn push_action(session_generation: u64, generation: u64, rendered_ok: bool) -> PushAction {
    if session_generation != generation {
        PushAction::Superseded
    } else if rendered_ok {
        PushAction::Publish
    } else {
        PushAction::Fail
    }
}

/// What a render that failed does to the rows on screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FailStep {
    /// The rows on screen stay: a refresh or an opening plan replaced nothing yet, so the
    /// prior result set is the only usable one.
    Keep,
    /// A run that could not show its results gives the old ones back, or leaves an empty list
    /// when none was set aside.
    RestoreOrClear,
}

/// What a failed render of a list of `kind` does to the shown rows: only a list that was just
/// planned replaces what is on screen.
const fn fail_step(kind: &ListKind) -> FailStep {
    if matches!(kind, ListKind::Planned) {
        FailStep::RestoreOrClear
    } else {
        FailStep::Keep
    }
}

/// What a finished render does to the shown results state.
enum Pushed {
    /// The rows are the newest and are stored: the window shows them. For an opened plan it
    /// carries the installation, whose window half is still to run.
    Publish(Option<Box<OpenInstall>>),
    /// The newest request failed; the rows and keep ticks on screen stay.
    Keep,
    /// The newest request failed; the results a run set aside come back to the window.
    Restore(Screen),
    /// The newest request failed with nothing set aside; the list was cleared.
    Clear,
    /// A newer request took over: nothing was changed.
    Superseded,
}

/// Applies a finished render of `state` that ended as `action` to `session`.
///
/// `rendered` is the formatting result `action` was decided from. Only the newest request
/// changes the shown results: a superseded render leaves `session` as it is, a failed refresh
/// or opening keeps the rows and keep ticks on screen, and a published render replaces them.
fn apply_push_outcome(
    session: &mut Session,
    state: ShownLayouts,
    action: PushAction,
    rendered: &Result<Rendered, String>,
) -> Pushed {
    // The newest request has ended, with rows or with an error.
    if action != PushAction::Superseded {
        session.run.answered();
    }
    match action {
        PushAction::Superseded => Pushed::Superseded,
        PushAction::Fail => match fail_step(&state.kind) {
            FailStep::Keep => Pushed::Keep,
            FailStep::RestoreOrClear => {
                if let Some(screen) = session.run.restore_replaced() {
                    Pushed::Restore(screen)
                } else {
                    session.run.clear();
                    Pushed::Clear
                }
            }
        },
        PushAction::Publish => {
            let mut state = state;
            if let Ok(rendered) = rendered {
                state.plan.rows = Arc::new(rendered.rows.clone());
                // A refresh had the data from the list on screen.
                if !matches!(state.kind, ListKind::Refreshed) {
                    state.plan.data = Some(Arc::clone(&rendered.data));
                }
            }
            Pushed::Publish(install_list(session, state))
        }
    }
}

/// Installs a list that won its render: for an opened plan first its rough and rules.
/// Answers the installation, whose window half is still to run.
pub(in crate::gui::rough_plan) fn install_list(
    session: &mut Session,
    shown: ShownLayouts,
) -> Option<Box<OpenInstall>> {
    match shown.kind {
        ListKind::Refreshed => {
            store_refresh(session, shown.plan);
            None
        }
        ListKind::Planned => {
            store_new_list(session, shown.plan);
            None
        }
        ListKind::Opened(install) => {
            // The rough and the rules first: `after_history` may count them as an edit of
            // the old list, and `store_new_list` then starts the new list as saved.
            install.install(session);
            store_new_list(session, shown.plan);
            Some(install)
        }
    }
}

/// Makes `plan` the list on screen, with no star. A new list ends the results a run set aside and
/// any question about them.
pub(in crate::gui::rough_plan) fn store_new_list(session: &mut Session, plan: ShownPlan) {
    let (fresh, count) = (plan.source == ResultsSource::Planned, plan.layouts.len());
    session.axis.reset_edit();
    let reasons = if fresh {
        if session.saved.forget_source() {
            session
                .history
                .adopt_local_design_rules(&plan.plan_overrides);
        }
        std::mem::take(&mut session.kept_reasons)
    } else {
        Vec::new()
    };
    session
        .history
        .reset_for_shown(fresh, &plan.layouts, &reasons);
    session.retire_open();
    session.run.publish_revision(!fresh, count);
    session.run.replaced = None;
    session.run.pending = None;
    session.run.keep = vec![false; count];
    session.run.shown = plan;
}

/// The rows of the list on screen were formatted again: what they were worked out with, and the
/// texts. The layouts are the history's (`Session::after_history`), the data is the list's.
fn store_refresh(session: &mut Session, plan: ShownPlan) {
    let shown = &mut session.run.shown;
    shown.basis = plan.basis;
    shown.rows = plan.rows;
}

/// The one end of a render on the UI thread: rows, a refused thread and a panic alike. A push
/// that a newer one superseded shows nothing (the newer rows win).
fn push(
    host: &Rc<Host>,
    state: ShownLayouts,
    rendered: Result<Rendered, String>,
    generation: u64,
) {
    let action = {
        let session = host.session.borrow();
        if matches!(&state.kind, ListKind::Opened(open) if open.seq != session.saved.open_seq) {
            return;
        }
        push_action(session.run.generation, generation, rendered.is_ok())
    };
    let opening = matches!(state.kind, ListKind::Opened(_));
    let refreshed = matches!(state.kind, ListKind::Refreshed);
    let outcome = apply_push_outcome(&mut host.session.borrow_mut(), state, action, &rendered);
    let error = rendered.as_ref().err().cloned();
    match outcome {
        Pushed::Publish(install) => {
            if let Ok(rendered) = rendered {
                if refreshed {
                    publish_refresh(host, rendered);
                } else {
                    publish(host, rendered);
                }
            }
            // The rough, the rules and the rows of an opened plan changed together in the
            // session; the window follows.
            if let Some(install) = install {
                install.show(host);
                show_loaded_banner(host);
            }
        }
        Pushed::Keep => {
            set_render_error(host, error);
            // A refresh that waited for the opening starts now. A failed refresh does not
            // ask again by itself: a fault that stays would then ask without end.
            if opening {
                axis::sync(host);
            }
        }
        Pushed::Restore(screen) => {
            show_again(host, screen);
            set_render_error(host, error);
        }
        Pushed::Clear => {
            host.result_rows.set_vec(Vec::new());
            push_list_facts(host);
            view::results_changed(host, -1);
            set_render_error(host, error);
        }
        Pushed::Superseded => {}
    }
}

/// Shows the error message of a failed render, if it failed.
fn set_render_error(host: &Rc<Host>, error: Option<String>) {
    if let Some(message) = error {
        host.window
            .global::<RoughPlanModel>()
            .set_error_text(message.into());
    }
}

/// Writes what the window says about the list as a whole, from the state that describes it.
pub(super) fn push_list_facts(host: &Host) {
    let (skipped, kept, unsaved, summary, stopped_at) = {
        let run = &host.session.borrow().run;
        (
            run.shown.skipped,
            run.kept(),
            run.results_unsaved,
            run.shown.summary.clone(),
            run.shown.stopped_at_limit,
        )
    };
    let model = host.window.global::<RoughPlanModel>();
    model.set_skipped_count(to_i32(skipped));
    model.set_keep_count(to_i32(kept));
    model.set_results_unsaved(unsaved);
    model.set_summary(summary.into());
    model.set_stopped_at_limit(stopped_at.is_some());
    let more = stopped_at.and_then(|secs| more_time(secs, MAX_LIMIT_SECS));
    model.set_more_time_secs(more.map_or(0, |secs| i32::try_from(secs).unwrap_or(i32::MAX)));
}

/// Shows a list again that a run had set aside; its state is the session's already.
pub(super) fn show_again(host: &Rc<Host>, screen: Screen) {
    let group = screen.selected_group;
    screen.show(host);
    let banner = host.session.borrow().run.banner();
    host.window
        .global::<RoughPlanModel>()
        .set_loaded_banner(banner.into());
    push_list_facts(host);
    view::results_changed(host, group);
}

/// Pushes a new list, as [`store_new_list`] stored it, and tells the view.
fn publish(host: &Rc<Host>, rendered: Rendered) {
    let model = host.window.global::<RoughPlanModel>();
    let (count, rows) = {
        let session = host.session.borrow();
        (
            session.run.shown.layouts.len(),
            slint_rows(&session, rendered),
        )
    };
    host.result_rows.set_vec(rows);
    let source = host.session.borrow().run.shown.source.clone();
    // Fresh and loaded plans alike show the designs that are excluded from the planner now.
    sync_row_flags(host);
    model.set_selected_result(if count == 0 { -1 } else { 0 });
    model.set_selected_group(-1);
    model.set_expanded_index(-1);
    push_list_facts(host);
    if source == ResultsSource::Planned {
        model.set_loaded_banner("".into());
    }
    model.set_confirm_replace_open(false);
    view::results_changed(host, -1);
}

/// Writes the rows of the list on screen, formatted again, and draws its picture again. The
/// list is the same: its facts, selection and the replace question stay.
fn publish_refresh(host: &Rc<Host>, rendered: Rendered) {
    let rows = slint_rows(&host.session.borrow(), rendered);
    refresh_rows(&host.result_rows, rows);
    sync_row_flags(host);
    view::redraw_results(host);
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_open;
#[cfg(test)]
mod tests_refresh;
#[cfg(test)]
mod tests_turn;
