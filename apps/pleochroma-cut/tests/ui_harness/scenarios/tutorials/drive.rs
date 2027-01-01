//! The guide driver: walks an open guide to its end the way a learner would, one step at a time.
//!
//! Per step:
//!
//! * a reading step (`completion == "manual"`) is worked by its route of
//!   `harness_routes::reading` when it has one, and then finished by pressing the panel's
//!   button;
//! * a step the panel offers to do (`offers_perform`) is done by pressing the same button. The
//!   harness then waits in REAL time, with mock time kept in step with it so the recipe's own
//!   tick budget behaves as in the app, until the step's goal is met;
//! * a step without a recipe is done by the routes of `harness_routes::table`, one for each
//!   thing it waits for, which act through the app's visible, enabled controls (`press`). The
//!   driver raises no event and writes no model. A wait without a route is a finding (the
//!   step is then skipped so the later steps are still tried), and so is a route that fails or
//!   whose effect the guide does not show.
//!
//! A step that only advances by skipping is always a finding, never a pass. Every step's
//! origin (demonstrated, already met, unsupported, failed) is kept in [`RunStats`]; only a
//! lesson whose every step was demonstrated, or announces that it can finish by itself, is a
//! strict completion (`harness_effects::steps`).

use crate::support::{Ctx, app::pump, effects::Credit, wait_real};
use pleochroma_cut::{
    EditorModel, GuideModel, MainWindow,
    harness_effects::{
        judges::lesson_walk::{PressFor, press_worked},
        steps::{Done, StepKey, StepOrigin, StepResult},
    },
    harness_lessons::{
        self,
        reading::{Reading, reading_step},
    },
    harness_routes::{
        operator::Operator,
        table::{Key, Route, Step, event_route, goal_name, route},
    },
};
use pleochroma_editor::guide::Goal;
use slint::ComponentHandle;
use std::{
    cell::Cell,
    time::{Duration, Instant},
};

mod events;
pub(super) mod muted;
mod press;
use events::{run_reading, run_route};
pub(in crate::scenarios::tutorials) use press::Hands;
use press::{Control, press_when_shown};

/// Runs `run` with hands of its own for `lesson` and ends every press by its answer.
///
/// The callbacks are not recorded, because no guide showed a step done.
pub(super) fn with_hands<T>(
    ctx: &mut Ctx<'_>,
    lesson: &str,
    run: impl FnOnce(&mut dyn Operator) -> Result<T, String>,
) -> Result<T, String> {
    let mut hands = Hands::new(ctx, lesson);
    let answer = run(&mut hands);
    for credit in hands.take().0 {
        credit.judge(answer.is_ok());
    }
    answer
}

/// How long one step may take before it is a finding (a solve takes seconds).
const STEP_TIMEOUT: Duration = Duration::from_secs(30);
/// The limit once an earlier step was skipped: the state may not be what the step expects.
const AFTER_SKIP_TIMEOUT: Duration = Duration::from_secs(10);
/// How long to keep waiting after the recipe gave up (a late solve result still completes the
/// step in the app).
const GIVE_UP_GRACE: Duration = Duration::from_secs(5);
/// Time for a freshly entered step to check its goal against the design.
const ENTRY_SETTLE: Duration = Duration::from_millis(120);
/// Time for a press to reach the guide.
const ROUTE_SETTLE: Duration = Duration::from_millis(1500);
/// The limit for the app to leave a finished step after its "Done" moment. The moment is short,
/// but [`wait_real`] moves the app's clock by at most 100 ms a round, so on a busy machine it
/// takes several times as long in real time.
const OWN_ADVANCE: Duration = Duration::from_secs(20);
/// What `GuideModel` shows right now.
#[derive(Clone, Debug, Default)]
pub struct Snap {
    pub open: bool,
    pub id: String,
    pub index: i32,
    pub total: i32,
    /// The step's state flags (`DONE` and the others below), read with the methods.
    flags: u8,
    pub title: String,
    pub waiting: String,
}

/// The goal of the step is met.
const DONE: u8 = 1;
/// The recipe of the step is running.
const BUSY: u8 = 1 << 1;
/// The recipe gave up.
const FAILED: u8 = 1 << 2;
/// The panel offers to do the step.
const OFFERS_PERFORM: u8 = 1 << 3;
/// The step is a reading step.
const MANUAL: u8 = 1 << 4;

impl Snap {
    /// The step's goal is met.
    pub const fn done(&self) -> bool {
        self.flags & DONE != 0
    }

