//! The waits that end a tutorial video step, over a [`SettleProbe`].
//!
//! The director implements the probe on the live window; the unit tests implement it with a
//! script of facts, so the same waits are driven without a window.

use super::{RenderWait, SettleSeen, SolveSeen, VerdictSeen, new_generation, settle_failure};
use crate::{SolverState, bridge::render_thread::{TRACE_TOTAL_CAP, TraceFrame, TraceWatch}};
use std::time::Duration;

mod path_entry;
mod tiers;
pub use path_entry::{EditorPathLayout, authored_path_entry_need};
pub use tiers::{TierLessonNeed, TierLessonReadback, authored_tier_need};

/// How long a solve may take after the debounce was pumped.
const SOLVE_CAP: Duration = Duration::from_secs(20);
/// How long the verdict of a finished solve may take.
const VERDICT_CAP: Duration = Duration::from_secs(30);
/// A tick after the solve landed, for the solid worker and the activity strip.
const AFTER_SOLVE: Duration = Duration::from_millis(100);
/// Time for the render thread to pick up a change and for the picture to be painted.
const RENDER_TICK: Duration = Duration::from_millis(300);

/// What `EditorModel.solve_state` says about the design.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SolveBadge {
    /// "Not solved": an edit left no solve behind, or there is no design.
    #[default]
    NotSolved,
    /// A solve is under way.
    Solving,
    /// Solved.
    Solved,
    /// Solved with a problem, or the solver failed.
    Failed,
}

impl SolveBadge {
    /// The badge of a `solve_state` value.
    #[must_use]
    pub const fn of(state: SolverState) -> Self {
        match state {
            SolverState::Solving => Self::Solving,
            SolverState::Solved => Self::Solved,
            SolverState::Failed => Self::Failed,
            SolverState::Stale => Self::NotSolved,
        }
    }
}

/// The real Girdle row and the status line of the solver-status lesson.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GirdleSolveReadback {
    /// Whether the sole Girdle row meets a vertex or has an exact scale, when either is shown.
    pub meet: Option<pleochroma_editor::guide::MeetKind>,
    /// The problem line is exactly the missing-anchor message for the Girdle alone.
    pub missing_girdle_only: bool,
    /// The status says the solid closed and the editor shows its facets.
    pub closed: bool,
}

impl GirdleSolveReadback {
    /// Reads the solver's actual problem flag and one-line status, plus the current tier and facets.
    #[must_use]
    pub fn from_window(
        meet: Option<pleochroma_editor::guide::MeetKind>,
        problem: bool,
        status: &str,
        facets: i32,
    ) -> Self {
        use pleochroma::geometry::meet_solver::Block;
        use pleochroma_cut_core::MissingAnchor;
        Self {
            meet,
            missing_girdle_only: problem && status == MissingAnchor::block_sentence(Block::Girdle),
            closed: !problem && facets > 0
                && (status == "Closed solid." || status.starts_with("Closed solid · volume ")),
        }
    }
}

/// The solver, as read now.
#[derive(Clone, Copy, Debug, Default)]
pub struct SolveFacts {
    /// A solve is running.
    pub running: bool,
    /// The count of applied solve results.
    pub generation: usize,
    /// The edited design generation, when there is a design.
    pub design: Option<u64>,
    /// Identity of the opened editor document, independent of its edit generation.
    pub epoch: Option<u64>,
    /// Girdle and solver strip readback, populated for the three authored lesson steps.
    pub girdle: GirdleSolveReadback,
    /// Exact authored tier and status readback for the tier lessons.
    pub tier_lesson: TierLessonReadback,
    /// Auto-solve is enabled and the open design is still marked unsolved.
    pub owes_solve: bool,
    /// The editor reports a canceled solve.
    pub canceled: bool,
    /// The badge of the design.
    pub badge: SolveBadge,
}

/// The verdict badge, as read now.
#[derive(Clone, Copy, Debug, Default)]
pub struct VerdictFacts {
    /// A fix is being planned or applied.
    pub busy: bool,
    /// The badge describes an earlier design.
    pub stale: bool,
}

