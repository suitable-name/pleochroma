//! Scenarios: a guide recipe that waits, behind a running solve or for the corner rings,
//! dies with whatever the learner does next.
//!
//! The recipe (type an index offset, then Solve) waits because the editor says it is busy; the
//! scenario sets that fact itself, so the order is fixed and no real solve is timed. Then the
//! learner goes back, closes the guide, picks another row or replaces the design, the busy fact
//! is cleared and the real retry timers run. Only the last, undisturbed press may edit.

use super::{
    Scenario,
    editor::{Card, replace_template, show_edit_tab, template_design},
    existing_install,
};
use crate::support::{Ctx, app::pump};
use pleochroma_cut::{
    EditorModel, GuideModel, MainWindow, ManipulateModel, SolidPreviewModel, TemplateGalleryModel,
    harness_support, harness_support::HeldJob,
};
use pleochroma_editor::{
    guide::{Goal, Guide, GuideCategory, GuideStep, Perform},
    long_jobs::LongJob,
};
use slint::{ComponentHandle, Model};
use std::time::Duration;

/// The id of the scenario's own lesson.
const LESSON: &str = "harness-guide-retries";
/// The index offset the recipe types, in teeth.
const OFFSET: f64 = 3.0;

/// The id of the pick lesson.
const PICK_LESSON: &str = "harness-guide-pick";
/// The template tier the pick recipe works on.
const PICK_TIER: &str = "Lower Girdle";

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "guide_retries_die_with_the_step_row_and_design",
            seed: existing_install,
            run: guide_retries_die_with_the_step_row_and_design,
        },
        Scenario {
            name: "guide_pick_recipe_dies_when_the_guide_closes",
            seed: existing_install,
            run: guide_pick_recipe_dies_when_the_guide_closes,
        },
        Scenario {
            name: "guide_pick_recipe_gives_back_the_mode_it_started",
            seed: existing_install,
            run: guide_pick_recipe_gives_back_the_mode_it_started,
        },
        Scenario {
            name: "a_mode_the_learner_starts_after_the_recipe_is_left_alone",
            seed: existing_install,
            run: a_mode_the_learner_starts_after_the_recipe_is_left_alone,
        },
    ]
}

/// A reading step, then a step whose recipe picks a corner for [`PICK_TIER`].
fn pick_lesson() -> Guide {
    Guide::new(
        PICK_LESSON,
        "Waiting for rings",
        "Exercise the timer of the pick recipe.",
        GuideCategory::Solving,
    )
    .step(
        GuideStep::new("Read", "Read this.")
            .actions(["Press Next."])
            .check("The next step."),
    )
    .step(
        GuideStep::new("Pick", "Pick a corner.")
            .actions(["Click Pick in View."])
            .check("A corner is picked.")
            .goal(
                Goal::TierExists("Never cut".to_owned()),
                "a tier nothing adds",
            )
            .perform(Perform::PickMeetCorner(PICK_TIER.to_owned())),
    )
}

/// Makes [`PICK_TIER`] meet two named facets, so it has corners to pick; returns its row.
fn prepare_pick_tier(ctx: &mut Ctx<'_>, ui: &MainWindow) -> Option<i32> {
    let editor = ui.global::<EditorModel>();
    let tiers = editor.get_tiers();
    let found = (0..tiers.row_count())
        .filter_map(|i| tiers.row_data(i).map(|row| (i, row)))
        .find(|(_, row)| row.name.as_str() == PICK_TIER);
    let Some((index, item)) = found else {
        ctx.expect(false, "pick-tier", "the template has no Lower Girdle");
        return None;
    };
    let row = i32::try_from(index).ok()?;
    editor.set_selected_tier_index(row);
    editor.invoke_save_tier(
        row,
        item.angle_full,
        1,
        "Pavilion Main, Girdle".into(),
        item.name,
        item.indices_full,
    );
    pump(300);
    ctx.wait_for("the Facets edit solves", Duration::from_secs(30), || {
        !editor.get_solve_running()
    });
    Some(row)
}

