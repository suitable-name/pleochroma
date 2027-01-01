//! Next on an unfinished step: carries out the step's recipe
//! ([`pleochroma_editor::guide::Perform`]) the way the learner would.
//!
//! Every part of a recipe is the very callback, property write or palette command the matching
//! control uses (the Tier form's Save, the Steps panel's Generate, the Solve button, the New
//! Design dialog's Create), so the edit is one undo step like the learner's own, a refused entry
//! is reported under its field by the same parser, and the guide's control locks do not matter:
//! they stop the learner's clicks, not the app. Nothing here judges success. The step's goal is
//! checked from state as ever ([`progress::check_now`]), so the step completes the usual way
//! (the "Done" chip, then the advance), and a recipe that did not get there leaves the step
//! open with a button that now says Skip step.
//!
//! The recipe runs a moment after the button press, on a later pass of the event loop, like a
//! palette command, never inside the button's own Slint handler. A recipe that starts a solve
//! has no result yet when it returns, so the button waits ([`GuideModel`]'s `perform_busy`) and
//! the overlay layer's timer calls [`tick`] a few times a second until the goal is met or the
//! recipe's ticks ([`SETTLE_TICKS`] for results that arrive asynchronously, [`QUICK_TICKS`]
//! otherwise) have passed. A recipe that presses Solve while a solve is still running (typically the
//! auto-solve after the previous step's edit) waits for it to finish first, as the learner
//! would, instead of being refused; the running solve's own result may already meet the goal.
//! Solve and Compare to Baseline wait for the exact request dispatched by this press.

mod compare_command;
mod pick_recipe;
pub(in crate::gui::editor) use compare_command::{
    GuideCompare, claim_guide_compare, track_guide_compare, tracks_guide_compare,
};
mod solve_command;
mod tier_action;

use crate::gui::messages::MessageKind;
use super::{launch, progress, runtime};
use crate::{
    ConcaveFormData, EditorModel, GuideModel, MainWindow, RelationModel, TierDraft,
    gui::{commands, show_toast},
};
#[cfg(test)]
use pick_recipe::{PICK_SETTLE_POLLS, PickLook, pick_look};
use pleochroma_editor::{
    guide::{
        CMD_COMPARE, CMD_SNAPSHOT, CMD_SOLVE, ConcaveEntry, InspectorTab, OptimizeView, Perform,
        StepSeries,
        TierAction,
        TierEntry, concave_position, resolve_concave, resolve_tier, tier_position,
    },
    loading::{ConcaveTierFormFields, concave_tier_form_fields},
};
use slint::{ComponentHandle, Model as _, Timer, TimerMode};
use std::{
    cell::Cell,
    sync::atomic::Ordering,
    time::Duration,
};

/// How long after the press the recipe runs. Long enough for the press to finish, as the
/// palette's own delay is.
const RUN_DELAY: Duration = Duration::from_millis(20);

/// How many timer ticks (300 ms each) a recipe awaiting work or an unsaved-changes answer has
/// to meet its goal before the button offers Skip step.
/// A late result still completes the step by itself.
const SETTLE_TICKS: u32 = 10;

/// How many ticks any other recipe gets: its callbacks have finished by the time it returns, so
/// a goal that is not met after a moment will not be met by waiting.
const QUICK_TICKS: u32 = 2;

/// How many ticks a recipe that solves waits for an already running solve to finish before it
/// runs anyway (and so says why it cannot): a Deep Solve or Optimize may run for long.
const BUSY_WAIT_TICKS: u32 = 100;

/// What one press of Next (a run of a recipe) belongs to: the press itself, the guide step it
/// was made on and the document it edits. Everything the run does later, the delayed start, the
/// wait for a solve and the pick recipe's timer, acts only while this still describes the
/// world.
#[derive(Clone, Debug, PartialEq, Eq)]
struct RunScope {
    /// Counts the presses (and the ends of runs): a newer press or a cancel makes it stale.
    serial: u64,
    guide_id: String,
    step: i32,
    /// `EditorState::design_epoch` the run edits; `None` when it could not be read.
    epoch: Option<u64>,
}

impl RunScope {
    /// Whether a run begun under `self` may still act when the world is `now` (`None`: no
    /// guide is open). An epoch that cannot be read on either side does not stop the run.
    fn holds(&self, now: Option<&Self>) -> bool {
        now.is_some_and(|now| {
            self.serial == now.serial
                && self.guide_id == now.guide_id
                && self.step == now.step
                && match (self.epoch, now.epoch) {
                    (Some(then), Some(now)) => then == now,
                    _ => true,
                }
        })
    }
}

