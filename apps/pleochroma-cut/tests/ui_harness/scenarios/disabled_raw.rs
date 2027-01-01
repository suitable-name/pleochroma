//! Scenarios: disabled controls and the raw text box, driven in the real window.
//!
//! - the Mast Position slider stays mounted when it reaches zero, and "Reset to the Plain
//!   Machine" goes back to the centered arm.
//! - the Optimize line reaches Copy Details; the crown percent field ignores invalid text
//!   and applies valid text without Enter; Compare keeps the text box and its undo history; a
//!   long diff line is as wide as its text.
//!
//! Not drivable from the harness: the disabled preference switch (no switch is ever disabled in
//! the dialog), Return on a job row in pick mode (only a finished job can load its view), and the
//! split handle (its pointer stream is the shell's).

use super::{
    Scenario,
    dialogs::scroll_dialog_until_visible,
    editor::{Card, show_edit_tab, template_design},
    existing_install,
};
use crate::support::{
    Ctx, HarnessApp,
    app::{pump, wait_until},
    driving::{self, stroke},
};
use pleochroma_cut::{
    EditorModel, SolverState, FacetingMachineModel, PreferencesModel, RawTextDiffRow, RawTextModel,
    RetargetModel, harness_routes::control::Control, harness_support,
};
use slint::{ComponentHandle, ModelRc, VecModel, platform::Key};
use std::time::Duration;
use uiprobe::{AccessibleRole, ElementHandle};

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "mast_position_stays_mounted_and_follows_a_reset",
            seed: existing_install,
            run: mast_position_stays_mounted,
        },
        Scenario {
            name: "details_copy_carries_the_optimize_line",
            seed: existing_install,
            run: details_copy_carries_the_optimize_line,
        },
        Scenario {
            name: "crown_percent_ignores_text_and_applies_without_enter",
            seed: existing_install,
            run: crown_percent_field,
        },
        Scenario {
            name: "compare_keeps_the_text_box_and_long_lines_scroll",
            seed: existing_install,
            run: compare_keeps_the_text_box,
        },
    ]
}

/// The element labelled `label` whose role is `role`.
fn element(app: &HarnessApp, label: &str, role: AccessibleRole) -> Option<ElementHandle> {
    app.main_view()
        .by_label(label)
        .into_iter()
        .find(|e| e.accessible_role() == Some(role))
}

/// "Mast to the Side" shows the Mast Position slider; stepping it down to zero keeps it mounted
/// (a keyboard walk through zero keeps its focus); the reset puts the pill back on the centered
/// arm and removes the slider.
fn mast_position_stays_mounted(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let machine = ui.global::<FacetingMachineModel>();
    machine.set_lap_radius_mm(100.0);
    machine.set_mast_distance_mm(0.0);
    ui.global::<PreferencesModel>().set_dialog_open(true);
    pump(400);
    ctx.expect(
        !ctx.app.main_view().has("Mast Position"),
        "mast-centered-at-start",
        "the Mast Position slider shows although the arm points at the lap center",
    );
    // The Faceting Machine section lies below the fold of the Preferences scroll area.
    scroll_dialog_until_visible(ctx.app, "PreferencesDialog", "Mast to the Side");
    let picked = driving::press(ctx.app, Control::named("Mast to the Side"));
    pump(200);
    scroll_dialog_until_visible(ctx.app, "PreferencesDialog", "Mast Position in Millimeters");
    pump(100);
    let slider_shown = ctx.app.main_view().has("Mast Position");
    ctx.expect(
        picked.is_ok() && slider_shown,
        "mast-side-shows-slider",
        format!(
            "Mast to the Side did not show the Mast Position slider (press: {:?})",
            picked.as_ref().err()
        ),
    );
    if let Ok(credit) = picked {
        credit.judge(slider_shown);
    }
    let Some(slider) = element(
        ctx.app,
        "Mast Position in Millimeters",
        AccessibleRole::Slider,
    ) else {
        ctx.expect(
            false,
            "mast-slider-found",
            "the Mast Position slider has no accessible element",
        );
        ui.global::<PreferencesModel>().set_dialog_open(false);
        return;
    };
    for _ in 0..400 {
        if machine.get_mast_distance_mm() <= 0.0 {
            break;
        }
        slider.invoke_accessible_decrement_action();
        pump(10);
    }
    pump(200);
    ctx.expect(
        machine.get_mast_distance_mm().abs() < 1e-6 && ctx.app.main_view().has("Mast Position"),
        "mast-slider-stays-at-zero",
        format!(
            "the Mast Position slider left the window at {} mm",
            machine.get_mast_distance_mm()
        ),
    );
    // The reset writes a mast of zero over zero.
    machine.invoke_reset_requested();
    pump(250);
    let centered = element(
        ctx.app,
        "Arm Points at the Lap Center",
        AccessibleRole::RadioButton,
    )
    .and_then(|pill| pill.accessible_checked());
    ctx.expect(
        !ctx.app.main_view().has("Mast Position") && centered == Some(true),
        "mast-reset-recenters",
        "the reset left the Mast to the Side pill and its slider",
    );
    ui.global::<PreferencesModel>().set_dialog_open(false);
    pump(150);
}

