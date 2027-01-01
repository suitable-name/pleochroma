//! Scenario: Cutting Mode has a keyboard focus cycle of its own.
//!
//! The screen swallows every key so that no shortcut reaches the design underneath; the cycle
//! lets a keyboard user reach every footer button anyway. `cutting_mode_focus_cycle` presses the
//! real keys: Tab and Shift+Tab (Backtab) move round the enabled buttons, Enter presses the one
//! the keyboard rests on exactly once (the reset question then rests on the safe answer), Escape
//! first answers the question and then leaves the screen.
//!
//! `the_error_page_follows_the_design` opens the screen on a design without tiers and takes the
//! removal back: the page builds its steps by itself.

use super::{
    Scenario,
    editor::{Card, show_edit_tab, solved_template, template_design},
    existing_install,
};
use crate::support::{
    Ctx,
    app::{drain_events, pump, wait_until},
    driving::stroke,
};
use pleochroma_cut::{CmChip, CmScheduleRow, CuttingModeModel, EditorModel, MainWindow};
use slint::{
    ComponentHandle, Model, ModelRc, VecModel,
    platform::Key,
};
use std::time::Duration;

/// The header slots of the cycle (`CuttingModeModel.focus_index`): the "?" button and Close; the
/// strip steps, the index chips and the four footer buttons follow (`footer_base`).
const HELP: i32 = 0;
const CLOSE: i32 = 1;

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "cutting_mode_focus_cycle",
            seed: existing_install,
            run: cutting_mode_focus_cycle,
        },
        Scenario {
            name: "cutting_mode_ring_follows_the_page",
            seed: existing_install,
            run: cutting_mode_ring_follows_the_page,
        },
        Scenario {
            name: "the_error_page_follows_the_design",
            seed: existing_install,
            run: the_error_page_follows_the_design,
        },
        Scenario {
            name: "the_ring_is_always_on_screen_in_the_window",
            seed: existing_install,
            run: the_ring_is_always_on_screen_in_the_window,
        },
        Scenario {
            name: "the_page_scrolls_with_the_arrows",
            seed: existing_install,
            run: the_page_scrolls_with_the_arrows,
        },
        Scenario {
            name: "the_key_line_changes_with_the_question",
            seed: existing_install,
            run: the_key_line_changes_with_the_question,
        },
    ]
}

/// The first step whose number of index chips differs from the next one's, shown on the page.
fn step_before_another_chip_count(ui: &MainWindow) -> bool {
    let model = ui.global::<CuttingModeModel>();
    let steps = model.get_step_count();
    let chips_at = |step: i32| {
        model.invoke_jump_to(step);
        drain_events();
        model.get_chips().row_count()
    };
    let found = (0..steps - 1).find(|&step| chips_at(step) != chips_at(step + 1));
    if let Some(step) = found {
        model.invoke_jump_to(step);
        drain_events();
    }
    found.is_some()
}

/// The ring stays on the done button when the arrow moves to a step with another number of
/// chips, and Space there marks that step.
fn cutting_mode_ring_follows_the_page(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let model = ui.global::<CuttingModeModel>();
    model.invoke_open_cutting_mode();
    if !ctx.wait_for(
        "Cutting Mode opens on a step",
        Duration::from_secs(30),
        || model.get_open() && !model.get_busy() && model.get_step_count() > 1,
    ) || !ctx.expect(
        step_before_another_chip_count(&ui),
        "chip-counts-differ",
        "no two neighbouring steps differ in their number of chips",
    ) {
        return;
    }
    let done_button = |ui: &MainWindow| {
        let model = ui.global::<CuttingModeModel>();
        model.get_focus_index() == model.invoke_footer_base() + 1
    };
    for _ in 0..model.invoke_footer_base() + 4 {
        stroke(ui.window(), Key::Tab);
        if done_button(&ui) {
            break;
        }
    }
    ctx.expect(done_button(&ui), "tab-reaches-done", "Tab never reached the done button");
    let (step, done) = (model.get_step_index(), model.get_done_count());
    stroke(ui.window(), Key::RightArrow);
    ctx.expect(
        done_button(&ui),
        "ring-follows-the-page",
        format!("after the arrow the keyboard rests on slot {}", model.get_focus_index()),
    );
    stroke(ui.window(), " ");
    ctx.wait_for("the mark is stored", Duration::from_secs(10), || {
        model.get_done_count() == done + 1
    });
    let next = usize::try_from(step + 1).unwrap_or(0);
    ctx.expect(
        model
            .get_schedule()
            .row_data(next)
            .is_some_and(|row| row.state == 1),
        "second-step-done",
        "the step after the arrow is not the one that is done",
    );
    model.invoke_close();
    ctx.check_health("the ring follows the page");
}

