//! Scenarios: marks pressed in Cutting Mode while another thread holds the design library. Every
//! press is stored, on the step it was made on, and the done button says that it saves.

use super::{Scenario, editor::solved_template, existing_install};
use crate::support::{
    Ctx,
    app::{drain_events, pump},
};
use pleochroma_cut::{
    CrystalAxisModel, CuttingModeModel, EditorModel, MainWindow, SettingsModel, ViewportModel,
    harness_support,
};
use slint::{ComponentHandle, LogicalSize, Model};
use std::time::Duration;

slint::slint! {
    #[edition = "1.19"]
    // The width a code of the step strip wants, in the face and weight its cell draws it.
    export component CodeProbe inherits Window {
        in property <string> text;
        in property <length> size: 12px;
        out property <length> wanted: label.preferred-width;
        default-font-family: "Segoe UI";
        label := Text { text: root.text; font-size: root.size; font-weight: 700; }
    }
}

/// How long the library is held at the longest; only reached when something is wrong.
const HOLD_LIMIT: Duration = Duration::from_secs(20);

/// How long opening the screen and storing the marks may take.
const WAIT: Duration = Duration::from_secs(30);

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "two_ticks_behind_a_slow_write_are_both_stored",
            seed: existing_install,
            run: two_ticks_behind_a_slow_write_are_both_stored,
        },
        Scenario {
            name: "a_tick_taken_back_at_once_ends_unticked",
            seed: existing_install,
            run: a_tick_taken_back_at_once_ends_unticked,
        },
        Scenario {
            name: "a_tick_made_before_stepping_stays_on_its_step",
            seed: existing_install,
            run: a_tick_made_before_stepping_stays_on_its_step,
        },
        Scenario {
            name: "done_pressed_again_while_saving_marks_one_step",
            seed: existing_install,
            run: done_pressed_again_while_saving_marks_one_step,
        },
        Scenario {
            name: "the_axis_picture_shows_the_tooth_count",
            seed: existing_install,
            run: the_axis_picture_shows_the_tooth_count,
        },
        Scenario {
            name: "a_changed_step_is_said_in_full",
            seed: existing_install,
            run: a_changed_step_is_said_in_full,
        },
        Scenario {
            name: "a_strip_code_is_never_elided",
            seed: existing_install,
            run: a_strip_code_is_never_elided,
        },
    ]
}

/// A sapphire whose axis lies in the table plane, on the open template design.
fn give_an_axis(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let viewport = ui.global::<ViewportModel>();
    if !ctx.wait_for("the picture shows the editor's design", WAIT, || {
        viewport.get_shows_editor_design()
    }) {
        return false;
    }
    let name = viewport
        .get_material_options()
        .iter()
        .find(|name| name.to_lowercase().contains("sapphire"));
    let editor = ui.global::<EditorModel>();
    let applied = name.is_some_and(|name| editor.invoke_apply_named_material(name, 0.0) == 0);
    if !ctx.expect(applied, "axis-material", "sapphire was not applied") {
        return false;
    }
    pump(400);
    let settings = ui.global::<SettingsModel>();
    if !ctx.wait_for("the axis can be set", WAIT, || {
        !editor.get_solve_running() && settings.get_c_axis_override_available()
    }) {
        return false;
    }
    ui.global::<CrystalAxisModel>()
        .invoke_geometry_preset_chosen(1);
    pump(500);
    let kept = ctx.wait_for("the axis is committed to the design", WAIT, || {
        !editor.get_live_effect_edit_pending() && settings.get_c_axis_override_enabled()
    });
    // The axis reaches the design after a debounce, and Cutting Mode reads the design.
    pump(2000);
    kept
}

/// The first page draws the gear's tooth count at the index mark; later pages draw nothing.
fn the_axis_picture_shows_the_tooth_count(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    if !give_an_axis(ctx, &ui) || !show_page(ctx, &ui) {
        return;
    }
    let model = ui.global::<CuttingModeModel>();
    ctx.expect(
        model.get_axis_index_label() == "96" && model.get_axis_index_y() < 0.1,
        "index-number",
        format!(
            "the number is {:?} at {}",
            model.get_axis_index_label(),
            model.get_axis_index_y()
        ),
    );
    model.invoke_jump_to(1);
    drain_events();
    ctx.expect(
        model.get_axis_index_label() == "",
        "index-number-gone",
        format!("step 2 keeps {:?}", model.get_axis_index_label()),
    );
    model.invoke_close();
    ctx.check_health("the number at the index mark");
}