/// A recipe held back until the editor is ready for its command.
struct Pending {
    /// The press it belongs to: a learner who moved on drops it.
    serial: u64,
    /// The tier-table row picked at the press: a learner who picked another row moved on too.
    row: i32,
    recipe: Perform,
}

/// The tier-table row the learner has picked. A held-back recipe does not outlive a change of
/// it (the recipe picks the row it edits itself, once it runs).
fn picked_row(ui: &MainWindow) -> i32 {
    ui.global::<EditorModel>().get_selected_tier_index()
}

struct TickLimit(u32);

impl Default for TickLimit {
    fn default() -> Self {
        Self(QUICK_TICKS)
    }
}

crate::gui::window_local::window_local! {
    /// Timer ticks since the recipe ran (or, while one is pending, since it was held back).
    static TICKS: u32, holds: |_| false;

    /// How many ticks the running recipe may take.
    static TICK_LIMIT: TickLimit, holds: |_| false;

    /// The recipe waiting for a running solve to finish.
    static PENDING: Option<Pending>, holds: |_| false;

    /// The delayed start of the recipe, kept alive until the next press replaces it.
    static RUN_TIMER: Option<Timer>, holds: |_| false;

    /// The run in progress, if any: what the ticks and the timers check themselves against.
    static RUNNING: Option<RunScope>, holds: |_| false;
}

thread_local! {
    /// The press counter behind [`RunScope::serial`].
    static SERIAL: Cell<u64> = const { Cell::new(0) };
}

/// Stops both timers without dropping them (a timer may be running its own callback).
fn stop_timers() {
    RUN_TIMER.with(|timer| {
        if let Some(timer) = timer {
            timer.stop();
        }
    });
    pick_recipe::end();
}

/// Ends the run in progress: its timers stop, the pick mode a recipe switched on goes off
/// again, a held-back recipe is dropped and every closure that captured its serial finds itself
/// stale.
fn finish_run() {
    stop_timers();
    compare_command::clear();
    solve_command::clear();
    SERIAL.set(SERIAL.get().wrapping_add(1));
    PENDING.set(None);
    TICKS.set(0);
    RUNNING.set(None);
}

/// Starts a run on step `step` of `guide_id` at document epoch `epoch`, ending any earlier run.
fn begin_run(guide_id: &str, step: i32, epoch: Option<u64>) -> RunScope {
    finish_run();
    let scope = RunScope {
        serial: SERIAL.get(),
        guide_id: guide_id.to_owned(),
        step,
        epoch,
    };
    RUNNING.set(Some(scope.clone()));
    scope
}

/// Whether the run `serial` is the one in progress and `now` still is its world.
fn live(serial: u64, now: Option<&RunScope>) -> bool {
    RUNNING.with(|run| {
        run.as_ref()
            .is_some_and(|run| run.serial == serial && run.holds(now))
    })
}

/// The world a run checks itself against: the open guide, its step and the open document.
fn scope_now(ui: &MainWindow) -> Option<RunScope> {
    let model = ui.global::<GuideModel>();
    model.get_open().then(|| RunScope {
        serial: SERIAL.get(),
        guide_id: model.get_guide_id().to_string(),
        step: model.get_step_index(),
        epoch: document_epoch(),
    })
}

/// [`live`] against the world as it is now.
fn run_is_live(ui: &MainWindow, serial: u64) -> bool {
    live(serial, scope_now(ui).as_ref())
}

/// The open document's epoch (another one is another design), when the state can be read.
fn document_epoch() -> Option<u64> {
    let state = runtime::state()?;
    let st = state.try_borrow().ok()?;
    Some(st.design_epoch.load(Ordering::Relaxed))
}

/// The recipe itself may have replaced the document (a new design): the run edits the one it
/// left behind from here on.
fn rebase_epoch() {
    let epoch = document_epoch();
    RUNNING.with_mut(|run| {
        if let Some(run) = run.as_mut().filter(|run| run.epoch.is_some()) {
            run.epoch = epoch;
        }
    });
}

/// Whether `perform` makes a new design, so the document epoch moves by its own doing.
fn replaces_document(perform: &Perform) -> bool {
    match perform {
        Perform::NewDesign { .. } => true,
        Perform::Sequence(parts) => parts.iter().any(replaces_document),
        _ => false,
    }
}

