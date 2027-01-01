//! Scenario: the Help window (F1, search, topics, the glossary, both ways of closing it).
//!
//! GAP: the Help window has no route to the glossary of its own (`open_glossary` is only handled
//! on the main window), so `help_window` opens the glossary through the main window's `HelpModel`
//! while the Help window is up.

use super::{
    Scenario, existing_install,
    secondary_windows::{close_with_title_bar, wait_open},
};
use pleochroma_cut::{EditorModel, ManualState, PreferencesModel, RoughPlanModel, Theme};
use pleochroma_cut::gui::help::{manual, topics};
use pleochroma_cut::harness_effects::judges::help_topic::TopicShown;
use crate::support::{
    Ctx, SecondaryWindow, Skip,
    app::{pump, wait_until},
    effects::Credit,
};
use pleochroma_cut::{HelpModel, MainWindow, harness_support};
use slint::{ComponentHandle, Model};
use std::time::Duration;

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "help_window",
            seed: existing_install,
            run: help_window,
        },
        Scenario {
            name: "a_search_after_a_failed_build_says_that_it_failed",
            seed: existing_install,
            run: a_search_after_a_failed_build_says_that_it_failed,
        },
        Scenario {
            name: "closing_the_main_window_closes_help",
            seed: existing_install,
            run: closing_the_main_window_closes_help,
        },
        Scenario {
            name: "the_open_windows_switch_together",
            seed: existing_install,
            run: the_open_windows_switch_together,
        },
    ]
}

/// The system refuses the manual's thread once: the window says that the manual could not be
/// loaded, also under a search, and Contents builds it and runs the search that waits. Fails when
/// the window says that nothing matches, or the search has to be typed again.
fn a_search_after_a_failed_build_says_that_it_failed(ctx: &mut Ctx<'_>) {
    if manual::is_built() {
        ctx.skip(Skip::NotOnThisMachine("the manual is built already".into()));
        return;
    }
    let fault = harness_support::refuse_next_thread("help-manual");
    ctx.press("F1");
    let opened = wait_open(SecondaryWindow::Help, true, 10);
    let window = harness_support::help_window().filter(|_| opened);
    let Some(window) = window else {
        ctx.expect(false, "help-opens-f1", "F1 did not open the Help window");
        return;
    };
    ctx.expect(fault.reached(), "help-failed-build", "no thread was asked for");
    let model = window.global::<HelpModel>();
    model.set_search_text("facet".into());
    model.invoke_search("facet".into());
    pump(200);
    ctx.expect(
        model.get_manual_state() == ManualState::Failed
            && model.invoke_search_line()
                == "The manual could not be loaded. Press Contents to try again.",
        "help-failed-build",
        format!("the search says {:?}", model.invoke_search_line()),
    );
    model.invoke_open_topic("README".into());
    ctx.wait_for(
        "the search runs once the manual is there",
        Duration::from_secs(60),
        || model.get_manual_state() == ManualState::Ready && model.get_hits().row_count() > 0,
    );
    model.invoke_close_window();
    pump(200);
    ctx.check_health("a search after a failed build");
}

/// Closing the main window with Help open takes the Help window with it.
fn closing_the_main_window_closes_help(ctx: &mut Ctx<'_>) {
    ctx.press("F1");
    let opened = wait_open(SecondaryWindow::Help, true, 10);
    ctx.expect(opened, "help-opens-f1", "F1 did not open the Help window");
    if !opened {
        return;
    }
    // The title-bar close, not the restart: the harness's own shutdown closes Help by itself.
    let ui = ctx.app.ui().clone_strong();
    close_with_title_bar(ui.window());
    let closed = !ui.window().is_visible();
    drop(ui);
    ctx.expect(closed, "main-window-closes", "the main window stayed open");
    ctx.expect(
        harness_support::help_window().is_none(),
        "help-closes-with-main",
        "the Help window outlived the main window",
    );
    if ctx.restart("restart after closing with Help open", || Ok(())) {
        ctx.check_health("closing the main window with Help open");
    }
}

/// The main window, the planner and the Material Reference switch their palette in one turn.
fn the_open_windows_switch_together(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    ui.global::<RoughPlanModel>().invoke_open();
    ui.global::<EditorModel>()
        .invoke_open_material_reference("Diamond".into());
    let open = wait_open(SecondaryWindow::RoughPlanner, true, 10)
        && wait_open(SecondaryWindow::MaterialReference, true, 10);
    ctx.expect(
        open,
        "windows-open",
        "the Rough Planner and the Material Reference did not both open",
    );
    let (Some(planner), Some(reference)) = (
        harness_support::rough_planner_window(),
        harness_support::material_reference_window(),
    ) else {
        return;
    };
    let preferences = ui.global::<PreferencesModel>();
    for on in [true, false] {
        preferences.set_high_contrast(on);
        preferences.invoke_high_contrast_changed(on);
        let seen = [
            ui.global::<Theme>().get_high_contrast(),
            planner.global::<Theme>().get_high_contrast(),
            reference.global::<Theme>().get_high_contrast(),
        ];
        ctx.expect(
            seen == [on; 3],
            "windows-switch-together",
            format!("high contrast {on}: main, planner, reference show {seen:?}"),
        );
    }
    ctx.check_health("high contrast in the open windows");
}

