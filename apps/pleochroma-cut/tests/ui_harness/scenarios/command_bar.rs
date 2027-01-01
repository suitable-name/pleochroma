//! Scenarios: the command bar in the wired app: its hint line, its menus and the Deep Solve
//! button's reasons.

use super::{
    Scenario,
    design_helpers::allow_deep_solve,
    editor::solved_template,
    existing_install,
    controls::{lock_guide, unlock_guide},
    meet_pick::prepare_tier,
    tooltips::{leave, opened_over},
};
use crate::support::{Ctx, HarnessApp, app::pump, driving};
use pleochroma_cut::{
    CommandModel, EditorModel, SolverState, HoverHint, MainWindow, VerdictModel, VerdictReasonData,
    harness_routes::control::Control, harness_support,
};
use pleochroma_editor::long_jobs::LongJob;
use slint::{
    ComponentHandle, LogicalPosition, ModelRc, SharedString, VecModel, platform::WindowEvent,
};
use std::time::Duration;
use uiprobe::{AccessibleRole, ElementHandle};

/// How long the solve after an edit may take.
const WORKER: Duration = Duration::from_secs(60);
const SOLVE_MENU: &str = "Auto-Solve Menu";
const BASELINE_MENU: &str = "Baseline Menu";

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "the_solve_hint_names_the_check_count_only_when_it_is_there_in_the_app",
            seed: existing_install,
            run: the_solve_hint_names_the_check_count_only_when_it_is_there_in_the_app,
        },
        Scenario {
            name: "the_hint_line_goes_with_the_pointer_in_the_app",
            seed: existing_install,
            run: the_hint_line_goes_with_the_pointer_in_the_app,
        },
        Scenario {
            name: "a_button_that_is_replaced_leaves_no_hint",
            seed: existing_install,
            run: a_button_that_is_replaced_leaves_no_hint,
        },
        Scenario {
            name: "the_baseline_menu_is_whole_in_the_narrow_bar",
            seed: existing_install,
            run: the_baseline_menu_is_whole_in_the_narrow_bar,
        },
        Scenario {
            name: "a_click_elsewhere_closes_the_solve_and_the_baseline_menu",
            seed: existing_install,
            run: a_click_elsewhere_closes_the_solve_and_the_baseline_menu,
        },
        Scenario {
            name: "the_auto_solve_menu_works_with_the_keyboard",
            seed: existing_install,
            run: the_auto_solve_menu_works_with_the_keyboard,
        },
        Scenario {
            name: "deep_solve_says_why_it_is_greyed_out_in_the_app",
            seed: existing_install,
            run: deep_solve_says_why_it_is_greyed_out_in_the_app,
        },
        Scenario {
            name: "a_locked_file_row_shows_one_tooltip_with_the_reason",
            seed: existing_install,
            run: a_locked_file_row_shows_one_tooltip_with_the_reason,
        },
        Scenario {
            name: "the_bar_shows_the_names_its_panel_has_room_for_in_the_app",
            seed: existing_install,
            run: the_bar_shows_the_names_its_panel_has_room_for_in_the_app,
        },
        Scenario {
            name: "the_deep_solve_place_keeps_its_width_in_the_app",
            seed: existing_install,
            run: the_deep_solve_place_keeps_its_width_in_the_app,
        },
        Scenario {
            name: "a_locked_control_ignores_the_screen_reader_press_in_the_app",
            seed: existing_install,
            run: a_locked_control_ignores_the_screen_reader_press_in_the_app,
        },
    ]
}

/// Moves the pointer onto the middle of the drawn button labelled `label`.
fn point_at(app: &HarnessApp, label: &str) -> bool {
    let view = app.main_view();
    let target = view.by_label(label).into_iter().find(|element| {
        let size = element.size();
        element.accessible_role() == Some(AccessibleRole::Button)
            && size.width > 0.0
            && size.height > 0.0
    });
    let Some(element) = target else {
        return false;
    };
    let origin = element.absolute_position();
    let size = element.size();
    let position = LogicalPosition::new(origin.x + size.width / 2.0, origin.y + size.height / 2.0);
    app.ui()
        .window()
        .dispatch_event(WindowEvent::PointerMoved { position });
    pump(80);
    true
}

