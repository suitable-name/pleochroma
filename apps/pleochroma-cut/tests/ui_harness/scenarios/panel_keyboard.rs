//! Scenarios: Paths and Optimize are operated by the keyboard.
//!
//! At the declared minimum width and at the laptop width, Tab walks from a focused option row
//! to the next control, Space picks radio options and opens the folded run cards, and the arrow,
//! Home and End keys move the numbers to both limits and to a value in between. The window
//! offers no query for "has focus", so the focus is proved by what the next key changes: a
//! control that ignores Space, or a Tab order that skips one, changes something else or nothing.
//! The two lists (paths and candidates) are one Tab stop each, moved by Up and Down.
//! The candidate cards show every figure at the narrow and the default dock widths.
//! The child module `aim` changes the objective while a run searches; `tone` moves the sliders
//! of the custom objective and reads the note and the estimate, and `run_focus` follows the
//! keyboard through the end of a run.

mod aim;
mod cards;
mod run_focus;
mod tone;

use super::{
    design_helpers::TALL_INSPECTOR,
    Scenario,
    editor::{Card, show_edit_tab, template_design},
    existing_install,
    explore_window::{explore_quick, open_paths_after_sensing},
};
use crate::support::{
    Ctx,
    app::{MINIMUM_SIZE, pump, wait_until},
    driving,
};
use pleochroma_cut::{
    EditorModel, KeyboardHolder, MainWindow, OptimizeModel, PathsModel,
    harness_routes::control::Control, harness_support,
};
use pleochroma_editor::optimize_view::MAX_YIELD_WEIGHT;
use slint::{ComponentHandle, Model, SharedString, platform::Key};
use std::time::Duration;
use uiprobe::AccessibleRole;

/// `EditorModel.inspector_tab` of the Optimize tab.
const OPTIMIZE_TAB: i32 = 2;
/// A tall window, so the whole form is inside the dock.
const TALL_HEIGHT: u32 = 3200;
/// `EditorModel.inspector_height` that lets the inspector grow into that window.
/// The laptop width of the second pass.
const LAPTOP_WIDTH: u32 = 1366;

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    let mut list = vec![
        Scenario {
            name: "paths_form_and_list_by_keyboard",
            seed: existing_install,
            run: paths_by_keyboard,
        },
        Scenario {
            name: "optimize_form_and_candidates_by_keyboard",
            seed: existing_install,
            run: optimize_by_keyboard,
        },
        Scenario {
            name: "no_figure_of_a_candidate_card_is_cut_off",
            seed: existing_install,
            run: cards::no_figure_of_a_candidate_card_is_cut_off,
        },
        Scenario {
            name: "a_wide_card_keeps_one_line",
            seed: existing_install,
            run: cards::a_wide_card_keeps_one_line,
        },
        aim::scenario(),
        tone::scenario(),
    ];
    list.extend(run_focus::scenarios());
    list
}

fn tab(ui: &MainWindow) {
    driving::stroke_for(ui.window(), Key::Tab, 60);
}

/// Records a finding named for the step when `held` is false.
fn check(ctx: &mut Ctx<'_>, held: bool, width: u32, step: &str) {
    ctx.expect(
        held,
        "panel-keyboard",
        format!("at {width} px wide: {step}"),
    );
}

/// Presses the control labelled `label` and judges the press by `seen`; a missing control is a
/// finding of `step`.
fn press_judged(
    ctx: &mut Ctx<'_>,
    label: &str,
    width: u32,
    step: &str,
    seen: impl FnOnce() -> bool,
) {
    match driving::press(ctx.app, Control::named(label)) {
        Ok(credit) => credit.judge(seen()),
        Err(why) => check(ctx, false, width, &format!("{step}: {why}")),
    }
}

/// Sizes the window and lets the inspector grow into it. The other layout mounts the form anew:
/// a field that had the keyboard is gone, and the window takes the keyboard back a moment later.
/// A click before that would lose it again. `false` records the finding.
fn resize(ctx: &mut Ctx<'_>, width: u32) -> bool {
    let ui = ctx.app.ui().clone_strong();
    ctx.app.set_size(width, TALL_HEIGHT);
    ui.global::<EditorModel>()
        .set_inspector_height(TALL_INSPECTOR);
    pump(400);
    let free = ctx.wait_for(
        "no text field has the keyboard",
        Duration::from_secs(5),
        || {
            !matches!(
                harness_support::keyboard_holder(ui.window()),
                KeyboardHolder::Line | KeyboardHolder::Text
            )
        },
    );
    pump(100);
    free
}