/// Stops the run in progress: a step was entered, the learner cancelled or the guide went.
pub(super) fn cancel(ui: &MainWindow) {
    finish_run();
    ui.global::<GuideModel>().set_perform_busy(false);
}

/// [`cancel`] for a caller without the window: the Slint side has already reset its own state
/// (`GuideModel.reset_perform`), only the Rust side of the run is ended.
pub(super) fn cancel_run() {
    finish_run();
}

/// Ends the recipe and invalidates its outstanding work for the closing window. It forgets the
/// pick mode of a recipe without a call: the window is going.
pub(super) fn release() {
    pick_recipe::forget();
    finish_run();
}

/// Whether `perform` presses Solve.
fn starts_solve(perform: &Perform) -> bool {
    match perform {
        Perform::Command(id) => id == CMD_SOLVE,
        Perform::Sequence(parts) => parts.iter().any(starts_solve),
        _ => false,
    }
}

/// Whether a Solve, Deep Solve or Optimize is running: the palette's own "busy" fact, which
/// refuses Solve.
fn editor_busy(ui: &MainWindow) -> bool {
    !ui.global::<EditorModel>().get_busy_action().is_empty()
}

/// Pin also needs a current preview solve. That cache can lag behind the end of a busy
/// action, or be absent when auto-solve is off. Give it a bounded wait before pressing Pin.
fn wait_for_solver(ui: &MainWindow, recipe: &Perform, waited: u32) -> bool {
    if starts_solve(recipe) && editor_busy(ui) {
        return true;
    }
    if matches!(recipe, Perform::Command(id) if id == CMD_SNAPSHOT) {
        return solve_command::awaiting_editor_picture(ui);
    }
    matches!(recipe, Perform::TierAction(TierAction::PinSolved(_)))
        && (editor_busy(ui) || (waited < SETTLE_TICKS && tier_action::waiting_for_mast()))
}

/// Whether the result arrives after the recipe returns: a solve, the measured Baseline
/// table, a pick on the next frame, or a new design that can ask about unsaved changes.
fn waits_for_result(perform: &Perform) -> bool {
    match perform {
        Perform::NewDesign { .. } | Perform::PickMeetCorner(_) => true,
        Perform::Command(id) => id == CMD_SOLVE || id == CMD_COMPARE,
        Perform::Sequence(parts) => parts.iter().any(waits_for_result),
        _ => false,
    }
}

fn begin_recipe(guide_id: &str, index: i32, epoch: Option<u64>, recipe: &Perform) -> RunScope {
    let scope = begin_run(guide_id, index, epoch);
    TICK_LIMIT.set(TickLimit(if waits_for_result(recipe) {
        SETTLE_TICKS
    } else {
        QUICK_TICKS
    }));
    scope
}

/// `GuideModel.perform(index)`: runs the recipe of step `index` of the running guide.
pub(super) fn start(ui: &MainWindow, index: i32) {
    let model = ui.global::<GuideModel>();
    let guide_id = model.get_guide_id().to_string();
    let recipe = usize::try_from(index)
        .ok()
        .and_then(|at| runtime::step_perform(&guide_id, at));
    let Some(recipe) = recipe else {
        give_up(ui);
        return;
    };
    // A recipe that makes the new design changes the epoch itself, later and after a question
    // the learner answers: the run then does not follow the document.
    let epoch = if replaces_document(&recipe) {
        None
    } else {
        document_epoch()
    };
    let serial = begin_recipe(&guide_id, index, epoch, &recipe).serial;
    let row = picked_row(ui);
    let ui_weak = ui.as_weak();
    let delayed = Timer::default();
    delayed.start(TimerMode::SingleShot, RUN_DELAY, move || {
        let Some(ui) = ui_weak.upgrade() else {
            return;
        };
        // The learner moved on (Back, close, another step, design or row, a newer press) in
        // the meantime: the press no longer applies. A newer press owns the busy flag.
        if !run_is_live(&ui, serial) || picked_row(&ui) != row {
            if SERIAL.get() == serial {
                finish_run();
                ui.global::<GuideModel>().set_perform_busy(false);
            }
            return;
        }
        // The learner waits for a preceding solve to finish or for a new design to
        // reach the picture. A recipe waits for those same prerequisites.
        if wait_for_solver(&ui, &recipe, 0) {
            PENDING.set(Some(Pending {
                serial,
                row,
                recipe: recipe.clone(),
            }));
            return;
        }
        run(&ui, &recipe);
    });
    RUN_TIMER.set(Some(delayed));
}

