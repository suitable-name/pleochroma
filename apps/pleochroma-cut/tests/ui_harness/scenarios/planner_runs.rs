//! Opening the Rough Planner, running one plan to its own end and saving it, for every scenario
//! that needs it.

use super::coverage::overlays;
use crate::support::{HarnessApp, SecondaryWindow, app::pump, reach};
use pleochroma_cut::{
    RoughPlanModel, RoughPlannerWindow,
    harness_effects::{
        PlanEnd,
        receipts::{
            ActionWrite, PlanContents, PlanRecord, PlanState, SaveEnd, SaveState, save_failure,
            saved_row_problem, write_of_save,
        },
    },
    harness_support::{self, SavedPlanReceipt},
};
use pleochroma_cut_core::rough_plan::saved::{
    format::{LoadedPlan, parse_and_validate_plan},
    naming::clean_plan_name,
};
use pleochroma_vault::{db::sqlite::Database, model::saved_rough_plan::SavedRoughPlan};
use slint::{ComponentHandle, Model};
use std::{cell::Cell, time::Duration};
use uiprobe::backend::wait_until_labeled;

/// How long one plan may take.
const PLAN_LIMIT: Duration = Duration::from_secs(60);

/// Opens the planner, waits for its materials and makes its window tall, so that the presses of a
/// state reach the controls at the end of a list.
pub(super) fn open_ready_planner(app: &HarnessApp) -> Result<RoughPlannerWindow, String> {
    overlays::open_planner(app)?;
    let window =
        harness_support::rough_planner_window().ok_or("the Rough Planner window is not there")?;
    let model = window.global::<RoughPlanModel>();
    if !wait_until_labeled("planner-open", Duration::from_secs(10), || {
        model.get_materials().row_count() > 0
    }) {
        return Err("the planner listed no materials within 10 s".to_owned());
    }
    overlays::grow(SecondaryWindow::RoughPlanner);
    Ok(window)
}

/// Commits a block of `size_mm`, planned from the whole library.
pub(super) fn set_block(window: &RoughPlannerWindow, size_mm: [&str; 3]) {
    let model = window.global::<RoughPlanModel>();
    model.invoke_set_base(0);
    model.set_rough_x(size_mm[0].into());
    model.set_rough_y(size_mm[1].into());
    model.set_rough_z(size_mm[2].into());
    model.set_use_filter(false);
    model.invoke_base_field_committed();
    pump(250);
}

/// Commits `width_mm` as the rough's X size without waiting for its figures.
pub(super) fn commit_width(window: &RoughPlannerWindow, width_mm: &str) {
    let model = window.global::<RoughPlanModel>();
    model.set_rough_x(width_mm.into());
    model.invoke_base_field_committed();
}

/// One press of Plan and the action it dispatched, after Replace when the window asks.
pub(super) struct PlanRequest {
    window: RoughPlannerWindow,
    action: Cell<Option<u64>>,
}

impl PlanRequest {
    /// Captures the dispatch made by `press` (a key, the button or the callback).
    pub(super) fn send(window: &RoughPlannerWindow, press: impl FnOnce()) -> Self {
        let window = window.clone_strong();
        let ((), action) = harness_support::capture_plan_dispatch(press);
        Self {
            window,
            action: Cell::new(action),
        }
    }

    /// Waits for the question about unsaved layouts and answers Replace.
    pub(super) fn replace(&self) -> Result<(), String> {
        let model = self.window.global::<RoughPlanModel>();
        reach("the replace question", Duration::from_secs(5), || {
            model.get_confirm_replace_open()
        })?;
        let ((), action) =
            harness_support::capture_plan_dispatch(|| model.invoke_confirm_replace(true));
        self.action.set(action);
        Ok(())
    }

    /// Waits for the end of this run.
    pub(super) fn finish(&self) -> Result<(), String> {
        reach("the end of the plan", PLAN_LIMIT, || {
            self.read(crate::support::effects::plan_settled)
        })?;
        self.read(crate::support::effects::plan_failure)
            .map_or(Ok(()), Err)
    }

