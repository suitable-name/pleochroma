//! What the routes report as driven: the callback the press really reached, and nothing where
//! the press did nothing or the work was done already.

use super::{Hands, Mute, Muted, Scenario, at_step, end_presses, tell_ledger};
use crate::support::Ctx;
use pleochroma_cut::{
    harness_routes::table::{Key, Step, route},
    harness_support,
};
use pleochroma_editor::guide::{
    solving_events::SNAPSHOT_TAKEN,
    viewing_events::{FACET_PICKED, ROUGH_PLANNER_OPENED},
};

/// The check name of these runs.
const CHECK: &str = "tutorial-route-check";

/// Runs the route of `key` for the step titled `title`; its answer and the callbacks it
/// credited.
fn credits_of(
    ctx: &mut Ctx<'_>,
    key: Key,
    lesson: &str,
    title: &str,
    mute: Option<Mute>,
) -> (Result<(), String>, Vec<&'static str>) {
    let step = Step { lesson, title };
    let Some(found) = route(key, step) else {
        return (Err(format!("no route for {key}")), Vec::new());
    };
    tell_ledger(ctx);
    let mut hands = Hands::new(ctx, lesson);
    let mut muted = Muted::new(&mut hands, mute);
    let answer = (found.run)(&mut muted, step);
    let (presses, credits) = hands.take();
    end_presses(presses, answer.is_ok(), mute.is_some());
    if answer.is_err() {
        harness_support::clear_picker_answers();
    }
    (answer, credits)
}

/// Fails if a dead facet click is credited, or a click in the Diagram credits another callback
/// than the Diagram's.
fn a_facet_click_credits_its_view(ctx: &mut Ctx<'_>) {
    const DIAGRAM_LESSON: &str = "viewing-diagram";
    const TITLE: &str = "Pick a facet";
    if at_step(ctx, DIAGRAM_LESSON, TITLE).is_none() {
        return;
    }
    let key = Key::Event(FACET_PICKED);
    let (dead, credits) = credits_of(ctx, key, DIAGRAM_LESSON, TITLE, Some(Mute::Clicks));
    ctx.expect(
        dead.is_err() && credits.is_empty(),
        CHECK,
        format!("a click that does nothing gave {dead:?} and credited {credits:?}"),
    );
    let (real, credits) = credits_of(ctx, key, DIAGRAM_LESSON, TITLE, None);
    ctx.expect(
        real.is_ok() && credits == ["SolidPreviewModel.diagram_facet_click"],
        CHECK,
        format!("a facet click in the Diagram gave {real:?} and credited {credits:?}"),
    );
}

/// Fails if opening the planner is not credited, or is credited while its window shows already.
fn an_open_planner_credits_nothing(ctx: &mut Ctx<'_>) {
    const PLANNER_LESSON: &str = "library-planner-results";
    let key = Key::Event(ROUGH_PLANNER_OPENED);
    let (opened, credits) = credits_of(ctx, key, PLANNER_LESSON, "", None);
    ctx.expect(
        opened.is_ok() && credits == ["RoughPlanModel.open"],
        CHECK,
        format!("opening the planner gave {opened:?} and credited {credits:?}"),
    );
    let (again, credits) = credits_of(ctx, key, PLANNER_LESSON, "", None);
    ctx.expect(
        again.is_ok() && credits.is_empty(),
        CHECK,
        format!("an open planner gave {again:?} and credited {credits:?}"),
    );
}

/// Fails if the sweep step's route credits another callback than the two it reaches, or
/// credits one when the angle is there already.
fn a_sweep_route_credits_its_two_presses(ctx: &mut Ctx<'_>) {
    const SWEEP_LESSON: &str = "optimizing-sweep";
    const TITLE: &str = "Run a sweep and use an angle";
    if at_step(ctx, SWEEP_LESSON, TITLE).is_none() {
        return;
    }
    let key = Key::Goal("pavilion mains moved");
    let (used, credits) = credits_of(ctx, key, SWEEP_LESSON, TITLE, None);
    ctx.expect(
        used.is_ok() && credits == ["SweepModel.run", "SweepModel.use_selected"],
        CHECK,
        format!("sweeping and using an angle gave {used:?} and credited {credits:?}"),
    );
    let (again, credits) = credits_of(ctx, key, SWEEP_LESSON, TITLE, None);
    ctx.expect(
        again.is_ok() && credits.is_empty(),
        CHECK,
        format!("a moved pavilion gave {again:?} and credited {credits:?}"),
    );
}

/// Fails if the Baseline route of the trials lesson credits the menu's callback instead of the
/// trial's.
fn a_trial_baseline_credits_the_trial(ctx: &mut Ctx<'_>) {
    const TRIALS_LESSON: &str = "solving-trials";
    const TITLE: &str = "Make a trial the Baseline";
    if at_step(ctx, TRIALS_LESSON, TITLE).is_none() {
        return;
    }
    let key = Key::Event(SNAPSHOT_TAKEN);
    let (set, credits) = credits_of(ctx, key, TRIALS_LESSON, TITLE, None);
    ctx.expect(
        set.is_ok() && credits == ["TrialsModel.select", "TrialsModel.set_as_baseline"],
        CHECK,
        format!("making a trial the Baseline gave {set:?} and credited {credits:?}"),
    );
}

/// The runs, each in a fresh app.
pub(super) fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "tutorial:route_check_credits:sweep",
            seed: super::super::existing_install,
            run: a_sweep_route_credits_its_two_presses,
        },
        Scenario {
            name: "tutorial:route_check_credits:trials",
            seed: super::super::existing_install,
            run: a_trial_baseline_credits_the_trial,
        },
        Scenario {
            name: "tutorial:route_check_credits",
            seed: super::super::existing_install,
            run: a_facet_click_credits_its_view,
        },
        Scenario {
            name: "tutorial:route_check_credits:planner",
            seed: super::super::existing_install,
            run: an_open_planner_credits_nothing,
        },
    ]
}