/// The page that says why there are no steps follows the design: an Undo that brings the tiers
/// back builds the steps with no other press.
fn the_error_page_follows_the_design(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    let rows = i32::try_from(editor.get_tiers().row_count()).unwrap_or(0);
    for row in 0..rows {
        editor.invoke_toggle_multi_select(row);
    }
    editor.invoke_remove_multi_selected();
    drain_events();
    let model = ui.global::<CuttingModeModel>();
    model.invoke_open_cutting_mode();
    if !ctx.wait_for(
        "the empty design is told",
        Duration::from_secs(30),
        || model.get_error() == "This design has no tiers to cut yet.",
    ) {
        return;
    }
    editor.invoke_undo();
    ctx.wait_for("the steps appear", Duration::from_secs(30), || {
        model.get_error().is_empty() && !model.get_busy() && model.get_step_count() > 0
    });
    model.invoke_close();
    ctx.check_health("the error page follows the design");
}

/// Cutting Mode open on a template design in a window of `width` by `height`.
fn open_in(ctx: &mut Ctx<'_>, width: u32, height: u32) -> Option<MainWindow> {
    let ui = solved_template(ctx)?;
    ctx.app.set_size(width, height);
    let model = ui.global::<CuttingModeModel>();
    model.invoke_open_cutting_mode();
    let ready = ctx.wait_for(
        "Cutting Mode opens on a step",
        Duration::from_secs(30),
        || model.get_open() && !model.get_busy() && model.get_error().is_empty(),
    );
    pump(300);
    ready.then(|| ui.clone_strong())
}

/// Whether an element labelled `label` lies inside the window.
fn in_window(ctx: &Ctx<'_>, label: &str) -> bool {
    let view = ctx.app.main_view();
    let (width, height) = view.size;
    view.by_label(label).into_iter().any(|element| {
        let (at, size) = (element.absolute_position(), element.size());
        at.x >= 0.0 && at.y >= 0.0 && at.x + size.width <= width && at.y + size.height <= height
    })
}

/// With forty steps, the cell the ring rests on is drawn at every stop of the strip.
fn the_ring_is_always_on_screen_in_the_window(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_in(ctx, 1366, 900) else {
        return;
    };
    let model = ui.global::<CuttingModeModel>();
    let schedule: Vec<CmScheduleRow> = (1..=40)
        .map(|step| CmScheduleRow {
            side: 0,
            code: format!("S{step}").into(),
            angle: "42.00\u{b0}".into(),
            indices: "96".into(),
            state: 0,
        })
        .collect();
    model.set_schedule(ModelRc::new(VecModel::from(schedule)));
    pump(200);
    stroke(ui.window(), Key::Tab);
    stroke(ui.window(), Key::Tab);
    for step in 0..40 {
        stroke(ui.window(), Key::Tab);
        let label = format!("Go to Step {}, S{}", step + 1, step + 1);
        ctx.expect(
            model.get_focused_step() == step && in_window(ctx, &label),
            "ring-on-screen",
            format!("the ring of step {} is not on screen", step + 1),
        );
    }
    model.invoke_close();
    ctx.check_health("the ring is always on screen");
}