    /// How this run ended; `None` until this press's own dispatch settles.
    pub(super) fn ended(&self) -> Option<PlanEnd> {
        self.action
            .get()
            .and_then(harness_support::plan_completion)
            .map(|receipt| receipt.end)
    }

    /// Whether this run has ended and the window is idle again.
    pub(super) fn is_over(&self) -> bool {
        self.ended().is_some() && !self.window.global::<RoughPlanModel>().get_running()
    }

    /// Hands what the window shows for this run to `judge`.
    pub(super) fn read<R>(&self, judge: impl FnOnce(PlanState<'_>) -> R) -> R {
        let model = self.window.global::<RoughPlanModel>();
        let error = model.get_error_text();
        judge(harness_support::planner_plan_state(
            &self.window,
            self.action.get(),
            error.as_str(),
        ))
    }
}

/// Saves every planner result and returns the plan read back from the library.
pub(super) fn save_plan_as(name: Option<&str>) -> Result<LoadedPlan, String> {
    let save = SaveRequest::send(name)?;
    if save.wait_answer()? {
        save.answer_replace(true)?;
    }
    save.finish().map(|(plan, _)| plan)
}

/// One press of Save and the independently captured plan it must persist.
pub(super) struct SaveRequest {
    window: RoughPlannerWindow,
    pub(super) action: u64,
    wanted: String,
    expected: PlanContents,
    prior: Vec<SavedRoughPlan>,
    seen: usize,
}

impl SaveRequest {
    /// Opens the name row, snapshots the shown plan and existing rows, and presses Save.
    pub(super) fn send(name: Option<&str>) -> Result<Self, String> {
        let window = harness_support::rough_planner_window()
            .ok_or("the Rough Planner window is not there")?;
        let model = window.global::<RoughPlanModel>();
        model.invoke_begin_save(false);
        reach("the plan save name row", Duration::from_secs(5), || {
            model.get_save_name_open()
        })?;
        if let Some(name) = name {
            model.set_save_name(name.into());
        }
        let wanted = clean_plan_name(&model.get_save_name());
        let expected = harness_support::planner_plan_contents()
            .ok_or("there are no planner results to save")?;
        let prior = read_plans_named(&wanted)?;
        let seen = harness_support::plan_saves(0).len();
        let before = harness_support::last_save_action();
        model.invoke_confirm_save();
        let action = harness_support::last_save_action();
        if action == before {
            return Err(format!("Save was refused ({:?})", model.get_error_text()));
        }
        if action != before.wrapping_add(1) {
            return Err("more than one save was dispatched by this press".to_owned());
        }
        Ok(Self {
            window,
            action,
            wanted,
            expected,
            prior,
            seen,
        })
    }

    /// Waits for the replace question or the exact save to settle.
    pub(super) fn wait_answer(&self) -> Result<bool, String> {
        let model = self.window.global::<RoughPlanModel>();
        reach("an answer to this Save", Duration::from_secs(15), || {
            model.get_confirm_overwrite_open() || self.completion().is_some()
        })?;
        Ok(model.get_confirm_overwrite_open())
    }

    /// Answers the open replace question.
    pub(super) fn answer_replace(&self, replace: bool) -> Result<(), String> {
        let model = self.window.global::<RoughPlanModel>();
        if !model.get_confirm_overwrite_open() {
            return Err("the plan replace question did not open".to_owned());
        }
        model.invoke_confirm_overwrite(replace);
        Ok(())
    }

    /// The terminal result of this request's own dispatch.
    pub(super) fn completion(&self) -> Option<SaveEnd> {
        harness_support::save_completion(self.action)
    }