/// Runs `recipe` now and checks the goal; a refusal is a toast and the button gives up.
fn run(ui: &MainWindow, recipe: &Perform) {
    TICKS.set(0);
    if let Err(message) = execute(ui, recipe) {
        show_toast(ui, &message, MessageKind::Error);
        give_up(ui);
        return;
    }
    rebase_epoch();
    progress::check_now(ui);
    settle_if_done(ui);
}

/// `GuideModel.perform_tick`: the recipe has run, or waits for a running solve, and the goal
/// is not met yet.
pub(super) fn tick(ui: &MainWindow) {
    // Ticks of a run that ended (cancelled, done, superseded) do nothing: they must not give
    // up on, or check, the step the learner is on now.
    let Some(serial) = RUNNING.with(|run| run.as_ref().map(|run| run.serial)) else {
        return;
    };
    if !run_is_live(ui, serial) {
        cancel(ui);
        return;
    }
    progress::check_now(ui);
    if settle_if_done(ui) {
        return;
    }
    if let Some(pending) = PENDING.take() {
        if !run_is_live(ui, pending.serial) {
            return;
        }
        if picked_row(ui) != pending.row {
            cancel(ui);
            return;
        }
        let waited = TICKS.with(|ticks| *ticks) + 1;
        if waited < BUSY_WAIT_TICKS && wait_for_solver(ui, &pending.recipe, waited) {
            TICKS.set(waited);
            PENDING.set(Some(pending));
        } else {
            // Idle now (or waited long enough: running it says why it cannot run).
            run(ui, &pending.recipe);
        }
        return;
    }
    if compare_command::pending(ui) || solve_command::pending() {
        return;
    }
    let ticks = TICKS.with(|ticks| *ticks) + 1;
    TICKS.set(ticks);
    if ticks >= TICK_LIMIT.with(|limit| limit.0) {
        give_up(ui);
    }
}

/// Stops waiting when the step is done. Returns whether it was.
fn settle_if_done(ui: &MainWindow) -> bool {
    let model = ui.global::<GuideModel>();
    let done = model.get_step_done();
    if done {
        model.set_perform_busy(false);
        // The step is done: nothing of this run may act any more, the pick timer included.
        finish_run();
    }
    done
}

/// The recipe did not finish the step: the button stops waiting and offers Skip step.
fn give_up(ui: &MainWindow) {
    compare_command::clear();
    solve_command::clear();
    let model = ui.global::<GuideModel>();
    model.set_perform_busy(false);
    model.set_perform_failed(true);
}

/// Opens the Optimize tab on `view`, as its Search, Tune and Paths segments do.
fn apply_optimize_view(ui: &MainWindow, view: OptimizeView) {
    commands::show_inspector_tab(ui, InspectorTab::Optimize);
    commands::show_optimize_view(ui, view);
}