fn point_away(app: &HarnessApp) {
    app.ui()
        .window()
        .dispatch_event(WindowEvent::PointerExited);
    pump(80);
}

fn shown(app: &HarnessApp, label: &str) -> bool {
    !app.main_view().by_label(label).is_empty()
}

/// The description of the first button labelled `label`, empty when there is none.
fn described(app: &HarnessApp, label: &str) -> String {
    app.main_view()
        .by_label(label)
        .into_iter()
        .find(|element| element.accessible_role() == Some(AccessibleRole::Button))
        .and_then(|element| element.accessible_description())
        .map_or_default(|text| text.to_string())
}

fn line(ui: &MainWindow) -> String {
    ui.global::<HoverHint>().get_text().to_string()
}

fn the_solve_hint_names_the_check_count_only_when_it_is_there_in_the_app(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    let verdict = ui.global::<VerdictModel>();

    // Warnings without a verdict: no count to press.
    verdict.set_level(-1);
    verdict.set_reasons(ModelRc::new(VecModel::<VerdictReasonData>::default()));
    editor.set_manufacturability_warnings(ModelRc::new(VecModel::from(vec![
        SharedString::from(
            "A warning"
        );
        2
    ])));
    pump(80);
    let said = described(ctx.app, "Solve");
    ctx.expect(
        said.contains("Details in the status strip lists them.")
            && !shown(ctx.app, "Design Checks"),
        "solve-checks-without-count",
        format!("with warnings and no verdict Solve reads {said:?}"),
    );

    verdict.set_reasons(ModelRc::new(VecModel::from(vec![VerdictReasonData {
        level: 1,
        text: "Too steep.".into(),
        tier: -1,
        fix_label: SharedString::new(),
        fix_hint: SharedString::new(),
    }])));
    verdict.set_level(1);
    pump(80);
    let said = described(ctx.app, "Solve");
    ctx.expect(
        said.contains("Press the check count for the reasons") && shown(ctx.app, "Design Checks"),
        "solve-checks-with-count",
        format!("with a verdict Solve reads {said:?}"),
    );
    ctx.check_health("solve hint and check count");
}

fn the_hint_line_goes_with_the_pointer_in_the_app(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    point_away(ctx.app);
    ctx.expect(
        line(&ui).is_empty(),
        "hint-outside",
        format!("with the pointer outside the line reads {:?}", line(&ui)),
    );
    // With auto-solve off the edit leaves the design out of date.
    editor.set_auto_solve_budget_ms(0);
    if prepare_tier(ctx, &ui, "Lower Girdle", 1, "Pavilion Main, Girdle").is_none() {
        return;
    }
    let pointed = point_at(ctx.app, "Solve");
    ctx.expect(
        pointed && line(&ui).contains("changed since the last solve"),
        "hint-stale",
        format!("over a stale Solve the line reads {:?}", line(&ui)),
    );
    editor.invoke_solve();
    ctx.wait_for("the solve lands", WORKER, || {
        !editor.get_solve_running() && editor.get_solve_state() == SolverState::Solved
    });
    point_at(ctx.app, "Solve");
    // The new meet leaves facets to look at, so the solved sentence is the one with checks.
    ctx.expect(
        line(&ui).contains("Solved, with ")
            && line(&ui).contains("to look at. Details in the status strip lists them."),
        "hint-solved",
        format!("after the solve the line reads {:?}", line(&ui)),
    );
    point_away(ctx.app);
    ctx.expect(
        line(&ui).is_empty(),
        "hint-left",
        format!("after the pointer left the line reads {:?}", line(&ui)),
    );
    ctx.check_health("hint line");
}

