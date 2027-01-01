//! The walk itself, checked on one lesson (`prefs-interface-mode`): a lesson done through its
//! controls is a strict completion, and one whose control is disabled is not: its steps fail
//! and are reported, since the driver stands in for nothing.
//!
//! Single routes are checked the same way: run on the running app, with one kind of input muted
//! where the check needs a control that does nothing.

mod ledger;
mod credits;
mod editor;
mod library;
mod material_variants;
mod output;
mod reading;
mod solving;

use super::{
    super::editor::{Card, duplicate_first_tier, show_edit_tab, template_design},
    Scenario, drive, start_builtin,
};
use crate::support::{
    Ctx,
    app::pump,
    effects, library_designs,
};
use ledger::{a_recipe_that_gives_up_covers_nothing, end_presses, tell_ledger};
use super::drive::{
    Hands,
    muted::{Mute, Muted},
};
use pleochroma_cut::{
    EditorModel, GuideModel, OpticalModel, OptimizeModel, PathsModel,
    PreferencesModel, RiBatchModel, RoughPlanModel,
    harness_effects::steps::{StepOrigin, StepProblem, lesson_manifest, strict_problems},
    harness_routes::{
        control::Control,
        operator::Operator,
        table::{Key, Step, route},
    },
    harness_support::{self, SecondaryWindow},
};
use pleochroma_editor::{
    guide::{
        Goal, GuideCatalog, StartingState, WELCOME_TOUR_ID, stage_for,
        solving_events::{AUTO_SOLVE_OFF, PATHS_SENSED, TWO_TIER_APPLIED},
        viewing_events::{
            OPTICAL_DIAGNOSTICS_ENABLED, ROUGH_DESIGN_SELECTED, ROUGH_PLANNER_OPENED,
        },
    },
    long_jobs::LongJob,
};
use slint::{ComponentHandle, Model};
use std::time::Duration;
use uiprobe::AccessibleRole;

/// The lesson: two reading steps around two presses of the header's Simple | Advanced pill.
const LESSON: &str = "prefs-interface-mode";
/// The geometry label of the two runs.
const GEOMETRY: &str = "route-check";

/// What the steps of `lesson` wait for; empty for an unknown lesson.
fn goals_of(lesson: &str) -> Vec<Goal> {
    GuideCatalog::new().get(lesson).map_or_else(Vec::new, |guide| {
        guide.steps.iter().map(|step| step.goal.clone()).collect()
    })
}

/// [`walk_lesson`] for [`LESSON`].
fn walk(ctx: &mut Ctx<'_>, disabled: bool) -> Option<(Vec<StepOrigin>, bool, Vec<bool>)> {
    walk_lesson(ctx, LESSON, disabled)
}

/// Starts `lesson`, disables the pill on its action steps when `disabled` (the step's own
/// lock, which the pill honors), walks it and returns each step's origin, whether the request
/// is a strict completion, and which steps wait for an event.
fn walk_lesson(
    ctx: &mut Ctx<'_>,
    lesson: &str,
    disabled: bool,
) -> Option<(Vec<StepOrigin>, bool, Vec<bool>)> {
    let catalog = GuideCatalog::new();
    let guide = catalog.get(lesson)?;
    if !start_builtin(ctx, lesson, guide) {
        return None;
    }
    let goals = goals_of(lesson);
    let event_steps: Vec<bool> = goals.iter().map(|g| matches!(g, Goal::Event(_))).collect();
    if disabled {
        let steps = ctx.app.ui().global::<GuideModel>().get_steps();
        for (n, waits) in event_steps.iter().enumerate() {
            if let Some(mut row) = steps.row_data(n).filter(|_| *waits) {
                row.allow.advanced = false;
                steps.set_row_data(n, row);
            }
        }
        pump(100);
    }
    let stats = drive::drive_guide(ctx, lesson, lesson, GEOMETRY, Some(&goals));
    let requested = lesson_manifest(lesson, GEOMETRY, guide.steps.len());
    let strict = strict_problems(&requested, &stats.results).is_empty();
    let origins = stats.results.iter().map(|result| result.origin).collect();
    Some((origins, strict, event_steps))
}