/// A focused chip is shown, and Down and Up scroll the stacked page.
fn the_page_scrolls_with_the_arrows(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_in(ctx, 900, 600) else {
        return;
    };
    let model = ui.global::<CuttingModeModel>();
    let chips: Vec<CmChip> = (1..=16)
        .map(|chip| CmChip {
            text: chip.to_string().into(),
            ticked: false,
        })
        .collect();
    model.set_chips(ModelRc::new(VecModel::from(chips)));
    pump(200);
    let heading = model.get_heading().to_string();
    let heading_y = |ctx: &Ctx<'_>| {
        ctx.app
            .main_view()
            .by_label(&heading)
            .into_iter()
            .next()
            .map(|element| element.absolute_position().y)
    };
    let first_place = heading_y(ctx);
    for _ in 0..80 {
        if model.get_focused_chip() == 15 {
            break;
        }
        stroke(ui.window(), Key::Tab);
    }
    pump(200);
    ctx.expect(
        in_window(ctx, "Index 16"),
        "chip-scrolled-into-view",
        "the last chip has the ring and is not shown",
    );
    let step = model.get_step_index();
    for _ in 0..30 {
        stroke(ui.window(), Key::DownArrow);
    }
    ctx.expect(
        !ctx.app.main_view().by_label("Index Wheel").is_empty() && model.get_step_index() == step,
        "down-reaches-the-wheel",
        "Down does not reach the index wheel, or changed the step",
    );
    for _ in 0..30 {
        stroke(ui.window(), Key::UpArrow);
    }
    let back = heading_y(ctx);
    ctx.expect(
        first_place.is_some() && back == first_place,
        "up-returns",
        format!("the heading was at {first_place:?} and is at {back:?}"),
    );
    model.invoke_close();
    ctx.check_health("the page scrolls with the arrows");
}

/// The line at the foot names the keys of the reset question while it shows.
fn the_key_line_changes_with_the_question(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_in(ctx, 1366, 900) else {
        return;
    };
    let model = ui.global::<CuttingModeModel>();
    let shows = |ctx: &Ctx<'_>, part: &str| {
        ctx.app
            .main_view()
            .labels()
            .iter()
            .any(|label| label.contains(part))
    };
    // Shift+Tab from nothing rests on the last control, Reset Progress.
    stroke(ui.window(), Key::Backtab);
    stroke(ui.window(), Key::Return);
    ctx.expect(
        model.get_confirm_reset() && shows(ctx, "Esc: keep my marks") && !shows(ctx, "Esc: leave"),
        "question-keys",
        "the key line does not name the keys of the question",
    );
    stroke(ui.window(), Key::Escape);
    ctx.expect(
        model.get_open() && shows(ctx, "Up and Down: scroll"),
        "page-keys",
        "the key line of the page does not come back",
    );
    model.invoke_close();
    ctx.check_health("the key line follows the question");
}

/// Tab and Shift+Tab visit the header, wrap round the start, skip the disabled Previous button
/// and end on Reset Progress. Returns how many steps back from Reset Progress lead past the
/// footer's enabled buttons.
fn tab_moves_round_the_buttons(ctx: &mut Ctx<'_>, ui: &MainWindow) -> i32 {
    let model = ui.global::<CuttingModeModel>();
    let steps = i32::try_from(model.get_schedule().row_count()).unwrap_or(0);
    let chips = i32::try_from(model.get_chips().row_count()).unwrap_or(0);
    let base = 2 + steps + chips;
    let reset_progress = base + 3;
    // Forward from nothing: the "?" button, then Close, then the first step of the strip.
    for expected in [HELP, CLOSE, 2] {
        stroke(ui.window(), Key::Tab);
        ctx.expect(
            model.get_focus_index() == expected,
            "tab-visits-the-header",
            format!(
                "Tab rested on slot {}, expected {expected}",
                model.get_focus_index()
            ),
        );
    }
    // Backward round the start: Shift+Tab from the first slots wraps to Reset Progress.
    stroke(ui.window(), Key::Backtab);
    stroke(ui.window(), Key::Backtab);
    stroke(ui.window(), Key::Backtab);
    ctx.expect(
        model.get_focus_index() == reset_progress,
        "backtab-wraps",
        format!(
            "Shift+Tab rested on slot {}, expected {reset_progress}",
            model.get_focus_index()
        ),
    );
    // Backward to the footer's first button: Previous is disabled on the first step, so the
    // cycle goes from the done button to the last control before the footer.
    let walk = if model.get_has_next() { 3 } else { 2 };
    for _ in 0..walk {
        stroke(ui.window(), Key::Backtab);
    }
    ctx.expect(
        model.get_focus_index() == base - 1,
        "never-on-disabled",
        format!(
            "the cycle rested on slot {}, expected {} (Previous is disabled)",
            model.get_focus_index(),
            base - 1
        ),
    );
    // Back to Reset Progress for the Enter check.
    for _ in 0..walk {
        stroke(ui.window(), Key::Tab);
    }
    ctx.expect(
        model.get_focus_index() == reset_progress,
        "tab-returns-to-reset",
        format!(
            "Tab rested on slot {}, expected {reset_progress}",
            model.get_focus_index()
        ),
    );
    walk
}

