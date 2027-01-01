//! The Retarget dialog's validity check and optical comparison, run off the UI thread.
//!
//! Building a plan is cheap and stays synchronous ([`super::proposal::rebuild_and_push`]).
//! Judging it is not: the check solves the original and the candidate stone, builds their
//! meshes and traces three small optical columns (`pleochroma_editor::retarget::check`).
//! [`begin_check`] hands that to a worker thread and shows `Checking...` meanwhile; the
//! result comes back through [`finish_check`], which drops it when a newer request has
//! superseded it.
//!
//! # State
//!
//! The editor crate owns the logic. This module holds the latest result in the window's
//! [`CHECK`] slot, like [`super::RETARGET_ASYNC`]. The worker sees only the [`CHECK_SERIAL`]
//! atomic: every request bumps it, and a worker whose serial differs stops at its
//! next step.
//!
//! - [`apply_gate`] decides whether Apply may go ahead; the exact checked state
//!   supplies the edit through [`validated_candidate_edit`].
//! - [`candidate_anchors`] gives the compare view the masts to build its candidate with
//!   (a comparison of an invalid change is allowed; one still being checked is not).
//! - [`reset_check`] forgets the slot, for Optimize mode before an option is picked and for
//!   closing the dialog.
//! - [`set_external_check`] fills the slot with the verdict of an Optimize option the search
//!   already judged, so Apply and the comparison treat it like a Shift result.

use crate::gui::messages::MessageKind;
use super::{
    apply_refusal::{ApplyRefusal, HeldInputs, apply_refusal},
    checked_target::CheckedTarget,
    proposal_view::{CheckView, plan_view, push_check_view, push_retarget_view},
    sync_embedded_comparison,
};
use crate::{
    MainWindow, RetargetModel,
    gui::{
        thread_start::{refusal_sentence, start_thread},
        window_local::window_local,
    },
};
use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::{Design, Edit};
use pleochroma_editor::{
    HistoryDesignId, ResultBasis,
    material_lookup::{StoneMaterial, design_stone_material},
    retarget::{
        AnchorChange, GirdleAllowance, RetargetPlan,
        check::{AnalysisResult, CheckInputs, MetricsRequest, RetargetCheck, run_check},
        metrics::RetargetMetrics,
        validity::{InvalidReason, RetargetValidity},
    },
};
use slint::{ComponentHandle, Timer, TimerMode};
use std::{
    cell::RefCell,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering as AtomicOrdering},
    },
    time::Duration,
};

/// Bumped by every request and every reset. The worker reads it to learn it was superseded.
/// Counts for the process; a release raises it, so a worker of a closed window stops.
pub(super) static CHECK_SERIAL: AtomicU64 = AtomicU64::new(0);

/// Where the latest request stands.
#[derive(Default)]
enum Progress {
    /// No check is relevant: Optimize mode, the dialog is closed, nothing to apply.
    #[default]
    Idle,
    /// A worker is running.
    Checking,
    /// The worker reported.
    Done(Box<RetargetCheck>),
}

/// [`CHECK`]'s payload.
#[derive(Default)]
struct CheckSlot {
    progress: Progress,
    /// The [`CHECK_SERIAL`] value of the request `progress` belongs to.
    serial: u64,
    /// The design that request was built against.
    at: Option<HistoryDesignId>,
    /// The analysis of the ORIGINAL stone at one design. It does not depend on
    /// the plan, so every slider tick of the same design reuses it.
    analysis: Option<(HistoryDesignId, Arc<AnalysisResult>)>,
    /// The edit the check produced, validated for one design. Validation is a full solve, so
    /// it runs once per check. Cleared whenever `progress` changes.
    validated: Option<PrevalidatedEdit>,
    /// The target material the request was made for. Apply compares the live target with it.
    target: Option<CheckedTarget>,
    /// The exact source design the request ran against; Apply refuses a live design that differs
    /// from it even when the expected identity matches.
    source: Option<Arc<Design>>,
    /// Why the edit of the held check does not validate for one design: kept, so a failed
    /// validation is not solved again on the UI thread by every Apply, preview and comparison.
    /// Cleared whenever `progress` changes.
    refused: Option<(Arc<Design>, String)>,
}

