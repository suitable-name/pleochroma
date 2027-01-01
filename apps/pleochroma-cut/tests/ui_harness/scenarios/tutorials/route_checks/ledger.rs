//! The presses of a single route run are judged here, and a lesson whose recipe gives up is
//! walked to see that the failed press covers nothing.

use super::{
    super::super::editor::{Card, show_edit_tab, template_design},
    GEOMETRY, drive, start_builtin,
};
use crate::support::{
    Ctx,
    effects::{self, Credit},
};
use pleochroma_cut::harness_support;
use pleochroma_editor::guide::{Goal, Guide, GuideCategory, GuideStep, Perform};

/// Turns what the ledger holds now into findings, so that dropping the failed presses of the
/// next run takes nothing else with them.
pub(super) fn tell_ledger(ctx: &mut Ctx<'_>) {
    for why in effects::take_findings() {
        ctx.report.add_simple("-", "coverage", why);
    }
}

/// Judges the presses of a run by whether it worked. With a muted input the failed presses are
/// what the check asks for, so they are taken off the ledger again.
pub(super) fn end_presses(presses: Vec<Credit>, worked: bool, muted: bool) {
    for credit in presses {
        credit.judge(worked);
    }
    if muted {
        drop(effects::take_findings());
    }
}

/// A reading step, then a step whose recipe runs and whose goal nothing meets.
fn lesson(id: &str) -> Guide {
    Guide::new(
        id,
        "A recipe that gives up",
        "Exercise the credits of a failed step.",
        GuideCategory::Solving,
    )
    .step(
        GuideStep::new("Read", "Read this.")
            .actions(["Press Next."])
            .check("The next step."),
    )
    .step(
        GuideStep::new("Offset", "Type an index offset.")
            .actions(["Type 3 in Index offset."])
            .check("Nothing meets this.")
            .goal(
                Goal::TierExists("Never cut".to_owned()),
                "a tier nothing adds",
            )
            .perform(Perform::GearIndexOffset("3".to_owned()).then(Perform::solve())),
    )
}

/// Fails if a recipe that never meets its goal counts the panel's button as covered.
pub(super) fn a_recipe_that_gives_up_covers_nothing(ctx: &mut Ctx<'_>) {
    const GIVES_UP: &str = "harness-recipe-gives-up";
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let guide = lesson(GIVES_UP);
    if let Err(why) = harness_support::register_guide(guide.clone()) {
        ctx.expect(false, "tutorial-route-check", why);
        return;
    }
    let goals: Vec<Goal> = guide.steps.iter().map(|step| step.goal.clone()).collect();
    tell_ledger(ctx);
    let (walked, report) = ctx.with_scratch_report(|ctx| {
        start_builtin(ctx, GIVES_UP, &guide)
            .then(|| drive::drive_guide(ctx, GIVES_UP, GIVES_UP, GEOMETRY, Some(&goals)))
    });
    let told = effects::take_findings();
    let Some(stats) = walked else {
        ctx.expect(false, "tutorial-route-check", "the lesson did not start");
        return;
    };
    ctx.expect(
        report
            .findings()
            .iter()
            .any(|finding| finding.check == "tutorial-step-not-completed"),
        "tutorial-route-check",
        "the step of the recipe that gave up was not reported",
    );
    ctx.expect(
        stats.credited == ["GuideModel.next", "GuideModel.next"],
        "tutorial-route-check",
        format!("the walk covered {:?}", stats.credited),
    );
    ctx.expect(
        told.len() == 1,
        "tutorial-route-check",
        format!("one failed press was expected: {told:?}"),
    );
}
