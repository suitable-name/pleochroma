//! Scenarios: the Rough Planner window, against a library of at least two designs.
//!
//! The planner is driven through its own `RoughPlanModel` (the window's instance, reached with
//! `harness_support::rough_planner_window()`): typed fields, `plan`, `begin_save`, `open_saved`,
//! `export_saved`, `import_saved` -- the callbacks its buttons call -- and the results are read
//! back from the same model. File pickers get their answers queued first.
//!
//! The export suffix comes from the app (`gui::rough_plan::saved::naming`) and is re-exported
//! by `harness_support`.
//! Saving under a name a saved plan already has asks "Replace Saved Plan?"
//! (`confirm_overwrite_open`); `planner_save_and_reopen` answers Cancel, then Replace. The other
//! replace question is "Plan again over results that were not saved" (`confirm_replace_open`).

use super::{Piece, Scenario, editor::tier_count, existing_install};
use crate::support::{
    Ctx, SecondaryWindow,
    app::{pump, wait_until},
    effects::Credit,
    library_designs,
};
use pleochroma_cut::{
    EditorModel, MainWindow, RoughPlanModel, RoughPlannerWindow,
    harness_effects::judges::planner_runs::{
        OpenedPlan, PlanAnswer, content_problem, first_save_problem, opened_problem,
        other_layouts, plan_answer,
    },
    harness_support,
};
use slint::{ComponentHandle, Model};
use std::time::Duration;

use harness_support::ROUGH_PLAN_EXPORT_SUFFIX as EXPORT_SUFFIX;
/// The header line that marks a plan file; it is looked for in the first eight lines.
const PLAN_FORMAT_LINE: &str = "format = \"pleochroma-rough-plan\"";

/// Number of pieces the planner click-everything pass is split into, so each stays short. Each
/// piece presses only the controls whose key hashes into its part (`support::part`).
const CLICK_PARTS: usize = 3;

/// The pieces of this file.
pub fn pieces() -> Vec<Piece> {
    let mut all: Vec<Piece> = vec![
        Scenario {
            name: "planner_empty_state",
            seed: existing_install,
            run: planner_empty_state,
        }
        .into(),
        Scenario {
            name: "planner_block_and_plan",
            seed: existing_install,
            run: planner_block_and_plan,
        }
        .into(),
        Scenario {
            name: "planner_stone_cap",
            seed: existing_install,
            run: planner_stone_cap,
        }
        .into(),
        Scenario {
            name: "planner_save_and_reopen",
            seed: existing_install,
            run: planner_save_and_reopen,
        }
        .into(),
        Scenario {
            name: "deleting_the_open_plan_asks_before_its_layouts_go",
            seed: existing_install,
            run: deleting_the_open_plan_asks_before_its_layouts_go,
        }
        .into(),
        Scenario {
            name: "planner_export_import_psrd",
            seed: existing_install,
            run: planner_export_import_psrd,
        }
        .into(),
        Scenario {
            name: "planner_open_in_editor",
            seed: existing_install,
            run: planner_open_in_editor,
        }
        .into(),
        Scenario {
            name: "planner_tabs_menus_legend",
            seed: existing_install,
            run: planner_tabs_menus_legend,
        }
        .into(),
        Scenario {
            name: "the_menu_of_a_saved_plan_keeps_its_plan_when_the_list_changes",
            seed: existing_install,
            run: the_menu_of_a_saved_plan_keeps_its_plan_when_the_list_changes,
        }
        .into(),
        Scenario {
            name: "an_open_delete_question_stays_with_its_plan_in_the_window",
            seed: existing_install,
            run: an_open_delete_question_stays_with_its_plan_in_the_window,
        }
        .into(),
        Scenario {
            name: "planner_scan_report",
            seed: existing_install,
            run: planner_scan_report,
        }
        .into(),
        Scenario {
            name: "planner_one_mesh_job",
            seed: existing_install,
            run: planner_one_mesh_job,
        }
        .into(),
    ];
    all.extend(steps::scenarios().into_iter().map(Piece::from));
    all.extend(scan_card_scenarios().into_iter().map(Piece::from));
    all.extend(help::scenarios().into_iter().map(Piece::from));
    all.extend(saving::pieces());
    all.extend(stored_limit::scenarios().into_iter().map(Piece::from));
    for index in 0..CLICK_PARTS {
        all.push(
            Piece::new(
                format!("planner_click_everything:{}of{CLICK_PARTS}", index + 1),
                existing_install,
                planner_click_everything,
            )
            .part(index, CLICK_PARTS),
        );
    }
    all
}