/// The tracer's activity and refusal.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TraceState {
    /// No trace is running and nothing was refused.
    #[default]
    Idle,
    /// A trace is running.
    Running,
    /// The tracer says why it cannot trace the scene.
    Refused,
}

/// The traced view, as read now.
#[derive(Clone, Copy, Debug, Default)]
pub struct RenderFacts {
    /// The step's picture is a traced view with a design and no render hold. Every other step
    /// is exempt from the render wait.
    pub expected: bool,
    /// This picture is of the editor design, so its solve can require a fresh frame.
    pub editor_picture: bool,
    /// The tracer.
    pub trace: TraceState,
    /// The generation of the scene as it is now; `None` if it is unavailable.
    pub scene: Option<u64>,
    /// The scene generation of the traced picture on screen; `None` before the first one.
    pub picture_scene: Option<u64>,
    /// The count of traced frames shown.
    pub frame_generation: usize,
    /// Sample and convergence receipt of an accepted stable frame, when the local tracer supplied one.
    pub trace_frame: Option<TraceFrame>,
    /// Effective local-only view, where a final-quality receipt is required even if it arrived quickly.
    pub local: bool,
    /// Applied picture layout and measurements for the authored editor Path-Traced entry.
    pub editor_path: Option<EditorPathLayout>,
}

/// Everything a settle wait reads.
#[derive(Clone, Copy, Debug, Default)]
pub struct SettleFacts {
    /// The solver.
    pub solve: SolveFacts,
    /// The verdict.
    pub verdict: VerdictFacts,
    /// The traced view.
    pub render: RenderFacts,
}

impl SettleFacts {
    /// The generations to read before an action or after a successful settlement.
    #[must_use]
    pub const fn mark(&self) -> SettleMark {
        SettleMark {
            solve: self.solve.generation,
            design: self.solve.design,
            epoch: self.solve.epoch,
            canceled: self.solve.canceled,
            frame: self.render.frame_generation,
            scene: self.render.scene,
        }
    }
}

/// The generations against which a step's outcomes are judged.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SettleMark {
    /// Applied solve results.
    pub solve: usize,
    /// Editor design generation, when known.
    pub design: Option<u64>,
    /// Identity of the opened editor document, when known.
    pub epoch: Option<u64>,
    /// A canceled solve was already visible at this observation.
    pub canceled: bool,
    /// Traced frames shown.
    pub frame: usize,
    /// Current scene generation, when known.
    pub scene: Option<u64>,
}

/// An outcome the action explicitly requests, in addition to changes observed on the window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SettleNeed {
    /// Require a fresh outcome if the action changed its solve or scene.
    #[default]
    Observe,
    /// The action must land a solve of its own.
    Solve,
    /// The action must land a traced picture of its own.
    Render,
    /// The authored editor mode transition with a deferred reframe.
    EditorPathEntry,
    /// The solver-status lesson removed the Girdle anchor.
    GirdleAnchorEdit,
    /// The solver-status lesson pressed Solve with the anchor still missing.
    GirdleAnchorSolve,
    /// The solver-status lesson restored the Girdle anchor and closed the stone.
    GirdleAnchorRepair,
    /// An authored tier lesson step has an exact expected solve outcome.
    TierLesson(TierLessonNeed),
}

impl SettleNeed {
    /// Whether this step requires the lesson's Girdle and solver strip readback.
    #[must_use]
    pub const fn reads_girdle(self) -> bool {
        matches!(self, Self::GirdleAnchorEdit | Self::GirdleAnchorSolve | Self::GirdleAnchorRepair)
    }
}

