//! The overall verdict on the open design: the Good / Check / Problem badge in the Edit
//! tab's status strip, its popover of reasons and the one-click fixes.
//!
//! What a verdict IS (the thresholds, the reasons, the wording, the fixes) is
//! `pleochroma_editor::verdict`, shared with the web app. This group is the desktop's glue:
//!
//! - [`on_solved`] is the one entry point. It is called wherever a solve's numbers reach the
//!   panel ([`super::view::push_proportion_verdicts_from_solved`]: the synchronous Solve, the
//!   background solve's completion and a finished solid-preview replan), so the verdict is
//!   recomputed exactly when a solve lands and never on its own. It costs a copy of the design
//!   and its masts; the work (the geometry checks and one fast optical measurement) runs on a
//!   worker thread after a short debounce, so a handle drag that replans many times a second
//!   starts one worker, not one per frame.
//! - [`mark_stale`] is called from the stale-panel refresh every edit ends in: the verdict on
//!   screen is dimmed and its Fix buttons wait until the next solve lands.
//! - [`work`] is the worker, [`present`] writes `VerdictModel`, [`apply`] answers the Fix
//!   buttons (plan on a worker, apply as one undo step, toast).
//!
//! # State
//!
//! A `thread_local!` [`SLOT`], like the Retarget check's: Slint's event loop is
//! single-threaded and the workers only hand a result back through the event loop. Every
//! request and every edit bumps [`Slot::serial`], so a result for an older design is dropped.
//! [`Slot::tiers`] remembers the tiers the verdict describes, which is how a Fix refuses to
//! run on a design that changed since (a reason names tiers by position).
//!
//! # The vanished-facet notice
//!
//! [`Slot::vanish_baseline`] is the facets that vanish as the last verdict of the open document
//! counted them. When the next verdict counts more, [`finish`] raises the notice ("This cut away
//! P2: ...") in the problem banner's slot. The baseline is frozen while a handle drag runs, so the
//! notice appears once, when the drag ends. It is dropped when the document is replaced (the
//! design epoch changes), so the first verdict of a document only sets it.
//!
//! A design gets more than one verdict: its solve asks for one, and so does the frame of the
//! picture that follows the solve. A verdict that repeats the one before (the same design, the
//! same facets gone) leaves the notice as it is ([`notice_change`]). [`mark_stale`], the notice's
//! cross, a verdict on a changed design that counts nothing new, and the problem banner hide it.

mod apply;
mod present;
#[cfg(test)]
mod tests;
mod work;

pub(in crate::gui::editor) use work::{apply_sense, apply_small_tilt};

use self::work::{Job, Outcome};
use super::state::EditorState;
use crate::{
    EditorModel, MainWindow, ManipulateModel, VerdictModel, ViewportModel,
    bridge::render_thread::RenderContext,
    gui::solid_preview::preview_state::{SolidLastSolved, SolidPreviewState},
};
use pleochroma::{geometry::meet_solver::SolvedTier, optics::LightingPreset};
use pleochroma_cut_core::{ConstraintTier, Design};
use pleochroma_editor::verdict::{
    FixAction, Level, ReasonKind, SolveFacts, VanishNotice, VanishSnapshot, Verdict, evaluate,
    vanish_notice,
};
use slint::{ComponentHandle, Timer, TimerMode};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{
        Arc, Mutex, TryLockError,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

/// How long a request waits for a newer one before its worker starts: long enough to skip the
/// replans of a handle drag, short enough not to be felt after a click.
const REQUEST_DEBOUNCE: Duration = Duration::from_millis(150);

/// Said when a Fix is pressed while the verdict on screen no longer describes the design.
const OUT_OF_DATE: &str =
    "The design changed since this was checked. The verdict updates when the solve finishes.";

/// Said when a Fix is pressed while another is still running.
const FIX_RUNNING: &str = "Another fix is still running.";

/// The handles the Fix callback needs, kept for the life of the window.
struct Services {
    editor: Rc<RefCell<EditorState>>,
    render_ctx: Arc<Mutex<RenderContext>>,
    preview_state: Arc<SolidPreviewState>,
    solid_last_solved: SolidLastSolved,
    /// The editor's design epoch: bumped whenever the open document is replaced (New, Open,
    /// Load Selected). Reading it needs no borrow of the editor state.
    design_epoch: Arc<AtomicU64>,
    /// The editor's generation: bumped by every edit, undo, redo and replacement, so two
    /// requests at the same value are about the same design. Shared like the epoch, and read
    /// without a borrow of the editor state.
    generation: Arc<AtomicU64>,
}

/// What the cutter hid with the cross of the design viewport's problem banner.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum HiddenBanner {
    /// Nothing: the banner shows whenever the design has a Problem.
    #[default]
    Nothing,
    /// The problem of the design as it stands, whose verdict has not landed yet: the first
    /// Problem of the next verdict is the one that was hidden.
    Next,
    /// The Problem of this kind, until a verdict lands without it in front.
    Kind(ReasonKind),
}