impl CheckSlot {
    /// Records what a request was made for: its serial, design identity, target and the exact
    /// source design. The one place [`begin_check`] and [`set_external_check`] fill them.
    fn bind_request(
        &mut self,
        serial: u64,
        at: HistoryDesignId,
        target: CheckedTarget,
        source: &Arc<Design>,
    ) {
        self.target = Some(target);
        self.source = Some(Arc::clone(source));
        self.serial = serial;
        self.at = Some(at);
        self.refused = None;
    }
}

/// `check` unless it allows Apply without an edit validated on the worker: then a refused
/// check, so the UI thread never has to solve the edit to find out.
fn refuse_unvalidated(check: RetargetCheck, edit: Option<&PrevalidatedEdit>) -> RetargetCheck {
    if edit.is_none() && check.allows_apply() {
        failed_check_with("the edit of this candidate was not validated")
    } else {
        check
    }
}

/// An edit and the exact design it was validated against: the answer is reused only for an
/// equal design.
pub(super) type PrevalidatedEdit = (Arc<Design>, Edit);

/// The edit of `check` against `design`, validated now. Meant for a worker thread: the
/// validation is a solve. `Ok(None)` for a check Apply would refuse anyway,
/// `Ok(Some(..))` for a validated edit, `Err(message)` for a check that allows Apply but whose
/// edit does not validate.
pub(super) fn try_prevalidate(
    check: &RetargetCheck,
    design: &Arc<Design>,
) -> Result<Option<PrevalidatedEdit>, String> {
    if !check.allows_apply() {
        return Ok(None);
    }
    if let Some(message) = injected_fault() {
        return Err(message);
    }
    check
        .validated_edit(design)
        .map(|edit| Some((Arc::clone(design), edit)))
}

/// The fault the UI harness armed for the next validation.
#[cfg(feature = "ui-harness")]
fn injected_fault() -> Option<String> {
    crate::harness_support::take_prevalidation_fault()
        .then(|| "the edit could not be validated (injected)".to_string())
}

/// Without the harness there is nothing to inject.
#[cfg(not(feature = "ui-harness"))]
const fn injected_fault() -> Option<String> {
    None
}

/// The worker's last step: validates the edit with `validate` behind its own panic guard
/// (a validation outside the guard would let a panic leave the
/// dialog on `Checking...`). A check that allowed Apply but whose edit failed or panicked is
/// replaced by a refused one, so Apply is denied and the UI thread never has to solve the edit
/// again just to find out.
fn settle_prevalidation(
    check: RetargetCheck,
    validate: impl FnOnce(&RetargetCheck) -> Result<Option<PrevalidatedEdit>, String>,
) -> (RetargetCheck, Option<PrevalidatedEdit>) {
    let verdict = catch_unwind(AssertUnwindSafe(|| validate(&check)))
        .unwrap_or_else(|_| Err("the check stopped unexpectedly".to_string()));
    match verdict {
        Ok(edit) => (check, edit),
        Err(message) => (failed_check_with(&message), None),
    }
}

window_local! {
    /// The latest request and what the worker said about it.
    static CHECK: CheckSlot, holds: |_| false;
    /// Holds the next worker back until requests stop arriving for [`CHECK_DEBOUNCE`].
    static DEBOUNCE: Timer, holds: |_| false;
}

/// Install a real shared-engine check without creating a Slint window in unit tests.
/// This only supplies the worker result; Apply still performs its production gate.
#[cfg(test)]
pub(super) fn set_check_for_test(at: Option<HistoryDesignId>, check: Option<RetargetCheck>) {
    CHECK.set(CheckSlot {
        at,
        progress: check.map_or(Progress::Idle, |check| Progress::Done(Box::new(check))),
        ..CheckSlot::default()
    });
}

/// [`set_check_for_test`] with the design and target the check was made for bound to it, as
/// Apply's target and source checks need.
#[cfg(test)]
pub(super) fn set_bound_check_for_test(
    at: HistoryDesignId,
    check: RetargetCheck,
    target: CheckedTarget,
    source: &Arc<Design>,
) {
    set_check_for_test(Some(at.clone()), Some(check));
    CHECK.with_mut(|slot| slot.bind_request(0, at, target, source));
}

