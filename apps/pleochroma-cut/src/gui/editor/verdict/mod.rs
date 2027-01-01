//! The overall verdict on the open design: the Good / Check / Problem badge in the Edit
//! tab's status strip, its popover of reasons and the one-click fixes.
//!
//! What a verdict IS (the thresholds, the reasons, the wording, the fixes) is
//! `pleochroma_editor::verdict`, shared with the web app. This group is the desktop's glue:
//!
//! - [`on_solved`] is the one entry point. It is called wherever a solve's numbers reach the
//!   panel ([`super::view::push_solved_panel`]: the synchronous Solve, the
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
//! [`SLOT`] is a `window_local!`: it is released with its window. The request numbers are not:
//! they go on, so an answer for the window before is never taken. Every request and every edit
//! takes a new number ([`Slot::serial`]), so a result for an older design is dropped.
//! [`Slot::tiers`] remembers the tiers the verdict describes, which is how a Fix refuses to
//! run on a design that changed since (a reason names tiers by position).
//!
//! # The vanished-facet notice
//!
//! [`Slot::vanish_baseline`] is the facets that vanish as the last verdict of the open document
//! counted them. When the next verdict counts more, [`finish`] raises the notice ("This cut away
//! P2: ...") among the picture's banners. The baseline is frozen while a handle drag runs, so the
//! notice appears once, when the drag ends. It is dropped when the document is replaced (the
//! design epoch changes), so the first verdict of a document only sets it.
//!
//! A solve asks for a verdict, and so do the frame of its picture and every replan of the same
//! design. A save of the custom material the design is cut in replans it
//! ([`material_moved`]). A question that was asked already is ignored ([`Question`]). A frame whose masts
//! differ from the solve's gets a verdict of its own; it leaves the notice as it is when the
//! same facets are gone ([`notice_change`]). [`mark_stale`], the notice's cross, a verdict on a
//! changed design that counts nothing new, and the problem banner hide it.

mod apply;
mod present;
#[cfg(test)]
mod tests;
mod work;

pub(in crate::gui::editor) use work::{apply_sense, apply_small_tilt};