/// Passing control: fails if a press of the real pill and
/// buttons does not count as demonstrated.
fn real_controls_are_a_strict_completion(ctx: &mut Ctx<'_>) {
    let Some((origins, strict, event_steps)) = walk(ctx, false) else {
        ctx.expect(false, "tutorial-route-check", "the lesson did not start");
        return;
    };
    ctx.expect(
        event_steps.iter().filter(|waits| **waits).count() == 2,
        "tutorial-route-check",
        "the lesson no longer has two steps that wait for an event",
    );
    ctx.expect(
        origins == vec![StepOrigin::Demonstrated; event_steps.len()] && strict,
        "tutorial-route-check",
        format!("through the real controls every step is demonstrated, got {origins:?}"),
    );
}

/// Fails if a disabled control still gives a strict
/// completion, or if the driver completes its step in the control's place.
fn a_disabled_control_is_no_strict_completion(ctx: &mut Ctx<'_>) {
    tell_ledger(ctx);
    // The findings the walk has to make are read here and do not fail the run.
    let (walked, made) = ctx.with_scratch_report(|ctx| walk(ctx, true));
    // The failed presses of the locked pill are what this run asks for.
    drop(effects::take_findings());
    let Some((origins, strict, event_steps)) = walked else {
        ctx.expect(false, "tutorial-route-check", "the lesson did not start");
        return;
    };
    let expected: Vec<StepOrigin> = event_steps
        .iter()
        .map(|waits| {
            if *waits {
                StepOrigin::Failed
            } else {
                StepOrigin::Demonstrated
            }
        })
        .collect();
    ctx.expect(
        origins == expected && !strict,
        "tutorial-route-check",
        format!("a disabled pill gives failed steps and no strict completion, got {origins:?}"),
    );
    // Anything else the walk found (a panic, a layout fault) is this run's finding.
    for finding in made.findings() {
        if !matches!(
            finding.check.as_str(),
            "tutorial-event-route" | "tutorial-step-not-completed"
        ) {
            ctx.report.add(finding.clone());
        }
    }
    ctx.expect(
        made.findings()
            .iter()
            .any(|finding| finding.check == "tutorial-event-route"),
        "tutorial-route-check",
        "the disabled pill was not reported as a failed route",
    );
}

/// Fails if a step whose goal holds when it is entered counts as demonstrated.
fn a_step_already_met_is_no_strict_completion(ctx: &mut Ctx<'_>) {
    const ALREADY_MET: &str = "harness-already-met";
    let catalog = GuideCatalog::new();
    let Some(mut guide) = catalog.get(LESSON).cloned() else {
        ctx.expect(false, "tutorial-route-check", "the lesson is missing");
        return;
    };
    ALREADY_MET.clone_into(&mut guide.id);
    let Some(step) = guide.steps.get_mut(1) else {
        ctx.expect(false, "tutorial-route-check", "the lesson has no second step");
        return;
    };
    // The picture starts in Solid.
    step.goal = Goal::ViewMode(0);
    if let Err(why) = harness_support::register_guide(guide.clone()) {
        ctx.expect(false, "tutorial-route-check", why);
        return;
    }
    let goals: Vec<Goal> = guide.steps.iter().map(|step| step.goal.clone()).collect();
    // The walk's findings are read through its results, not reported.
    let (walked, _scratch) = ctx.with_scratch_report(|ctx| {
        start_builtin(ctx, ALREADY_MET, &guide).then(|| {
            drive::drive_guide(ctx, ALREADY_MET, ALREADY_MET, GEOMETRY, Some(&goals))
        })
    });
    let Some(stats) = walked else {
        ctx.expect(false, "tutorial-route-check", "the lesson did not start");
        return;
    };
    let origins: Vec<StepOrigin> = stats.results.iter().map(|result| result.origin).collect();
    ctx.expect(
        origins
            == [
                StepOrigin::Demonstrated,
                StepOrigin::AlreadyMet { announced: false },
                StepOrigin::Demonstrated,
                StepOrigin::Demonstrated,
            ],
        "tutorial-route-check",
        format!("step 2 was already met, got {origins:?}"),
    );
    ctx.expect(
        stats.met_on_entry == 1 && stats.by_goal == 1,
        "tutorial-route-check",
        format!(
            "one step by itself and one by its goal, got {} and {}",
            stats.met_on_entry, stats.by_goal
        ),
    );
    let requested = lesson_manifest(ALREADY_MET, GEOMETRY, guide.steps.len());
    let problems = strict_problems(&requested, &stats.results);
    ctx.expect(
        problems == [(StepProblem::AlreadyMet, requested.get(1).cloned())],
        "tutorial-route-check",
        format!("the one problem is step 2 already met, got {problems:?}"),
    );
}