/// How long a request waits for a newer one before its worker starts: long enough to skip
/// the ticks of a slider drag, short enough not to be felt after a click.
const CHECK_DEBOUNCE: Duration = Duration::from_millis(120);

/// What the check says about a proposal.
pub(super) enum CheckStatus {
    /// No check applies (Optimize mode, a different design, nothing requested).
    Idle,
    /// The worker has not reported yet.
    Checking,
    /// The worker reported.
    Done {
        /// The masts to apply with the angles.
        anchors: Vec<AnchorChange>,
        /// `false` for an invalid retarget.
        allows_apply: bool,
        /// The verdict line, for a refusal message.
        headline: String,
    },
}

fn filed_for(slot: &CheckSlot, built: &ResultBasis) -> bool {
    slot.at.as_ref().is_some_and(|at| built.describes(at))
}

/// The status of the check filed for the proposal.
pub(super) fn status_for(built: &ResultBasis) -> CheckStatus {
    CHECK.with(|slot| {
        match &slot.progress {
            Progress::Checking if filed_for(slot, built) => CheckStatus::Checking,
            Progress::Done(check) if filed_for(slot, built) => CheckStatus::Done {
                anchors: check.anchors.clone(),
                allows_apply: check.allows_apply(),
                headline: if check.candidate.is_none() && check.validity.allows_apply() {
                    CheckView::from_check(check).headline
                } else {
                    check.validity.headline()
                },
            },
            Progress::Idle | Progress::Checking | Progress::Done(_) => CheckStatus::Idle,
        }
    })
}

/// The check run's held analysis of an ORIGINAL stone, without a judgement whose it is: the
/// caller asks [`pleochroma_editor::retarget::validity::StoneAnalysis::reusable_for`].
pub(super) fn cached_original() -> Option<Arc<AnalysisResult>> {
    CHECK.with(|slot| {
        slot.analysis
            .as_ref()
            .map(|(_, analysis)| Arc::clone(analysis))
    })
}

/// The exact authored state delivered by this check. A comparison guard holds this too,
/// since two candidates can share requested angles and anchor deltas.
pub(super) fn checked_candidate(built: &ResultBasis) -> Option<Design> {
    CHECK.with(|slot| match &slot.progress {
        Progress::Done(check) if filed_for(slot, built) => check.candidate.clone(),
        _ => None,
    })
}

/// The headline of the finished check filed for the proposal; `None` without one.
pub(super) fn verdict_headline(built: &ResultBasis) -> Option<String> {
    match status_for(built) {
        CheckStatus::Done { headline, .. } => Some(headline),
        CheckStatus::Idle | CheckStatus::Checking => None,
    }
}

/// Why nothing is applied or built when no finished check is held.
pub(super) const NOT_CHECKED: &str = "it has not been checked.";

/// Whether Apply may commit the plan built against the proposal's basis.
pub(super) enum ApplyGate {
    /// No finished or running check is filed for the plan.
    Unchecked,
    /// The current check permits materializing its exact accepted geometry.
    Open,
    /// The check is still running.
    Checking,
    /// The check found the retarget invalid; the string is the verdict line.
    Blocked(String),
}

/// [`ApplyGate`] for the plan built against the proposal's basis.
pub(super) fn apply_gate(built: &ResultBasis) -> ApplyGate {
    match status_for(built) {
        CheckStatus::Idle => ApplyGate::Unchecked,
        CheckStatus::Checking => ApplyGate::Checking,
        CheckStatus::Done {
            allows_apply,
            headline,
            ..
        } => {
            if allows_apply {
                ApplyGate::Open
            } else {
                ApplyGate::Blocked(headline)
            }
        }
    }
}

/// The masts the compare view builds its candidate with, for the plan built against
/// the proposal's basis. An invalid change is still compared (that is how the cutter sees what is
/// wrong with it); one still being checked is not.
///
/// # Errors
///
/// A cutter-facing sentence while the check is running.
pub(super) fn candidate_anchors(built: &ResultBasis) -> Result<Vec<AnchorChange>, String> {
    match status_for(built) {
        CheckStatus::Idle => Ok(Vec::new()),
        CheckStatus::Checking => {
            Err("Checking this change -- the comparison appears when it is done.".to_string())
        }
        CheckStatus::Done { anchors, .. } => Ok(anchors),
    }
}

