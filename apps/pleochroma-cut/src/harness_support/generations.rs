//! Result counters and logs of the UI harnesses: how many solves, plans and frames landed, and
//! what was saved, opened and reported.
//!
//! They only grow and outlive a relaunch. So read the count, or the length of the log, before the
//! action and look only at what came after it. `plan_saves` keeps each saved plan with its
//! document, because a check compares the document with the row in the library.
//!
//! A wait that must see a NEW result reads the counter before its action and compares after
//! (`verdicts::new_generation`): a result that lands between two polling ticks still counts, which
//! a poll for a transient "busy" flag misses.

use crate::harness_effects::{
    DeepSolveEnd, PlanReceipt, PlanState,
    receipts::{PlanContents, PlanReceipts, SaveEnd},
};
use slint::{ComponentHandle, Model};
use std::{
    collections::BTreeMap,
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicI32, AtomicU64, AtomicUsize, Ordering},
    },
};

/// Solves whose result was applied to the window.
static SOLVES_LANDED: AtomicUsize = AtomicUsize::new(0);
/// Rough-planner dispatches and terminal receipts survive window relaunches.
static PLAN_RECEIPTS: PlanReceipts = PlanReceipts::new();
/// How the Deep Solve status on screen ended; `None` while a run goes or none was shown.
static LAST_DEEP_SOLVE_END: Mutex<Option<DeepSolveEnd>> = Mutex::new(None);
struct SaveJournal {
    written: Vec<SavedPlanReceipt>,
    ended: BTreeMap<u64, SaveEnd>,
    held: BTreeMap<u64, Option<SavedPlanReceipt>>,
}

impl SaveJournal {
    fn publish(&mut self, receipt: SavedPlanReceipt) {
        self.ended.insert(receipt.action, SaveEnd::Written);
        self.written.push(receipt);
    }
}

/// Terminal save results and any receipts the harness is holding at delivery.
static PLAN_SAVES: Mutex<SaveJournal> = Mutex::new(SaveJournal {
    written: Vec::new(),
    ended: BTreeMap::new(),
    held: BTreeMap::new(),
});

/// One rough plan as the save that wrote it committed it.
#[derive(Clone, Debug)]
pub struct SavedPlanReceipt {
    /// The save press that asked for this write (see [`last_save_action`]).
    pub action: u64,
    /// The row's id in the library.
    pub plan_id: i64,
    /// The plan's name.
    pub name: String,
    /// The revision: the time the row was written.
    pub revision: i64,
    /// The result list and edit revision captured with the write request.
    pub result_revision: (u64, u64),
    /// The committed plan document.
    pub payload: String,
}

/// How many saves of rough plans were sent off; also the id of the newest one.
static SAVE_ACTIONS: AtomicU64 = AtomicU64::new(0);

/// A press on Save was taken up; returns its id (called by the app).
pub fn note_save_dispatched() -> u64 {
    SAVE_ACTIONS.fetch_add(1, Ordering::AcqRel) + 1
}

/// The id of the newest save the app took up; 0 before the first. A refused press takes none,
/// so a press whose id does not move saves nothing.
#[must_use]
pub fn last_save_action() -> u64 {
    SAVE_ACTIONS.load(Ordering::Acquire)
}

/// The design generation of every replan of the committed design that was asked for, oldest
/// first.
static REPLAN_REQUESTS: Mutex<Vec<u64>> = Mutex::new(Vec::new());

/// A new picture of design generation `generation` was asked for (called by the app).
pub fn note_replan_requested(generation: u64) {
    REPLAN_REQUESTS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(generation);
}

/// The replans asked for after the first `seen`, as the design generation each was for.
#[must_use]
pub fn replan_requests(seen: usize) -> Vec<u64> {
    REPLAN_REQUESTS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .skip(seen)
        .copied()
        .collect()
}

/// A save wrote a rough plan (called by the app).
pub fn note_plan_saved(receipt: SavedPlanReceipt) {
    let mut journal = PLAN_SAVES.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(held) = journal.held.get_mut(&receipt.action) {
        *held = Some(receipt);
    } else {
        journal.publish(receipt);
    }
}

/// A dispatched save was cancelled or failed to write (called by the app).
pub fn note_save_ended(action: u64, end: SaveEnd) {
    PLAN_SAVES
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .ended
        .insert(action, end);
}

/// The terminal answer for this save, when it has been delivered.
#[must_use]
pub fn save_completion(action: u64) -> Option<SaveEnd> {
    PLAN_SAVES
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .ended
        .get(&action)
        .cloned()
}

/// Delays delivery of one successful write's receipt, without delaying its database commit.
pub struct PlanSaveHold(u64);

impl PlanSaveHold {
    /// Whether this write committed and its receipt is held.
    #[must_use]
    pub fn arrived(&self) -> bool {
        PLAN_SAVES
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .held
            .get(&self.0)
            .is_some_and(Option::is_some)
    }
}