/// Tab, Shift+Tab, Enter and Escape on the open screen.
///
/// Fails when Tab is swallowed without effect: `focus_index` stays at -1 and the footer buttons
/// can only be pressed with the pointer.
fn cutting_mode_focus_cycle(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let model = ui.global::<CuttingModeModel>();
    model.invoke_open_cutting_mode();
    let ready = wait_until(Duration::from_secs(30), || {
        model.get_open() && !model.get_busy() && model.get_error().is_empty()
    });
    if !ctx.expect(
        ready,
        "cutting-mode-opens",
        format!("Cutting Mode did not open on a step: {}", model.get_error()),
    ) {
        return;
    }
    ctx.expect(
        model.get_focus_index() == -1 && !model.get_has_previous(),
        "cycle-starts-unset",
        "the screen opens with the keyboard resting on a button, or not on the first step",
    );
    let walk = tab_moves_round_the_buttons(ctx, &ui);
    // Enter presses the button once: the reset question opens and rests on Keep My Marks.
    stroke(ui.window(), Key::Return);
    ctx.expect(
        model.get_confirm_reset() && model.get_focus_index() == 1,
        "enter-presses-once",
        format!(
            "Enter on Reset Progress left question open = {}, slot {}",
            model.get_confirm_reset(),
            model.get_focus_index()
        ),
    );
    // Escape answers the question first and leaves the screen second.
    stroke(ui.window(), Key::Escape);
    ctx.expect(
        !model.get_confirm_reset() && model.get_open() && model.get_focus_index() == -1,
        "escape-answers-the-question",
        "the first Escape did not only close the reset question",
    );
    // The ring stays on the done button.
    let step = model.get_step_index();
    for _ in 0..walk {
        stroke(ui.window(), Key::Backtab);
    }
    let done_slot = model.invoke_footer_base() + 1;
    ctx.expect(
        model.get_focus_index() == done_slot,
        "backtab-reaches-done",
        format!(
            "the keyboard rests on slot {}, expected the done button {done_slot}",
            model.get_focus_index()
        ),
    );
    stroke(ui.window(), Key::Return);
    // The mark is stored on the library worker, so the page lands later.
    let reached = wait_until(Duration::from_secs(5), || {
        !model.get_open()
            || (model.get_step_index() != step
                && model.get_focus_index() == model.invoke_footer_base() + 1)
    });
    ctx.expect(
        reached
            && model.get_step_index() != step
            && model.get_focus_index() == model.invoke_footer_base() + 1,
        "ring-stays-on-done-button",
        format!(
            "after Enter on the done button the step is {} (was {step}) and the keyboard rests on slot {}",
            model.get_step_index(),
            model.get_focus_index()
        ),
    );
    stroke(ui.window(), Key::Escape);
    ctx.expect(
        !model.get_open(),
        "escape-leaves",
        "the second Escape did not leave Cutting Mode",
    );
    ctx.check_health("cutting mode focus cycle");
}