/// An Optimize status line is part of the text Copy Details puts on the
/// clipboard, and an Optimize-only message is not "Nothing to report.". Fails when only the
/// Deep Solve line is copied and the popup claims there is nothing to report.
fn details_copy_carries_the_optimize_line(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    ctx.wait_for("the first solve ends", Duration::from_secs(60), || {
        let state = editor.get_solve_state();
        !editor.get_solve_running() && matches!(state, SolverState::Solved | SolverState::Failed)
    });
    editor.set_optimize_status("Optimize test line".into());
    pump(300);
    let _ = harness_support::take_clipboard_writes();
    let opened = driving::press(ctx.app, Control::named("Details"));
    pump(300);
    ctx.expect(
        opened.is_ok(),
        "details-button",
        format!(
            "the status strip has no Details button: {:?}",
            opened.as_ref().err()
        ),
    );
    if let Ok(credit) = opened {
        credit.judge(ctx.app.main_view().has("Copy Details"));
    }
    ctx.expect(
        !ctx.app.main_view().has("Nothing to report."),
        "optimize-only-is-not-nothing-to-report",
        "the Details popup says Nothing to report. although an Optimize line is set",
    );
    let copied = driving::press(ctx.app, Control::named("Copy Details"));
    let mut writes: Vec<String> = Vec::new();
    wait_until(Duration::from_secs(10), || {
        writes.extend(harness_support::take_clipboard_writes());
        !writes.is_empty()
    });
    let carried = writes
        .iter()
        .any(|text| text.contains("Optimize\nOptimize test line"));
    ctx.expect(
        copied.is_ok() && carried,
        "details-copy-optimize-line",
        format!(
            "Copy Details wrote {writes:?}, none with the Optimize line (press: {:?})",
            copied.as_ref().err()
        ),
    );
    if let Ok(credit) = copied {
        credit.judge(carried);
    }
    editor.set_optimize_status("".into());
    pump(100);
}

/// Types `text` into the focused field, one key at a time.
fn type_keys(ctx: &Ctx<'_>, text: &str) {
    let ui = ctx.app.ui().clone_strong();
    for c in text.chars() {
        stroke(ui.window(), c.to_string());
    }
}

/// Empties the focused field and types `text`.
fn retype(ctx: &Ctx<'_>, text: &str) {
    let ui = ctx.app.ui().clone_strong();
    for _ in 0..6 {
        stroke(ui.window(), Key::Backspace);
    }
    type_keys(ctx, text);
    pump(150);
}

