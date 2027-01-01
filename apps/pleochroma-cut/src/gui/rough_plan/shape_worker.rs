//! Live geometry of the edited rough on a background thread: volume, weight check, the
//! mesh the view draws and the volume the selected cut removes.
//!
//! Every model change submits a request with a mark of its own; an answer whose mark a newer
//! request has withdrawn is dropped. The worker keeps only the latest request. The evaluation
//! itself is `pleochroma_cut_core::rough_plan::readout`; this module keeps the mark, the debounce
//! and the window glue.

use super::{
    host::{Host, on_host},
    view,
};
use crate::{
    RoughPlanModel, RoughPlannerWindow,
    gui::{
        background::{Asked, Question},
        latest_worker::LatestWorker,
        thread_start::refusal_sentence,
    },
};
use pleochroma::geometry::stone_metrics::SolidMesh;
#[cfg(test)]
pub(super) use pleochroma_cut_core::rough_plan::readout::centred_mesh;
use pleochroma_cut_core::rough_plan::{
    RoughBase, RoughMeasure, RoughModel, ShapeError,
    readout::{self, Readout, ReadoutRequest},
};
use pleochroma_editor::rough_planner::{
    base::ImpossibleModel,
    texts::{
        INTERNAL_ERROR_TEXT, format_weight_check, model_text, removed_text, weight_check_lines,
    },
};
use slint::{ComponentHandle, Model, Timer, TimerMode, Weak};
use std::{
    cell::RefCell,
    collections::BTreeSet,
    rc::Rc,
    sync::Arc,
    time::Duration,
};

/// How long a pebble edit waits for the next one before its (slow) evaluation starts.
const PEBBLE_DEBOUNCE: Duration = Duration::from_millis(60);

/// What is asked of the worker.
#[derive(Debug, Clone)]
pub(super) struct ShapeAsk {
    /// The model to evaluate.
    pub(super) model: RoughModel,
    /// The material's specific gravity (0 when no material is picked).
    pub(super) specific_gravity: f64,
    /// The material's name for the readout ("" when no material is picked).
    pub(super) material_name: String,
    /// The weighed carat to check against.
    pub(super) weighed_ct: Option<f64>,
    /// The cut whose removed volume is wanted.
    pub(super) selected_cut: Option<usize>,
}

impl ShapeAsk {
    /// Whether `other` asks for the same evaluation.
    fn same_inputs(&self, other: &Self) -> bool {
        self.readout_request().same_inputs(&other.readout_request())
            && self.material_name == other.material_name
    }

    /// What the core readout evaluates for this request (the material's name stays here: it is
    /// text only).
    fn readout_request(&self) -> ReadoutRequest {
        ReadoutRequest {
            model: self.model.clone(),
            specific_gravity: self.specific_gravity,
            weighed_ct: self.weighed_ct,
            selected_cut: self.selected_cut,
        }
    }
}

/// A request with the mark of its question.
struct ShapeRequest {
    /// Whether the answer is still wanted when it arrives.
    asked: Asked,
    /// What to evaluate.
    ask: ShapeAsk,
}

/// The latest measurement and the request it answers.
#[derive(Clone)]
pub(super) struct Measured {
    /// The measured solid.
    pub(super) measure: RoughMeasure,
    /// The mark of the request: the measurement is current while it is wanted.
    pub(super) asked: Asked,
}

/// What became of a request for figures.
pub(super) enum Submitted {
    /// It is under way (for a pebble after the short wait).
    Sent,
    /// It asks for exactly what the last one did.
    Repeat,
    /// The thread could not be started; the cause.
    Refused {
        /// The mark of the request that was not sent.
        asked: Asked,
        /// Why the thread could not be started.
        error: String,
    },
}