/// The kind of the Problem the banner words: the first reason, when it is a Problem.
fn first_problem(verdict: &Verdict) -> Option<ReasonKind> {
    verdict
        .reasons
        .first()
        .filter(|reason| reason.level == Level::Problem)
        .map(|reason| reason.kind)
}

/// What stays hidden once a verdict whose banner would word `problem` has landed.
///
/// The banner stays away while the same kind of Problem is in front (a stone that loses 67 % of
/// its light and then 64 % is the same matter). It comes back for another kind of Problem, and
/// after the Problem went away, so one that returns later is said again.
fn hidden_after(hidden: HiddenBanner, problem: Option<ReasonKind>) -> HiddenBanner {
    match (hidden, problem) {
        (HiddenBanner::Next, Some(kind)) => HiddenBanner::Kind(kind),
        (HiddenBanner::Kind(was), Some(kind)) if was == kind => hidden,
        _ => HiddenBanner::Nothing,
    }
}

/// What the UI thread remembers of the latest verdict.
#[derive(Default)]
struct Slot {
    /// What the problem banner's cross hid.
    hidden: HiddenBanner,
    /// Bumped by every request and every edit. A worker result with another serial is dropped.
    serial: u64,
    /// The verdict on screen, if any.
    verdict: Option<Verdict>,
    /// The tiers of the design that verdict describes.
    tiers: Vec<ConstraintTier>,
    /// The refractive index the verdict was worked out for (the windowing fix needs it).
    n_d: f64,
    /// `true` when the verdict on screen describes the design as it stands: no edit and no
    /// request since it landed.
    current: bool,
    /// A fix is being planned or applied.
    busy: bool,
    /// The facets that vanish as the last verdict of the open document counted them; `None`
    /// until the document's first verdict lands.
    vanish_baseline: Option<VanishSnapshot>,
    /// The editor's generation the baseline was counted at. A verdict at the same generation
    /// that counts the same facets repeats the one before ([`notice_change`]).
    vanish_generation: u64,
    /// The editor's generation the latest request was made at.
    generation: u64,
    /// The design epoch the latest request and the baseline belong to.
    epoch: u64,
}

thread_local! {
    /// The window's handles, set once by [`setup_verdict`].
    static SERVICES: RefCell<Option<Rc<Services>>> = const { RefCell::new(None) };
    static SLOT: RefCell<Slot> = RefCell::new(Slot::default());
    /// Holds the next worker back until requests stop arriving for [`REQUEST_DEBOUNCE`].
    static DEBOUNCE: Timer = Timer::default();
}

fn services() -> Option<Rc<Services>> {
    SERVICES.with(|cell| cell.borrow().clone())
}

/// Registers `VerdictModel`'s Fix callback and keeps the handles it needs. The badge stays
/// hidden until the first solve lands.
pub(super) fn setup_verdict(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &SolidLastSolved,
) {
    SERVICES.with(|cell| {
        *cell.borrow_mut() = Some(Rc::new(Services {
            editor: Rc::clone(state),
            render_ctx: Arc::clone(render_ctx),
            preview_state: Arc::clone(preview_state),
            solid_last_solved: Arc::clone(solid_last_solved),
            design_epoch: Arc::clone(&state.borrow().design_epoch),
            generation: Arc::clone(&state.borrow().generation),
        }));
    });
    let ui_weak = ui.as_weak();
    ui.global::<VerdictModel>().on_fix_reason(move |index| {
        if let Some(ui) = ui_weak.upgrade() {
            apply::fix_reason(&ui, index);
        }
    });
    let ui_weak = ui.as_weak();
    ui.global::<VerdictModel>()
        .on_vanish_notice_dismiss(move || {
            if let Some(ui) = ui_weak.upgrade() {
                present::set_vanish_notice(&ui, None);
            }
        });
    let ui_weak = ui.as_weak();
    ui.global::<VerdictModel>()
        .on_problem_banner_dismiss(move || {
            if let Some(ui) = ui_weak.upgrade() {
                dismiss_problem_banner(&ui);
            }
        });
}