/// The checked solver outcome associated with one authored step of Reading the Solver Status.
///
/// # Errors
///
/// The lesson's indexed title or visible input recipe changed.
pub fn authored_girdle_need(
    guide: &pleochroma_editor::guide::Guide,
    index: usize,
) -> Result<SettleNeed, &'static str> {
    use pleochroma_editor::guide::{Perform, TierEntry};
    if guide.id != "solving-status" {
        return Ok(SettleNeed::Observe);
    }
    let (title, recipe, need) = match index {
        2 => (
            "Take away the girdle's anchor",
            Perform::Tier(TierEntry::of("Girdle").angle("90").meets(0, "")),
            SettleNeed::GirdleAnchorEdit,
        ),
        3 => ("Solve the broken design", Perform::solve(), SettleNeed::GirdleAnchorSolve),
        4 => (
            "Fix it and solve again",
            Perform::Tier(TierEntry::of("Girdle").meets(2, "1")).then(Perform::solve()),
            SettleNeed::GirdleAnchorRepair,
        ),
        _ => return Ok(SettleNeed::Observe),
    };
    guide.steps.get(index)
        .is_some_and(|step| step.title == title && step.perform.as_ref() == Some(&recipe))
        .then_some(need)
        .ok_or("the authored Girdle solver-status lesson step changed")
}

/// What the waits act on.
pub trait SettleProbe {
    /// The facts now.
    fn facts(&mut self) -> SettleFacts;

    /// Advances the app by `time`.
    fn pump(&mut self, time: Duration);

    /// Advances the app until `done` holds before the cap. Elapsed time is read after the facts.
    fn wait(&mut self, cap: Duration, done: &mut dyn FnMut(&SettleFacts, Duration) -> bool) -> bool;

    /// Waits for the camera to stop moving, if it is part of this check.
    ///
    /// # Errors
    ///
    /// The camera did not settle in time.
    fn settle_camera(&mut self) -> Result<(), &'static str> {
        Ok(())
    }
}

/// Reads a condition only before its deadline and accepts its answer only before the deadline.
///
/// `None` means the observer should stop because the deadline passed.
pub fn before_deadline(
    cap: Duration,
    mut elapsed: impl FnMut() -> Duration,
    condition: impl FnOnce() -> bool,
) -> Option<bool> {
    if elapsed() >= cap {
        return None;
    }
    let met = condition();
    (elapsed() < cap).then_some(met)
}

/// The verdict a step must still wait for: a solved design is judged, a "Not solved" one keeps
/// its dimmed badge.
const fn verdict_outdated(facts: &SettleFacts) -> bool {
    facts.verdict.stale && matches!(facts.solve.badge, SolveBadge::Solved | SolveBadge::Failed)
}

/// Whether the picture on screen is the one of the scene as it is now.
const fn current(facts: &RenderFacts) -> bool {
    matches!((facts.scene, facts.picture_scene), (Some(scene), Some(picture)) if scene == picture)
}

fn fail<T>(seen: SettleSeen) -> Result<T, &'static str> {
    Err(settle_failure(seen).unwrap_or("the step's outcome was not reached"))
}

/// What the verdict badge says after its wait; an expired wait is never a current verdict.
const fn verdict_seen(facts: &SettleFacts, in_time: bool) -> VerdictSeen {
    if facts.verdict.busy || (!in_time && !verdict_outdated(facts)) {
        VerdictSeen::Busy
    } else if verdict_outdated(facts) {
        VerdictSeen::Stale
    } else {
        VerdictSeen::Current
    }
}

fn solve_changed(expected: &SolveFacts, actual: &SolveFacts) -> bool {
    actual.running
        || actual.generation != expected.generation
        || actual.design != expected.design
        || actual.epoch != expected.epoch
        || actual.girdle != expected.girdle
        || actual.tier_lesson != expected.tier_lesson
        || actual.canceled != expected.canceled
        || actual.badge != expected.badge
}

fn solve_required(before: SettleMark, need: SettleNeed, solve: &SolveFacts) -> bool {
    matches!(need, SettleNeed::Solve | SettleNeed::GirdleAnchorSolve | SettleNeed::GirdleAnchorRepair)
        || matches!(need, SettleNeed::TierLesson(lesson) if lesson.edits())
        || (solve.owes_solve && solve.design != before.design)
}

const MISSING_SOLVE: &str = "the step's required solve did not land";