/// A finished evaluation of a valid model.
#[derive(Debug)]
pub(super) struct ShapeOutput {
    /// The measured solid.
    pub(super) measure: RoughMeasure,
    /// The solid's mesh in the centred frame (bounding-box centre at the origin, mm). The
    /// same allocation is handed on for every request that only changes what is shown
    /// about the model, so the view can tell an unchanged solid by identity.
    pub(super) mesh: Arc<SolidMesh>,
    /// The inclusion shells, clipped by the cuts, in the same centred frame: a layer of its
    /// own that the view draws see-through over the rough and never picks (empty without
    /// inclusions).
    pub(super) inclusions: Arc<SolidMesh>,
    /// The cut the request asked about (the row the removed volume belongs to).
    pub(super) selected_cut: Option<usize>,
    /// Volume the `selected_cut` removes, in mm^3.
    pub(super) removed_mm3: Option<f64>,
    /// "Model 257 mm³ · 3.40 ct (Quartz, SG 2.65)".
    pub(super) model_text: String,
    /// The weight check sentence ("" without a weighed carat).
    pub(super) check_text: String,
    /// 0 none, 1 matches, 2 close, 3 check the model.
    pub(super) check_level: i32,
    /// The material's specific gravity (for the removed-volume text).
    pub(super) specific_gravity: f64,
}

/// Why a request has no figures.
#[derive(Debug)]
pub(super) enum ShapeFailure {
    /// The model could not produce a usable solid.
    Invalid(ShapeError),
    /// The evaluation itself went wrong (the worker panicked on the request).
    Internal,
    /// The worker's thread could not be started; the cause.
    NotStarted(String),
}

impl ShapeFailure {
    /// The sentence shown as the model error.
    fn message(&self) -> String {
        match self {
            Self::Invalid(error) => error.to_string(),
            Self::Internal => INTERNAL_ERROR_TEXT.to_string(),
            Self::NotStarted(error) => format!(
                "{} Edit the model to try again.",
                refusal_sentence("The rough could not be measured", error)
            ),
        }
    }

    /// What the failure says about `model` itself: only an invalid model is remembered, a
    /// worker that failed says nothing about it.
    fn impossible(&self, model: &RoughModel) -> Option<ImpossibleModel> {
        match self {
            Self::Invalid(error) => Some(ImpossibleModel::new(model.clone(), error.to_string())),
            Self::Internal | Self::NotStarted(_) => None,
        }
    }

    /// The cut row the failure belongs to, if it names one.
    const fn row(&self) -> Option<usize> {
        match self {
            Self::Invalid(error) => error_row(error),
            Self::Internal | Self::NotStarted(_) => None,
        }
    }
}

/// The worker's answer to one request.
pub(super) struct ShapeResult {
    /// The mark of the request this answers.
    pub(super) asked: Asked,
    /// The evaluation, or why there is none.
    pub(super) outcome: Result<ShapeOutput, ShapeFailure>,
}

/// Evaluates `request`, reusing `previous`'s readout when it describes the same model.
/// Returns the answer and the readout to keep for the next request (none when the model is
/// invalid). Pure: no window, no session.
fn evaluate_reusing(
    request: &ShapeRequest,
    previous: Option<&Readout>,
) -> (ShapeResult, Option<Readout>) {
    let ask = &request.ask;
    match readout::evaluate(&ask.readout_request(), previous) {
        Ok(found) => {
            let (check_text, check_level) = format_weight_check(
                found.measure.volume_mm3,
                ask.specific_gravity,
                ask.weighed_ct,
            );
            let output = ShapeOutput {
                model_text: model_text(
                    &found.measure,
                    ask.specific_gravity,
                    &ask.material_name,
                ),
                measure: found.measure,
                mesh: Arc::clone(&found.mesh),
                inclusions: Arc::clone(&found.inclusions),
                selected_cut: found.selected_cut,
                removed_mm3: found.removed_mm3,
                check_text,
                check_level,
                specific_gravity: ask.specific_gravity,
            };
            let result = ShapeResult {
                asked: request.asked.clone(),
                outcome: Ok(output),
            };
            (result, Some(found))
        }
        Err(error) => {
            let result = ShapeResult {
                asked: request.asked.clone(),
                outcome: Err(ShapeFailure::Invalid(error)),
            };
            (result, None)
        }
    }
}

/// The background thread, its request mailbox and the pebble debounce.
pub(super) struct ShapeWorker {
    worker: Rc<LatestWorker<ShapeRequest>>,
    debounce: Timer,
    pending: Rc<RefCell<Option<ShapeRequest>>>,
    last: Rc<RefCell<Option<ShapeAsk>>>,
    question: Question,
}