/// The problem banner's cross: hides the banner for the Problem it words.
///
/// That is the first Problem of the verdict on screen when the verdict describes the design as
/// it stands, and otherwise (a solve that just failed, whose verdict is still on its way) the
/// first Problem of the next verdict. [`hidden_after`] says when the banner comes back.
fn dismiss_problem_banner(ui: &MainWindow) {
    SLOT.with(|cell| {
        let mut slot = cell.borrow_mut();
        let worded = if slot.current {
            slot.verdict.as_ref().and_then(first_problem)
        } else {
            None
        };
        slot.hidden = worded.map_or(HiddenBanner::Next, HiddenBanner::Kind);
    });
    present::set_problem_banner_hidden(ui, true);
}

/// Lets the problem banner show again: the document was replaced or has nothing to judge.
fn show_problem_banner(ui: &MainWindow) {
    SLOT.with(|cell| cell.borrow_mut().hidden = HiddenBanner::Nothing);
    present::set_problem_banner_hidden(ui, false);
}

/// A solve's numbers reached the panel: asks for a new verdict on `design`.
///
/// `solved` is the masts of its solve (`None` when it did not solve) and `n_d` its effective
/// refractive index.
///
/// Cheap on the UI thread (it copies the design and the masts and restarts a timer); the work
/// happens on a worker once requests pause for [`REQUEST_DEBOUNCE`]. Until that worker lands
/// the verdict on screen is shown as out of date.
pub(super) fn on_solved(ui: &MainWindow, design: &Design, solved: Option<&[SolvedTier]>, n_d: f64) {
    let Some(services) = services() else {
        return;
    };
    if design.tiers.is_empty() {
        reset(ui);
        return;
    }
    // A replaced document starts its own baseline: its first verdict only sets it.
    let epoch = services.design_epoch.load(Ordering::Relaxed);
    if SLOT.with(|cell| cell.borrow().epoch) != epoch {
        forget_vanish_baseline();
        SLOT.with(|cell| cell.borrow_mut().epoch = epoch);
        present::set_vanish_notice(ui, None);
        // What was hidden was hidden for the document before.
        show_problem_banner(ui);
    }
    let generation = services.generation.load(Ordering::Relaxed);
    let serial = SLOT.with(|cell| {
        let mut slot = cell.borrow_mut();
        slot.serial += 1;
        slot.current = false;
        slot.tiers.clone_from(&design.tiers);
        slot.n_d = n_d;
        slot.generation = generation;
        slot.serial
    });
    present::set_stale(ui, true);

    // The custom materials, only to find the design's material for the optical figures. A
    // render thread holding the context just means this verdict comes without them: the UI
    // thread never waits on it.
    let custom = match services.render_ctx.try_lock() {
        Ok(ctx) => Some(Arc::clone(&ctx.custom_materials)),
        Err(TryLockError::Poisoned(poisoned)) => {
            Some(Arc::clone(&poisoned.into_inner().custom_materials))
        }
        Err(TryLockError::WouldBlock) => None,
    };
    let job = RefCell::new(Some(Job {
        design: design.clone(),
        solved: solved.map(<[SolvedTier]>::to_vec),
        n_d,
        lighting: LightingPreset::from_index(
            ui.global::<ViewportModel>().get_selected_lighting_index(),
        ),
        custom,
        serial,
        ui_weak: ui.as_weak(),
    }));
    DEBOUNCE.with(|timer| {
        timer.start(TimerMode::SingleShot, REQUEST_DEBOUNCE, move || {
            let pending = job.borrow_mut().take();
            if let Some(job) = pending {
                work::spawn(job);
            }
        });
    });
}