/// Whether the check for the plan built against the proposal's basis found it invalid.
pub(super) fn is_invalid(built: &ResultBasis) -> bool {
    matches!(
        status_for(built),
        CheckStatus::Done {
            allows_apply: false,
            ..
        }
    )
}

/// Shared final materialization for Shift and Optimize preview/Apply.
///
/// The check's edit was validated on a worker when the check finished, so this normally
/// returns it without solving. Only a design that differs from the one it was validated
/// against (or a check installed without a prevalidated edit) is validated here, once, and
/// the answer kept for the next ask.
pub(super) fn validated_candidate_edit(
    design: &pleochroma_cut_core::Design,
) -> Result<pleochroma_cut_core::Edit, String> {
    CHECK.with_mut(|slot| {
        // Field-wise borrows: the check is read while the cache is written.
        let Progress::Done(check) = &slot.progress else {
            return Err(NOT_CHECKED.into());
        };
        if let Some((validated_for, edit)) = &slot.validated
            && validated_for.as_ref() == design
        {
            return Ok(edit.clone());
        }
        if let Some((refused_for, message)) = &slot.refused
            && refused_for.as_ref() == design
        {
            return Err(message.clone());
        }
        match check.validated_edit(design) {
            Ok(edit) => {
                slot.validated = Some((Arc::new(design.clone()), edit.clone()));
                Ok(edit)
            }
            Err(message) => {
                slot.refused = Some((Arc::new(design.clone()), message.clone()));
                Err(message)
            }
        }
    })
}

/// Forgets the slot and tells a running worker to stop. Shows no validity block.
pub(super) fn reset_check(ui: &MainWindow) {
    CHECK_SERIAL.fetch_add(1, AtomicOrdering::SeqCst);
    DEBOUNCE.with(Timer::stop);
    CHECK.with_mut(|slot| {
        slot.progress = Progress::Idle;
        slot.validated = None;
        slot.refused = None;
        slot.target = None;
        slot.source = None;
        slot.serial = 0;
        slot.at = None;
    });
    push_check_view(ui, &CheckView::default());
}

/// Why Apply must not commit the check held for the proposal's basis, given the live target and the
/// live design: the pure decision is [`apply_refusal`].
pub(super) fn refusal_for(
    built: &ResultBasis,
    live_target: &CheckedTarget,
    live_design: &Design,
) -> Option<ApplyRefusal> {
    CHECK.with(|slot| {
        if !filed_for(slot, built) {
            return None;
        }
        let held = HeldInputs {
            target: slot.target.clone(),
            source: slot.source.clone(),
        };
        apply_refusal(&held, live_target, live_design)
    })
}

/// Shows `check` as the verdict for the plan built against the proposal's basis, without running a
/// worker: the Optimize search already judged each option it offers, so picking one just
/// copies its verdict, masts and optical table into the slot Apply, the comparison and the
/// compare window read. Supersedes any check still running.
///
/// `edit` is the option's edit, validated on the search's worker (see [`try_prevalidate`]); `None`
/// leaves the first Apply or comparison to validate it.
pub(super) fn set_external_check(
    ui: &MainWindow,
    at: HistoryDesignId,
    check: RetargetCheck,
    edit: Option<PrevalidatedEdit>,
    target: CheckedTarget,
    source: &Arc<Design>,
) {
    let serial = CHECK_SERIAL.fetch_add(1, AtomicOrdering::SeqCst) + 1;
    DEBOUNCE.with(Timer::stop);
    // An allowed option without its validated edit would be solved on the UI thread by the
    // first Apply: it is refused here instead.
    let check = refuse_unvalidated(check, edit.as_ref());
    let view = CheckView::from_check(&check);
    CHECK.with_mut(|slot| {
        slot.progress = Progress::Done(Box::new(check));
        slot.validated = edit;
        slot.bind_request(serial, at, target, source);
    });
    push_check_view(ui, &view);
}

