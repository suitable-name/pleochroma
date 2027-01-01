//! What a planner run, a plan save and a Deep Solve must leave behind to count.
//!
//! An old result list, an old saved plan or a closed question proves nothing: a plan counts
//! only with the end of the run that the request started, a save only with a write under the
//! asked name made since the request, read back from the library.

use std::{
    collections::BTreeMap,
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
};

/// Whether the library list shows the `wanted` designs a relaunch stored; never for a relaunch
/// that stored none.
#[must_use]
pub fn library_listed(status: &str, rows: usize, wanted: usize) -> bool {
    wanted > 0 && rows >= wanted && status.starts_with("Library loaded:")
}

/// How a rough-planner run ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlanEnd {
    /// The run finished and its result rows were shown.
    Finished,
    /// The run was cancelled.
    Cancelled,
    /// The run failed.
    Failed,
}

/// The outcome of one plan dispatch and the result list it published, when it finished.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlanReceipt {
    /// How this run ended.
    pub end: PlanEnd,
    /// The identity of the list it published.
    pub result_identity: Option<u64>,
}

impl PlanReceipt {
    /// Counts only the layouts still belonging to this run's result.
    #[must_use]
    pub fn shown_layouts(self, current: Option<u64>, layouts: usize) -> usize {
        if current.is_some() && self.result_identity == current { layouts } else { 0 }
    }
}

/// Plan dispatches and terminal receipts, including ones from an earlier window.
pub(crate) struct PlanReceipts {
    actions: AtomicU64,
    ended: Mutex<BTreeMap<u64, PlanReceipt>>,
}

impl PlanReceipts {
    pub(crate) const fn new() -> Self {
        Self {
            actions: AtomicU64::new(0),
            ended: Mutex::new(BTreeMap::new()),
        }
    }

    pub(crate) fn dispatch(&self) -> u64 {
        self.actions.fetch_add(1, Ordering::AcqRel) + 1
    }

    /// The press owns a dispatch only if the app sent exactly one plan during it.
    pub(crate) fn capture<T>(&self, press: impl FnOnce() -> T) -> (T, Option<u64>) {
        let before = self.actions.load(Ordering::Acquire);
        let result = press();
        let action = self.actions.load(Ordering::Acquire);
        (result, (action == before.wrapping_add(1)).then_some(action))
    }

    pub(crate) fn record(&self, action: u64, receipt: PlanReceipt) {
        self.ended
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(action, receipt);
    }

    pub(crate) fn completion(&self, action: u64) -> Option<PlanReceipt> {
        self.ended
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&action)
            .copied()
    }

    /// The state of one press, crediting only the result list its dispatch published.
    pub(crate) fn state<'a>(
        &self,
        action: Option<u64>,
        running: bool,
        error: &'a str,
        shown: impl FnOnce() -> (Option<u64>, usize),
    ) -> PlanState<'a> {
        let receipt = action.and_then(|action| self.completion(action));
        PlanState {
            ended: receipt.map(|receipt| receipt.end),
            running,
            layouts: receipt.map_or(0, |receipt| {
                let (identity, count) = shown();
                receipt.shown_layouts(identity, count)
            }),
            error,
        }
    }
}

/// What the planner shows after a plan request.
#[derive(Clone, Copy, Debug)]
pub struct PlanState<'a> {
    /// The end of this request's run, when its receipt has arrived.
    pub ended: Option<PlanEnd>,
    /// A run is in progress.
    pub running: bool,
    /// Result rows listed (possibly an earlier run's).
    pub layouts: usize,
    /// The planner's error line.
    pub error: &'a str,
}

/// Whether the request has an answer: its run ended, or the planner refused it.
#[must_use]
pub fn plan_settled(state: PlanState<'_>) -> bool {
    !state.running && (state.ended.is_some() || !state.error.trim().is_empty())
}

/// Whether the request's own run finished with layouts and no error.
#[must_use]
pub fn plan_succeeded(state: PlanState<'_>) -> bool {
    !state.running
        && state.ended == Some(PlanEnd::Finished)
        && state.layouts > 0
        && state.error.trim().is_empty()
}