// ---------------------------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------------------------

/// Opens the planner from the main window's menu route and waits until it is showing with its
/// material list; `None` when it did not open in time.
fn open_planner_raw(ui: &MainWindow) -> Option<RoughPlannerWindow> {
    ui.global::<RoughPlanModel>().invoke_open();
    let ready = wait_until(Duration::from_secs(10), || {
        harness_support::is_window_open(SecondaryWindow::RoughPlanner)
            && harness_support::rough_planner_window()
                .is_some_and(|w| w.global::<RoughPlanModel>().get_materials().row_count() > 0)
    });
    if ready {
        harness_support::rough_planner_window()
    } else {
        None
    }
}

/// [`open_planner_raw`] with a finding when it fails.
pub(super) fn open_planner(ctx: &mut Ctx<'_>) -> Option<RoughPlannerWindow> {
    let ui = ctx.app.ui().clone_strong();
    let window = open_planner_raw(&ui);
    ctx.expect(
        window.is_some(),
        "planner-opens",
        "RoughPlanModel.open did not show the Rough Planner with its materials within 10 s",
    );
    window
}

/// The block most scenarios plan: 40 x 30 x 25 mm (x, y, z as typed into the size fields).
pub(super) const BLOCK_MM: [&str; 3] = ["40", "30", "25"];

/// The block of [`planner_stone_cap`]: 60 x 8 x 8 mm, a long thin rough that holds several
/// stones in a row, so a cap of two stones binds.
pub(super) const STONE_CAP_BLOCK_MM: [&str; 3] = ["60", "8", "8"];

/// Types a block of `size_mm` (x, y, z, in mm), asks all of the library, sets "Designs (Up To)"
/// to `max_designs` and "Stones (Up To)" to `max_stones` (0: no limit), plans, and waits (real
/// time, up to 60 s) for the layouts, each of at most that many different designs and stones.
/// A question about unsaved layouts is answered with Keep, since nothing is planned then.
/// `Err` carries what the window said.
pub(super) fn plan_block_raw(
    window: &RoughPlannerWindow,
    size_mm: [&str; 3],
    max_designs: i32,
    max_stones: i32,
) -> Result<(), String> {
    let model = window.global::<RoughPlanModel>();
    model.invoke_set_base(0);
    model.set_rough_x(size_mm[0].into());
    model.set_rough_y(size_mm[1].into());
    model.set_rough_z(size_mm[2].into());
    model.set_max_designs(max_designs);
    model.set_max_stones(max_stones);
    model.set_use_filter(false);
    model.invoke_base_field_committed();
    pump(250);
    model.invoke_plan();
    let asked = model.get_confirm_replace_open();
    if asked {
        model.invoke_confirm_replace(false);
    } else {
        wait_until(Duration::from_secs(60), || {
            !model.get_running()
                && (model.get_results().row_count() > 0 || !model.get_error_text().is_empty())
        });
    }
    let (stage, error, summary) = (
        model.get_stage(),
        model.get_error_text(),
        model.get_summary(),
    );
    plan_answer(&PlanAnswer {
        asked,
        running: model.get_running(),
        stage: &stage,
        error: &error,
        layouts: model.get_results().row_count(),
        summary: &summary,
    })
}

/// [`plan_block_raw`] on the standard block, with at most three designs per layout and no stone
/// limit, with a finding when it fails.
fn plan_block(ctx: &mut Ctx<'_>, window: &RoughPlannerWindow) -> bool {
    plan_with_finding(ctx, window, BLOCK_MM, 0)
}

/// [`plan_block_raw`] on `size_mm` with three designs and `max_stones` stones at most, with a
/// finding when it fails.
fn plan_with_finding(
    ctx: &mut Ctx<'_>,
    window: &RoughPlannerWindow,
    size_mm: [&str; 3],
    max_stones: i32,
) -> bool {
    match plan_block_raw(window, size_mm, 3, max_stones) {
        Ok(()) => true,
        Err(message) => {
            ctx.expect(
                false,
                "plan-runs",
                format!("planning a block failed: {message}"),
            );
            false
        }
    }
}