/// The design's current selection resolved once against the catalogue, or `None` when the
/// design names nothing usable (its column is then left out of the check).
pub(super) fn current_gem(design: &Design, custom: &[GemMaterial]) -> Option<StoneMaterial> {
    design_stone_material(design, custom).ok()
}

/// A check that did not finish never authorizes Apply.
fn failed_check() -> RetargetCheck {
    failed_check_with("the check stopped unexpectedly")
}

/// [`failed_check`] naming `reason`.
fn failed_check_with(reason: &str) -> RetargetCheck {
    RetargetCheck {
        candidate: None,
        baseline: None,
        validity: RetargetValidity::unchecked(&InvalidReason::DoesNotSolve(reason.to_string())),
        anchors: Vec::new(),
        metrics: RetargetMetrics::default(),
    }
}

/// Everything a worker needs, bundled so the debounce timer can hold it until it fires.
struct CheckJob {
    design: Arc<Design>,
    plan: Arc<RetargetPlan>,
    custom: Arc<Vec<GemMaterial>>,
    girdle_allowance: bool,
    serial: u64,
    at: HistoryDesignId,
}

/// The job of one request: it shares the design, the plan and the material list with its
/// caller, and copies none of them.
fn check_job(
    design: &Arc<Design>,
    plan: &Arc<RetargetPlan>,
    custom: &Arc<Vec<GemMaterial>>,
    girdle_allowance: bool,
    serial: u64,
    at: HistoryDesignId,
) -> CheckJob {
    CheckJob {
        design: Arc::clone(design),
        plan: Arc::clone(plan),
        custom: Arc::clone(custom),
        girdle_allowance,
        serial,
        at,
    }
}

/// Starts checking a plan for the design at `at`.
///
/// Supersedes any check still running. Shows `Checking...` at once; Apply stays disabled
/// until [`finish_check`] reports. The worker starts only after [`CHECK_DEBOUNCE`] without
/// a newer request, so dragging the crown slider does not start a solve per tick.
pub(super) fn begin_check(
    ui: &MainWindow,
    design: &Arc<Design>,
    plan: &Arc<RetargetPlan>,
    custom: &Arc<Vec<GemMaterial>>,
    at: HistoryDesignId,
    target: CheckedTarget,
) {
    super::shift_seed::clear();
    let serial = CHECK_SERIAL.fetch_add(1, AtomicOrdering::SeqCst) + 1;
    #[cfg(feature = "ui-harness")]
    crate::harness_support::RETARGET_CHECKS.opened(serial);
    CHECK.with_mut(|slot| {
        slot.progress = Progress::Checking;
        slot.validated = None;
        slot.bind_request(serial, at.clone(), target, design);
    });
    push_check_view(ui, &CheckView::checking());

    let girdle_allowance = ui.global::<RetargetModel>().get_girdle_allowance();
    let job = RefCell::new(Some(check_job(
        design,
        plan,
        custom,
        girdle_allowance,
        serial,
        at,
    )));
    let ui_weak = ui.as_weak();
    DEBOUNCE.with(|timer| {
        timer.start(TimerMode::SingleShot, CHECK_DEBOUNCE, move || {
            let pending = job.borrow_mut().take();
            if let Some(job) = pending {
                spawn_worker(job, ui_weak.clone());
            }
        });
    });
}