/// Opens the Help window with F1 and with `HelpModel.open_topic`; searches the manual and gets
/// hits; opens the glossary; closes the window with its own close callback and with the title
/// bar. The window is open exactly when expected each time.
fn help_window(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    ctx.press("F1");
    let opened = wait_open(SecondaryWindow::Help, true, 10);
    ctx.expect(opened, "help-opens-f1", "F1 did not open the Help window");
    if !opened {
        return;
    }
    ctx.sweep_secondary(SecondaryWindow::Help, "opened with F1");
    search_manual(ctx);
    ui.global::<HelpModel>().invoke_open_glossary("".into());
    pump(300);
    ctx.expect(
        ui.global::<HelpModel>().get_glossary_open(),
        "help-glossary",
        "the glossary did not open while the Help window was up",
    );
    ui.global::<HelpModel>().set_glossary_open(false);
    pump(150);
    // Read while the window is up: closing only hides it, so its list stays as it is here.
    let before = topic_on_screen();
    if let Some(window) = harness_support::help_window() {
        window.global::<HelpModel>().invoke_close_window();
    }
    pump(300);
    ctx.expect(
        !harness_support::is_window_open(SecondaryWindow::Help),
        "help-closes",
        "the Help window is still open after its close callback",
    );
    topic_then_title_bar(ctx, &ui, before.as_deref());
    ctx.check_health("Help window");
}

/// Searches the open Help window for a term the manual certainly holds and sweeps the results.
fn search_manual(ctx: &mut Ctx<'_>) {
    let Some(window) = harness_support::help_window() else {
        return;
    };
    let model = window.global::<HelpModel>();
    model.set_search_text("facet".into());
    model.invoke_search("facet".into());
    let credit = Credit::callback("HelpModel.search");
    let found = wait_until(Duration::from_secs(10), || {
        model.get_searching() && model.get_hits().row_count() > 0
    });
    ctx.expect(
        found,
        "help-search",
        format!(
            "searching the manual for \"facet\" gave no hits (status: {})",
            model.get_status()
        ),
    );
    credit.judge(found);
    if found {
        ctx.sweep_secondary(SecondaryWindow::Help, "search results");
    }
    model.set_search_text("".into());
    model.invoke_search("".into());
    pump(200);
}

/// The topic of the current row of the Help window's chapter list, while the window is shown.
fn topic_on_screen() -> Option<String> {
    harness_support::help_window()?
        .global::<HelpModel>()
        .get_nav()
        .iter()
        .find(|row| row.current)
        .map(|row| row.topic.to_string())
}

/// Why the Help window does not show the status strip's topic after `before`.
fn topic_problem(before: Option<&str>) -> Option<String> {
    let Some(window) = harness_support::help_window() else {
        return Some("the Help window is gone".to_owned());
    };
    let model = window.global::<HelpModel>();
    let current = topic_on_screen();
    let chapter = model
        .get_nav()
        .iter()
        .find(|row| row.open)
        .map(|row| row.label);
    let title = model.get_chapter_title();
    let status = model.get_status();
    TopicShown {
        before,
        current: current.as_deref(),
        chapter: chapter.as_deref(),
        title: &title,
        status: &status,
        blocks: model.get_blocks().row_count(),
    }
    .problem(topics::STATUS_STRIP)
}

/// `HelpModel.open_topic` shows the window again at the topic; the title-bar close hides it.
fn topic_then_title_bar(ctx: &mut Ctx<'_>, ui: &MainWindow, before: Option<&str>) {
    let credit = Credit::callback("HelpModel.open_topic");
    ui.global::<HelpModel>()
        .invoke_open_topic(topics::STATUS_STRIP.into());
    let opened = wait_open(SecondaryWindow::Help, true, 10);
    ctx.expect(
        opened,
        "help-opens-topic",
        "HelpModel.open_topic did not open the Help window",
    );
    if !opened {
        credit.failed();
        return;
    }
    ctx.wait_for(
        "the Help window reaches the topic",
        Duration::from_secs(10),
        || topic_on_screen().as_deref() == Some(topics::STATUS_STRIP),
    );
    let problem = topic_problem(before);
    credit.judge(problem.is_none());
    ctx.expect(
        problem.is_none(),
        "help-chapter",
        problem.unwrap_or_default(),
    );
    ctx.sweep_secondary(SecondaryWindow::Help, "opened on a topic");
    if let Some(window) = harness_support::help_window() {
        close_with_title_bar(window.window());
    }
    ctx.expect(
        !harness_support::is_window_open(SecondaryWindow::Help),
        "help-closes-title-bar",
        "the Help window is still open after the title-bar close",
    );
}