/// The one failure sentence both secondary-window hosts report; `None` when the block was
/// planned.
#[must_use]
pub fn plan_failure(state: PlanState<'_>) -> Option<String> {
    if plan_succeeded(state) {
        return None;
    }
    let error = state.error.trim();
    let detail = if state.running {
        "the planner was still running when the wait expired".to_owned()
    } else if !error.is_empty() {
        format!("the planner reported {error:?}")
    } else {
        match state.ended {
            None => "no run of this request ended".to_owned(),
            Some(PlanEnd::Cancelled) => "the run was cancelled".to_owned(),
            Some(PlanEnd::Failed) => "the run failed".to_owned(),
            Some(PlanEnd::Finished) => "the planner listed no layout and no error".to_owned(),
        }
    };
    Some(format!("the block planned no layout: {detail}"))
}

/// How a Deep Solve run ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeepSolveEnd {
    /// The run finished and its report is shown, whether it accepts the design or not.
    Finished,
    /// The run was cancelled.
    Cancelled,
    /// The run could not be done.
    Failed,
}

/// What the editor shows after a Deep Solve request.
#[derive(Clone, Copy, Debug)]
pub struct DeepSolveState<'a> {
    /// The end of the newest run; `None` while none ended.
    pub ended: Option<DeepSolveEnd>,
    /// A run is in progress.
    pub running: bool,
    /// The status line, which only adds to a failure sentence.
    pub status: &'a str,
}

/// Whether the request has an answer: no run goes, and one ended.
#[must_use]
pub const fn deep_solve_settled(state: DeepSolveState<'_>) -> bool {
    !state.running && state.ended.is_some()
}

/// Why the run is not the demonstrated outcome; `None` when it finished.
#[must_use]
pub fn deep_solve_failure(state: DeepSolveState<'_>) -> Option<String> {
    let lead = if state.running {
        "Deep Solve was still running when the wait expired"
    } else {
        match state.ended {
            None => "no Deep Solve ended",
            Some(DeepSolveEnd::Cancelled) => "Deep Solve was cancelled",
            Some(DeepSolveEnd::Failed) => "Deep Solve could not run",
            Some(DeepSolveEnd::Finished) => return None,
        }
    };
    Some(format!("{lead}: {:?}", state.status))
}

/// The terminal result of a particular dispatched save.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SaveEnd {
    /// The write committed.
    Written,
    /// The user declined to replace the saved plan.
    Cancelled,
    /// The save did not complete.
    Failed(String),
}

/// What the planner shows after a save request.
#[derive(Clone, Copy, Debug)]
pub struct SaveState<'a> {
    /// The names credited to the request.
    pub written: &'a [String],
    /// The name the request saves under.
    pub wanted: &'a str,
    /// A save is still in progress.
    pub saving: bool,
    /// The replace question is open.
    pub overwrite_open: bool,
    /// The name row is open.
    pub name_open: bool,
    /// The planner's error line.
    pub error: &'a str,
}

impl SaveState<'_> {
    fn wrote_wanted(self) -> bool {
        self.written.iter().any(|name| name == self.wanted)
    }
}

/// Whether the save request has an answer: its plan was written, or an error came.
#[must_use]
pub fn save_settled(state: SaveState<'_>) -> bool {
    !state.saving && !state.overwrite_open && (state.wrote_wanted() || !state.error.trim().is_empty())
}

/// The one failure sentence both secondary-window hosts report; `None` when the plan was
/// written.
#[must_use]
pub fn save_failure(state: SaveState<'_>) -> Option<String> {
    let error = state.error.trim();
    let detail = if state.saving {
        "the planner was still saving".to_owned()
    } else if state.overwrite_open {
        "the replace question stayed open".to_owned()
    } else if !error.is_empty() {
        format!("the planner reported {error:?}")
    } else if state.name_open {
        "the name row stayed open".to_owned()
    } else if !state.wrote_wanted() {
        format!("no plan called {:?} was written", state.wanted)
    } else {
        return None;
    };
    Some(format!("the plan was not saved: {detail}"))
}