/// Runs one job on a worker thread; its result comes back through [`finish_check`].
fn spawn_worker(job: CheckJob, ui_weak: slint::Weak<MainWindow>) {
    // Read when the timer fires, so a check that finished meanwhile has left its analysis.
    let cached = CHECK.with(|slot| {
        slot.analysis
            .as_ref()
            .filter(|(at, _)| *at == job.at)
            .map(|(_, analysis)| Arc::clone(analysis))
    });
    let ui_refused = ui_weak.clone();
    let ticket = (job.serial, job.at.clone());
    let (refused_design, refused_plan) = (Arc::clone(&job.design), Arc::clone(&job.plan));
    let started = start_thread("retarget-check", move || {
        let CheckJob {
            design,
            plan,
            custom,
            girdle_allowance,
            serial,
            at,
        } = job;
        let stop = move || CHECK_SERIAL.load(AtomicOrdering::SeqCst) != serial;
        let current = current_gem(&design, &custom);
        let inputs = CheckInputs {
            design: &design,
            plan: &plan,
            current_gem: current.as_ref(),
            girdle: girdle_allowance.then(GirdleAllowance::standard),
            metrics: MetricsRequest::Measure,
        };
        // A panic inside the check must not leave the dialog on `Checking...` forever.
        let outcome = catch_unwind(AssertUnwindSafe(|| run_check(&inputs, cached, &stop)));
        let (analysis, check) = match outcome {
            Ok(Some((analysis, check))) => (Some(analysis), check),
            // Superseded: the newer request reports instead.
            Ok(None) => return,
            Err(_) => (None, failed_check()),
        };
        // Validate the edit Apply will ask for here, on the worker, so the UI thread never
        // solves it. Skipped when a newer request has already superseded this one.
        let (check, edit) = if stop() {
            (check, None)
        } else {
            settle_prevalidation(check, |check| try_prevalidate(check, &design))
        };
        let _ = ui_weak.upgrade_in_event_loop(move |ui| {
            let land = move |ui: &MainWindow| {
                finish_check(
                    ui,
                    (serial, at),
                    analysis,
                    check,
                    edit,
                    (&design, &plan),
                )
            };
            #[cfg(feature = "ui-harness")]
            crate::harness_support::RETARGET_CHECKS.deliver(serial, &ui, land);
            #[cfg(not(feature = "ui-harness"))]
            let _ = land(&ui);
        });
    });
    if let Err(error) = started
        && let Some(ui) = ui_refused.upgrade()
    {
        let sentence = refusal_sentence("The retarget could not be checked", &error);
        let _ = finish_check(
            &ui,
            ticket,
            None,
            failed_check_with(&sentence),
            None,
            (&refused_design, &refused_plan),
        );
        crate::gui::show_toast(&ui, &sentence, MessageKind::Error);
    }
}

/// A worker's result, back on the UI thread. Dropped when `serial` (of `request`, with the
/// design identity) is stale. `checked` is the design the plan was built against, and the plan.
///
/// In Shift mode a valid check also repaints the table with the checked stone's angles
/// ([`RetargetPlan::with_checked`]): the check may turn a facet a little away from the plan, and
/// the table is to read what Apply commits. Optimize mode keeps its table, which lists the Shift
/// angles a search starts from or the option picked.
fn finish_check(
    ui: &MainWindow,
    request: (u64, HistoryDesignId),
    analysis: Option<Arc<AnalysisResult>>,
    check: RetargetCheck,
    edit: Option<PrevalidatedEdit>,
    checked: (&Arc<Design>, &RetargetPlan),
) -> bool {
    let (serial, at) = request;
    let (source, plan) = checked;
    // Both stages check Shift first; an invalid Shift can still be repaired by Optimize.
    let view = CheckView::from_check(&check).with_optimize_hint();
    let shift_mode = ui.global::<RetargetModel>().get_mode_index() == 0;
    let table = check
        .candidate
        .as_ref()
        .filter(|_| shift_mode && check.allows_apply())
        .map(|candidate| plan_view(&plan.with_checked(source, candidate)).with_tier_names(source));
    let current = CHECK.with_mut(|slot| {
        if slot.serial != serial || slot.at.as_ref() != Some(&at) {
            return false;
        }
        if let Some(analysis) = analysis {
            slot.analysis = Some((at, analysis));
        }
        slot.progress = Progress::Done(Box::new(check));
        slot.validated = edit;
        slot.refused = None;
        true
    });
    if !current {
        return false;
    }
    CHECK.with(|slot| {
        if let Progress::Done(check) = &slot.progress {
            super::shift_seed::install(source, check, slot.validated.as_ref());
        }
    });
    push_check_view(ui, &view);
    if let Some(table) = table {
        push_retarget_view(ui, table);
    }
    // The pane opened on the plan while it was still being checked and shows only that it
    // is waiting; now that the masts are known it can build the real candidate. No editor
    // state is borrowed here.
    sync_embedded_comparison(ui, true);
    true
}

#[cfg(test)]
mod slot_tests;

#[cfg(test)]
mod tests;