fn a_button_that_is_replaced_leaves_no_hint(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    // One step on the undo stack: Undo switches itself off under the pointer.
    if prepare_tier(ctx, &ui, "Lower Girdle", 1, "Pavilion Main, Girdle").is_none() {
        return;
    }
    let pointed = point_at(ctx.app, "Undo");
    ctx.expect(
        pointed && !line(&ui).is_empty(),
        "hint-undo",
        "Undo shows no hint",
    );
    editor.invoke_undo();
    pump(200);
    ctx.expect(
        line(&ui).is_empty(),
        "hint-greyed",
        format!("after the only step was undone the line reads {:?}", line(&ui)),
    );
    if !allow_deep_solve(ctx, &ui, "Lower Girdle", "Pavilion Main, Girdle") {
        return;
    }
    let pointed = point_at(ctx.app, "Deep Solve");
    ctx.expect(
        pointed && line(&ui).contains("a slow check"),
        "hint-deep-solve",
        format!("over Deep Solve the line reads {:?}", line(&ui)),
    );
    let held = harness_support::hold_long_job(&ui, LongJob::DeepSolve);
    pump(200);
    ctx.expect(
        !line(&ui).contains("a slow check"),
        "hint-replaced",
        format!("with Cancel in the slot the line reads {:?}", line(&ui)),
    );
    drop(held);
    pump(200);
    ctx.check_health("replaced button");
}

/// The first element labelled `label` of the component `kind`.
fn of_kind(app: &HarnessApp, label: &str, kind: &str) -> Option<ElementHandle> {
    app.main_view()
        .by_label(label)
        .into_iter()
        .find(|element| element.type_name().is_some_and(|name| name.as_str() == kind))
}

fn a_locked_file_row_shows_one_tooltip_with_the_reason(ctx: &mut Ctx<'_>) {
    const SAVE_HINT: &str = "Save the whole design to its .psdd file and update its library entry.";
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    lock_guide(&ui);
    pump(200);
    if let Some(button) = of_kind(ctx.app, "File", "BarButton") {
        button.invoke_accessible_default_action();
        pump(200);
    }
    let Some(row) = of_kind(ctx.app, "Save", "KitMenuItem") else {
        ctx.expect(false, "file-row", "the File menu shows no Save row");
        unlock_guide(&ui);
        return;
    };
    let said = |row: &ElementHandle| {
        row.accessible_description()
            .map_or_default(|text| text.to_string())
    };
    let why = ui.global::<CommandModel>().invoke_why_not("file.save".into());
    let tooltips = opened_over(&ui, &row);
    ctx.expect(
        tooltips == 1,
        "file-row-tooltips",
        format!("{tooltips} tooltips are open over the locked Save row"),
    );
    ctx.expect(
        !why.is_empty() && said(&row) == why.as_str(),
        "file-row-reason",
        format!("the locked row says {:?}, the reason is {why:?}", said(&row)),
    );
    leave(&ui);
    unlock_guide(&ui);
    pump(200);
    let after = of_kind(ctx.app, "Save", "KitMenuItem").map(|row| said(&row));
    ctx.expect(
        after.as_deref() == Some(SAVE_HINT),
        "file-row-hint",
        format!("the unlocked row says {after:?}"),
    );
    ctx.check_health("locked File row");
}

/// The left edge and width of the open Baseline menu on the window.
fn menu_edges(app: &HarnessApp) -> Option<(f32, f32)> {
    let element = app
        .main_view()
        .by_label(BASELINE_MENU)
        .into_iter()
        .next()?;
    let origin = element.absolute_position();
    let size = element.size();
    let type_name = element.type_name()?;
    let id = element.id().unwrap_or_default();
    let center = (origin.x + size.width / 2.0, origin.y + size.height / 2.0);
    let (dx, _) = harness_support::popups::popup_offset(app.ui().window(), &type_name, &id, center);
    Some((origin.x + dx, size.width))
}

fn the_baseline_menu_is_whole_in_the_narrow_bar(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    // A 600 px panel beside the picture, then the stacked layout of a narrow window.
    for (width, dock) in [(1386_u16, Some(600.0_f32)), (700, None)] {
        ctx.app.set_size(u32::from(width), 900);
        if let Some(dock) = dock {
            ui.global::<EditorModel>().set_dock_width(dock);
        }
        pump(300);
        let pressed = driving::pointer_press(ctx.app, Control::named("Baseline"));
        pump(200);
        let edges = menu_edges(ctx.app);
        let whole = edges.is_some_and(|(left, menu_width)| {
            (menu_width - 276.0).abs() < 0.5
                && left >= -0.5
                && left + menu_width <= f32::from(width) + 0.5
        });
        ctx.expect(
            pressed.is_ok() && whole,
            "baseline-menu-cut",
            format!(
                "at {width} px the Baseline menu lies at {edges:?} (press: {:?})",
                pressed.as_ref().err()
            ),
        );
        if let Ok(credit) = pressed {
            credit.judge(edges.is_some());
        }
        // A press on the button while the menu is open closes it and is swallowed.
        match driving::pointer_press(ctx.app, Control::named("Baseline")) {
            Ok(credit) => {
                pump(200);
                credit.judge(!shown(ctx.app, BASELINE_MENU));
            }
            Err(why) => {
                ctx.expect(false, "baseline-menu-cut", format!("at {width} px: {why}"));
            }
        }
    }
    ctx.check_health("narrow Baseline menu");
}