/// Fails if entering a step with Next does not set Keep the Design's Look as the step's stage
/// says, or changes it on a step whose stage says nothing.
fn the_look_switch_follows_the_stage(ctx: &mut Ctx<'_>) {
    const LOOK_LESSON: &str = "optimizing-optimize";
    let catalog = GuideCatalog::new();
    let Some(guide) = catalog.get(LOOK_LESSON) else {
        ctx.expect(false, "tutorial-look-switch", "the lesson is missing");
        return;
    };
    ctx.app.ui().global::<OptimizeModel>().set_keep_look(true);
    if !start_builtin(ctx, LOOK_LESSON, guide) {
        ctx.expect(false, "tutorial-look-switch", "the lesson did not start");
        return;
    }
    for index in 1..guide.steps.len() {
        let before = ctx.app.ui().global::<OptimizeModel>().get_keep_look();
        ctx.app.ui().global::<GuideModel>().invoke_next();
        pump(100);
        let wanted = stage_for(guide, index).keep_look.unwrap_or(before);
        let shown = ctx.app.ui().global::<OptimizeModel>().get_keep_look();
        ctx.expect(
            shown == wanted,
            "tutorial-look-switch",
            format!("step {index}: the switch is {shown}, expected {wanted}"),
        );
    }
    ctx.app.ui().global::<GuideModel>().invoke_close();
    pump(50);
}

/// A guide that still waits for its new design is forgotten when another one opens: the
/// design that arrives after the unsaved-changes question does not bring the first one back.
fn a_new_guide_ends_a_waiting_start(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    if let Err(why) = duplicate_first_tier(ctx.app) {
        ctx.expect(false, "duplicate-tier", why);
        return;
    }
    pump(300);
    let catalog = GuideCatalog::new();
    let Some(waiting) = catalog
        .all()
        .iter()
        .find(|guide| matches!(guide.starting_state, StartingState::Template(_)))
    else {
        ctx.expect(false, "waiting-start", "no lesson starts from a new design");
        return;
    };
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    let guide = ui.global::<GuideModel>();
    guide.invoke_start_guide(waiting.id.as_str().into());
    if !ctx.wait_for(
        "the unsaved-changes question",
        Duration::from_secs(5),
        || editor.get_unsaved_dialog_open(),
    ) {
        return;
    }
    guide.invoke_start_guide(WELCOME_TOUR_ID.into());
    editor.invoke_unsaved_dialog_discard();
    pump(1500);
    ctx.expect(
        guide.get_open() && guide.get_guide_id() == WELCOME_TOUR_ID && !guide.get_launch_pending(),
        "waiting-start",
        format!("the guide on screen is {}", guide.get_guide_id()),
    );
    ctx.check_health("a new guide ends a waiting start");
}

/// Starts `lesson` and walks it up to the step titled `title`; its index. A step that is not
/// reached is a finding.
fn at_step(ctx: &mut Ctx<'_>, lesson: &str, title: &str) -> Option<usize> {
    let catalog = GuideCatalog::new();
    let found = catalog.get(lesson).and_then(|guide| {
        let index = guide.steps.iter().position(|step| step.title == title)?;
        Some((guide, index))
    });
    let reached = found.and_then(|(guide, index)| {
        if !start_builtin(ctx, lesson, guide) {
            return None;
        }
        let goals = goals_of(lesson);
        let stats = drive::drive_to(ctx, lesson, lesson, GEOMETRY, Some(&goals), 0..index);
        (stats.why.is_empty() && drive::snap(ctx.app.ui()).at(index)).then_some(index)
    });
    ctx.expect(
        reached.is_some(),
        "tutorial-route-check",
        format!("{lesson}: the step {title:?} was not reached"),
    );
    reached
}

/// Runs the route of `key` for the step on screen; its answer and how many waits ended in
/// vain.
fn run_with(
    ctx: &mut Ctx<'_>,
    key: Key,
    lesson: &str,
    mute: Option<Mute>,
) -> (Result<(), String>, u32) {
    let title = drive::snap(ctx.app.ui()).title;
    run_titled(ctx, key, lesson, &title, mute)
}