impl Drop for PlanSaveHold {
    fn drop(&mut self) {
        let mut journal = PLAN_SAVES.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(Some(receipt)) = journal.held.remove(&self.0) {
            journal.publish(receipt);
        }
    }
}

/// Holds a dispatched action's receipt before it lands. Dropping the hold releases it.
///
/// # Errors
///
/// The action has already ended or someone already holds it.
pub fn hold_plan_save(action: u64) -> Result<PlanSaveHold, &'static str> {
    let mut journal = PLAN_SAVES.lock().unwrap_or_else(PoisonError::into_inner);
    if journal.ended.contains_key(&action) || journal.held.contains_key(&action) {
        return Err("the save receipt has already landed or is already held");
    }
    journal.held.insert(action, None);
    drop(journal);
    Ok(PlanSaveHold(action))
}

/// The rough plans written after the first `seen`, oldest first.
///
/// `plan_saves(0)` lists the plans of the whole process, earlier scenarios included.
#[must_use]
pub fn plan_saves(seen: usize) -> Vec<SavedPlanReceipt> {
    PLAN_SAVES
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .written
        .iter()
        .skip(seen)
        .cloned()
        .collect()
}

/// Traced frames pushed to the viewport.
static FRAMES_LANDED: AtomicUsize = AtomicUsize::new(0);

/// The design generation (`EditorState` session generation) of the newest preview job whose frame
/// landed for the live design. 0 before the first.
static PREVIEW_JOB_LANDED: AtomicU64 = AtomicU64::new(0);

/// How many preview jobs landed a frame for the live design.
static PREVIEW_JOBS_LANDED: AtomicUsize = AtomicUsize::new(0);

/// Every design file the app opened, in order (the receipt of File > Open for the path asked).
static OPENED_DESIGNS: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// A design file was opened and replaced the design (called by the app).
pub fn note_design_opened(path: &std::path::Path) {
    if let Ok(mut opened) = OPENED_DESIGNS.lock() {
        opened.push(path.display().to_string());
    }
}

/// The design files opened so far, oldest first.
#[must_use]
pub fn opened_designs() -> Vec<String> {
    OPENED_DESIGNS
        .lock()
        .map_or_else(|_| Vec::new(), |opened| opened.clone())
}

/// How often the surface finish marks over the picture were placed.
static SURFACE_MARKS_PLACED: AtomicUsize = AtomicUsize::new(0);

/// The surface finish marks were placed anew (called by the app).
pub fn note_surface_marks_placed() {
    SURFACE_MARKS_PLACED.fetch_add(1, Ordering::AcqRel);
}

/// How often the surface finish marks were placed since the start.
#[must_use]
pub fn surface_marks_placed() -> usize {
    SURFACE_MARKS_PLACED.load(Ordering::Acquire)
}

/// A solve result was applied (called by the app).
pub fn note_solve_landed() {
    SOLVES_LANDED.fetch_add(1, Ordering::AcqRel);
}

/// Assigns the id of the plan the app actually sends.
pub fn note_plan_dispatched() -> u64 {
    PLAN_RECEIPTS.dispatch()
}

/// Does one press and captures its dispatch, if the app started a plan during that press.
pub fn capture_plan_dispatch<T>(press: impl FnOnce() -> T) -> (T, Option<u64>) {
    PLAN_RECEIPTS.capture(press)
}

/// Records the terminal outcome of exactly this dispatch (called by the app).
pub fn note_plan_ended(action: u64, receipt: PlanReceipt) {
    PLAN_RECEIPTS.record(action, receipt);
}

/// The terminal outcome of this dispatch, including the identity it published on success.
#[must_use]
pub fn plan_completion(action: u64) -> Option<PlanReceipt> {
    PLAN_RECEIPTS.completion(action)
}

/// The planner's state after one press. Old result rows cannot stand for this action's layouts.
#[must_use]
pub fn planner_plan_state<'a>(
    window: &crate::RoughPlannerWindow,
    action: Option<u64>,
    error: &'a str,
) -> PlanState<'a> {
    let model = window.global::<crate::RoughPlanModel>();
    PLAN_RECEIPTS.state(action, model.get_running(), error, || {
        (
            crate::gui::harness_plan_identity(window),
            model.get_results().row_count(),
        )
    })
}

/// The actual plan shown now, before sending a save.
#[must_use]
pub fn planner_plan_contents() -> Option<PlanContents> {
    crate::gui::harness_plan_contents()
}

/// Called by the app. `None`: a run started, or the design it belonged to was replaced.
pub fn note_deep_solve(end: Option<DeepSolveEnd>) {
    *LAST_DEEP_SOLVE_END
        .lock()
        .unwrap_or_else(PoisonError::into_inner) = end;
}