    /// Waits for this save, then independently reads and verifies the row it wrote.
    pub(super) fn finish(&self) -> Result<(LoadedPlan, SavedPlanReceipt), String> {
        reach("the end of this Save", Duration::from_secs(15), || {
            self.completion().is_some()
        })?;
        match self.completion() {
            Some(SaveEnd::Written) => self.read_back(),
            Some(SaveEnd::Cancelled) => Err("the plan save was cancelled".to_owned()),
            Some(SaveEnd::Failed(message)) => Err(format!("the plan was not saved: {message}")),
            None => Err("the plan save did not settle".to_owned()),
        }
    }

    fn read_back(&self) -> Result<(LoadedPlan, SavedPlanReceipt), String> {
        let receipts = harness_support::plan_saves(self.seen);
        let receipt = receipts
            .iter()
            .filter(|receipt| receipt.action == self.action)
            .find(|receipt| receipt.name == self.wanted)
            .ok_or_else(|| format!("this save wrote no plan called {:?}", self.wanted))?;
        let prior = self
            .prior
            .iter()
            .find(|row| row.meta.plan_id == receipt.plan_id);
        if prior.is_none() && !self.prior.is_empty() {
            return Err("the save did not replace an existing row under this name".to_owned());
        }
        let writes: Vec<_> = receipts
            .iter()
            .map(|receipt| ActionWrite {
                action: receipt.action,
                record: PlanRecord {
                    name: &receipt.name,
                    revision: receipt.revision,
                    payload: &receipt.payload,
                },
            })
            .collect();
        let written = write_of_save(self.action, &self.wanted, prior.map(row_record), &writes)?;
        let model = self.window.global::<RoughPlanModel>();
        if let Some(problem) = save_failure(SaveState {
            written: std::slice::from_ref(&receipt.name),
            wanted: &self.wanted,
            saving: model.get_saving(),
            overwrite_open: model.get_confirm_overwrite_open(),
            name_open: model.get_save_name_open(),
            error: model.get_error_text().as_str(),
        }) {
            return Err(problem);
        }
        if receipt.result_revision != self.expected.revision {
            return Err("the save wrote another revision of the planner results".to_owned());
        }
        let rows = read_plans_named(&self.wanted)?;
        let row = rows.iter().find(|row| row.meta.plan_id == receipt.plan_id);
        if let Some(problem) = saved_row_problem(&self.wanted, written, row.map(row_record)) {
            return Err(problem);
        }
        let row = row.ok_or("the saved plan is not in the library")?;
        let stored = parse_and_validate_plan(&row.payload)?;
        if stored.name != self.wanted {
            return Err("the saved document does not match the row's name".to_owned());
        }
        if let Some(problem) = self.expected.stored_problem(&stored) {
            return Err(problem.to_owned());
        }
        Ok((stored, receipt.clone()))
    }
}

/// Reads the named rows in a fresh database connection.
pub(super) fn read_plans_named(name: &str) -> Result<Vec<SavedRoughPlan>, String> {
    let path = harness_support::database_path();
    let path = path.to_str().ok_or("the library path is not valid UTF-8")?;
    let db = Database::new(Some(path))
        .map_err(|error| format!("the saved plans cannot be opened: {error:#}"))?;
    db.in_read_snapshot(|db| {
        db.saved_rough_plan_ids_named(name)
            .map_err(|error| format!("the saved plans cannot be listed: {error:#}"))?
            .into_iter()
            .map(|id| {
                db.get_saved_rough_plan(id)
                    .map_err(|error| format!("the saved plan cannot be read back: {error:#}"))?
                    .ok_or_else(|| format!("the saved plan {id} disappeared"))
            })
            .collect()
    })
    .map_err(|error| format!("the saved plans cannot be read in one snapshot: {error:#}"))?
}

fn row_record(plan: &SavedRoughPlan) -> PlanRecord<'_> {
    PlanRecord {
        name: &plan.meta.name,
        revision: plan.meta.created_at,
        payload: &plan.payload,
    }
}