/// The pick recipe's repeating timer outlives no closed guide, which ends
/// no run on its own. An undisturbed press then picks. Fails when the timer's own liveness
/// check is removed.
fn guide_pick_recipe_dies_when_the_guide_closes(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    let guide = ui.global::<GuideModel>();
    let manipulate = ui.global::<ManipulateModel>();
    ctx.wait_for(
        "the new design's first solve ends",
        Duration::from_secs(30),
        || !editor.get_solve_running(),
    );
    let Some(row) = prepare_pick_tier(ctx, &ui) else {
        return;
    };
    if let Err(message) = harness_support::register_guide(pick_lesson()) {
        ctx.expect(false, "lesson-registered", message);
        return;
    }
    let press = || {
        guide.invoke_start_guide(PICK_LESSON.into());
        pump(100);
        guide.invoke_next();
        pump(300);
        editor.set_selected_tier_index(0);
        pump(50);
        guide.invoke_go_on();
        pump(100);
    };

    press();
    ctx.expect(
        editor.get_selected_tier_index() == row && !manipulate.get_pick_mode(),
        "pick-recipe-waits",
        "the recipe did not pick its row and wait for the rings",
    );
    let before = harness_support::design_revision();
    guide.invoke_close();
    pump(1500);
    ctx.expect(
        !manipulate.get_pick_mode() && harness_support::design_revision() == before,
        "closed-guide-picks-nothing",
        "the pick recipe went on after the guide was closed",
    );

    press();
    editor.set_selected_tier_index(0);
    pump(1500);
    ctx.expect(
        !manipulate.get_pick_mode() && harness_support::design_revision() == before,
        "row-switch-ends-the-pick",
        "the pick recipe went on for a row the learner picked meanwhile",
    );
    guide.invoke_close();

    press();
    ctx.wait_for(
        "the undisturbed pick recipe acts",
        Duration::from_secs(30),
        || manipulate.get_pick_mode() || harness_support::design_revision() != before,
    );
    guide.invoke_close();
    pump(300);
    ctx.expect(
        !manipulate.get_pick_mode(),
        "closed-guide-ends-the-mode",
        "the pick mode the recipe started stayed on after the guide was closed",
    );
    ctx.check_health("held back pick recipe");
}

/// Makes a design with a tier the pick recipe can work on and registers the pick lesson.
fn pick_setup(ctx: &mut Ctx<'_>) -> Option<MainWindow> {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return None;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    ctx.wait_for(
        "the new design's first solve ends",
        Duration::from_secs(30),
        || !editor.get_solve_running(),
    );
    prepare_pick_tier(ctx, &ui)?;
    if let Err(message) = harness_support::register_guide(pick_lesson()) {
        ctx.expect(false, "lesson-registered", message);
        return None;
    }
    Some(ui)
}

/// Starts the pick lesson up to its recipe step, with row 0 picked.
fn open_pick_lesson(ui: &MainWindow) {
    let guide = ui.global::<GuideModel>();
    guide.invoke_start_guide(PICK_LESSON.into());
    pump(100);
    guide.invoke_next();
    pump(300);
    ui.global::<EditorModel>().set_selected_tier_index(0);
    pump(50);
}

/// Presses Next and turns the loop until the recipe has started pick mode.
fn press_until_armed(ui: &MainWindow) -> bool {
    let manipulate = ui.global::<ManipulateModel>();
    ui.global::<GuideModel>().invoke_go_on();
    for _ in 0..100 {
        if manipulate.get_pick_mode() {
            break;
        }
        pump(20);
    }
    manipulate.get_pick_mode()
}