/// An edit landed: the verdict on screen no longer describes the design. It stays visible,
/// dimmed, with its Fix buttons waiting; a worker still running for the older design is
/// dropped. The next solve brings the new verdict through [`on_solved`].
pub(super) fn mark_stale(ui: &MainWindow) {
    SLOT.with(|cell| {
        let mut slot = cell.borrow_mut();
        slot.serial += 1;
        slot.current = false;
    });
    DEBOUNCE.with(Timer::stop);
    present::set_stale(ui, true);
    present::set_vanish_notice(ui, None);
}

/// Forgets the facets that vanish as the last verdict counted them, so the next verdict only
/// sets the baseline again (the open document was replaced).
pub(in crate::gui::editor) fn forget_vanish_baseline() {
    SLOT.with(|cell| cell.borrow_mut().vanish_baseline = None);
}

/// Forgets the verdict and hides the badge (the design has no tiers).
fn reset(ui: &MainWindow) {
    SLOT.with(|cell| {
        let mut slot = cell.borrow_mut();
        slot.serial += 1;
        slot.verdict = None;
        slot.vanish_baseline = None;
        slot.tiers.clear();
        slot.current = false;
        slot.hidden = HiddenBanner::Nothing;
    });
    DEBOUNCE.with(Timer::stop);
    present::push_hidden(ui);
    // No tiers: the Stone tab's RI chip goes too.
    super::ri_range::design_cleared(ui);
}

/// The sentence for a design that did not solve, from the editor's own status line.
///
/// Only when that line says the solve failed: `None` while it is the "not solved yet" marker
/// or empty.
fn failure_text(solve_state: &str, status_text: &str) -> Option<String> {
    let text = status_text.trim();
    (solve_state == "failed" && !text.is_empty()).then(|| text.to_string())
}

/// A worker's result, back on the UI thread. Dropped when `serial` is no longer current.
///
/// `had_solution` says whether the worker was given a mast list; without one the failure
/// sentence is the editor's status line, which the background solve sets AFTER it pushes the
/// numbers (the reason this is read here and not when the request is made).
fn finish(ui: &MainWindow, serial: u64, had_solution: bool, outcome: Option<Outcome>) {
    if SLOT.with(|cell| cell.borrow().serial) != serial {
        return;
    }
    // The worker stopped unexpectedly: the verdict on screen stays, marked out of date.
    let Some((mut inputs, vanished)) = outcome else {
        return;
    };
    if inputs.is_empty() {
        reset(ui);
        return;
    }
    if !had_solution && let SolveFacts::DoesNotSolve(why) = &mut inputs.solve {
        let model = ui.global::<EditorModel>();
        if let Some(text) = failure_text(
            model.get_solve_state().as_str(),
            model.get_status_text().as_str(),
        ) {
            *why = text;
        }
    }
    let verdict = present::locked_by_guide(ui, evaluate(&inputs));
    let banner_hidden = SLOT.with(|cell| {
        let mut slot = cell.borrow_mut();
        slot.hidden = hidden_after(slot.hidden, first_problem(&verdict));
        slot.verdict = Some(verdict.clone());
        slot.current = true;
        slot.hidden != HiddenBanner::Nothing
    });
    // Before the verdict, so a banner that stays hidden does not show for a frame.
    present::set_problem_banner_hidden(ui, banner_hidden);
    present::push_verdict(ui, &verdict);
    // Only a design that closes has facets to count; one that does not solve keeps the baseline.
    if inputs.solve == SolveFacts::Closed {
        track_vanished(ui, vanished);
    }
}

/// What the verdict that just landed does to the vanished-facet notice.
#[derive(Debug, PartialEq, Eq)]
enum NoticeChange {
    /// Nothing: the verdict repeats the one before. A notice that shows still says what the last
    /// edit did, and one the cutter closed stays closed.
    Keep,
    /// Shows these words: more facets are gone than the verdict before counted.
    Raise(VanishNotice),
    /// Hides it: the design changed and nothing more is gone, a drag is still running, or the
    /// verdict is the document's first.
    Hide,
}