impl ShapeWorker {
    /// Starts the thread; its results are applied on `window`'s UI thread.
    ///
    /// Should an evaluation panic, the request it was working on is answered with an
    /// internal-error result, so the window shows a message instead of stale figures.
    #[must_use]
    pub(super) fn new(window: Weak<RoughPlannerWindow>) -> Self {
        let failed_window = window.clone();
        let mut kept: Option<Readout> = None;
        let worker = LatestWorker::new(
            "rough-shape",
            |request: &ShapeRequest| request.asked.clone(),
            move |request: ShapeRequest, _| {
                let (result, solid) = evaluate_reusing(&request, kept.as_ref());
                kept = solid;
                let _ = window.upgrade_in_event_loop(move |_window| {
                    on_host(|host| apply_result(host, result));
                });
            },
            move |asked: Asked, _| {
                let _ = failed_window.upgrade_in_event_loop(move |_window| {
                    on_host(|host| apply_internal_failure(host, asked));
                });
            },
        );
        Self::with_worker(worker)
    }

    /// The worker's mailbox with an empty debounce and no question asked.
    fn with_worker(worker: LatestWorker<ShapeRequest>) -> Self {
        Self {
            worker: Rc::new(worker),
            debounce: Timer::default(),
            pending: Rc::new(RefCell::new(None)),
            last: Rc::new(RefCell::new(None)),
            question: Question::default(),
        }
    }

    /// A worker whose thread is always refused.
    #[cfg(test)]
    #[must_use]
    pub(super) fn refusing() -> Self {
        Self::with_worker(LatestWorker::without_thread())
    }

    /// The mark of the newest request.
    #[cfg(test)]
    #[must_use]
    pub(super) fn newest_asked(&self) -> Asked {
        self.question.current()
    }

    /// Sends `ask` unless it asks for exactly what the previous one did. A request that is
    /// sent withdraws the mark of every earlier one at once.
    ///
    /// A pebble waits [`PEBBLE_DEBOUNCE`] for a further edit first; a refusal after that wait
    /// is shown by [`apply_not_started`].
    pub(super) fn submit_changed(&self, ask: ShapeAsk) -> Submitted {
        if self
            .last
            .borrow()
            .as_ref()
            .is_some_and(|last| last.same_inputs(&ask))
        {
            return Submitted::Repeat;
        }
        *self.last.borrow_mut() = Some(ask.clone());
        let pebble = matches!(ask.model.base, RoughBase::Pebble { .. });
        let request = ShapeRequest {
            asked: self.question.ask(),
            ask,
        };
        if !pebble {
            self.pending.borrow_mut().take();
            self.debounce.stop();
            return send(&self.worker, &self.last, request);
        }
        *self.pending.borrow_mut() = Some(request);
        let pending = Rc::clone(&self.pending);
        let worker = Rc::clone(&self.worker);
        let last = Rc::clone(&self.last);
        self.debounce
            .start(TimerMode::SingleShot, PEBBLE_DEBOUNCE, move || {
                let request = pending.borrow_mut().take();
                if let Some(request) = request
                    && let Submitted::Refused { asked, error } = send(&worker, &last, request)
                {
                    on_host(|host| apply_not_started(host, asked, error));
                }
            });
        Submitted::Sent
    }

    /// Forgets the last request, so the next [`ShapeWorker::submit_changed`] always
    /// sends, withdraws its mark and drops a debounced one that has not been sent yet.
    pub(super) fn invalidate(&self) {
        self.question.withdraw();
        self.last.borrow_mut().take();
        self.pending.borrow_mut().take();
        self.debounce.stop();
    }

    /// Forgets only the last request, so the same inputs can be submitted again. A
    /// debounced request that has not been sent yet stays queued.
    fn forget_last(&self) {
        self.last.borrow_mut().take();
    }
}

/// Hands `request` to the thread. A refusal forgets `last`, so the same inputs are asked for
/// again.
fn send(
    worker: &LatestWorker<ShapeRequest>,
    last: &RefCell<Option<ShapeAsk>>,
    request: ShapeRequest,
) -> Submitted {
    match worker.submit(request) {
        Ok(_) => Submitted::Sent,
        Err(refused) => {
            last.borrow_mut().take();
            Submitted::Refused {
                asked: refused.request.asked,
                error: refused.error.to_string(),
            }
        }
    }
}