/// How the Deep Solve run whose status is shown ended; `None` while a run goes or before any.
#[must_use]
pub fn last_deep_solve_end() -> Option<DeepSolveEnd> {
    *LAST_DEEP_SOLVE_END
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
}

/// A traced frame was pushed to the viewport (called by the app).
pub fn note_frame_landed() {
    FRAMES_LANDED.fetch_add(1, Ordering::AcqRel);
}

/// A solid-preview (replan) frame of design generation `generation` landed for the live design
/// (called by the app).
pub fn note_preview_job_landed(generation: u64) {
    PREVIEW_JOB_LANDED.store(generation, Ordering::Release);
    PREVIEW_JOBS_LANDED.fetch_add(1, Ordering::AcqRel);
}

/// How many preview jobs have landed a frame for the live design.
#[must_use]
pub fn preview_jobs_landed() -> usize {
    PREVIEW_JOBS_LANDED.load(Ordering::Acquire)
}

/// The design generation the newest landed preview job carried.
///
/// A replan
/// row compares it with [`crate::harness_support::editor_generation`] after its action, so a
/// frame of an older job cannot stand for the replan the action started.
#[must_use]
pub fn preview_job_generation() -> u64 {
    PREVIEW_JOB_LANDED.load(Ordering::Acquire)
}

/// The number of solve results applied so far.
#[must_use]
pub fn solve_generation() -> usize {
    SOLVES_LANDED.load(Ordering::Acquire)
}

/// The number of traced frames pushed to the viewport so far.
#[must_use]
pub fn render_generation() -> usize {
    FRAMES_LANDED.load(Ordering::Acquire)
}

/// The number of the last search whose list the library showed; 0 before the first.
static SEARCH_LANDED: AtomicI32 = AtomicI32::new(0);

/// The library showed the list of search number `request` (called by the app).
pub fn note_search_landed(request: i32) {
    SEARCH_LANDED.store(request, Ordering::Release);
}

/// The number of the search whose list the library showed last (`LibraryModel.local_search_request`
/// at that moment).
#[must_use]
pub fn search_landed() -> i32 {
    SEARCH_LANDED.load(Ordering::Acquire)
}

/// Every UI event the app reported for a tutorial, oldest first, whether or not one was open.
static TUTORIAL_EVENTS: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// The app reported UI event `name` for a tutorial (called by the app).
pub fn note_tutorial_event(name: &str) {
    TUTORIAL_EVENTS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(name.to_owned());
}

/// The UI events reported so far, oldest first.
#[must_use]
pub fn tutorial_events() -> Vec<String> {
    TUTORIAL_EVENTS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

/// How often the app has reported the UI event `name`.
///
/// It counts events raised in Rust (`gui::tutorial_events::raise`); an event a Slint component
/// sends to `GuideModel.event` itself is not in the list.
#[must_use]
pub fn tutorial_event_count(name: &str) -> usize {
    TUTORIAL_EVENTS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .filter(|seen| seen.as_str() == name)
        .count()
}

#[cfg(test)]
mod tests {
    use super::{
        SavedPlanReceipt, note_plan_saved, note_tutorial_event, plan_saves, tutorial_event_count,
    };

    #[test]
    fn a_mark_shows_only_the_plans_saved_after_it() {
        const FIRST: &str = "generations test one";
        const SECOND: &str = "generations test two";
        let save = |plan_id: i64, name: &str, payload: &str| {
            note_plan_saved(SavedPlanReceipt {
                action: 0,
                plan_id,
                name: name.into(),
                revision: 1,
                result_revision: (1, 0),
                payload: payload.into(),
            });
        };
        // Other tests of the process may save plans, so the entries are searched by name.
        let documents = |seen: usize, name: &str| -> Vec<String> {
            plan_saves(seen)
                .into_iter()
                .filter(|saved| saved.name == name)
                .map(|saved| saved.payload)
                .collect()
        };

        save(1, FIRST, "{\"a\":1}");
        let seen = plan_saves(0).len();
        save(2, SECOND, "{\"b\":2}");

        assert_eq!(documents(seen, FIRST), [] as [String; 0]);
        assert_eq!(documents(seen, SECOND), ["{\"b\":2}"]);
        assert_eq!(documents(0, FIRST), ["{\"a\":1}"]);
        assert_eq!(documents(0, SECOND), ["{\"b\":2}"]);
        assert!(plan_saves(usize::MAX).is_empty());
    }

    #[test]
    fn the_count_answers_for_one_event_name() {
        assert_eq!(tutorial_event_count("count-test-a"), 0);
        note_tutorial_event("count-test-a");
        note_tutorial_event("count-test-b");
        note_tutorial_event("count-test-a");
        assert_eq!(tutorial_event_count("count-test-a"), 2);
        assert_eq!(tutorial_event_count("count-test-b"), 1);
        assert_eq!(tutorial_event_count("count-test"), 0);
    }
}