/// The line about changed steps, when it shows, has room for all its words.
fn a_changed_step_is_said_in_full(ctx: &mut Ctx<'_>) {
    const LINE: &str = "1 step changed since you marked it";
    let Some(ui) = open_page(ctx) else {
        return;
    };
    let model = ui.global::<CuttingModeModel>();
    for done in 1..=2 {
        model.invoke_mark_done_and_next();
        if !ctx.wait_for("the step is marked", WAIT, || {
            model.get_done_count() == done && !model.get_saving()
        }) {
            return;
        }
    }
    model.invoke_close();
    drain_events();
    let editor = ui.global::<EditorModel>();
    editor.invoke_nudge_angle(0, 0.5);
    drain_events();
    if !ctx.wait_for("the changed design is solved", WAIT, || {
        !editor.get_solve_running()
    }) {
        return;
    }
    ui.window().set_size(LogicalSize::new(1366.0, 768.0));
    if !show_page(ctx, &ui) {
        return;
    }
    for width in [1366.0, 720.0] {
        ui.window().set_size(LogicalSize::new(width, 768.0));
        pump(300);
        // The column is as wide as the sentence needs up to 320 px, so a narrower one holds it.
        let widest = ctx
            .app
            .main_view()
            .by_label(LINE)
            .into_iter()
            .map(|line| line.size().width)
            .fold(0.0_f32, f32::max);
        ctx.expect(
            widest > 0.0 && widest < 320.0,
            "changed-line-in-full",
            format!("at {width} px the line is {widest} px wide"),
        );
    }
    editor.invoke_undo();
    drain_events();
    if !ctx.wait_for("the line goes with the change", WAIT, || {
        model.get_changed_text() == ""
    }) {
        return;
    }
    pump(200);
    ctx.expect(
        !ctx.app.main_view().has(LINE),
        "changed-line-gone",
        "the line stays after Undo",
    );
    model.invoke_close();
    ctx.check_health("a changed step on a line of its own");
}

/// A code of three characters has the room it wants in every cell, also beside a done mark.
fn a_strip_code_is_never_elided(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_page(ctx) else {
        return;
    };
    let model = ui.global::<CuttingModeModel>();
    let schedule = model.get_schedule();
    let steps = schedule.row_count();
    for row in 0..steps {
        if let Some(mut data) = schedule.row_data(row) {
            data.code = format!("P{}", 10 + row).into();
            data.state = i32::from(row == 0);
            schedule.set_row_data(row, data);
        }
    }
    let probe = match CodeProbe::new() {
        Ok(probe) => probe,
        Err(error) => {
            ctx.expect(false, "code-probe", format!("no probe window: {error}"));
            return;
        }
    };
    // The widest of the staged codes at the font size of a cell.
    let widest_at = |size: f32| {
        probe.set_size(size);
        (0..steps)
            .map(|row| {
                probe.set_text(format!("P{}", 10 + row).into());
                probe.get_wanted()
            })
            .fold(0.0_f32, f32::max)
    };
    let (small, large) = (widest_at(12.0), widest_at(13.0));
    for width in [720.0, 1100.0] {
        ui.window().set_size(LogicalSize::new(width, 768.0));
        pump(300);
        let codes = ctx
            .app
            .main_view()
            .root
            .query_descendants()
            .match_id("CmStripCell::code-text")
            .find_all();
        let widths: Vec<f32> = codes.iter().map(|code| code.size().width).collect();
        ctx.expect(
            !widths.is_empty()
                && widths
                    .iter()
                    .all(|&width| width >= if width < 40.0 { small } else { large }),
            "strip-codes-whole",
            format!(
                "at {width} px the codes have {widths:?} px and want {small} px, or {large} px in a \
                 wide cell"
            ),
        );
    }
    model.invoke_close();
    ctx.check_health("codes of the step strip");
}

/// Opens the screen and waits for a page.
fn show_page(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let model = ui.global::<CuttingModeModel>();
    model.invoke_open_cutting_mode();
    ctx.wait_for("Cutting Mode opens on a step", WAIT, || {
        model.get_open() && !model.get_busy() && model.get_step_count() > 1
    })
}

/// A solved template with the screen open on its first step.
fn open_page(ctx: &mut Ctx<'_>) -> Option<MainWindow> {
    let ui = solved_template(ctx)?;
    show_page(ctx, &ui).then_some(ui)
}

/// Which chips of the page are ticked.
fn ticked(ui: &MainWindow) -> Vec<bool> {
    ui.global::<CuttingModeModel>()
        .get_chips()
        .iter()
        .map(|chip| chip.ticked)
        .collect()
}

/// Goes to `step` and reads its chips.
fn ticked_on(ui: &MainWindow, step: i32) -> Vec<bool> {
    ui.global::<CuttingModeModel>().invoke_jump_to(step);
    drain_events();
    ticked(ui)
}

/// Shows the first step with `wanted` index chips or more.
fn step_with_chips(ctx: &mut Ctx<'_>, ui: &MainWindow, wanted: usize) -> Option<i32> {
    let steps = ui.global::<CuttingModeModel>().get_step_count();
    let found = (0..steps).find(|&step| ticked_on(ui, step).len() >= wanted);
    ctx.expect(
        found.is_some(),
        "step-with-chips",
        format!("no step has {wanted} index chips"),
    );
    found
}