/// The contents shown before a save. Independent of a receipt or the library's stored row.
#[derive(Clone, Debug, PartialEq)]
pub struct PlanContents {
    /// The identity and edit count of the displayed list.
    pub revision: (u64, u64),
    /// The stored rough geometry and crystal orientation.
    pub model: pleochroma_cut_core::rough_plan::RoughModel,
    /// The scan's original rough frame, when present.
    pub source_frame: Option<pleochroma_cut_core::rough_plan::shape::hull::SourceFrame>,
    /// The ordered layouts, including the cut plans and the stones' positions and orientations.
    pub layouts: Vec<pleochroma_cut_core::rough_plan::RoughLayout>,
}

impl PlanContents {
    /// Which part of the stored plan differs from what was on screen.
    #[must_use]
    pub fn stored_problem(
        &self,
        stored: &pleochroma_cut_core::rough_plan::saved::format::LoadedPlan,
    ) -> Option<&'static str> {
        if self.model.orientation != stored.model.orientation {
            Some("the stored plan has another crystal orientation")
        } else if self.model != stored.model || self.source_frame != stored.source_frame {
            Some("the stored plan has another rough geometry or source frame")
        } else if self.layouts != stored.layouts {
            Some("the stored plan has different layouts or stone orientations")
        } else {
            None
        }
    }
}

/// One saved plan: as the save reported it, or as the library holds it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlanRecord<'a> {
    /// The plan's name.
    pub name: &'a str,
    /// The revision: the time the row was written.
    pub revision: i64,
    /// The plan document.
    pub payload: &'a str,
}

/// A write, with the id of the save press that asked for it.
#[derive(Clone, Copy, Debug)]
pub struct ActionWrite<'a> {
    /// The id of the press.
    pub action: u64,
    /// What it wrote.
    pub record: PlanRecord<'a>,
}

/// The write under `wanted` that the save press `action` made; `before` is the plan it was to
/// replace, if any.
///
/// A write of another press, however alike its name and time, is not it, and a replacement
/// that leaves the document as it was proves nothing.
///
/// # Errors
///
/// What is missing, as a sentence.
pub fn write_of_save<'a>(
    action: u64,
    wanted: &str,
    before: Option<PlanRecord<'_>>,
    writes: &[ActionWrite<'a>],
) -> Result<PlanRecord<'a>, String> {
    let mut matching = writes
        .iter()
        .filter(|write| write.action == action && write.record.name == wanted);
    let record = matching
        .next()
        .map(|write| write.record)
        .ok_or_else(|| format!("this save wrote no plan called {wanted:?}"))?;
    if matching.next().is_some() {
        return Err(format!("this save reported multiple writes called {wanted:?}"));
    }
    if let Some(before) = before {
        if same_document(before.payload, record.payload) {
            return Err("the replacement changed nothing".to_owned());
        }
        if record.revision < before.revision {
            return Err("the replacement is older than its previous revision".to_owned());
        }
    }
    Ok(record)
}

/// A new timestamp cannot make an unchanged plan a replacement.
fn same_document(before: &str, after: &str) -> bool {
    if before == after {
        return true;
    }
    let body = |text| {
        let mut fields = toml::from_str::<toml::Table>(text).ok()?;
        fields.remove("created_at");
        Some(fields)
    };
    body(before).zip(body(after)).is_some_and(|(before, after)| before == after)
}

/// What is wrong with the row read back after a save; `None` when it is what was written.
#[must_use]
pub fn saved_row_problem(
    wanted: &str,
    written: PlanRecord<'_>,
    stored: Option<PlanRecord<'_>>,
) -> Option<String> {
    let Some(stored) = stored else {
        return Some("the saved plan is not in the library".to_owned());
    };
    let what = if stored.name != wanted {
        "name"
    } else if stored.revision != written.revision {
        "revision"
    } else if stored.payload != written.payload {
        "payload"
    } else {
        return None;
    };
    Some(format!("the stored plan's {what} is not what was saved"))
}

#[cfg(test)]
mod tests;