/// One step up of the crown's slider.
fn step_slider(ctx: &mut Ctx<'_>) {
    let Some(slider) = element(
        ctx.app,
        "Crown Fraction of the Pavilion Shift",
        AccessibleRole::Slider,
    ) else {
        ctx.expect(false, "crown-slider-found", "the crown slider is not showing");
        return;
    };
    slider.invoke_accessible_increment_action();
    pump(150);
}

/// The percent field and the slider after typing: the field follows the slider, Enter only ends
/// the typing, and a text that cannot be used greys Apply until a step replaces it.
fn check_field_follows_slider(ctx: &mut Ctx<'_>, field: &ElementHandle) {
    let ui = ctx.app.ui().clone_strong();
    let model = ui.global::<RetargetModel>();
    for _ in 0..4 {
        step_slider(ctx);
    }
    let shown = field.accessible_value().map_or_default(|v| v.to_string());
    ctx.expect(
        shown == "60" && (model.get_crown_fraction() - 0.6).abs() < 1e-4,
        "crown-field-follows-slider",
        format!(
            "the field reads {shown:?} at the fraction {}",
            model.get_crown_fraction()
        ),
    );
    field.invoke_accessible_default_action();
    stroke(ui.window(), "\n");
    pump(150);
    ctx.expect(
        model.get_is_open() && (model.get_crown_fraction() - 0.6).abs() < 1e-4,
        "crown-enter-applies-nothing",
        "Enter in the field applied the change or moved the fraction",
    );
    retype(ctx, "ab");
    let apply = element(ctx.app, "Apply", AccessibleRole::Button);
    let greyed = apply.is_some_and(|button| {
        button.accessible_enabled() == Some(false)
            && button
                .accessible_description()
                .is_some_and(|text| text == "Correct the crown fraction first.")
    });
    ctx.expect(
        greyed && (model.get_crown_fraction() - 0.6).abs() < 1e-4,
        "crown-bad-text-stops-apply",
        "Apply is not greyed for the text that cannot be read",
    );
    step_slider(ctx);
    ctx.expect(
        model.get_crown_percent_error().is_empty(),
        "crown-slider-clears-the-error",
        format!("the error stays: {}", model.get_crown_percent_error()),
    );
}

/// The Retarget dialog's crown percent. Text that is not a number changes nothing; a valid
/// number applies as it is typed, without Enter; the field then follows the slider.
fn crown_percent_field(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    ctx.wait_for("the first solve ends", Duration::from_secs(30), || {
        !ui.global::<EditorModel>().get_solve_running()
    });
    let model = ui.global::<RetargetModel>();
    model.invoke_open();
    model.set_target_ri_override_text("2.4".into());
    model.set_crown_follows_pavilion(false);
    model.invoke_proposal_changed();
    ctx.wait_for("the retarget check ends", Duration::from_secs(10), || {
        !model.get_is_busy()
    });
    pump(300);
    model.set_crown_fraction(0.7);
    model.set_crown_percent_text("70".into());
    pump(200);
    let Some(field) = element(
        ctx.app,
        "Crown Fraction in Percent",
        AccessibleRole::TextInput,
    ) else {
        ctx.expect(
            false,
            "crown-field-found",
            "the crown percent field is not showing",
        );
        model.invoke_close();
        return;
    };
    field.invoke_accessible_default_action();
    pump(100);
    for _ in 0..6 {
        stroke(ui.window(), Key::Backspace);
    }
    type_keys(ctx, "ab");
    stroke(ui.window(), "\n");
    pump(150);
    ctx.expect(
        (model.get_crown_fraction() - 0.7).abs() < 1e-4,
        "crown-invalid-text-changes-nothing",
        format!(
            "text that is not a number set the crown fraction to {}",
            model.get_crown_fraction()
        ),
    );
    for _ in 0..4 {
        stroke(ui.window(), Key::Backspace);
    }
    type_keys(ctx, "40");
    pump(150);
    ctx.expect(
        (model.get_crown_fraction() - 0.4).abs() < 1e-4,
        "crown-valid-text-applies-without-enter",
        format!(
            "typing 40 without Enter left the crown fraction at {}",
            model.get_crown_fraction()
        ),
    );
    check_field_follows_slider(ctx, &field);
    model.invoke_close();
    pump(150);
}