/// The value a control of `role` labelled `label` shows.
fn shown_value(ctx: &Ctx<'_>, label: &str, role: AccessibleRole) -> Option<String> {
    ctx.app
        .main_view()
        .by_label(label)
        .into_iter()
        .find(|element| element.accessible_role() == Some(role))
        .and_then(|element| element.accessible_value())
        .map(|value| value.to_string())
}

fn is_shown(ctx: &Ctx<'_>, label: &str) -> bool {
    ctx.app
        .main_view()
        .by_label(label)
        .into_iter()
        .next()
        .is_some()
}

/// Walks the focused integer box to both limits (and past them) and one step back.
fn spin_to_limits(
    ctx: &mut Ctx<'_>,
    width: u32,
    label: &str,
    (min, max): (i32, i32),
    read: &dyn Fn(&MainWindow) -> i32,
) {
    let ui = ctx.app.ui().clone_strong();
    let presses = max - min + 1;
    for (key, wanted) in [(Key::DownArrow, min), (Key::UpArrow, max)] {
        for _ in 0..presses {
            driving::stroke_for(ui.window(), key, 60);
        }
        let shown = shown_value(ctx, label, AccessibleRole::Spinbox);
        check(
            ctx,
            read(&ui) == wanted && shown == Some(wanted.to_string()),
            width,
            &format!("{label}: the arrows stop at {wanted}, showing {shown:?}"),
        );
    }
    driving::stroke_for(ui.window(), Key::DownArrow, 60);
    check(
        ctx,
        read(&ui) == max - 1,
        width,
        &format!("{label}: one Down from the upper limit"),
    );
}

/// Block, run size, tilt rating, run card and "Paths to Show", from a focused option row.
fn paths_form(ctx: &mut Ctx<'_>, width: u32) {
    let ui = ctx.app.ui().clone_strong();
    let model = ui.global::<PathsModel>();
    model.set_tilt_rating(1);
    press_judged(
        ctx,
        "Only the Pavilion",
        width,
        "the row Only the Pavilion is shown",
        || model.get_block() == 1,
    );
    tab(&ui);
    driving::stroke_for(ui.window(), " ", 60);
    check(
        ctx,
        model.get_block() == 2,
        width,
        "Space picks Only the Crown",
    );
    for (size, name) in ["Quick", "Standard", "Thorough"].into_iter().enumerate() {
        tab(&ui);
        driving::stroke_for(ui.window(), " ", 60);
        check(
            ctx,
            usize::try_from(model.get_size()) == Ok(size),
            width,
            &format!("Tab and Space pick the size {name}"),
        );
    }
    tab(&ui);
    driving::stroke_for(ui.window(), " ", 60);
    check(ctx, model.get_tilt_rating() == 0, width, "Space picks ±30°");
    tab(&ui);
    driving::stroke_for(ui.window(), " ", 60);
    check(ctx, model.get_tilt_rating() == 1, width, "Space picks ±90°");
    tab(&ui);
    let was_open = model.get_run_card_open();
    driving::stroke_for(ui.window(), " ", 60);
    check(
        ctx,
        model.get_run_card_open() != was_open,
        width,
        "Space folds or unfolds the Run card",
    );
    if !model.get_run_card_open() {
        driving::stroke_for(ui.window(), " ", 60);
    }
    tab(&ui);
    let limits = (model.get_max_paths_min(), model.get_max_paths_max());
    spin_to_limits(ctx, width, "Paths to Show", limits, &|ui| {
        ui.global::<PathsModel>().get_max_paths()
    });
    run_card_fields(ctx, width);
}