/// [`run_with`] for the step titled `title`, for a second run after the guide moved on.
fn run_titled(
    ctx: &mut Ctx<'_>,
    key: Key,
    lesson: &str,
    title: &str,
    mute: Option<Mute>,
) -> (Result<(), String>, u32) {
    let step = Step { lesson, title };
    let Some(found) = route(key, step) else {
        return (Err(format!("no route for {key}")), 0);
    };
    tell_ledger(ctx);
    let mut missed = 0;
    let answer = drive::with_hands(ctx, lesson, |hands| {
        let mut muted = Muted::new(hands, mute);
        let answer = (found.run)(&mut muted, step);
        missed = muted.missed();
        answer
    });
    // With a muted input the failed presses are what the check asks for.
    if mute.is_some() {
        drop(effects::take_findings());
    }
    if answer.is_err() {
        harness_support::clear_picker_answers();
    }
    (answer, missed)
}

/// Fails if the card route calls a dead click a selection, or needs a second wait to select a
/// design that is selected already.
fn a_dead_design_card_is_reported(ctx: &mut Ctx<'_>) {
    const RESULTS_LESSON: &str = "library-planner-results";
    // The planner plans from the designs of the library.
    if !ctx.relaunch_with_library(&library_designs())
        || at_step(ctx, RESULTS_LESSON, "Pick a Design").is_none()
    {
        return;
    }
    let key = Key::Event(ROUGH_DESIGN_SELECTED);
    let selected = || {
        harness_support::rough_planner_window()
            .map(|window| window.global::<RoughPlanModel>().get_selected_group())
    };
    let (first, _) = run_with(ctx, key, RESULTS_LESSON, None);
    let group = selected();
    ctx.expect(
        first.is_ok() && group == Some(0),
        "tutorial-route-check",
        format!("the first design was not selected: {first:?}, selected {group:?}"),
    );
    let (dead, _) = run_with(ctx, key, RESULTS_LESSON, Some(Mute::Clicks));
    ctx.expect(
        dead.as_ref().is_err_and(|why| {
            why.contains("changed no selection (design 1 is still selected)")
        }),
        "tutorial-route-check",
        format!("a click that does nothing gave {dead:?}"),
    );
    let (again, missed) = run_with(ctx, key, RESULTS_LESSON, None);
    let group = selected();
    ctx.expect(
        again.is_ok() && group == Some(0) && missed == 0,
        "tutorial-route-check",
        format!("a selected design: {again:?}, selected {group:?}, {missed} waits in vain"),
    );
}

/// Fails if a running library batch leads the menu route to another row than Plan Rough.
fn the_planner_opens_while_a_batch_runs(ctx: &mut Ctx<'_>) {
    const PLANNER_LESSON: &str = "library-rough-planner";
    for (job, label) in [
        (LongJob::PreviewBatch, "a preview batch"),
        (LongJob::TiltBatch, "a tilt batch"),
    ] {
        if !ctx.relaunch_seeded(label, |_| Ok(())) {
            return;
        }
        let ui = ctx.app.ui().clone_strong();
        ui.global::<PreferencesModel>().set_simple_mode(false);
        pump(100);
        let held = harness_support::hold_long_job(&ui, job);
        if at_step(ctx, PLANNER_LESSON, "Open the Rough Planner").is_some() {
            let key = Key::Event(ROUGH_PLANNER_OPENED);
            let (answer, _) = run_with(ctx, key, PLANNER_LESSON, None);
            let shown = SecondaryWindow::RoughPlanner.shown_window().is_some();
            let dialog = ui.global::<RiBatchModel>().get_visible();
            ctx.expect(
                answer.is_ok() && shown && !dialog,
                "tutorial-route-check",
                format!("{label}: {answer:?}, planner shown {shown}, RI dialog {dialog}"),
            );
        }
        drop(held);
    }
}