/// The row a shape error belongs to, if it names a cut.
#[must_use]
const fn error_row(error: &ShapeError) -> Option<usize> {
    match *error {
        ShapeError::CutNotForBase { index }
        | ShapeError::BadFaces { index }
        | ShapeError::BadSetback { index, .. }
        | ShapeError::BadNormal { index }
        | ShapeError::BadDepth { index, .. } => Some(index),
        ShapeError::NonPositiveSize
        | ShapeError::TooLarge
        | ShapeError::NothingLeft
        | ShapeError::Incomplete(_)
        | ShapeError::OutlineUnavailable
        | ShapeError::BadInset { .. }
        // An inclusion index, not a cut row: the error shows on the model line.
        | ShapeError::Inclusion { .. } => None,
    }
}

/// What the cut rows show after an evaluation.
struct RowNotes {
    /// The row of the cut the error names.
    error_row: Option<usize>,
    /// The error's text.
    error: String,
    /// The row of the selected cut and its removed-volume line.
    removed: Option<(usize, String)>,
}

/// Writes the error and removed-volume lines into the cut rows, leaving alone the rows
/// whose own fields hold text that is not a number (their message is the live one).
fn set_row_notes(model: &RoughPlanModel<'_>, notes: &RowNotes, typing_errors: &BTreeSet<usize>) {
    let rows = model.get_cuts();
    for index in 0..rows.row_count() {
        let Some(mut row) = rows.row_data(index) else {
            continue;
        };
        let error = if notes.error_row == Some(index) {
            notes.error.as_str()
        } else {
            ""
        };
        let removed = notes
            .removed
            .as_ref()
            .filter(|(at, _)| *at == index)
            .map_or("", |(_, text)| text.as_str());
        let error_changed = !typing_errors.contains(&index) && row.error.as_str() != error;
        if error_changed || row.removed_text.as_str() != removed {
            if error_changed {
                row.error = error.into();
            }
            row.removed_text = removed.into();
            rows.set_row_data(index, row);
        }
    }
}

/// Shows the weight check of the weighed carat field in the window.
///
/// Only text typed over the model's own carat is checked: the carat the window wrote itself
/// (which reads "0.00" for a tiny rough) is a display, not a weighing.
pub(super) fn set_weight_check(
    host: &Rc<Host>,
    model: &RoughPlanModel<'_>,
    check_text: String,
    check_level: i32,
) {
    let typed = super::carat::typed_text(host);
    let (text, level) = weight_check_lines(&typed, check_text, check_level);
    model.set_weight_check_text(text.into());
    model.set_weight_check_level(level);
}

/// Whether no newer request has withdrawn the one `result` answers.
fn is_wanted(result: &ShapeResult) -> bool {
    result.asked.still_wanted()
}

/// Applies a finished evaluation on the UI thread: stores the mesh and measurement in
/// the session, fills the readout and the row notes, and tells the view.
fn apply_result(host: &Rc<Host>, result: ShapeResult) {
    if !is_wanted(&result) {
        return;
    }
    let typing_errors: BTreeSet<usize> = host
        .session
        .borrow()
        .bad_fields
        .keys()
        .map(|&(row, _)| row)
        .collect();
    let model = host.window.global::<RoughPlanModel>();
    match result.outcome {
        Ok(output) => {
            // The removed volume belongs to the cut the request asked about, which is not
            // necessarily the row that is selected by the time the result arrives.
            let removed = output
                .removed_mm3
                .zip(output.selected_cut)
                .map(|(mm3, row)| (row, removed_text(mm3, output.specific_gravity)));
            super::carat::show(host, &model, &output);
            {
                let mut session = host.session.borrow_mut();
                session.model_mesh = Some(output.mesh);
                session.model_inclusions = output.inclusions;
                session.model_measure = Some(Measured {
                    measure: output.measure,
                    asked: result.asked,
                });
                session.impossible = None;
            }
            model.set_model_text(output.model_text.into());
            model.set_model_error("".into());
            let notes = RowNotes {
                error_row: None,
                error: String::new(),
                removed,
            };
            set_row_notes(&model, &notes, &typing_errors);
        }
        Err(failure) => {
            {
                let mut session = host.session.borrow_mut();
                session.model_mesh = None;
                session.model_inclusions = Arc::default();
                session.model_measure = None;
                session.fit_pending = false;
                if let Some(found) = failure.impossible(&session.history.model) {
                    session.impossible = Some(found);
                }
            }
            model.set_model_text("".into());
            set_weight_check(host, &model, String::new(), 0);
            let text = failure.message();
            model.set_model_error(text.clone().into());
            let notes = RowNotes {
                error_row: failure.row(),
                error: text,
                removed: None,
            };
            set_row_notes(&model, &notes, &typing_errors);
        }
    }
    view::model_changed(host);
    super::steps::refresh(host);
    // A Fit to Weight that waited for this measurement runs against it now.
    let fit = super::carat::take_pending_fit(&mut host.session.borrow_mut());
    if fit {
        super::carat::fit_to_weight(host);
    }
}