/// Watches both debounce windows and distinguishes work left pending from a solve that ended.
fn settle_solve(
    probe: &mut impl SettleProbe,
    before: SettleMark,
    need: SettleNeed,
    debounce: Duration,
) -> Result<(SolveFacts, bool), &'static str> {
    let mut ran = false;
    for round in 0..2 {
        let start = probe.facts().solve;
        let mut running = start.running;
        let canceled_before = if round == 0 {
            before.canceled
        } else {
            start.canceled
        };
        probe.pump(debounce);
        let in_time = probe.wait(SOLVE_CAP, &mut |facts, _| {
            let solve = &facts.solve;
            running |= solve.running;
            !solve.running
                && (new_generation(before.solve, solve.generation)
                    || running
                    || (solve.canceled && !canceled_before)
                    || (solve.badge == SolveBadge::Failed
                        && need != SettleNeed::GirdleAnchorSolve
                        && !matches!(need, SettleNeed::TierLesson(lesson) if lesson.edits()))
                    || !solve_required(before, need, solve))
        });
        if !in_time {
            return if running {
                fail(SettleSeen {
                    solve: SolveSeen::Running,
                    ..SettleSeen::default()
                })
            } else {
                Err(MISSING_SOLVE)
            };
        }
        let answer = probe.facts().solve;
        let observed_cancel = answer.canceled && !canceled_before;
        if (running || observed_cancel)
            && !new_generation(start.generation, answer.generation)
            && answer.badge != SolveBadge::Failed
        {
            return fail(SettleSeen {
                solve: SolveSeen::Canceled,
                ..SettleSeen::default()
            });
        }
        ran |= running;
    }
    let solve = probe.facts().solve;
    if solve.running {
        return fail(SettleSeen {
            solve: SolveSeen::Running,
            ..SettleSeen::default()
        });
    }

    if solve_required(before, need, &solve)
        && !new_generation(before.solve, solve.generation)
        && solve.badge != SolveBadge::Failed
    {
        return Err(MISSING_SOLVE);
    }
    Ok((solve, ran))
}

/// Waits for the verdict of the finished solve. An intervening solve cannot supply its verdict.
fn settle_verdict(probe: &mut impl SettleProbe, solved: &SolveFacts) -> Result<(), &'static str> {
    probe.pump(AFTER_SOLVE);
    let in_time = probe.wait(VERDICT_CAP, &mut |facts, _| {
        solve_changed(solved, &facts.solve) || (!facts.verdict.busy && !verdict_outdated(facts))
    });
    let facts = probe.facts();
    let seen = SettleSeen {
        solve: if solve_changed(solved, &facts.solve) {
            SolveSeen::Late
        } else {
            SolveSeen::Settled
        },
        verdict: verdict_seen(&facts, in_time),
        ..SettleSeen::default()
    };
    settle_failure(seen).map_or(Ok(()), Err)
}

fn needs_new_frame(before: SettleMark, need: SettleNeed, facts: &SettleFacts) -> bool {
    matches!(need, SettleNeed::Render | SettleNeed::EditorPathEntry)
        || facts.render.scene != before.scene
        || (facts.render.editor_picture && new_generation(before.solve, facts.solve.generation))
}

fn current_trace_frame(render: &RenderFacts) -> Option<TraceFrame> {
    render.trace_frame.filter(|frame| {
        render.local && current(render) && Some(frame.scene) == render.scene
            && frame.frame == render.frame_generation
    })
}