/// Stones in the best layout.
fn first_stone_count(window: &RoughPlannerWindow) -> i32 {
    window
        .global::<RoughPlanModel>()
        .get_results()
        .row_data(0)
        .map_or(0, |layout| layout.stone_count)
}

/// Every layout on screen, row by row: rank, weight, yield, stone count, label and each design
/// group's name, count and size text, joined. Row and stone counts alone cannot tell two plans
/// apart; two plans with the same signature show the same layouts, placement by placement.
pub(super) fn layouts_signature(window: &RoughPlannerWindow) -> String {
    let results = window.global::<RoughPlanModel>().get_results();
    (0..results.row_count())
        .filter_map(|at| results.row_data(at))
        .map(|row| {
            let groups = (0..row.groups.row_count())
                .filter_map(|g| row.groups.row_data(g))
                .map(|group| format!("{}x{}@{}", group.name, group.count, group.detail))
                .collect::<Vec<_>>()
                .join("+");
            format!(
                "{}|{}|{}|{}|{}|{groups}",
                row.rank, row.total_ct, row.yield_pct, row.stone_count, row.label
            )
        })
        .collect::<Vec<_>>()
        .join(";")
}

/// The id of the first saved plan.
fn first_saved_id(window: &RoughPlannerWindow) -> Option<i32> {
    window
        .global::<RoughPlanModel>()
        .get_saved_plans()
        .row_data(0)
        .map(|row| row.id)
}

/// Another block, whose layouts differ from those of [`BLOCK_MM`].
const OTHER_BLOCK_MM: [&str; 3] = ["26", "20", "16"];

/// Plans `size_mm`; its layouts, or `None` (a finding) when planning failed or they equal
/// `than`.
fn show_other_layouts(
    ctx: &mut Ctx<'_>,
    window: &RoughPlannerWindow,
    size_mm: [&str; 3],
    than: &str,
) -> Option<String> {
    let planned = plan_block_raw(window, size_mm, 3, 0).and_then(|()| {
        let shown = layouts_signature(window);
        other_layouts(&shown, than).map(|()| shown)
    });
    match planned {
        Ok(shown) => Some(shown),
        Err(why) => {
            ctx.expect(false, "other-layouts", why);
            None
        }
    }
}