/// Compares `vanished`, the facets of the verdict that just landed, with the baseline and
/// raises, keeps or hides the notice ([`notice_change`]).
fn track_vanished(ui: &MainWindow, vanished: VanishSnapshot) {
    let dragging = ui.global::<ManipulateModel>().get_dragging();
    let live_epoch = services().map(|services| services.design_epoch.load(Ordering::Relaxed));
    let change = SLOT.with(|cell| {
        let mut guard = cell.borrow_mut();
        let slot = &mut *guard;
        // A result for a document that has been replaced since its request counts for nothing.
        if live_epoch != Some(slot.epoch) {
            return NoticeChange::Hide;
        }
        notice_change(
            &mut slot.vanish_baseline,
            &mut slot.vanish_generation,
            vanished,
            slot.generation,
            dragging,
        )
    });
    match change {
        NoticeChange::Keep => {}
        NoticeChange::Raise(notice) => present::set_vanish_notice(ui, Some(&notice)),
        NoticeChange::Hide => present::set_vanish_notice(ui, None),
    }
}

/// What a verdict that counts `after` at the editor's `generation` does to the notice.
///
/// A design gets more than one verdict. Every solve asks for one, and so does the frame of the
/// picture that follows the solve ([`on_solved`]). Requests closer together than
/// [`REQUEST_DEBOUNCE`] share a worker, but a frame that takes longer (a large design, a busy
/// machine, the full replan after a frame that ran out of time) brings a second verdict on the
/// same design. It counts the same facets, and a verdict that counted nothing new used to hide
/// the notice: the cutter saw it appear and go a moment later. So a verdict that repeats the one
/// before, at the same generation with the same facets gone, changes nothing.
///
/// `counted_at` is the generation the baseline was counted at, and it moves with the baseline.
/// A verdict at another generation is no repeat even when the same facets are gone (an edit
/// that left them as they were): the notice would then speak of an edit that is no longer the
/// last one, and its Undo would take back something else.
fn notice_change(
    baseline: &mut Option<VanishSnapshot>,
    counted_at: &mut u64,
    after: VanishSnapshot,
    generation: u64,
    dragging: bool,
) -> NoticeChange {
    if !dragging && *counted_at == generation && baseline.as_ref() == Some(&after) {
        return NoticeChange::Keep;
    }
    let raised = advance_baseline(baseline, after, dragging);
    if !dragging {
        *counted_at = generation;
    }
    raised.map_or(NoticeChange::Hide, NoticeChange::Raise)
}

/// Moves `baseline` to `after` and says what vanished on the way.
///
/// `None` while `dragging` (the baseline stays where the drag began, so the whole drag is one
/// comparison), for the document's first verdict (it only sets the baseline), and when nothing
/// new vanished.
fn advance_baseline(
    baseline: &mut Option<VanishSnapshot>,
    after: VanishSnapshot,
    dragging: bool,
) -> Option<VanishNotice> {
    if dragging {
        return None;
    }
    let before = baseline.replace(after)?;
    vanish_notice(&before, baseline.as_ref()?)
}

/// Whether a Fix may run against a design with `tiers`: the verdict on screen must describe
/// it, and no other fix may be running.
///
/// # Errors
///
/// The sentence to toast.
fn ensure_current(tiers: &[ConstraintTier]) -> Result<(), String> {
    SLOT.with(|cell| {
        let slot = cell.borrow();
        if slot.busy {
            Err(FIX_RUNNING.to_string())
        } else if !slot.current || slot.tiers != tiers {
            Err(OUT_OF_DATE.to_string())
        } else {
            Ok(())
        }
    })
}

/// The fix behind reason `index` of the verdict on screen, and the question to ask before
/// applying it (`Some` where it removes something or moves depths).
///
/// # Errors
///
/// The sentence to toast: the verdict is out of date for the design with `tiers`, another fix
/// is running, or the reason has no fix.
fn pending_fix(
    index: usize,
    tiers: &[ConstraintTier],
) -> Result<(FixAction, Option<String>), String> {
    ensure_current(tiers)?;
    SLOT.with(|cell| {
        cell.borrow()
            .verdict
            .as_ref()
            .and_then(|verdict| verdict.reasons.get(index))
            .and_then(|reason| reason.fix.clone().map(|fix| (fix, reason.confirm.clone())))
            .ok_or_else(|| "There is no automatic fix for this one.".to_string())
    })
}