/// Reads the rendered outcome of this action, if a traced view is on screen.
fn settle_render(
    probe: &mut impl SettleProbe,
    before: SettleMark,
    need: SettleNeed,
    solved: &SolveFacts,
) -> Result<Option<RenderFacts>, &'static str> {
    let initial = probe.facts();
    revalidate(&initial, solved, None)?;
    if initial.render.trace == TraceState::Refused && (initial.render.expected || initial.render.local) {
        return fail(SettleSeen { render: RenderWait::Refused, ..SettleSeen::default() });
    }
    if !initial.render.expected {
        return if matches!(need, SettleNeed::Render | SettleNeed::EditorPathEntry) {
            Err("the step requested a frame but no traced view is available")
        } else {
            Ok(None)
        };
    }

    let mut path_entry = (need == SettleNeed::EditorPathEntry)
        .then(|| path_entry::PathEntry::new(&initial.render)).transpose()?;
    if path_entry.is_some()
        && (before.epoch.is_none() || solved.epoch != before.epoch || solved.design != before.design)
    {
        return Err("the Path-Traced entry no longer shows the same editor design");
    }

    probe.pump(RENDER_TICK);
    let mut refused = false;
    let mut shown = None;
    let mut watch = TraceWatch::new();
    let mut idle_expired = false;
    let mut changed = None;
    let in_time = probe.wait(TRACE_TOTAL_CAP, &mut |facts, elapsed| {
        if watch.expired(elapsed) {
            idle_expired = true;
            return true;
        }
        refused = facts.render.trace == TraceState::Refused;
        if refused || solve_changed(solved, &facts.solve) || !facts.render.expected {
            return true;
        }
        if let Some(entry) = &mut path_entry {
            match entry.observe(&facts.render, before.frame) {
                Ok(true) => {}
                Ok(false) => return false,
                Err(why) => {
                    changed = Some(why);
                    return true;
                }
            }
        }
        let frame = current_trace_frame(&facts.render);
        if watch.has_progress() && !facts.render.local {
            changed = Some("the live trace changed backends while its frame was settling");
            return true;
        }
        changed = watch.observe(
            elapsed, facts.render.scene, frame,
            current(&facts.render).then_some(facts.render.frame_generation),
            before.frame, facts.render.trace == TraceState::Running,
        ).err();
        let done = facts.render.trace == TraceState::Idle
            && current(&facts.render)
            && watch.finished(frame, facts.render.local)
            && (!needs_new_frame(before, need, facts)
                || new_generation(before.frame, facts.render.frame_generation));
        if done && changed.is_none() {
            shown = Some(facts.render);
        }
        done || changed.is_some()
    });
    let end = probe.facts();
    if refused || end.render.trace == TraceState::Refused {
        return fail(SettleSeen {
            render: RenderWait::Refused,
            ..SettleSeen::default()
        });
    }
    revalidate(&end, solved, shown.as_ref())?;
    if let Some(why) = changed {
        return Err(why);
    }
    if let Some(frame) = shown.filter(|_| in_time) {
        return Ok(Some(frame));
    }
    unfinished_render(&end.render, path_entry.as_ref(), &watch, idle_expired)
}

fn unfinished_render(
    end: &RenderFacts,
    path_entry: Option<&path_entry::PathEntry>,
    watch: &TraceWatch,
    idle_expired: bool,
) -> Result<Option<RenderFacts>, &'static str> {
    if !end.expected {
        return Err("the traced view stopped before its frame settled");
    }
    if path_entry.is_some_and(path_entry::PathEntry::waiting) {
        return Err("the editor Path-Traced layout or its fresh current frame did not arrive");
    }
    if watch.has_progress() {
        return Err(if idle_expired {
            "the current live trace stopped advancing before it converged"
        } else {
            "the current live trace did not converge before its total limit"
        });
    }
    if end.scene.is_none() {
        return Err("the traced scene was unavailable when its wait expired");
    }
    if end.picture_scene.is_some() && !current(end) {
        return Err("the traced frame is still from an earlier scene");
    }
    fail(SettleSeen {
        render: RenderWait::Pending,
        ..SettleSeen::default()
    })
}

/// Judges the facts after the last pump against the ones the waits ended on.
fn revalidate(
    end: &SettleFacts,
    solved: &SolveFacts,
    shown: Option<&RenderFacts>,
) -> Result<(), &'static str> {
    let solve = if solve_changed(solved, &end.solve) {
        SolveSeen::Late
    } else {
        SolveSeen::Settled
    };
    let verdict = verdict_seen(end, true);
    let render = match shown {
        None => RenderWait::NotExpected,
        Some(_) if end.render.trace == TraceState::Refused => RenderWait::Refused,
        Some(_) if end.render.trace == TraceState::Running => RenderWait::Pending,
        Some(frame)
            if !end.render.expected
                || end.render.scene != frame.scene
                || end.render.editor_picture != frame.editor_picture
                || end.render.local != frame.local
                || end.render.editor_path != frame.editor_path
                || end.render.frame_generation < frame.frame_generation
                || !current(&end.render)
                || current_trace_frame(frame).is_some_and(|finished| {
                    !current_trace_frame(&end.render).is_some_and(|shown| {
                        shown.same_trace(finished) && shown.finished()
                    })
                }) =>
        {
            RenderWait::Moved
        }
        Some(_) => RenderWait::Landed,
    };
    settle_failure(SettleSeen {
        solve,
        verdict,
        render,
    })
    .map_or(Ok(()), Err)
}