/// Carries out `perform`.
///
/// # Errors
///
/// A sentence for the learner: the row a recipe names is not in the design, or a palette
/// command cannot run right now. A refused form entry is not an error here: it is reported
/// under its field by the form's own callback, and the step stays open.
fn execute(ui: &MainWindow, perform: &Perform) -> Result<(), String> {
    if matches!(
        perform,
        Perform::AddConcaveTier(_) | Perform::EditConcaveTier { .. }
    ) {
        let draft = ui.global::<TierDraft>();
        concave_draft_ready(
            &draft.get_loaded_concave_snapshot(),
            &draft.get_concave_signature(),
        )?;
    }
    match perform {
        Perform::NewDesign {
            template_index,
            spec,
        } => {
            launch::request_new_design(ui, spec, *template_index);
            Ok(())
        }
        Perform::Tier(entry) => save_tier(ui, entry),
        Perform::TierAction(action) => tier_action::execute(ui, action),
        Perform::AddConcaveTier(tier) => {
            let editor = ui.global::<EditorModel>();
            editor.invoke_add_concave_tier();
            editor.invoke_save_concave_tier(-1, concave_form_data(concave_tier_form_fields(tier)));
            Ok(())
        }
        Perform::EditConcaveTier { tier, change } => edit_concave_tier(ui, tier, change),
        Perform::SelectTier(name) => select_row(ui, name).map(|_| ()),
        Perform::Steps(series) => {
            generate_steps(ui, series);
            Ok(())
        }
        Perform::MirrorTier { tier, suffix } => {
            let row = select_row(ui, tier)?;
            ui.global::<EditorModel>()
                .invoke_mirror_tier_to_other_block(row, suffix.as_str().into());
            Ok(())
        }
        Perform::ClearRelation(tier) => {
            let row = select_row(ui, tier)?;
            ui.global::<RelationModel>().invoke_remove_relation(row);
            Ok(())
        }
        Perform::TierNote { tier, text } => {
            commit_tier_text(ui, select_row(ui, tier)?, text, false)
        }
        Perform::CheaterOffset { tier, text } => {
            commit_tier_text(ui, select_row(ui, tier)?, text, true)
        }
        Perform::Material(name) => apply_material(ui, name),
        Perform::GearIndexOffset(text) => {
            apply_gear_index_offset(ui, text);
            Ok(())
        }
        Perform::Yield { girdle_diameter_mm } => apply_yield(ui, *girdle_diameter_mm),
        Perform::ViewMode(mode) => {
            commands::set_solid_view_mode(ui, *mode);
            Ok(())
        }
        Perform::InspectorTab(tab) => {
            commands::show_inspector_tab(ui, *tab);
            Ok(())
        }
        Perform::OptimizeView(view) => {
            apply_optimize_view(ui, *view);
            Ok(())
        }
        Perform::HistoryView(view) => {
            commands::show_history_view(ui, *view);
            Ok(())
        }
        Perform::PickMeetCorner(tier) => pick_recipe::start(ui, SERIAL.get(), tier),
        Perform::Command(id) if id == CMD_COMPARE => compare_command::execute(ui),
        Perform::Command(id) if id == CMD_SOLVE => solve_command::execute(ui),
        Perform::Command(id) => commands::run_unlocked(ui, id),
        Perform::Sequence(parts) => parts.iter().try_for_each(|part| execute(ui, part)),
    }
}

/// Picks the row called `name` in the tier table (a flat tier, else a concave one) and returns
/// its table position.
fn select_row(ui: &MainWindow, name: &str) -> Result<i32, String> {
    let position = with_design(|design| {
        tier_position(design, name)
            .or_else(|| concave_position(design, name).map(|at| design.tiers.len() + at))
    })?
    .ok_or_else(|| format!("There is no tier called '{}'.", name.trim()))?;
    let row = i32::try_from(position).map_err(|_| "The design has too many tiers.".to_owned())?;
    ui.global::<EditorModel>().set_selected_tier_index(row);
    Ok(row)
}

/// Commits `text` as the note, or with `cheater` as the cheater offset, of the tier in table row
/// `row`; `Err` is the sentence that says why not.
fn commit_tier_text(ui: &MainWindow, row: i32, text: &str, cheater: bool) -> Result<(), String> {
    let model = ui.global::<EditorModel>();
    let identity = usize::try_from(row)
        .ok()
        .and_then(|row| model.get_tier_form_identities().row_data(row))
        .ok_or_else(|| "The tier is not in the design any more.".to_owned())?;
    let answer = if cheater {
        model.invoke_commit_tier_cheater(identity, text.into())
    } else {
        model.invoke_commit_tier_note(identity, text.into())
    };
    if answer.is_empty() {
        Ok(())
    } else {
        Err(answer.to_string())
    }
}

/// Reads the open design.
fn with_design<R>(read: impl FnOnce(&pleochroma_cut_core::Design) -> R) -> Result<R, String> {
    let state = runtime::state().ok_or_else(|| "The editor is not ready yet.".to_owned())?;
    let st = state
        .try_borrow()
        .map_err(|_| "The editor is busy for a moment.".to_owned())?;
    Ok(read(&st.design))
}

/// The Tier form: "+ Add Tier" or the picked row, then the form's commit with the fields
/// `entry` describes.
fn save_tier(ui: &MainWindow, entry: &TierEntry) -> Result<(), String> {
    let save = with_design(|design| resolve_tier(design, entry))??;
    if save.index < 0 {
        // The button that opens the form blank: the new tier goes to the end of the table.
        commands::add_tier(ui);
    } else {
        ui.global::<EditorModel>()
            .set_selected_tier_index(save.index);
    }
    ui.global::<EditorModel>().invoke_save_tier(
        save.index,
        save.angle.into(),
        save.constraint_kind,
        save.constraint_text.into(),
        save.name.into(),
        save.indices.into(),
    );
    Ok(())
}