/// Runs `start` (an open or an import) over layouts that are not saved, answers Replace and
/// waits for the banner of the opened plan. `false` (a finding) when a step did not come.
fn open_over_unsaved(
    ctx: &mut Ctx<'_>,
    window: &RoughPlannerWindow,
    start: impl FnOnce(&RoughPlanModel<'_>),
) -> bool {
    let model = window.global::<RoughPlanModel>();
    if !ctx.expect(
        model.get_loaded_banner().is_empty(),
        "banner-before-open",
        "the banner of an opened plan stands before the open",
    ) {
        return false;
    }
    start(&model);
    ctx.wait_for(
        "the open asks about the unsaved layouts",
        Duration::from_secs(15),
        || model.get_confirm_replace_open(),
    );
    let asked = model.get_confirm_replace_open();
    model.invoke_confirm_replace(true);
    ctx.wait_for("the plan opens", Duration::from_secs(15), || {
        !model.get_loaded_banner().is_empty() || !model.get_error_text().is_empty()
    });
    let (banner, error) = (model.get_loaded_banner(), model.get_error_text());
    let problem = opened_problem(&OpenedPlan {
        asked,
        banner: &banner,
        error: &error,
    });
    problem.is_none_or(|why| ctx.expect(false, "plan-opens", why))
}

/// Saves every result under the suggested name, which no saved plan has yet, and waits until
/// the list grows.
fn save_all(ctx: &mut Ctx<'_>, window: &RoughPlannerWindow) -> bool {
    let model = window.global::<RoughPlanModel>();
    let before = model.get_saved_plans().row_count();
    model.invoke_begin_save(false);
    pump(150);
    let named = model.get_save_name_open() && !model.get_save_name().is_empty();
    ctx.expect(
        named,
        "save-name-row",
        "Save All did not open the name row with a suggested name",
    );
    if !named {
        return false;
    }
    ctx.sweep_secondary(SecondaryWindow::RoughPlanner, "save name row");
    let save = Credit::callback("RoughPlanModel.confirm_save");
    model.invoke_confirm_save();
    ctx.wait_for("the saved plan is listed", Duration::from_secs(15), || {
        model.get_saved_plans().row_count() > before || model.get_confirm_overwrite_open()
    });
    let problem = first_save_problem(
        model.get_confirm_overwrite_open(),
        before,
        model.get_saved_plans().row_count(),
    );
    let listed = problem.is_none();
    if let Some(why) = problem {
        ctx.expect(false, "first-save", why);
    }
    save.judge(listed);
    if !listed {
        ctx.report.note(format!(
            "planner save: not listed; error line {:?}, name row open {}, replace question open {}",
            model.get_error_text().to_string(),
            model.get_save_name_open(),
            model.get_confirm_overwrite_open()
        ));
        if model.get_confirm_overwrite_open() {
            model.invoke_confirm_overwrite(false);
        }
    }
    listed
}

// ---------------------------------------------------------------------------------------------
// Scenarios
// ---------------------------------------------------------------------------------------------

/// The planner opens empty: no layouts, no typed size, not running, no error; sweeps clean at its
/// default and minimum size.
fn planner_empty_state(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_with_library(&library_designs()) {
        return;
    }
    let Some(window) = open_planner(ctx) else {
        return;
    };
    let model = window.global::<RoughPlanModel>();
    ctx.expect(
        model.get_results().row_count() == 0
            && model.get_rough_x().is_empty()
            && !model.get_running()
            && model.get_error_text().is_empty(),
        "planner-empty-state",
        "a fresh planner shows layouts, a size, a running plan or an error",
    );
    ctx.sweep_secondary(SecondaryWindow::RoughPlanner, "empty state");
    ctx.check_health("planner empty state");
}

/// A block rough: shape cuts can be added and removed, then Plan over the whole library
/// finishes with at least one layout holding at least one placed stone and a summary line; the
/// result state sweeps clean.
fn planner_block_and_plan(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_with_library(&library_designs()) {
        return;
    }
    let Some(window) = open_planner(ctx) else {
        return;
    };
    let model = window.global::<RoughPlanModel>();
    model.invoke_set_base(0);
    model.set_rough_x("40".into());
    model.set_rough_y("30".into());
    model.set_rough_z("25".into());
    model.invoke_base_field_committed();
    pump(250);
    model.invoke_add_cut(0);
    pump(250);
    ctx.expect(
        model.get_cuts().row_count() == 1,
        "planner-add-cut",
        format!(
            "Add edge cut left {} cut row(s), expected 1",
            model.get_cuts().row_count()
        ),
    );
    model.invoke_remove_cut(0);
    pump(250);
    ctx.expect(
        model.get_cuts().row_count() == 0,
        "planner-remove-cut",
        "Remove did not take the cut away",
    );
    let credit = Credit::callback("RoughPlanModel.plan");
    if !plan_block(ctx, &window) {
        credit.failed();
        return;
    }
    credit.judge(ctx.expect(
        first_stone_count(&window) >= 1,
        "planner-stones",
        "the best layout holds no placed stone",
    ));
    ctx.expect(
        !model.get_summary().is_empty(),
        "planner-summary",
        "the finished plan shows no summary line",
    );
    ctx.sweep_secondary(SecondaryWindow::RoughPlanner, "plan result");
    ctx.check_health("planner block and plan");
}

/// The most stones the layouts of [`planner_stone_cap`] may hold.
pub(super) const STONE_CAP: i32 = 2;

/// A 60 x 8 x 8 mm block planned with Designs (Up To) 3 and Stones (Up To) 2: every layout in
/// the list holds one or two stones, the best holds two (the cap binds, since the block has room
/// for more), and a saved plan brings both limits back when it is opened again.
fn planner_stone_cap(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_with_library(&library_designs()) {
        return;
    }
    let Some(window) = open_planner(ctx) else {
        return;
    };
    if !plan_with_finding(ctx, &window, STONE_CAP_BLOCK_MM, STONE_CAP) {
        return;
    }
    let model = window.global::<RoughPlanModel>();
    let results = model.get_results();
    let counts: Vec<i32> = (0..results.row_count())
        .filter_map(|at| results.row_data(at))
        .map(|layout| layout.stone_count)
        .collect();
    ctx.expect(
        counts.iter().all(|stones| (1..=STONE_CAP).contains(stones)),
        "stone-cap-respected",
        format!("a layout holds no stone or more than {STONE_CAP}: stones per layout {counts:?}"),
    );
    ctx.expect(
        counts.first() == Some(&STONE_CAP),
        "stone-cap-binds",
        format!("the best layout should hold {STONE_CAP} stones: stones per layout {counts:?}"),
    );
    ctx.sweep_secondary(SecondaryWindow::RoughPlanner, "stone cap result");

    if !save_all(ctx, &window) {
        return;
    }
    let Some(id) = first_saved_id(&window) else {
        return;
    };
    // Change both limits first, so that opening the plan has to bring them back.
    model.set_max_designs(1);
    model.set_max_stones(0);
    let credit = Credit::callback("RoughPlanModel.open_saved");
    model.invoke_open_saved(id);
    let opened = ctx.wait_for("the saved plan opens", Duration::from_secs(15), || {
        !model.get_loaded_banner().is_empty()
    });
    let stones_back = ctx.expect(
        model.get_max_stones() == STONE_CAP,
        "stone-cap-reopened",
        format!(
            "the reopened plan shows Stones (Up To) {}, saved {STONE_CAP}",
            model.get_max_stones()
        ),
    );
    let designs_back = ctx.expect(
        model.get_max_designs() == 3,
        "design-cap-reopened",
        format!(
            "the reopened plan shows Designs (Up To) {}, saved 3",
            model.get_max_designs()
        ),
    );
    credit.judge(opened && stones_back && designs_back);
    ctx.sweep_secondary(SecondaryWindow::RoughPlanner, "stone cap plan reopened");
    ctx.check_health("planner stone cap");
}

/// Plan again over results that were not saved asks to replace them (Keep leaves them
/// untouched); Save All lists the plan; a second save under the same name asks to replace it
/// (Cancel keeps the row, Replace leaves one plan with the new layouts); opening the saved plan
/// over other layouts brings back the same layouts and stone count.
fn planner_save_and_reopen(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_with_library(&library_designs()) {
        return;
    }
    let Some(window) = open_planner(ctx) else {
        return;
    };
    if !plan_block(ctx, &window) {
        return;
    }
    let model = window.global::<RoughPlanModel>();
    let rows = model.get_results().row_count();
    let stones = first_stone_count(&window);
    let layouts = layouts_signature(&window);
    ctx.expect(
        !layouts.is_empty(),
        "layouts-nonempty",
        "the plan has no layout to compare after the reopen",
    );
    replace_prompt(ctx, &window, rows);
    ctx.expect(
        layouts_signature(&window) == layouts,
        "replace-keep-layouts",
        "Keep on the replace question changed a layout of the results",
    );
    if !save_all(ctx, &window) {
        return;
    }
    let Some(id) = first_saved_id(&window) else {
        return;
    };
    if show_other_layouts(ctx, &window, OTHER_BLOCK_MM, &layouts).is_none() {
        return;
    }
    let credit = Credit::callback("RoughPlanModel.open_saved");
    if !open_over_unsaved(ctx, &window, |model| model.invoke_open_saved(id)) {
        credit.failed();
        return;
    }
    let problem = content_problem(&layouts_signature(&window), &layouts);
    let same_layouts = problem.is_none();
    if let Some(why) = problem {
        ctx.expect(false, "reopen-same-layouts", why);
    }
    let same_plan = ctx.expect(
        model.get_results().row_count() == rows && first_stone_count(&window) == stones,
        "reopen-same-plan",
        format!(
            "reopened plan shows {} layout(s) / {} stone(s), saved {rows} / {stones}",
            model.get_results().row_count(),
            first_stone_count(&window)
        ),
    );
    credit.judge(same_layouts && same_plan);
    ctx.sweep_secondary(SecondaryWindow::RoughPlanner, "saved plan reopened");
    if !overwrite_question(ctx, &window) {
        return;
    }
    ctx.check_health("planner save and reopen");
}

/// Plan over unsaved results asks "replace?"; Keep answers no and leaves the results as they
/// were.
fn replace_prompt(ctx: &mut Ctx<'_>, window: &RoughPlannerWindow, rows: usize) {
    let model = window.global::<RoughPlanModel>();
    model.invoke_plan();
    pump(250);
    let asked = model.get_confirm_replace_open() && model.get_confirm_replace_count() > 0;
    ctx.expect(
        asked,
        "replace-prompt",
        "Plan over results that were not saved did not ask whether to replace them",
    );
    if !asked {
        return;
    }
    ctx.sweep_secondary(SecondaryWindow::RoughPlanner, "replace question");
    model.invoke_confirm_replace(false);
    pump(250);
    ctx.expect(
        !model.get_confirm_replace_open()
            && !model.get_running()
            && model.get_results().row_count() == rows,
        "replace-keep",
        "Keep on the replace question did not leave the results alone",
    );
}

/// Deleting the saved plan on screen takes its banner away and marks the layouts unsaved, so
/// the next plan asks first, and Save All stores them again.
fn deleting_the_open_plan_asks_before_its_layouts_go(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_with_library(&crate::support::library_designs()) {
        return;
    }
    let Some(window) = open_planner(ctx) else {
        return;
    };
    if !plan_block(ctx, &window) || !save_all(ctx, &window) {
        return;
    }
    let model = window.global::<RoughPlanModel>();
    let Some(id) = first_saved_id(&window) else {
        return;
    };
    model.invoke_open_saved(id);
    if !ctx.wait_for("the saved plan opens", Duration::from_secs(15), || {
        !model.get_loaded_banner().is_empty()
    }) {
        return;
    }
    let rows = model.get_results().row_count();
    model.invoke_delete_saved(id);
    if !ctx.wait_for("the saved plan is deleted", Duration::from_secs(15), || {
        model.get_saved_plans().row_count() == 0
    }) {
        return;
    }
    ctx.expect(
        model.get_loaded_banner().is_empty() && model.get_results_unsaved(),
        "deleted-plan-detached",
        "the layouts of the deleted plan keep their banner or count as saved",
    );
    model.invoke_plan();
    pump(250);
    let asked = model.get_confirm_replace_open()
        && usize::try_from(model.get_confirm_replace_count()).ok() == Some(rows);
    ctx.expect(
        asked,
        "deleted-plan-replace-prompt",
        "Plan over the layouts of a deleted plan did not ask whether to replace them",
    );
    model.invoke_confirm_replace(false);
    pump(250);
    if save_all(ctx, &window) {
        ctx.expect(
            model.get_saved_plans().row_count() == 1,
            "deleted-plan-saved-again",
            "Save All after the delete did not leave one saved plan",
        );
    }
    ctx.check_health("delete the open plan");
}

/// "Open in Editor" on a result hands a piece of rough to the main window's editor: it ends up
/// with a design (tier count above zero).
fn planner_open_in_editor(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_with_library(&library_designs()) {
        return;
    }
    let Some(window) = open_planner(ctx) else {
        return;
    };
    if !plan_block(ctx, &window) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    ctx.expect(
        tier_count(&ui) == 0,
        "editor-starts-empty",
        "the editor already holds a design before Open in Editor",
    );
    let credit = Credit::callback("RoughPlanModel.open_in_editor");
    window
        .global::<RoughPlanModel>()
        .invoke_open_in_editor(0, 0);
    let opened = ctx.wait_for(
        "the editor receives the design",
        Duration::from_secs(20),
        || tier_count(&ui) > 0,
    );
    if opened {
        credit.judge(ctx.expect(
            ui.global::<EditorModel>().get_has_design(),
            "editor-has-design",
            "tiers arrived but the editor reports no design",
        ));
    } else {
        credit.failed();
    }
    ctx.check_health("planner open in editor");
}

// The redesigned window's steps (`steps`), tabs, menus, legend and scan report (`tabs_scan`).
mod export_ask;
mod help;
mod overwrite;
mod saving;
mod steps;
mod stored_limit;
mod tabs_scan;
mod transfer;
use overwrite::overwrite_question;
use tabs_scan::{
    an_open_delete_question_stays_with_its_plan_in_the_window, planner_click_everything,
    planner_one_mesh_job, planner_scan_report, planner_tabs_menus_legend, scan_card_scenarios,
    the_menu_of_a_saved_plan_keeps_its_plan_when_the_list_changes,
};
use transfer::planner_export_import_psrd;