/// Back and Close take the mode the recipe started with them: the Cut slider, pick mode and
/// the design are as before the press.
fn guide_pick_recipe_gives_back_the_mode_it_started(ctx: &mut Ctx<'_>) {
    let Some(ui) = pick_setup(ctx) else {
        return;
    };
    let guide = ui.global::<GuideModel>();
    let manipulate = ui.global::<ManipulateModel>();
    let preview = ui.global::<SolidPreviewModel>();
    for close in [false, true] {
        open_pick_lesson(&ui);
        let cutoff = preview.get_tier_cutoff();
        let revision = harness_support::design_revision();
        if !ctx.expect(
            press_until_armed(&ui),
            "pick-recipe-starts",
            "the recipe did not start pick mode",
        ) {
            return;
        }
        if close {
            guide.invoke_close();
            pump(200);
        } else {
            guide.invoke_back();
        }
        ctx.expect(
            !manipulate.get_pick_mode()
                && preview.get_tier_cutoff() == cutoff
                && harness_support::design_revision() == revision,
            "ended-recipe-gives-the-mode-back",
            format!("pick mode, Cut slider or design differ after close = {close}"),
        );
        guide.invoke_close();
        pump(100);
    }
    ctx.check_health("pick recipe gives the mode back");
}

/// The learner leaves the mode the recipe started and switches it on himself: it stays his.
fn a_mode_the_learner_starts_after_the_recipe_is_left_alone(ctx: &mut Ctx<'_>) {
    let Some(ui) = pick_setup(ctx) else {
        return;
    };
    let manipulate = ui.global::<ManipulateModel>();
    open_pick_lesson(&ui);
    if !ctx.expect(
        press_until_armed(&ui),
        "pick-recipe-starts",
        "the recipe did not start pick mode",
    ) {
        return;
    }
    manipulate.set_pick_mode(false);
    manipulate.invoke_pick_toggled();
    pump(300);
    manipulate.set_pick_mode(true);
    manipulate.invoke_pick_toggled();
    ui.global::<GuideModel>().invoke_close();
    pump(300);
    ctx.expect(
        manipulate.get_pick_mode(),
        "own-mode-is-left-alone",
        "the pick mode the learner started was taken from him",
    );
    manipulate.set_pick_mode(false);
    manipulate.invoke_pick_toggled();
    ctx.check_health("own pick mode");
}

/// A reading step (so Back has somewhere to go), then the step with the recipe.
fn lesson() -> Guide {
    Guide::new(
        LESSON,
        "Held back recipes",
        "Exercise the retry of a recipe that waits.",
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
            .check("The offset is 3.")
            .goal(Goal::GearIndexOffset(OFFSET), "an index offset of 3")
            .perform(Perform::GearIndexOffset("3".to_owned()).then(Perform::solve())),
    )
}

/// Whether the design on screen carries the recipe's offset.
fn edited(ui: &MainWindow) -> bool {
    ui.global::<EditorModel>()
        .get_design_gear_index_offset()
        .parse::<f64>()
        .is_ok_and(|teeth| (teeth - OFFSET).abs() < 1e-9)
}

/// Starts the lesson and goes to the recipe step.
fn open_lesson(ui: &MainWindow) {
    let guide = ui.global::<GuideModel>();
    guide.invoke_start_guide(LESSON.into());
    pump(100);
    guide.invoke_next();
    pump(100);
}

/// Makes the editor busy, picks row 0 and presses Next on the recipe step.
fn press_while_busy(ui: &MainWindow) -> HeldJob {
    let held = harness_support::hold_long_job(ui, LongJob::DeepSolve);
    ui.global::<EditorModel>().set_selected_tier_index(0);
    pump(50);
    ui.global::<GuideModel>().invoke_go_on();
    held
}

/// Ends the busy fact, delivers a late tick and lets the retry timer run, then checks that
/// nothing was edited and nothing is waiting any more.
fn expect_dropped(ctx: &mut Ctx<'_>, ui: &MainWindow, held: HeldJob, after: &str) {
    let guide = ui.global::<GuideModel>();
    drop(held);
    pump(50);
    guide.invoke_perform_tick();
    pump(900);
    ctx.expect(
        !edited(ui),
        "held-recipe-edits-nothing",
        format!("the recipe held back before {after} edited the design"),
    );
    ctx.expect(
        !guide.get_perform_busy() && !guide.get_step_done(),
        "held-recipe-does-not-resume",
        format!("the recipe held back before {after} is still waiting or completed the step"),
    );
}