/// Fails if the Auto-Solve route needs a second entry to choose Off when it is ticked.
fn off_is_picked_while_it_is_ticked(ctx: &mut Ctx<'_>) {
    const SOLVE_LESSON: &str = "solving-solve";
    let Some(index) = at_step(ctx, SOLVE_LESSON, "Turn auto-solve off") else {
        return;
    };
    ctx.app
        .ui()
        .global::<EditorModel>()
        .set_auto_solve_budget_ms(0);
    pump(100);
    let key = Key::Event(AUTO_SOLVE_OFF);
    let mute = Some(Mute::Forbidden("Auto-Solve 1 s"));
    let (answer, _) = run_with(ctx, key, SOLVE_LESSON, mute);
    ctx.expect(
        answer.is_ok(),
        "tutorial-route-check",
        format!("choosing Off again gave {answer:?}"),
    );
    let ui = ctx.app.ui().clone_strong();
    ctx.wait_for("the Auto-Solve step is done", Duration::from_secs(10), || {
        let now = drive::snap(&ui);
        now.done() || !now.at(index)
    });
    let budget = ui.global::<EditorModel>().get_auto_solve_budget_ms();
    ctx.expect(
        budget == 0,
        "tutorial-route-check",
        format!("the Auto-Solve time reads {budget} ms"),
    );
}

/// Fails if a sweep route does not name a Use button that does nothing.
fn a_dead_use_button_is_named(ctx: &mut Ctx<'_>) {
    const SWEEP_LESSON: &str = "optimizing-sweep";
    const TWO_TIER_LESSON: &str = "optimizing-sweep-two-tiers";
    if at_step(ctx, SWEEP_LESSON, "Run a sweep and use an angle").is_some() {
        let key = Key::Goal("pavilion mains moved");
        let mute = Some(Mute::Press("Use "));
        let before = harness_support::editor_design();
        let (answer, missed) = run_with(ctx, key, SWEEP_LESSON, mute);
        let after = harness_support::editor_design();
        ctx.expect(
            before.is_some() && after == before && missed == 1 && answer
                .as_ref()
                .is_err_and(|why| why.contains("did not set Pavilion Main to 42 degrees")),
            "tutorial-route-check",
            format!("a dead Use button gave {answer:?}, {missed} unfulfilled wait(s)"),
        );
    }
    if !ctx.relaunch_seeded("the two-tier sweep", |_| Ok(())) {
        return;
    }
    let title = "Run a two-tier sweep and use a pair";
    if at_step(ctx, TWO_TIER_LESSON, title).is_none() {
        return;
    }
    let key = Key::Event(TWO_TIER_APPLIED);
    let mute = Some(Mute::Press("Use These Angles"));
    let before = harness_support::editor_design();
    let (answer, missed) = run_with(ctx, key, TWO_TIER_LESSON, mute);
    let after = harness_support::editor_design();
    ctx.expect(
        before.is_some() && after == before && missed == 1 && answer
            .as_ref()
            .is_err_and(|why| why.as_str() == "Use These Angles changed no tier angle"),
        "tutorial-route-check",
        format!("a dead Use These Angles button gave {answer:?}, {missed} unfulfilled wait(s)"),
    );
}

/// Fails if the sensing route takes the Diagnostics panel's button of the same name.
fn the_paths_route_passes_the_diagnostics_button(ctx: &mut Ctx<'_>) {
    const PATHS_LESSON: &str = "optimizing-explore-paths";
    let Some(index) = at_step(ctx, PATHS_LESSON, "Let the app say what it sees") else {
        return;
    };
    let path_traced = Control::named("Path-Traced").role(AccessibleRole::Button);
    let mut hands = Hands::new(ctx, PATHS_LESSON);
    let pressed = hands.press(path_traced);
    end_presses(hands.take().0, pressed.is_ok(), false);
    if let Err(why) = pressed {
        ctx.expect(false, "tutorial-route-check", why);
        return;
    }
    pump(300);
    let key = Key::Event(OPTICAL_DIAGNOSTICS_ENABLED);
    let ui = ctx.app.ui().clone_strong();
    let optical = ui.global::<OpticalModel>();
    let mark = harness_support::tutorial_event_count(OPTICAL_DIAGNOSTICS_ENABLED);
    let (muted, missed) = run_with(ctx, key, PATHS_LESSON, Some(Mute::Clicks));
    if !ctx.expect(
        muted.as_ref().is_err_and(|why| {
            why.split_once("; ").is_some_and(|(what, input)| {
                what == "Enable Optical Diagnostics did not switch on and report it"
                    && input.starts_with("click ")
            })
        })
            && missed == 1 && optical.get_panel_open() && !optical.get_enabled()
            && harness_support::tutorial_event_count(OPTICAL_DIAGNOSTICS_ENABLED) == mark,
        "tutorial-diagnostics-muted",
        format!("the muted checkbox gave {muted:?}, {missed} unfulfilled wait(s), enabled {}", optical.get_enabled()),
    ) {
        return;
    }
    let (switched, _) = run_with(ctx, key, PATHS_LESSON, None);
    let panel = (
        optical.get_panel_open(),
        optical.get_enabled(),
        optical.get_pattern_sensed(),
    );
    ctx.expect(
        switched.is_ok() && panel == (true, true, false)
            && harness_support::tutorial_event_count(OPTICAL_DIAGNOSTICS_ENABLED) == mark + 1,
        "tutorial-route-check",
        format!("the diagnostics: {switched:?}, open, enabled and sensed {panel:?}"),
    );
    let key = Key::Event(PATHS_SENSED);
    let (sensed, _) = run_with(ctx, key, PATHS_LESSON, None);
    let has_sensing = ui.global::<PathsModel>().get_has_sensing();
    ctx.expect(
        sensed.is_ok() && has_sensing,
        "tutorial-route-check",
        format!("the sensing: {sensed:?}, the view has it: {has_sensing}"),
    );
    ctx.wait_for("the sensing step is done", Duration::from_secs(10), || {
        let now = drive::snap(&ui);
        now.done() || !now.at(index)
    });
}