    /// The step's recipe is running.
    pub const fn busy(&self) -> bool {
        self.flags & BUSY != 0
    }

    /// The step's recipe gave up.
    pub const fn failed(&self) -> bool {
        self.flags & FAILED != 0
    }

    /// The panel offers to do the step.
    pub const fn offers_perform(&self) -> bool {
        self.flags & OFFERS_PERFORM != 0
    }

    /// The step is a reading step.
    pub const fn manual(&self) -> bool {
        self.flags & MANUAL != 0
    }

    /// Whether step `n` (0-based) is the open guide's current step.
    pub fn at(&self, n: usize) -> bool {
        self.open && usize::try_from(self.index) == Ok(n)
    }
}

/// Reads `GuideModel`.
pub fn snap(ui: &MainWindow) -> Snap {
    let guide = ui.global::<GuideModel>();
    let current = guide.get_current();
    Snap {
        open: guide.get_open(),
        id: guide.get_guide_id().to_string(),
        index: guide.get_step_index(),
        total: guide.get_total_steps(),
        flags: [
            (guide.get_step_done(), DONE),
            (guide.get_perform_busy(), BUSY),
            (guide.get_perform_failed(), FAILED),
            (guide.get_offers_perform(), OFFERS_PERFORM),
            (guide.get_current_is_manual(), MANUAL),
        ]
        .into_iter()
        .filter(|(on, _)| *on)
        .fold(0, |all, (_, bit)| all | bit),
        title: current.title.to_string(),
        waiting: current.waiting.to_string(),
    }
}

/// What a run of [`drive_guide`] did.
#[derive(Debug, Default)]
pub struct RunStats {
    /// Steps the guide has.
    pub steps: usize,
    /// Steps finished by their goal (a recipe, or the thing the step asks for).
    pub by_goal: usize,
    /// Reading steps finished with Next.
    pub read: usize,
    /// Steps whose goal was met although nothing was pressed for them.
    pub met_on_entry: usize,
    /// Steps the harness has no route for (each a finding).
    pub gaps: usize,
    /// Steps passed with Skip (after a finding).
    pub skipped: usize,
    /// The walk ended early because the guide was not where it should be.
    pub aborted: bool,
    /// What was observed for every step that was driven.
    pub results: Vec<StepResult>,
    /// For every step that failed: its title, what it waited for and what was found while it
    /// was driven. Those findings stand under the step's own context; this puts them beside
    /// the lesson's.
    pub why: Vec<String>,
    /// The callbacks this walk recorded as covered.
    pub credited: Vec<String>,
}