/// The press was held back: the step still waits and nothing was edited.
fn expect_held(ctx: &mut Ctx<'_>, ui: &MainWindow, before: &str) {
    pump(100);
    ctx.expect(
        ui.global::<GuideModel>().get_perform_busy() && !edited(ui),
        "recipe-held-back",
        format!("the recipe did not wait for the busy editor before {before}"),
    );
}

/// Back, closing the guide, another row (before and after the delayed start)
/// and a replaced design each drop the held-back recipe; an undisturbed press then applies it
/// exactly once. Fails when the retry timer's or the delayed start's own check is removed.
fn guide_retries_die_with_the_step_row_and_design(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    let guide = ui.global::<GuideModel>();
    ctx.wait_for(
        "the new design's first solve ends",
        Duration::from_secs(30),
        || !editor.get_solve_running(),
    );
    if let Err(message) = harness_support::register_guide(lesson()) {
        ctx.expect(false, "lesson-registered", message);
        return;
    }
    open_lesson(&ui);
    if !ctx.expect(
        guide.get_open() && guide.get_step_index() == 1 && guide.get_offers_perform(),
        "recipe-step-open",
        "the lesson did not reach its recipe step",
    ) {
        return;
    }

    let held = press_while_busy(&ui);
    expect_held(ctx, &ui, "Back");
    guide.invoke_back();
    expect_dropped(ctx, &ui, held, "Back");
    guide.invoke_next();
    pump(100);

    let held = press_while_busy(&ui);
    expect_held(ctx, &ui, "close");
    guide.invoke_close();
    expect_dropped(ctx, &ui, held, "close");
    open_lesson(&ui);

    let held = press_while_busy(&ui);
    expect_held(ctx, &ui, "a row switch");
    editor.set_selected_tier_index(1);
    expect_dropped(ctx, &ui, held, "a row switch");

    // The row changes before the delayed start has run at all.
    let held = press_while_busy(&ui);
    editor.set_selected_tier_index(2);
    expect_dropped(ctx, &ui, held, "a row switch ahead of the delayed start");

    let held = press_while_busy(&ui);
    expect_held(ctx, &ui, "a design replacement");
    show_edit_tab(ctx.app);
    if let Err(why) = replace_template(ctx.app, Card::First) {
        let state = new_design_state(&ui);
        ctx.expect(false, "second-template", format!("{why}; {state}"));
        return;
    }
    expect_dropped(ctx, &ui, held, "a design replacement");
    ctx.wait_for(
        "the replacement's first solve ends",
        Duration::from_secs(30),
        || !editor.get_solve_running(),
    );

    expect_current_press_applies_once(ctx, &ui);
    guide.invoke_close();
    ctx.check_health("held back guide recipes");
}

/// What decides whether a template design can replace the open one, for a finding.
fn new_design_state(ui: &MainWindow) -> String {
    let editor = ui.global::<EditorModel>();
    format!(
        "New Design open {}, unsaved question {}, gallery cards {}, toast {:?}",
        editor.get_new_dialog_open(),
        editor.get_unsaved_dialog_open(),
        ui.global::<TemplateGalleryModel>().get_shapes().row_count(),
        ui.get_toast_message()
    )
}

/// Control: nothing disturbs this press, so the held recipe applies, exactly once.
fn expect_current_press_applies_once(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let guide = ui.global::<GuideModel>();
    let held = press_while_busy(ui);
    expect_held(ctx, ui, "the control");
    drop(held);
    ctx.wait_for(
        "the held recipe runs and the step completes",
        Duration::from_secs(30),
        || guide.get_step_done() || guide.get_step_index() != 1,
    );
    ctx.expect(
        edited(ui),
        "current-recipe-applies",
        "the undisturbed press did not apply the offset",
    );
    let applied = harness_support::design_revision();
    guide.invoke_perform_tick();
    pump(900);
    ctx.expect(
        harness_support::design_revision() == applied,
        "current-recipe-applies-once",
        "a late tick edited the design again",
    );
}