/// The text of the Edit as Text box, when it is mounted.
fn text_box_value(ctx: &Ctx<'_>) -> Option<String> {
    element(
        ctx.app,
        "Cutting instructions as .asc text",
        AccessibleRole::TextInput,
    )
    .map(|e| e.accessible_value().map_or_default(|v| v.to_string()))
}

/// Compare keeps the text box mounted. A letter typed into the box, two
/// comparisons shown and closed, and Ctrl+Z takes the letter away again (the undo history lived
/// through them; the undo history can only live in a mounted box). And a long diff line is as wide as its text, so its end can be scrolled to.
fn compare_keeps_the_text_box(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let raw = ui.global::<RawTextModel>();
    raw.invoke_open();
    let ready = ctx.wait_for(
        "Edit as Text shows the text",
        Duration::from_secs(30),
        || raw.get_is_open() && !raw.get_busy() && !raw.get_text().is_empty(),
    );
    if !ready {
        return;
    }
    pump(200);
    let Some(original) = text_box_value(ctx) else {
        ctx.expect(
            false,
            "text-box-found",
            "the Edit as Text box is not showing",
        );
        return;
    };
    if let Some(field) = element(
        ctx.app,
        "Cutting instructions as .asc text",
        AccessibleRole::TextInput,
    ) {
        field.invoke_accessible_default_action();
    }
    pump(100);
    stroke(ui.window(), "Q");
    pump(100);
    let typed = text_box_value(ctx).unwrap_or_default();
    if !ctx.expect(
        typed != original,
        "text-box-typed",
        "a typed letter did not reach the text box",
    ) {
        raw.invoke_close();
        return;
    }
    for round in 0..2 {
        raw.set_compare_title("Your text against the saved file".into());
        raw.set_compare_summary("One line differs.".into());
        raw.set_diff_rows(ModelRc::new(VecModel::from(vec![RawTextDiffRow {
            kind: 1,
            old_line: "1".into(),
            new_line: "1".into(),
            text: format!("{}TAIL", "x".repeat(400)).into(),
        }])));
        raw.set_compare_open(true);
        pump(300);
        if round == 0 {
            check_long_line_is_wide(ctx);
        }
        // The second round leaves with the keyboard, the first by the callback.
        if round == 0 {
            raw.invoke_leave_compare();
        } else {
            ctx.press("Escape");
        }
        pump(300);
        ctx.expect(
            raw.get_is_open() && !raw.get_compare_open(),
            "compare-left",
            "the comparison did not lead back to the text",
        );
    }
    ctx.press("Ctrl+Z");
    pump(200);
    ctx.expect(
        text_box_value(ctx).as_deref() == Some(original.as_str()),
        "compare-keeps-undo",
        "Ctrl+Z after two comparisons did not take the typed letter away: the undo history was lost",
    );
    raw.invoke_close();
    pump(150);
    ctx.wait_for("Edit as Text closes", Duration::from_secs(5), || {
        !raw.get_is_open()
    });
}

/// The comparison's long line (400 letters and a tail) is wider than the window, so the list
/// scrolls sideways to the tail instead of cutting it off.
fn check_long_line_is_wide(ctx: &mut Ctx<'_>) {
    let window_width = ctx.app.main_view().size.0;
    let widest = ctx
        .app
        .main_view()
        .elements()
        .into_iter()
        .filter(|e| {
            e.accessible_label()
                .is_some_and(|l| l.starts_with("Added: xxxxxxxx"))
        })
        .map(|e| e.size().width)
        .fold(0.0_f32, f32::max);
    ctx.expect(
        widest > window_width,
        "long-diff-line-is-as-wide-as-its-text",
        format!("the long diff line is {widest} px wide in a {window_width} px window: its tail is cut off"),
    );
}