/// Evaluates the session's model on the calling thread and applies the answer, as the worker's
/// would be applied: in a unit test the worker's answer does not land.
#[cfg(test)]
pub(super) fn answer_now(host: &Rc<Host>) {
    let inputs = super::editing::read_inputs(host);
    let model = host.session.borrow().history.model.clone();
    if pleochroma_editor::rough_planner::base::is_blank(&model) {
        return;
    }
    let request = ShapeRequest {
        asked: host.shape.question.ask(),
        ask: ShapeAsk {
            model,
            specific_gravity: inputs.specific_gravity,
            material_name: inputs.material_name,
            weighed_ct: inputs.weighed_ct,
            selected_cut: inputs.selected_cut,
        },
    };
    let (result, _) = evaluate_reusing(&request, None);
    apply_result(host, result);
}

/// The worker panics on the request for the model as it is now, on the calling thread.
#[cfg(test)]
pub(super) fn fail_now(host: &Rc<Host>) {
    let asked = host.shape.question.ask();
    apply_internal_failure(host, asked);
}

/// The worker panicked on the request marked `asked`: shows the internal-error message
/// for it (when it is still wanted) and lets the same inputs be submitted again.
fn apply_internal_failure(host: &Rc<Host>, asked: Asked) {
    if asked.still_wanted() {
        host.shape.forget_last();
    }
    let result = ShapeResult {
        asked,
        outcome: Err(ShapeFailure::Internal),
    };
    apply_result(host, result);
}

/// The thread for the request marked `asked` could not be started: shows why, like any other
/// failed measurement (when the request is still wanted).
pub(super) fn apply_not_started(host: &Rc<Host>, asked: Asked, error: String) {
    let result = ShapeResult {
        asked,
        outcome: Err(ShapeFailure::NotStarted(error)),
    };
    apply_result(host, result);
}

/// A cut row became the selected one: asks for the figures again, so the "removes ..."
/// line moves to that row. The request differs from the last only in the selected cut, so
/// it is not dropped as a repeat.
pub(super) fn selected_cut_changed(host: &Rc<Host>) {
    super::editing::after_change(host);
}

/// Clears everything the worker fills, for a model that has no size yet.
pub(super) fn show_blank(host: &Rc<Host>) {
    {
        let mut session = host.session.borrow_mut();
        session.model_mesh = None;
        session.model_inclusions = Arc::default();
        session.model_measure = None;
        session.fit_pending = false;
    }
    let model = host.window.global::<RoughPlanModel>();
    model.set_model_text("".into());
    set_weight_check(host, &model, String::new(), 0);
    model.set_model_error("".into());
    let notes = RowNotes {
        error_row: None,
        error: String::new(),
        removed: None,
    };
    let typing_errors: BTreeSet<usize> = host
        .session
        .borrow()
        .bad_fields
        .keys()
        .map(|&(row, _)| row)
        .collect();
    set_row_notes(&model, &notes, &typing_errors);
    view::model_changed(host);
    super::steps::refresh(host);
}

#[cfg(test)]
mod tests;