fn a_click_elsewhere_closes_the_solve_and_the_baseline_menu(ctx: &mut Ctx<'_>) {
    if solved_template(ctx).is_none() {
        return;
    }
    for (opener, menu) in [("Auto-Solve", SOLVE_MENU), ("Baseline", BASELINE_MENU)] {
        let pressed = driving::pointer_press(ctx.app, Control::named(opener));
        pump(200);
        let open = shown(ctx.app, menu);
        ctx.expect(
            pressed.is_ok() && open,
            "menu-open",
            format!("{opener} opened no menu (press: {:?})", pressed.as_ref().err()),
        );
        if let Ok(credit) = pressed {
            credit.judge(open);
        }
        // The header, outside the panel.
        ctx.app
            .ui()
            .window()
            .dispatch_event(WindowEvent::PointerPressed {
                position: LogicalPosition::new(2.0, 2.0),
                button: slint::platform::PointerEventButton::Left,
            });
        ctx.app
            .ui()
            .window()
            .dispatch_event(WindowEvent::PointerReleased {
                position: LogicalPosition::new(2.0, 2.0),
                button: slint::platform::PointerEventButton::Left,
            });
        pump(600);
        ctx.expect(
            !shown(ctx.app, menu),
            "menu-stays",
            format!("{menu} stays after a press elsewhere"),
        );
    }
    ctx.check_health("press beside a menu");
}

fn the_auto_solve_menu_works_with_the_keyboard(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    editor.set_auto_solve_budget_ms(0);
    let pressed = driving::pointer_press(ctx.app, Control::named("Auto-Solve"));
    pump(200);
    let open = shown(ctx.app, SOLVE_MENU);
    ctx.expect(
        pressed.is_ok() && open,
        "menu-open",
        format!(
            "the chevron opened no menu (press: {:?})",
            pressed.as_ref().err()
        ),
    );
    if let Ok(credit) = pressed {
        credit.judge(open);
    }
    for key in ["Down", "Down", "Return"] {
        if let Err(finding) = uiprobe::view::press(ctx.app.ui().window(), key) {
            ctx.expect(false, "menu-key", finding.detail);
        }
        pump(80);
    }
    ctx.expect(
        editor.get_auto_solve_budget_ms() == 300 && !shown(ctx.app, SOLVE_MENU),
        "menu-choice",
        format!("the budget is {}", editor.get_auto_solve_budget_ms()),
    );
    ctx.check_health("Auto-Solve menu by keys");
}

/// The left edge and width of the drawn button labelled `label`.
fn button_box(app: &HarnessApp, label: &str) -> Option<(f32, f32)> {
    let element = app.main_view().by_label(label).into_iter().find(|element| {
        element.accessible_role() == Some(AccessibleRole::Button) && element.size().width > 0.0
    })?;
    Some((element.absolute_position().x, element.size().width))
}

fn the_bar_shows_the_names_its_panel_has_room_for_in_the_app(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    // Stacked, where the stored panel width is not the width of the panel.
    editor.set_dock_width(1000.0);
    ctx.app.set_size(900, 900);
    pump(300);
    let deep = button_box(ctx.app, "Deep Solve");
    let file = button_box(ctx.app, "File");
    ctx.expect(
        deep.is_some_and(|(_, width)| width < 40.0)
            && file.is_some_and(|(left, width)| left >= -0.5 && left + width <= 900.5),
        "bar-narrow",
        format!("at 900 px Deep Solve lies at {deep:?}, File at {file:?}"),
    );
    editor.set_dock_width(600.0);
    ctx.app.set_size(1080, 900);
    pump(300);
    let batch = button_box(ctx.app, "Tilt Batch...");
    ctx.expect(
        batch.is_some_and(|(_, width)| width > 60.0),
        "bar-wide",
        format!("at 1080 px Tilt Batch lies at {batch:?}"),
    );
    ctx.check_health("command bar widths");
}