/// Tab from the number box to each typed field of the Run card, and type into it.
fn run_card_fields(ctx: &mut Ctx<'_>, width: u32) {
    let ui = ctx.app.ui().clone_strong();
    let model = ui.global::<PathsModel>();
    let kept = [
        model.get_seeds_text(),
        model.get_refine_text(),
        model.get_steps_text(),
        model.get_seed_text(),
    ];
    model.set_seeds_text("".into());
    model.set_refine_text("".into());
    model.set_steps_text("".into());
    model.set_seed_text("".into());
    pump(100);
    let fields: [(&str, &dyn Fn() -> SharedString); 4] = [
        ("Seeds per Move", &|| model.get_seeds_text()),
        ("Refine Steps", &|| model.get_refine_text()),
        ("Steps", &|| model.get_steps_text()),
        ("Seed", &|| model.get_seed_text()),
    ];
    for (name, read) in fields {
        tab(&ui);
        driving::stroke_for(ui.window(), "2", 60);
        check(
            ctx,
            read() == "2",
            width,
            &format!("Tab reaches {name} and it takes the typed number"),
        );
    }
    let [seeds, refine, steps, seed] = kept;
    model.set_seeds_text(seeds);
    model.set_refine_text(refine);
    model.set_steps_text(steps);
    model.set_seed_text(seed);
    model.invoke_form_edited();
}

/// Up and Down in the path list, with both ends.
fn path_list(ctx: &mut Ctx<'_>, width: u32) {
    let ui = ctx.app.ui().clone_strong();
    let model = ui.global::<PathsModel>();
    model.set_gallery_open(false);
    pump(300);
    let count = i32::try_from(model.get_cards().row_count()).unwrap_or(0);
    let Some(first) = model.get_cards().row_data(0) else {
        return;
    };
    press_judged(
        ctx,
        &first.title,
        width,
        "the first path line is shown",
        || model.get_selected() == 0,
    );
    for _ in 0..count {
        driving::stroke_for(ui.window(), Key::UpArrow, 60);
    }
    check(
        ctx,
        model.get_selected() == 0,
        width,
        "Up stops at the first path",
    );
    // One path alone could not show a move.
    check(ctx, count > 1, width, "the run lists more than one path");
    driving::stroke_for(ui.window(), Key::DownArrow, 60);
    check(
        ctx,
        model.get_selected() == 1,
        width,
        "Down picks the second path",
    );
    for _ in 0..count {
        driving::stroke_for(ui.window(), Key::DownArrow, 60);
    }
    check(
        ctx,
        model.get_selected() == count - 1,
        width,
        "Down stops at the last path",
    );
}