/// The presses of one step with the callback each fires, judged once the guide shows what became of them.
#[derive(Default)]
struct StepPresses {
    goal: Vec<(Credit, Option<&'static str>)>,
    advance: Vec<(Credit, Option<&'static str>)>,
    routes: Vec<&'static str>,
}

impl StepPresses {
    /// Ends every press by whether the goal was met or the guide moved on.
    fn settle(self, met: bool, advanced: bool, stats: &mut RunStats) {
        let goal = press_worked(PressFor::Goal, met, advanced);
        let advance = press_worked(PressFor::Advance, met, advanced);
        let ends = self
            .goal
            .into_iter()
            .map(|press| (press, goal))
            .chain(self.advance.into_iter().map(|press| (press, advance)));
        for ((credit, callback), worked) in ends {
            credit.judge(worked);
            if let Some(name) = callback.filter(|_| worked) {
                stats.credited.push(name.to_owned());
            }
        }
        if met {
            for name in self.routes {
                Credit::callback(name).verified();
                stats.credited.push(name.to_owned());
            }
        }
    }
}

/// Walks the open guide from its current step to its end. `goals` are the guide's goals when
/// the guide is a built-in one (they tell the harness what a step without a recipe waits for);
/// `scenario` names the scenario for the findings, `geometry` the design the lesson is walked
/// on.
pub fn drive_guide(
    ctx: &mut Ctx<'_>,
    scenario: &str,
    guide_id: &str,
    geometry: &str,
    goals: Option<&[Goal]>,
) -> RunStats {
    drive_to(ctx, scenario, guide_id, geometry, goals, 0..usize::MAX)
}

/// Walks the steps `steps` of the open guide; the guide is at the first of them now. A walk that
/// starts at the first step of the lesson empties the lesson's output folder.
pub fn drive_to(
    ctx: &mut Ctx<'_>,
    scenario: &str,
    guide_id: &str,
    geometry: &str,
    goals: Option<&[Goal]>,
    steps: std::ops::Range<usize>,
) -> RunStats {
    let mut stats = RunStats::default();
    let first = snap(ctx.app.ui());
    let total = usize::try_from(first.total).unwrap_or(0);
    stats.steps = total;
    if steps.start == 0
        && let Err(why) = harness_lessons::pure_tables::clear_lesson_output(
            &ctx.profile.scratch_dir(),
            guide_id,
        )
    {
        ctx.report.add_simple(
            "MainWindow",
            "tutorial-output",
            format!("{scenario}: {why}"),
        );
        stats.aborted = true;
        return stats;
    }
    for n in steps.take_while(|&n| n < total) {
        let before = snap(ctx.app.ui());
        let label = format!("{guide_id} step {}: {}", n + 1, before.title);
        ctx.report.set_context(format!("{scenario}: {label}"));
        if !before.at(n) {
            ctx.report.add_simple(
                "MainWindow",
                "tutorial-state",
                format!(
                    "the guide should be at step {} but shows open={} step_index={}",
                    n + 1,
                    before.open,
                    before.index
                ),
            );
            stats.aborted = true;
            break;
        }
        // The registry names the step this lesson was written for;
        // acting on a different step would demonstrate the wrong thing.
        if let Some(title) = harness_lessons::registered_step_title(guide_id, n)
            && before.title != title
        {
            ctx.report.add_simple(
                "MainWindow",
                "tutorial-step-identity",
                format!(
                    "{guide_id} step {}: the panel shows {:?}, the lesson registry expects {title:?}",
                    n + 1,
                    before.title
                ),
            );
            stats.aborted = true;
            break;
        }
        if n == 0 {
            ctx.sweep_main_at_sizes(&format!("{guide_id} guide panel open"));
        }
        let goal = goals.and_then(|all| all.get(n));
        let (gaps, skipped, findings) = (stats.gaps, stats.skipped, ctx.report.len());
        let pressed = drive_step(ctx, &label, n, total, &before, goal, &mut stats);
        let healthy = ctx.check_health(&label);
        let failed =
            !healthy || stats.aborted || stats.skipped > skipped || ctx.report.len() > findings;
        if failed {
            stats.why.push(step_failure(ctx, &label, &before, findings));
        }
        let done = if pressed {
            Done::ByControls
        } else {
            Done::ByItself {
                announced: harness_lessons::may_finish_by_itself(guide_id, &before.title),
            }
        };
        stats.results.push(StepResult {
            key: StepKey {
                lesson: before.id.clone(),
                geometry: geometry.to_owned(),
                step: n,
            },
            origin: StepOrigin::of(stats.gaps > gaps, failed, done),
        });
        if stats.aborted {
            break;
        }
    }
    ctx.report.set_context(scenario.to_owned());
    stats
}

/// One line about a failed step: the findings added since the report held `since` of them.
fn step_failure(ctx: &Ctx<'_>, label: &str, before: &Snap, since: usize) -> String {
    let found: Vec<String> = ctx
        .report
        .findings()
        .iter()
        .skip(since)
        .map(|finding| {
            let detail: String = finding.detail.chars().take(500).collect();
            format!("{}: {detail}", finding.check)
        })
        .collect();
    format!(
        "{label} (waiting for: {}): {}",
        before.waiting,
        found.join(" / ")
    )
}

/// Finishes step `n` and checks that the guide moved on; says whether a control was pressed
/// for this step.
fn drive_step(
    ctx: &mut Ctx<'_>,
    label: &str,
    n: usize,
    total: usize,
    before: &Snap,
    goal: Option<&Goal>,
    stats: &mut RunStats,
) -> bool {
    // Waits up to `ENTRY_SETTLE` for the goal to show. A reading step and a step the goal already
    // finished (the guide moved on or reports it done) end the wait at once; any other step gets
    // the full time to check its goal.
    let _ = wait_real(ENTRY_SETTLE, || {
        let now = snap(ctx.app.ui());
        !now.at(n) || now.manual() || now.done()
    });
    let now = snap(ctx.app.ui());
    let mut presses = StepPresses::default();
    let mut met = false;
    let acted = if !now.at(n) {
        // The goal held on entry and the "Done" moment already moved on.
        stats.met_on_entry += 1;
        false
    } else if now.manual() {
        stats.read += 1;
        if let Some(Reading::Do(route)) =
            reading_step(&before.id, &before.title).map(|row| row.act)
        {
            stats.credited.extend(run_reading(ctx, route, label));
        }
        press_next(ctx, &mut presses);
        true
    } else if now.done() {
        // The goal already held when the step was entered.
        stats.met_on_entry += 1;
        await_own_advance(ctx, n);
        false
    } else if now.offers_perform() {
        let button_credit = press_panel_button(ctx);
        let acted = button_credit.is_some();
        if let Some(credit) = button_credit {
            presses
                .goal
                .push((credit.drives("GuideModel.go_on"), Some("GuideModel.go_on")));
        }
        met = await_and_advance(ctx, label, n, before, acted, &mut presses, stats);
        acted
    } else {
        let (ran, done) = drive_without_recipe(ctx, label, n, goal, before, &mut presses, stats);
        met = done;
        ran
    };
    let advanced = verify_advanced(ctx, label, n, total, stats);
    presses.settle(met, advanced, stats);
    acted
}

/// Presses the guide panel's right-hand button (Next, Finish or Skip Step).
fn press_panel_button(ctx: &Ctx<'_>) -> Option<Credit> {
    ["Next", "Finish", "Skip Step"].into_iter().find_map(|label| {
        press::press(ctx, Control::named(label).id("action-button-offers-next")).ok()
    })
}

/// Waits for the app to leave the finished step `n` by itself after its "Done" moment (the
/// panel's button is off meanwhile); `verify_advanced` reports a guide that stays.
fn await_own_advance(ctx: &Ctx<'_>, n: usize) {
    let _ = wait_real(OWN_ADVANCE, || !snap(ctx.app.ui()).at(n));
}

/// The Next button, once it takes a press.
fn press_next(ctx: &mut Ctx<'_>, presses: &mut StepPresses) {
    let mut button_credit = None;
    let _ = wait_real(ROUTE_SETTLE, || {
        button_credit = press_panel_button(ctx);
        button_credit.is_some()
    });
    if let Some(credit) = button_credit {
        // Judged once verify_advanced saw whether the step moved on.
        presses
            .advance
            .push((credit.drives("GuideModel.next"), Some("GuideModel.next")));
    } else {
        ctx.report.add_simple(
            "MainWindow",
            "tutorial-panel-button",
            "the guide panel offers no visible, enabled Next, Finish or Skip Step button",
        );
    }
}

/// Waits for step `n` to be done and for the app to go on by itself after the "Done" moment.
/// A recipe that gave up, a timeout and an unsaved-changes question are findings; the step is
/// then skipped so the later steps are still tried. Says whether the goal was met.
fn await_and_advance(
    ctx: &mut Ctx<'_>,
    label: &str,
    n: usize,
    before: &Snap,
    acted: bool,
    presses: &mut StepPresses,
    stats: &mut RunStats,
) -> bool {
    let timeout = if stats.skipped > 0 {
        AFTER_SKIP_TIMEOUT
    } else {
        STEP_TIMEOUT
    };
    let started = Instant::now();
    let gave_up_at: Cell<Option<Instant>> = Cell::new(None);
    let question = Cell::new(false);
    let ui = ctx.app.ui();
    let _ = wait_real(timeout, || {
        let s = snap(ui);
        if !s.at(n) || s.done() {
            return true;
        }
        if ui.global::<EditorModel>().get_unsaved_dialog_open() {
            question.set(true);
            return true;
        }
        if s.failed() && !s.busy() {
            let since = gave_up_at.get().unwrap_or_else(Instant::now);
            gave_up_at.set(Some(since));
            return since.elapsed() >= GIVE_UP_GRACE;
        }
        false
    });
    let end = snap(ui);
    let after_skip = if stats.skipped > 0 {
        " (an earlier step of this guide was skipped, so the state may not match)"
    } else {
        ""
    };
    let waiting = &before.waiting;
    if question.get() {
        ctx.report.add_simple(
            "MainWindow",
            "tutorial-unsaved-question",
            format!("{label}: the unsaved-changes question appeared; waiting for: {waiting}"),
        );
        if let Some(credit) = press_when_shown(ctx, Control::named("Discard")) {
            pump(100);
            credit.judge(!ui.global::<EditorModel>().get_unsaved_dialog_open());
        } else {
            ctx.report.add_simple(
                "MainWindow",
                "tutorial-unsaved-question",
                format!("{label}: the question offers no Discard button"),
            );
        }
        skip(ctx, presses, stats);
        false
    } else if !end.at(n) || end.done() {
        if acted {
            stats.by_goal += 1;
        } else {
            stats.met_on_entry += 1;
        }
        if gave_up_at.get().is_some() {
            ctx.report.add_simple(
                "MainWindow",
                "tutorial-perform-gave-up",
                format!(
                    "{label}: the recipe gave up (perform_failed) before its goal was met; \
                     the step was done after {} ms. Waiting for: {waiting}",
                    started.elapsed().as_millis()
                ),
            );
        }
        if end.at(n) {
            await_own_advance(ctx, n);
        }
        true
    } else {
        let why = if gave_up_at.get().is_some() {
            "the recipe ran, gave up (perform_failed) and the goal was never met"
        } else {
            "the goal was not met in time"
        };
        ctx.report.add_simple(
            "MainWindow",
            "tutorial-step-not-completed",
            format!(
                "{label}: {why} after {} ms. Waiting for: {waiting}{after_skip}",
                started.elapsed().as_millis()
            ),
        );
        skip(ctx, presses, stats);
        false
    }
}

/// "Skip step": Next on an unfinished step.
fn skip(ctx: &mut Ctx<'_>, presses: &mut StepPresses, stats: &mut RunStats) {
    stats.skipped += 1;
    press_next(ctx, presses);
}

/// A step with no recipe: the routes of the shared table for what it waits for, one after
/// another, then the usual wait. The callback of a route counts as covered only when the guide
/// showed the step done. Says whether at least one route ran to its end, and whether the goal
/// was met.
fn drive_without_recipe(
    ctx: &mut Ctx<'_>,
    label: &str,
    n: usize,
    goal: Option<&Goal>,
    before: &Snap,
    presses: &mut StepPresses,
    stats: &mut RunStats,
) -> (bool, bool) {
    let Some(goal) = goal else {
        no_route(
            ctx,
            label,
            "a step without a recipe in a lesson with no goal information",
            presses,
            stats,
        );
        return (false, false);
    };
    // Every part needs its route before anything is pressed.
    let mut routes = Vec::new();
    let step = Step {
        lesson: &before.id,
        title: &before.title,
    };
    if let Err(why) = routes_of(goal, step, &mut routes) {
        no_route(ctx, label, &why, presses, stats);
        return (false, false);
    }
    let mut ran = false;
    for route in routes {
        let now = snap(ctx.app.ui());
        if !now.at(n) || now.done() {
            break;
        }
        let outcome = run_route(ctx, route, label);
        presses
            .goal
            .extend(outcome.presses.into_iter().map(|credit| (credit, None)));
        if outcome.worked {
            ran = true;
            presses.routes.extend(outcome.callbacks);
        }
    }
    let met = await_and_advance(ctx, label, n, before, ran, presses, stats);
    (ran, met)
}

/// Adds the route of `goal`, or of each of its parts, to `routes`; each serves `step`.
fn routes_of(
    goal: &Goal,
    step: Step<'_>,
    routes: &mut Vec<&'static Route>,
) -> Result<(), String> {
    match goal {
        Goal::Manual => {}
        Goal::All(parts) | Goal::Any(parts) => {
            for part in parts {
                routes_of(part, step, routes)?;
            }
        }
        Goal::Event(name) => routes.push(
            event_route(name, step)
                .ok_or_else(|| format!("there is no route for the event {name}"))?,
        ),
        other => {
            let name = goal_name(other);
            routes.push(
                route(Key::Goal(name), step)
                    .ok_or_else(|| format!("there is no route for the goal {name}"))?,
            );
        }
    }
    Ok(())
}

/// Records the finding of a wait without a route and skips the step.
fn no_route(
    ctx: &mut Ctx<'_>,
    label: &str,
    why: &str,
    presses: &mut StepPresses,
    stats: &mut RunStats,
) {
    stats.gaps += 1;
    ctx.report
        .add_simple("MainWindow", "tutorial-no-route", format!("{label}: {why}"));
    skip(ctx, presses, stats);
}

/// After step `n` was finished: the guide is at step `n + 1`, or closed after the last step.
/// Says whether it is.
fn verify_advanced(
    ctx: &mut Ctx<'_>,
    label: &str,
    n: usize,
    total: usize,
    stats: &mut RunStats,
) -> bool {
    pump(30);
    let s = snap(ctx.app.ui());
    let advanced = if n + 1 < total { s.at(n + 1) } else { !s.open };
    if !advanced {
        ctx.report.add_simple(
            "MainWindow",
            "tutorial-advance",
            format!(
                "{label}: after finishing the step the guide shows open={} step_index={} \
                 (expected {})",
                s.open,
                s.index,
                if n + 1 < total {
                    format!("step {}", n + 2)
                } else {
                    "closed".to_owned()
                }
            ),
        );
        stats.aborted = true;
    }
    advanced
}