/// Judges the solver readback of the three authored steps that remove and restore the anchor.
fn girdle_outcome(
    before: SettleMark,
    need: SettleNeed,
    solved: &SolveFacts,
    ran: bool,
) -> Result<(), &'static str> {
    use pleochroma_editor::guide::MeetKind;
    let (Some(prior), Some(current)) = (before.design, solved.design) else {
        return Err("the Girdle lesson has no current editor design");
    };
    if before.epoch.is_none() || solved.epoch != before.epoch
        || match need {
            SettleNeed::GirdleAnchorSolve => current != prior,
            _ => current <= prior,
        }
    {
        return Err("the Girdle lesson settled against the wrong editor revision");
    }
    let fresh = new_generation(before.solve, solved.generation);
    if solved.canceled {
        return Err("the Girdle lesson's solve was canceled");
    }
    if need == SettleNeed::GirdleAnchorRepair {
        return (fresh && solved.badge == SolveBadge::Solved && solved.girdle.closed
            && solved.girdle.meet == Some(MeetKind::ExactScale))
            .then_some(())
            .ok_or("the restored Girdle did not land a fresh closed solve");
    }
    if solved.girdle.meet != Some(MeetKind::Unspecified) {
        return Err("the Girdle did not lose its anchor");
    }
    if need == SettleNeed::GirdleAnchorEdit && !ran && solved.generation == before.solve
        && solved.badge == SolveBadge::NotSolved && !solved.owes_solve
    {
        return Ok(());
    }
    if !fresh {
        return Err("no fresh solve landed for the missing Girdle anchor");
    }
    if solved.badge != SolveBadge::Failed {
        return Err("the unanchored Girdle did not produce the authored failed solve");
    }
    solved.girdle.missing_girdle_only.then_some(())
        .ok_or("the solve did not report only the missing Girdle anchor")
}

/// Waits for the action's solve, verdict, camera and traced picture to settle.
///
/// An unchanged reading step can retain its current picture. A render request, a new solve of
/// the pictured design or a changed traced scene needs a matching frame newer than the one
/// before the action. The last pump can expose another change, so the returned mark is taken
/// only after revalidating it.
///
/// # Errors
///
/// Which outcome was missing, expired or changed before the final observation.
pub fn settle_step(
    probe: &mut impl SettleProbe,
    before: SettleMark,
    need: SettleNeed,
    debounce: Duration,
) -> Result<SettleMark, &'static str> {
    let (solved, ran) = settle_solve(probe, before, need, debounce)?;
    settle_verdict(probe, &solved)?;
    if need.reads_girdle() {
        girdle_outcome(before, need, &solved, ran)?;
    } else if let SettleNeed::TierLesson(lesson) = need {
        tiers::tier_outcome(before, lesson, &solved)?;
    } else if solved.badge == SolveBadge::Failed
        && (ran
            || need == SettleNeed::Solve
            || new_generation(before.solve, solved.generation)
            || solved.design != before.design)
    {
        return Err("the step's solve failed");
    }
    probe.settle_camera()?;
    let shown = settle_render(probe, before, need, &solved)?;
    if shown.is_some() {
        probe.pump(RENDER_TICK);
    }
    let end = probe.facts();
    revalidate(&end, &solved, shown.as_ref())?;
    if shown.is_none() && end.render.expected {
        return fail(SettleSeen {
            render: RenderWait::Pending,
            ..SettleSeen::default()
        });
    }
    Ok(end.mark())
}