fn paths_by_keyboard(ctx: &mut Ctx<'_>) {
    if !open_paths_after_sensing(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let model = ui.global::<PathsModel>();
    for width in [MINIMUM_SIZE.0, LAPTOP_WIDTH] {
        if !resize(ctx, width) {
            return;
        }
        paths_form(ctx, width);
    }
    // The form walk left the thorough size and a block; the list is read from a quick run.
    model.set_block(0);
    model.invoke_form_edited();
    if explore_quick(ctx, &model) {
        // The template's Quick run may keep one path only; the list's arrows need several.
        let filled = harness_support::repeat_paths(&ui, 3);
        check(
            ctx,
            filled,
            LAPTOP_WIDTH,
            "the result is filled to three paths",
        );
        pump(300);
        for width in [MINIMUM_SIZE.0, LAPTOP_WIDTH] {
            if !resize(ctx, width) {
                return;
            }
            path_list(ctx, width);
        }
    }
    ctx.check_health("Paths by keyboard");
}

/// The last objective tile, the three weights of the custom objective and the run card.
fn optimize_form(ctx: &mut Ctx<'_>, width: u32) {
    let ui = ctx.app.ui().clone_strong();
    let model = ui.global::<OptimizeModel>();
    let labels = model.get_preset_labels();
    let Some(first) = labels.row_data(0) else {
        check(ctx, false, width, "the objectives are listed");
        return;
    };
    // The first objective again, so the weights are folded away and Shift+Tab meets a tile.
    press_judged(
        ctx,
        &first,
        width,
        "the first objective tile is shown",
        || model.get_preset_index() == 0,
    );
    // Twice: the row is focused and left as it was.
    let look = model.get_keep_look();
    for wanted in [!look, look] {
        press_judged(
            ctx,
            "Keep the Design's Look (Angles Only)",
            width,
            "the row Keep the Design's Look is shown",
            || model.get_keep_look() == wanted,
        );
    }
    driving::stroke_for(ui.window(), Key::Backtab, 60);
    driving::stroke_for(ui.window(), " ", 60);
    check(
        ctx,
        usize::try_from(model.get_preset_index()) == Ok(labels.row_count() - 1),
        width,
        "Shift+Tab and Space pick the last objective",
    );
    pump(300);
    weight_sliders(ctx, width);
    run_settings(ctx, width);
}

/// The three weight sliders of the custom objective, from its focused tile.
fn weight_sliders(ctx: &mut Ctx<'_>, width: u32) {
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    // Past the three weight fields to the first slider.
    for _ in 0..3 {
        tab(&ui);
    }
    let sliders: [(&str, f32, f32, &str); 3] = [
        ("Yield Weight", 0.0, MAX_YIELD_WEIGHT, "Yield Weight: 2.9"),
        ("Tone Weight", -3.0, 3.0, "Tone: Deeper (2.9)"),
        ("Lively Weight", 0.0, 30.0, "Lively: 29.9"),
    ];
    for (name, min, max, readout) in sliders {
        tab(&ui);
        let value = || match name {
            "Yield Weight" => editor.get_optimize_weight_yield(),
            "Tone Weight" => editor.get_optimize_weight_tone(),
            _ => editor.get_optimize_weight_lively(),
        };
        let near = |wanted: f32| (value() - wanted).abs() < 1e-3;
        driving::stroke_for(ui.window(), Key::Home, 60);
        driving::stroke_for(ui.window(), Key::LeftArrow, 60);
        check(
            ctx,
            near(min),
            width,
            &format!("{name}: the lower limit {min}"),
        );
        driving::stroke_for(ui.window(), Key::End, 60);
        driving::stroke_for(ui.window(), Key::RightArrow, 60);
        check(
            ctx,
            near(max),
            width,
            &format!("{name}: the upper limit {max}"),
        );
        driving::stroke_for(ui.window(), Key::LeftArrow, 60);
        check(
            ctx,
            near(max - 0.1) && is_shown(ctx, readout),
            width,
            &format!("{name}: one Left from the upper limit reads {readout:?}"),
        );
    }
    run_near_the_end_of_the_yield_slider(ctx, width);
}

/// A yield weight near the end of its slider starts a run.
fn run_near_the_end_of_the_yield_slider(ctx: &mut Ctx<'_>, width: u32) {
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    editor.set_optimize_weight_tone(0.0);
    editor.set_optimize_weight_lively(0.0);
    editor.invoke_optimize(
        editor.get_optimize_weight_windowing(),
        editor.get_optimize_weight_extinction(),
        editor.get_optimize_weight_tilt_brilliance(),
        editor.get_optimize_weight_yield(),
        editor.get_optimize_weight_tone(),
    );
    check(
        ctx,
        editor.get_optimize_running() && !editor.get_optimize_status_is_problem(),
        width,
        &format!(
            "a run starts near the end of Yield Weight: {}",
            editor.get_optimize_status()
        ),
    );
    editor.invoke_optimize_cancel();
    let ended = wait_until(Duration::from_mins(20), || !editor.get_optimize_running());
    check(ctx, ended, width, "the cancelled run ends");
}

/// The Run card and its number of candidates, from the last option row.
fn run_settings(ctx: &mut Ctx<'_>, width: u32) {
    let ui = ctx.app.ui().clone_strong();
    // Twice: focus on the last row before the range link and the Run card.
    let editor = ui.global::<EditorModel>();
    let only = editor.get_optimize_only_selected();
    for wanted in [!only, only] {
        press_judged(
            ctx,
            "Only Selected Tiers",
            width,
            "the row Only Selected Tiers is shown",
            || editor.get_optimize_only_selected() == wanted,
        );
    }
    tab(&ui);
    tab(&ui);
    let was_open = is_shown(ctx, "Search Budget");
    driving::stroke_for(ui.window(), " ", 60);
    check(
        ctx,
        is_shown(ctx, "Search Budget") != was_open,
        width,
        "Space folds or unfolds the Run settings",
    );
    if !is_shown(ctx, "Search Budget") {
        driving::stroke_for(ui.window(), " ", 60);
    }
    // Budget, Starts, Seed, then Candidates.
    let model = ui.global::<OptimizeModel>();
    editor.set_optimize_budget_text("".into());
    model.set_starts_text("".into());
    editor.set_optimize_seed_text("".into());
    pump(100);
    let fields: [(&str, &dyn Fn() -> SharedString); 3] = [
        ("Budget", &|| editor.get_optimize_budget_text()),
        ("Starts", &|| model.get_starts_text()),
        ("Seed", &|| editor.get_optimize_seed_text()),
    ];
    for (name, read) in fields {
        tab(&ui);
        driving::stroke_for(ui.window(), "2", 60);
        check(
            ctx,
            read() == "2",
            width,
            &format!("Tab reaches {name} and it takes the typed number"),
        );
    }
    tab(&ui);
    spin_to_limits(ctx, width, "Number of Candidates to Keep", (1, 5), &|ui| {
        ui.global::<OptimizeModel>().get_candidates()
    });
    let summary = ctx
        .app
        .main_view()
        .by_label("Run Settings")
        .into_iter()
        .find_map(|element| element.accessible_description())
        .map_or_default(|text| text.to_string());
    check(
        ctx,
        summary.contains("4 candidates") && !summary.contains("result"),
        width,
        &format!("the Run line counts candidates: {summary:?}"),
    );
}

/// Up and Down between the starting stone and the candidates, with both ends.
fn candidate_list(ctx: &mut Ctx<'_>, width: u32) {
    let ui = ctx.app.ui().clone_strong();
    let model = ui.global::<OptimizeModel>();
    let count = i32::try_from(model.get_candidate_rows().row_count()).unwrap_or(0);
    let start = format!("Starting Stone, score {}", model.get_baseline_row().score);
    press_judged(
        ctx,
        &start,
        width,
        "the starting stone's row is shown",
        || model.get_selected_candidate() == -1,
    );
    driving::stroke_for(ui.window(), Key::UpArrow, 60);
    check(
        ctx,
        model.get_selected_candidate() == -1,
        width,
        "Up stops at the starting stone",
    );
    for _ in 0..=count {
        driving::stroke_for(ui.window(), Key::DownArrow, 60);
    }
    check(
        ctx,
        model.get_selected_candidate() == count - 1,
        width,
        "Down stops at the last candidate",
    );
    driving::stroke_for(ui.window(), Key::UpArrow, 60);
    check(
        ctx,
        model.get_selected_candidate() == count - 2,
        width,
        "Up picks the row above",
    );
}

fn optimize_by_keyboard(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    ctx.wait_for(
        "the new design's first solve ends",
        Duration::from_secs(60),
        || !editor.get_solve_running(),
    );
    editor.set_inspector_tab(OPTIMIZE_TAB);
    editor.set_inspector_collapsed(false);
    for width in [MINIMUM_SIZE.0, LAPTOP_WIDTH] {
        if !resize(ctx, width) {
            return;
        }
        optimize_form(ctx, width);
    }

    // A small search with the first objective gives the list its rows.
    let model = ui.global::<OptimizeModel>();
    if let Some(first) = model.get_preset_labels().row_data(0) {
        press_judged(
            ctx,
            &first,
            LAPTOP_WIDTH,
            "the first objective tile is shown",
            || model.get_preset_index() == 0,
        );
    }
    model.set_candidates(3);
    editor.set_optimize_budget_text("40".into());
    model.invoke_settings_edited();
    pump(300);
    editor.invoke_optimize(
        editor.get_optimize_weight_windowing(),
        editor.get_optimize_weight_extinction(),
        editor.get_optimize_weight_tilt_brilliance(),
        editor.get_optimize_weight_yield(),
        editor.get_optimize_weight_tone(),
    );
    let ended = wait_until(Duration::from_mins(20), || !editor.get_optimize_running());
    if !ctx.expect(
        ended && model.get_has_results() && model.get_candidate_rows().row_count() > 0,
        "optimize-gave-candidates",
        format!("status: {}", editor.get_optimize_status()),
    ) {
        return;
    }
    for width in [MINIMUM_SIZE.0, LAPTOP_WIDTH] {
        if !resize(ctx, width) {
            return;
        }
        candidate_list(ctx, width);
    }
    ctx.check_health("Optimize by keyboard");
}