/// Runs `presses` while the library is held, then lets go and waits until every press is stored.
/// `while_held` looks at the screen before the library is let go.
fn press_behind_a_held_library(
    ctx: &mut Ctx<'_>,
    ui: &MainWindow,
    presses: impl FnOnce(&CuttingModeModel<'_>),
    while_held: impl FnOnce(&mut Ctx<'_>),
) -> bool {
    let Some(hold) = harness_support::hold_design_library(HOLD_LIMIT) else {
        ctx.expect(
            false,
            "library-hold",
            "the design library could not be held",
        );
        return false;
    };
    let model = ui.global::<CuttingModeModel>();
    presses(&model);
    drain_events();
    pump(100);
    if !ctx.wait_for("the done button says that it saves", WAIT, || {
        model.get_saving()
    }) {
        return false;
    }
    while_held(ctx);
    ctx.expect(
        hold.still_held(),
        "press-window-thread",
        "a press waited for the design library",
    );
    drop(hold);
    ctx.wait_for("every press is stored", WAIT, || !model.get_saving())
}

/// Three clicks on three chips behind one slow write are three ticks, also after the screen was
/// closed and opened again.
fn two_ticks_behind_a_slow_write_are_both_stored(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_page(ctx) else {
        return;
    };
    let Some(step) = step_with_chips(ctx, &ui, 3) else {
        return;
    };
    let clicks = |model: &CuttingModeModel<'_>| {
        for chip in 0..3 {
            model.invoke_chip_clicked(chip);
        }
    };
    if !press_behind_a_held_library(ctx, &ui, clicks, |_| {}) {
        return;
    }
    let three = |ui: &MainWindow| ticked(ui).iter().take(3).all(|&tick| tick);
    ctx.expect(three(&ui), "three-ticks", format!("{:?}", ticked(&ui)));
    ui.global::<CuttingModeModel>().invoke_close();
    drain_events();
    if !show_page(ctx, &ui) {
        return;
    }
    ticked_on(&ui, step);
    ctx.expect(three(&ui), "three-ticks-stored", format!("{:?}", ticked(&ui)));
    ui.global::<CuttingModeModel>().invoke_close();
    ctx.check_health("three ticks behind a slow write");
}

/// A double click on a chip takes the tick back.
fn a_tick_taken_back_at_once_ends_unticked(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_page(ctx) else {
        return;
    };
    if step_with_chips(ctx, &ui, 2).is_none() {
        return;
    }
    let clicks = |model: &CuttingModeModel<'_>| {
        for chip in [0, 1, 1] {
            model.invoke_chip_clicked(chip);
        }
    };
    if !press_behind_a_held_library(ctx, &ui, clicks, |_| {}) {
        return;
    }
    let chips = ticked(&ui);
    ctx.expect(
        chips.first() == Some(&true) && chips.get(1) == Some(&false),
        "tick-taken-back",
        format!("{chips:?}"),
    );
    ui.global::<CuttingModeModel>().invoke_close();
    ctx.check_health("a tick taken back at once");
}

/// Ticks pressed before the page moved on stay on the step they were pressed on.
fn a_tick_made_before_stepping_stays_on_its_step(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_page(ctx) else {
        return;
    };
    let presses = |model: &CuttingModeModel<'_>| {
        model.invoke_chip_clicked(0);
        model.invoke_chip_clicked(1);
        model.invoke_next();
    };
    if !press_behind_a_held_library(ctx, &ui, presses, |_| {}) {
        return;
    }
    let model = ui.global::<CuttingModeModel>();
    ctx.expect(
        model.get_step_index() == 1,
        "page-moved-on",
        format!("the page is on step {}", model.get_step_index()),
    );
    let second = ticked(&ui);
    ctx.expect(
        second.iter().all(|&tick| !tick),
        "no-tick-on-the-next-step",
        format!("{second:?}"),
    );
    let first = ticked_on(&ui, 0);
    ctx.expect(
        first.first() == Some(&true) && first.get(1) == Some(&true),
        "ticks-on-their-step",
        format!("{first:?}"),
    );
    model.invoke_close();
    ctx.check_health("ticks before stepping");
}

/// Three presses of the done button while the first one waits are one done step.
fn done_pressed_again_while_saving_marks_one_step(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_page(ctx) else {
        return;
    };
    let presses = |model: &CuttingModeModel<'_>| {
        for _ in 0..3 {
            model.invoke_mark_done_and_next();
        }
    };
    let button = |ctx: &mut Ctx<'_>| {
        let says = ctx.app.main_view().has("Saving...");
        ctx.expect(says, "button-says-saving", "the button does not say Saving...");
    };
    if !press_behind_a_held_library(ctx, &ui, presses, button) {
        return;
    }
    let model = ui.global::<CuttingModeModel>();
    ctx.expect(
        model.get_done_count() == 1 && model.get_step_index() == 1 && !model.get_saving(),
        "one-step-done",
        format!(
            "{} steps done, the page is on step {}",
            model.get_done_count(),
            model.get_step_index()
        ),
    );
    model.invoke_close();
    ctx.check_health("done pressed again while saving");
}