/// An empty snapshot means the inspector has never mounted. Even a blank draft has
/// a nonempty signature once the inspector has taken its first snapshot.
fn concave_draft_ready(snapshot: &str, current: &str) -> Result<(), String> {
    if !snapshot.is_empty() && current != snapshot {
        return Err("Save or discard the concave tier you are editing first.".to_owned());
    }
    Ok(())
}

/// Select the concave row using its table position, keeping the form's full precision.
fn edit_concave_tier(ui: &MainWindow, tier: &str, change: &ConcaveEntry) -> Result<(), String> {
    let (position, fields) = with_design(|design| {
        resolve_concave(design, tier, change).map(|(at, fields)| (design.tiers.len() + at, fields))
    })??;
    let row = i32::try_from(position).map_err(|_| "The design has too many tiers.".to_owned())?;
    let editor = ui.global::<EditorModel>();
    editor.set_selected_tier_index(row);
    editor.invoke_save_concave_tier(row, concave_form_data(fields));
    Ok(())
}

/// The concave form's fields as the inspector's draft holds them.
fn concave_form_data(fields: ConcaveTierFormFields) -> ConcaveFormData {
    ConcaveFormData {
        name: fields.name.into(),
        angle_deg: fields.angle_deg.into(),
        indices: fields.indices.into(),
        instructions: fields.instructions.into(),
        tool: fields.tool.into(),
        tool_azimuth_deg: fields.tool_azimuth_deg.into(),
        x: fields.x.into(),
        y: fields.y.into(),
        z: fields.z.into(),
        diameter_ratio: fields.diameter_ratio.into(),
        tool_angle_deg: fields.tool_angle_deg.into(),
        reciprocating: fields.reciprocating,
    }
}

/// The Steps panel's Generate with `series` typed in.
fn generate_steps(ui: &MainWindow, series: &StepSeries) {
    if series.linked {
        ui.global::<RelationModel>()
            .invoke_generate_step_series_linked(
                series.name.as_str().into(),
                series.start.as_str().into(),
                series.step.as_str().into(),
                series.count.to_string().into(),
                series.indices.as_str().into(),
                series.anchor.as_str().into(),
            );
    } else {
        ui.global::<EditorModel>().invoke_generate_step_series(
            series.name.as_str().into(),
            series.start.as_str().into(),
            series.step.as_str().into(),
            series.count.to_string().into(),
            series.indices.as_str().into(),
            series.anchor.as_str().into(),
        );
    }
}

/// The Stone tab: pick `name` in the Material list. The tab applies a pick at once through
/// `EditorModel.material_picked` (the callback this calls), as one undo step.
fn apply_material(ui: &MainWindow, name: &str) -> Result<(), String> {
    let editor = ui.global::<EditorModel>();
    let options = editor.get_material_combo_options();
    let wanted = name.trim();
    let index = (0..options.row_count())
        .find(|&at| {
            options
                .row_data(at)
                .is_some_and(|option| option.trim().eq_ignore_ascii_case(wanted))
        })
        .and_then(|at| i32::try_from(at).ok())
        .ok_or_else(|| format!("'{wanted}' is not in the Material list."))?;
    editor.invoke_material_picked(index);
    Ok(())
}

/// The Preform tab: type the Girdle Width and press Enter (it applies on its own). A refused
/// width is the error, so the lesson step stops.
fn apply_yield(ui: &MainWindow, girdle_diameter_mm: f64) -> Result<(), String> {
    let answer = ui
        .global::<EditorModel>()
        .invoke_commit_stone_width(girdle_diameter_mm.to_string().into());
    if answer.is_empty() {
        Ok(())
    } else {
        Err(answer.into())
    }
}

/// Design Settings' Index offset field: type `text` and press Enter (it applies on its own).
fn apply_gear_index_offset(ui: &MainWindow, text: &str) {
    let editor = ui.global::<EditorModel>();
    let refusal = editor.invoke_commit_index_offset(text.into());
    if !refusal.is_empty() {
        show_toast(ui, &refusal, MessageKind::Error);
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
pub(in crate::gui::editor) use tests::{advance_compare_wait, guide_compare_press, guide_compare_cancel};