fn the_deep_solve_place_keeps_its_width_in_the_app(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    ctx.app.set_size(1920, 900);
    for panel in [900.0_f32, 700.0] {
        editor.set_dock_width(panel);
        pump(300);
        let idle = button_box(ctx.app, "Deep Solve");
        let held = harness_support::hold_long_job(&ui, LongJob::DeepSolve);
        pump(200);
        let running = button_box(ctx.app, "Cancel Deep Solve");
        drop(held);
        pump(200);
        let same = idle.zip(running).is_some_and(|(idle, running)| {
            (idle.0 - running.0).abs() < 0.5 && (idle.1 - running.1).abs() < 0.5
        });
        ctx.expect(
            same,
            "deep-solve-place",
            format!("in a {panel} px panel: {idle:?} idle, {running:?} running"),
        );
    }
    ctx.check_health("Deep Solve place");
}

/// Sends the screen reader's press to the first element labelled `label`; `false` without one.
fn reader_press(app: &HarnessApp, label: &str) -> bool {
    let target = app.main_view().by_label(label).into_iter().next();
    let found = target.is_some();
    if let Some(element) = target {
        element.invoke_accessible_default_action();
        pump(200);
    }
    found
}

fn a_locked_control_ignores_the_screen_reader_press_in_the_app(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    let pressed = driving::pointer_press(ctx.app, Control::named("Edit Design Settings"));
    pump(300);
    let opened = pressed.is_ok() && shown(ctx.app, "Design Sheet");
    let why = pressed.as_ref().err().cloned();
    if let Ok(credit) = pressed {
        credit.judge(opened);
    }
    let area = ctx
        .app
        .main_view()
        .by_label("Design Sheet")
        .into_iter()
        .find_map(|sheet| {
            sheet
                .query_descendants()
                .match_inherits("ScrollView")
                .find_first()
        });
    if let Some(area) = area {
        area.scroll(0.0, -4000.0);
        pump(300);
    }
    lock_guide(&ui);
    pump(200);

    let budget = editor.get_auto_solve_budget_ms();
    let chevron = reader_press(ctx.app, "Auto-Solve");
    ctx.expect(
        chevron
            && !shown(ctx.app, SOLVE_MENU)
            && editor.get_auto_solve_budget_ms() == budget,
        "locked-chevron",
        "the locked chevron answered a screen reader",
    );
    let chip = reader_press(ctx.app, "Printed L/W");
    ctx.expect(
        opened && chip && !shown(ctx.app, "Printed Length over Width"),
        "locked-chip",
        format!("the locked chip answered a screen reader (sheet press: {why:?})"),
    );
    unlock_guide(&ui);
    pump(200);
    ctx.check_health("locked controls");
}

fn deep_solve_says_why_it_is_greyed_out_in_the_app(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    let without = described(ctx.app, "Deep Solve");
    ctx.expect(
        without == editor.get_deep_solve_hint().as_str() && without.contains("printed proportions"),
        "deep-solve-figures",
        format!("without printed figures the button says {without:?}"),
    );
    if !allow_deep_solve(ctx, &ui, "Lower Girdle", "Pavilion Main, Girdle") {
        return;
    }
    pump(200);
    let ready = described(ctx.app, "Deep Solve");
    ctx.expect(
        ready.contains("a slow check"),
        "deep-solve-ready",
        format!("an available button says {ready:?}"),
    );
    let held = harness_support::hold_long_job(&ui, LongJob::Optimize);
    pump(200);
    let busy = described(ctx.app, "Deep Solve");
    ctx.expect(
        busy.contains("Optimize"),
        "deep-solve-busy",
        format!("during Optimize the button says {busy:?}"),
    );
    drop(held);
    ctx.check_health("Deep Solve reasons");
}