/// The runs, each in a fresh app.
pub(super) fn scenarios() -> Vec<Scenario> {
    let mut all = vec![
        Scenario {
            name: "tutorial:a_new_guide_ends_a_waiting_start",
            seed: super::existing_install,
            run: a_new_guide_ends_a_waiting_start,
        },
        Scenario {
            name: "tutorial:the_look_switch_follows_the_stage",
            seed: super::existing_install,
            run: the_look_switch_follows_the_stage,
        },
        Scenario {
            name: "tutorial:route_check_real",
            seed: super::existing_install,
            run: real_controls_are_a_strict_completion,
        },
        Scenario {
            name: "tutorial:route_check_already_met",
            seed: super::existing_install,
            run: a_step_already_met_is_no_strict_completion,
        },
        Scenario {
            name: "tutorial:route_check_disabled",
            seed: super::existing_install,
            run: a_disabled_control_is_no_strict_completion,
        },
        Scenario {
            name: "tutorial:route_check_recipe_gives_up",
            seed: super::existing_install,
            run: a_recipe_that_gives_up_covers_nothing,
        },
        Scenario {
            name: "tutorial:route_check_files",
            seed: super::existing_install,
            run: output::two_lessons_with_the_same_file_name_both_pass,
        },
        Scenario {
            name: "tutorial:route_check_queue",
            seed: super::existing_install,
            run: output::a_lesson_that_stops_with_the_queue_running_lets_the_job_go,
        },
        Scenario {
            name: "tutorial:route_check_planner",
            seed: super::existing_install,
            run: a_dead_design_card_is_reported,
        },
        Scenario {
            name: "tutorial:route_check_menu",
            seed: super::existing_install,
            run: the_planner_opens_while_a_batch_runs,
        },
        Scenario {
            name: "tutorial:route_check_auto_solve",
            seed: super::existing_install,
            run: off_is_picked_while_it_is_ticked,
        },
        Scenario {
            name: "tutorial:route_check_sweep",
            seed: super::existing_install,
            run: a_dead_use_button_is_named,
        },
        Scenario {
            name: "tutorial:route_check_paths",
            seed: super::existing_install,
            run: the_paths_route_passes_the_diagnostics_button,
        },
        Scenario {
            name: "tutorial:route_check_import",
            seed: super::existing_install,
            run: library::a_refused_import_is_named_and_a_good_one_passes,
        },
        Scenario {
            name: "tutorial:route_check_shape",
            seed: super::existing_install,
            run: library::a_shape_selection_needs_its_own_list,
        },
        Scenario {
            name: "tutorial:route_check_range",
            seed: super::existing_install,
            run: library::a_range_without_its_list_is_reported,
        },
        Scenario {
            name: "tutorial:route_check_filter_reset",
            seed: super::existing_install,
            run: library::a_scrolled_filter_reset_needs_its_own_page,
        },
    ];
    all.extend(credits::scenarios());
    all.extend(editor::scenarios());
    all.extend(material_variants::scenarios());
    all.extend(reading::scenarios());
    all.extend(solving::scenarios());
    all
}

