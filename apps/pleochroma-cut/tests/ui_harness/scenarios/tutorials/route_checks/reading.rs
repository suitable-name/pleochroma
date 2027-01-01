//! The routes of the reading steps, run on the running app by walking their lesson.

use super::{
    super::{Scenario, start_builtin},
    GEOMETRY, drive, goals_of, walk_lesson,
};
use crate::support::{Ctx, library_designs};
use pleochroma_cut::{
    CrystalAxisModel, FacetingMachineModel, PreferencesModel, RenderEffectsModel,
    harness_effects::steps::StepOrigin,
    harness_routes::control::Control,
    harness_support::SecondaryWindow,
};
use pleochroma_editor::guide::GuideCatalog;
use slint::ComponentHandle;
use uiprobe::AccessibleRole;

/// Fails if the walk only presses Next on the Faceting Machine step, or its route fails.
fn the_faceting_machine_step_is_worked(ctx: &mut Ctx<'_>) {
    let walked = walk_lesson(ctx, "materials-scratch-direction", false);
    let Some((origins, _, _)) = walked else {
        ctx.expect(false, "tutorial-route-check", "the lesson did not start");
        return;
    };
    let ui = ctx.app.ui().clone_strong();
    let machine = ui.global::<FacetingMachineModel>();
    let sweep = machine.get_sweep_preset();
    let mast = machine.get_mast_distance_mm();
    let open = ui.global::<PreferencesModel>().get_dialog_open();
    ctx.expect(
        sweep == 2 && mast == 0.0 && !open,
        "tutorial-route-check",
        format!("sweep {sweep}, mast {mast} mm, Preferences open {open}"),
    );
    ctx.expect(
        origins
            .iter()
            .all(|origin| *origin == StepOrigin::Demonstrated),
        "tutorial-route-check",
        format!("every step is demonstrated, got {origins:?}"),
    );
    let failed = ctx
        .report
        .findings()
        .iter()
        .any(|finding| finding.check == "tutorial-reading-route");
    ctx.expect(
        !failed,
        "tutorial-route-check",
        "the route of the reading step failed",
    );
}

/// Fails unless every step of the walk was demonstrated and no reading route failed.
fn expect_demonstrated(ctx: &mut Ctx<'_>, lesson: &str, origins: &[StepOrigin]) {
    ctx.expect(
        !origins.is_empty()
            && origins
                .iter()
                .all(|origin| *origin == StepOrigin::Demonstrated),
        "tutorial-route-check",
        format!("{lesson}: every step is demonstrated, got {origins:?}"),
    );
    let failed = ctx
        .report
        .findings()
        .iter()
        .any(|finding| finding.check == "tutorial-reading-route");
    ctx.expect(
        !failed,
        "tutorial-route-check",
        format!("{lesson}: the route of a reading step failed"),
    );
}

/// Walks `lesson` in the running app; `false` when it did not start.
fn walk_demonstrated(ctx: &mut Ctx<'_>, lesson: &str) -> bool {
    let Some((origins, _, _)) = walk_lesson(ctx, lesson, false) else {
        ctx.expect(false, "tutorial-route-check", "the lesson did not start");
        return false;
    };
    expect_demonstrated(ctx, lesson, &origins);
    true
}

/// Walks the Labradorite lesson and compares the seed before and after its last step.
fn the_labradorite_keeps_its_seed(ctx: &mut Ctx<'_>) {
    const LESSON: &str = "materials-labradorite-schiller";
    let catalog = GuideCatalog::new();
    let Some(guide) = catalog.get(LESSON) else {
        ctx.expect(false, "tutorial-route-check", "the lesson is missing");
        return;
    };
    if !start_builtin(ctx, LESSON, guide) {
        ctx.expect(false, "tutorial-route-check", "the lesson did not start");
        return;
    }
    let goals = goals_of(LESSON);
    let end = guide.steps.len();
    let last = end.saturating_sub(1);
    let first = drive::drive_to(ctx, LESSON, LESSON, GEOMETRY, Some(&goals), 0..last);
    let seed = ctx
        .app
        .ui()
        .global::<RenderEffectsModel>()
        .get_structure_seed();
    let turn = drive::drive_to(ctx, LESSON, LESSON, GEOMETRY, Some(&goals), last..end);
    let origins: Vec<StepOrigin> = first
        .results
        .iter()
        .chain(&turn.results)
        .map(|result| result.origin)
        .collect();
    expect_demonstrated(ctx, LESSON, &origins);
    let after = ctx
        .app
        .ui()
        .global::<RenderEffectsModel>()
        .get_structure_seed();
    ctx.expect(
        after == seed,
        "tutorial-route-check",
        format!("the seed reads {after}, before the last step {seed}"),
    );
}

/// Fails if the walk of one of these lessons only presses Next on a step that asks for
/// something, or if the app does not hold what the step leaves behind.
fn the_asking_steps_are_worked(ctx: &mut Ctx<'_>) {
    const RESULTS: &str = "library-planner-results";
    if !ctx.relaunch_seeded("the labradorite lesson", |_| Ok(())) {
        return;
    }
    the_labradorite_keeps_its_seed(ctx);

    if !ctx.relaunch_seeded("the sapphire lesson", |_| Ok(())) {
        return;
    }
    if walk_demonstrated(ctx, "materials-orient-sapphire") {
        let ui = ctx.app.ui().clone_strong();
        let text = ui.global::<CrystalAxisModel>().get_axis_angle_text();
        ctx.expect(
            text == "90\u{b0}",
            "tutorial-route-check",
            format!("the axis reads {text}"),
        );
    }

    if !ctx.relaunch_seeded("the tanzanite lesson", |_| Ok(())) {
        return;
    }
    if walk_demonstrated(ctx, "materials-best-blue-tanzanite") {
        let ui = ctx.app.ui().clone_strong();
        let set = ui.global::<CrystalAxisModel>().get_second_set();
        ctx.expect(set, "tutorial-route-check", "the Second Axis is not set");
    }

    // The planner plans from the designs of the library.
    if !ctx.relaunch_with_library(&library_designs()) {
        return;
    }
    if walk_demonstrated(ctx, RESULTS) {
        let shown = drive::with_hands(ctx, RESULTS, |hands| {
            hands.attach(SecondaryWindow::RoughPlanner)?;
            Ok(hands.shows(
                Control::named("All figures")
                    .role(AccessibleRole::Button)
                    .in_window(SecondaryWindow::RoughPlanner),
            ))
        });
        ctx.expect(
            shown == Ok(true),
            "tutorial-route-check",
            format!("the planner shows All figures again: {shown:?}"),
        );
    }
}

/// The runs, each in a fresh app.
pub(super) fn scenarios() -> Vec<Scenario> {
    vec![Scenario {
        name: "tutorial:reading_steps_act",
        seed: super::super::existing_install,
        run: |ctx| {
            the_faceting_machine_step_is_worked(ctx);
            the_asking_steps_are_worked(ctx);
        },
    }]
}