use self::work::{Job, Outcome};
use super::{ri_range::DesignKey, state::EditorState};
use crate::{
    EditorModel, MainWindow, ManipulateModel, SolverState, VerdictModel,
    bridge::render_thread::RenderContext,
    gui::{
        solid_preview::preview_state::{SolidLastSolved, SolidPreviewState},
        window_local::window_local,
    },
};
use pleochroma::{geometry::meet_solver::SolvedTier, optics::materials::GemMaterial};
use pleochroma_cut_core::{ConstraintTier, Design};
use pleochroma_editor::{
    DesignWatch,
    material_lookup::StoneMaterial,
    verdict::{
        FixAction, Level, ReasonKind, SolveFacts, VanishNotice, VanishSnapshot, Verdict, evaluate,
        vanish_notice,
    },
};
use slint::{ComponentHandle, Timer, TimerMode};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::{
        Arc, Mutex, PoisonError,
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
    /// The identity of the open design, read without a borrow of the editor state.
    watch: DesignWatch,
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

/// What a verdict is asked about. Two equal questions have one answer.
struct Question {
    /// The design epoch: another document is another question.
    epoch: u64,
    /// The editor's generation.
    generation: u64,
    /// The bits of the refractive index.
    n_d: u64,
    /// The masts of the solve, or `None` when the design did not solve.
    masts: Option<Arc<[SolvedTier]>>,
    /// The custom materials. Holding the list keeps its address, so an edit of the list makes a
    /// new one and equal pointers mean an equal list.
    custom: Arc<Vec<GemMaterial>>,
    /// Their specific gravities. The verdict reads none, so two questions that differ only here
    /// are not compared by it; [`material_moved`] reads what the figures were worked out with.
    custom_sg: Arc<Vec<(String, f64)>>,
}

impl Question {
    /// Whether `other` asks the same as this question. Generations that differ in nothing a
    /// solve reads count as equal (`auto_solve::generation_now`).
    fn repeats(&self, other: &Self) -> bool {
        use crate::gui::editor::auto_solve::generation_now;
        self.epoch == other.epoch
            && generation_now(self.generation) == generation_now(other.generation)
            && self.n_d == other.n_d
            && Arc::ptr_eq(&self.custom, &other.custom)
            && self.masts == other.masts
    }
}

/// What the UI thread remembers of the latest verdict.
#[derive(Default)]
struct Slot {
    /// What the problem banner's cross hid.
    hidden: HiddenBanner,
    /// The newest request or edit. A worker result with another serial is dropped.
    serial: u64,
    /// The question the verdict on screen, or the one on its way, answers; `None` when no answer
    /// is shown or coming.
    asked: Option<Question>,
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

impl Slot {
    /// Whether `question` was asked already and its answer is shown or on its way.
    fn asks_again(&self, question: &Question) -> bool {
        self.asked
            .as_ref()
            .is_some_and(|asked| asked.repeats(question))
    }
}

window_local! {
    /// The window's handles, set once by [`setup_verdict`].
    static SERVICES: Option<Rc<Services>>, holds: Option::is_some;
    /// What is on screen; every solve of an open window fills it again.
    static SLOT: Slot, holds: |_| false;
    /// Holds the next worker back until requests stop arriving for [`REQUEST_DEBOUNCE`].
    static DEBOUNCE: Timer, holds: |_| false;
}

thread_local! {
    /// Numbers requests and fixes; they go on over the windows, so a late answer never matches.
    static NUMBERS: Cell<(u64, u64)> = const { Cell::new((0, 0)) };
}

/// A new request number; the first one is 1.
fn next_serial() -> u64 {
    NUMBERS.with(|numbers| {
        let (serial, fix) = numbers.get();
        numbers.set((serial + 1, fix));
        serial + 1
    })
}

/// A new number for a fix handed to the planner, so each plan's answer is told apart.
fn next_fix_request() -> u64 {
    NUMBERS.with(|numbers| {
        let (serial, fix) = numbers.get();
        numbers.set((serial, fix + 1));
        fix + 1
    })
}

fn services() -> Option<Rc<Services>> {
    SERVICES.with(Clone::clone)
}

/// The key of the design `watch` names now, at the editor's `generation`.
fn key_of(watch: &DesignWatch, generation: &AtomicU64) -> DesignKey {
    DesignKey {
        design: watch.now(),
        generation: generation.load(Ordering::Relaxed),
    }
}

/// The key of the design the editor holds now, for a caller that waits for its RI range.
/// `None` without a window's editor.
pub(in crate::gui::editor) fn open_design_key() -> Option<DesignKey> {
    services().map(|services| key_of(&services.watch, &services.generation))
}

/// The stone `editor`'s design is traced as, with where its material comes from. `None` while
/// the editor is borrowed and while the design's material is refused.
fn material_of(
    editor: &RefCell<EditorState>,
    ctx: &Mutex<RenderContext>,
) -> Option<StoneMaterial> {
    let editor = editor.try_borrow().ok()?;
    RenderContext::design_material(ctx, &editor.design).ok()
}

/// The material the open design is traced as, for a caller that words where it comes from. `None`
/// without a window's editor, while the editor is borrowed, and while the design's material is
/// refused.
pub(in crate::gui::editor) fn open_design_material() -> Option<StoneMaterial> {
    services().and_then(|services| material_of(&services.editor, &services.render_ctx))
}

/// Whether a solve of the open design reached the panel and its job has not started yet. The RI
/// range worker gets that solve when the job starts.
pub(in crate::gui::editor) fn solve_is_landing() -> bool {
    DEBOUNCE.with(Timer::running)
}

/// Whether the custom material `design` is cut in is no longer the one the latest question was
/// asked with: it was saved with other optics or another specific gravity, or deleted.
///
/// `false` when no question stands (an edit that waits for its solve asks by itself), for a
/// design that names no material, and after a change of other materials only.
pub(in crate::gui::editor) fn material_moved(design: &Design) -> bool {
    let (Some(services), Some(name)) = (services(), design.material.name.as_deref()) else {
        return false;
    };
    let now = RenderContext::custom_catalog(&services.render_ctx);
    let now_sg = specific_gravities(&services.render_ctx);
    let entry = |list: &[GemMaterial], gravities: &[(String, f64)]| {
        let material = list
            .iter()
            .find(|material| material.name.eq_ignore_ascii_case(name))
            .cloned();
        let gravity = gravities
            .iter()
            .find(|(stored, _)| stored.eq_ignore_ascii_case(name))
            .map(|(_, gravity)| gravity.to_bits());
        (material, gravity)
    };
    SLOT.with(|slot| {
        slot.asked.as_ref().is_some_and(|asked| {
            entry(&asked.custom, &asked.custom_sg) != entry(&now, &now_sg)
        })
    })
}

/// The specific gravities recorded for the custom materials.
fn specific_gravities(render_ctx: &Mutex<RenderContext>) -> Arc<Vec<(String, f64)>> {
    Arc::clone(&RenderContext::lock(render_ctx).custom_material_specific_gravity)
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
    SERVICES.set(Some(Rc::new(Services {
        editor: Rc::clone(state),
        render_ctx: Arc::clone(render_ctx),
        preview_state: Arc::clone(preview_state),
        solid_last_solved: Arc::clone(solid_last_solved),
        design_epoch: Arc::clone(&state.borrow().design_epoch),
        generation: Arc::clone(&state.borrow().generation),
        watch: state.borrow().design_watch(),
    })));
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
    SLOT.with_mut(|slot| {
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
    SLOT.with_mut(|slot| slot.hidden = HiddenBanner::Nothing);
    present::set_problem_banner_hidden(ui, false);
}

/// A solve's numbers reached the panel: asks for a new verdict on `design`.
///
/// `solved` is the masts of its solve (`None` when it did not solve) and `n_d` its effective
/// refractive index.
///
/// A question that was asked already ([`Question`]) changes nothing: the verdict on screen or on
/// its way is its answer.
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
    let epoch = services.design_epoch.load(Ordering::Relaxed);
    let generation = services.generation.load(Ordering::Relaxed);
    let (custom, view_closed) = {
        let context = services.render_ctx.lock().unwrap_or_else(PoisonError::into_inner);
        (Arc::clone(&context.custom_materials), Arc::clone(&context.view_closed))
    };
    if view_closed.load(Ordering::Acquire) {
        return;
    }
    let question = Question {
        epoch,
        generation,
        n_d: n_d.to_bits(),
        masts: solved.map(Arc::from),
        custom,
        custom_sg: specific_gravities(&services.render_ctx),
    };
    if SLOT.with(|slot| slot.asks_again(&question)) {
        return;
    }
    // A replaced document starts its own baseline: its first verdict only sets it.
    if SLOT.with(|slot| slot.epoch) != epoch {
        forget_vanish_baseline();
        SLOT.with_mut(|slot| slot.epoch = epoch);
        present::set_vanish_notice(ui, None);
        // What was hidden was hidden for the document before.
        show_problem_banner(ui);
    }
    let masts = question.masts.clone();
    let custom = Arc::clone(&question.custom);
    let serial = next_serial();
    SLOT.with_mut(|slot| {
        slot.serial = serial;
        slot.current = false;
        slot.tiers.clone_from(&design.tiers);
        slot.n_d = n_d;
        slot.generation = generation;
        slot.asked = Some(question);
    });
    present::set_stale(ui, true);

    // The custom materials are the question's own list; the window thread took the context's
    // lock for that one pointer. The color presets are read on the worker.
    let job = RefCell::new(Some(Job {
        design: design.clone(),
        solved: masts,
        n_d,
        custom,
        render_ctx: Arc::clone(&services.render_ctx),
        view_closed,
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
    let serial = next_serial();
    SLOT.with_mut(|slot| {
        slot.serial = serial;
        slot.current = false;
        slot.asked = None;
    });
    DEBOUNCE.with(Timer::stop);
    present::set_stale(ui, true);
    present::set_vanish_notice(ui, None);
}

/// Forgets the facets that vanish as the last verdict counted them, so the next verdict only
/// sets the baseline again (the open document was replaced).
pub(in crate::gui::editor) fn forget_vanish_baseline() {
    SLOT.with_mut(|slot| slot.vanish_baseline = None);
}

/// Forgets the verdict and hides the badge (the design has no tiers).
fn reset(ui: &MainWindow) {
    let serial = next_serial();
    SLOT.with_mut(|slot| {
        slot.serial = serial;
        slot.asked = None;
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
fn failure_text(solve_state: SolverState, status_text: &str) -> Option<String> {
    let text = status_text.trim();
    (solve_state == SolverState::Failed && !text.is_empty()).then(|| text.to_string())
}

/// A worker's result, back on the UI thread. Dropped when `serial` is no longer current.
/// Returns whether the result was taken (`false` for a dropped or an unusable one).
///
/// `had_solution` says whether the worker was given a mast list; without one the failure
/// sentence is the editor's status line, which the background solve sets AFTER it pushes the
/// numbers (the reason this is read here and not when the request is made).
fn finish(ui: &MainWindow, serial: u64, had_solution: bool, outcome: Option<Outcome>) -> bool {
    if SLOT.with(|slot| slot.serial) != serial {
        return false;
    }
    // The worker stopped unexpectedly: the verdict on screen stays, marked out of date, and the
    // next solve asks again.
    let Some((mut inputs, vanished)) = outcome else {
        SLOT.with_mut(|slot| slot.asked = None);
        return false;
    };
    if inputs.is_empty() {
        reset(ui);
        return true;
    }
    if !had_solution && let SolveFacts::DoesNotSolve(why) = &mut inputs.solve {
        let model = ui.global::<EditorModel>();
        if let Some(text) = failure_text(
            model.get_solve_state(),
            model.get_status_text().as_str(),
        ) {
            *why = text;
        }
    }
    let verdict = present::locked_by_guide(ui, evaluate(&inputs));
    let banner_hidden = SLOT.with_mut(|slot| {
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
    true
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
    let change = SLOT.with_mut(|slot| {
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
/// A design can get more than one verdict: a frame whose masts differ from its solve's asks again
/// ([`on_solved`]). A verdict that repeats the one before, at the same generation with the same
/// facets gone, changes nothing: hiding the notice for it would make it appear and go a moment
/// later.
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
    // A frame that lands after an edit which left the stone as it is repeats its verdict.
    let repeated = crate::gui::editor::auto_solve::generation_now(*counted_at)
        == crate::gui::editor::auto_solve::generation_now(generation);
    if !dragging && repeated && baseline.as_ref() == Some(&after) {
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
    SLOT.with(|slot| {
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
    SLOT.with(|slot| {
        slot.verdict
            .as_ref()
            .and_then(|verdict| verdict.reasons.get(index))
            .and_then(|reason| reason.fix.clone().map(|fix| (fix, reason.confirm.clone())))
            .ok_or_else(|| "There is no automatic fix for this one.".to_string())
    })
}
