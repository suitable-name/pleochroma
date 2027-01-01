//! Scenarios: what happens to a typed trial note and to the keyboard on the trial card.

use super::{
    Scenario,
    editor::tier_angle,
    existing_install,
    design_helpers::{free_tier, open_tier_form, text_field, type_into},
    trials_tune::{click_field, keep},
};
use crate::support::{
    Ctx,
    app::{pump, wait_until},
    driving::{self, stroke_held},
};
use pleochroma_cut::{EditorModel, MainWindow, TrialsModel, VariantsModel, harness_support};
use slint::{ComponentHandle, Model, platform::Key};
use std::time::Duration;
use uiprobe::AccessibleRole;

const NOTE: &str = "steeper crown";
const WAIT: Duration = Duration::from_secs(20);

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "a_typed_trial_note_survives_every_way_to_leave_the_card",
            seed: existing_install,
            run: note_survives_every_way_to_leave_the_card,
        },
        Scenario {
            name: "undo_works_after_a_restore_from_the_keyboard",
            seed: existing_install,
            run: undo_works_after_a_restore_from_the_keyboard,
        },
    ]
}

/// The window on the Trials view with `count` trials of as many designs, and their numbers.
fn trials_of(ctx: &mut Ctx<'_>, count: u8) -> Option<(MainWindow, usize, Vec<i32>)> {
    let ui = open_tier_form(ctx)?;
    let found = free_tier(&ui);
    ctx.expect(found.is_some(), "free-tier", "no free, non-zero flat tier");
    let index = found?;
    show_trials(&ui);
    let angle: f64 = tier_angle(&ui, index).parse().unwrap_or(40.0);
    for at in 0..count {
        if at > 0 {
            set_angle(&ui, index, 0.3f64.mul_add(f64::from(at), angle));
        }
        if !keep(ctx, &ui, usize::from(at) + 1) {
            return None;
        }
    }
    let rows = ui.global::<TrialsModel>().get_rows();
    let numbers = (0..rows.row_count())
        .filter_map(|i| rows.row_data(i).map(|row| row.number))
        .collect();
    Some((ui, index, numbers))
}

fn show_trials(ui: &MainWindow) {
    ui.global::<EditorModel>().set_inspector_tab(4);
    ui.global::<VariantsModel>().set_view(2);
    pump(400);
}

/// Picks trial `number`. A second press on the picked row would clear the pick, and a short
/// visit of another tab may end before the view lets the pick go.
fn pick(ui: &MainWindow, number: i32) {
    let trials = ui.global::<TrialsModel>();
    if trials.get_selected() != number {
        trials.invoke_select(number);
    }
    pump(400);
}

fn set_angle(ui: &MainWindow, index: usize, angle: f64) {
    ui.global::<EditorModel>().invoke_inline_set_angle(
        i32::try_from(index).unwrap_or(0),
        format!("{angle}").into(),
    );
    pump(400);
}

fn note_of(ui: &MainWindow, number: i32) -> Option<String> {
    let rows = ui.global::<TrialsModel>().get_rows();
    (0..rows.row_count())
        .filter_map(|i| rows.row_data(i))
        .find(|row| row.number == number)
        .map(|row| row.note.to_string())
}

/// Activates the control with `role` and `label` as a screen reader does.
fn activate(ctx: &Ctx<'_>, role: AccessibleRole, label: &str) -> bool {
    let control = ctx
        .app
        .main_view()
        .by_label(label)
        .into_iter()
        .find(|e| e.accessible_role() == Some(role));
    control.is_some_and(|control| {
        control.invoke_accessible_default_action();
        pump(400);
        true
    })
}

fn note_survives_every_way_to_leave_the_card(ctx: &mut Ctx<'_>) {
    let Some((ui, _, numbers)) = trials_of(ctx, 2) else {
        return;
    };
    let Some(&first) = numbers.first() else {
        return;
    };
    let trials = ui.global::<TrialsModel>();
    for way in ["Restore", "the row again", "Steps", "Tier"] {
        trials.invoke_commit_trial_note(format!("{first}").into(), "".into());
        show_trials(&ui);
        pick(&ui, first);
        type_into(ctx, text_field("Trial Note"), NOTE);
        let done = match way {
            "Restore" => activate(ctx, AccessibleRole::Button, "Restore"),
            "Steps" => activate(ctx, AccessibleRole::RadioButton, "Steps"),
            "Tier" => {
                ui.global::<EditorModel>().set_inspector_tab(0);
                true
            }
            _ => {
                trials.invoke_select(first);
                true
            }
        };
        pump(200);
        show_trials(&ui);
        ctx.expect(
            done && note_of(&ui, first).as_deref() == Some(NOTE),
            "note-kept",
            format!("after {way} the trial reads {:?}", note_of(&ui, first)),
        );
    }
    save_compare_and_delete(ctx, &ui, first);
    ctx.check_health("typed trial note");
}

fn save_compare_and_delete(ctx: &mut Ctx<'_>, ui: &MainWindow, first: i32) {
    let trials = ui.global::<TrialsModel>();
    trials.invoke_commit_trial_note(format!("{first}").into(), "".into());
    pick(ui, first);
    let typed = type_into(ctx, text_field("Trial Note"), NOTE);
    let mark = harness_support::message_mark();
    trials.invoke_save_as_variant();
    let saved = ctx.expect_message(mark, "success", "Saved \"");
    let variants = ui.global::<VariantsModel>();
    variants.set_view(1);
    let listed = wait_until(WAIT, || variants.get_rows().row_count() > 0);
    let stored = variants.get_rows().row_data(0).map(|row| row.note.to_string());
    ctx.expect(
        typed && saved && listed && stored.as_deref() == Some(NOTE),
        "note-on-the-variant",
        format!("the variant reads {stored:?}"),
    );

    show_trials(ui);
    pick(ui, first);
    let long = "a".repeat(201);
    let typed = type_into(ctx, text_field("Trial Note"), &long);
    let mark = harness_support::message_mark();
    trials.invoke_compare();
    pump(600);
    ctx.expect_message(mark, "error", "Use a shorter note: a trial note holds");
    ctx.expect(
        typed && harness_support::compare_window().is_none(),
        "long-note-stops-compare",
        format!("typed = {typed}, or the Compare window opened"),
    );
    ctx.expect(
        driving::field_text(ctx.app, text_field("Trial Note")).as_deref() == Some(long.as_str()),
        "long-note-stays",
        "the field does not hold the refused text",
    );
    let mark = harness_support::message_mark();
    trials.invoke_delete();
    pump(600);
    let said = harness_support::messages_since(mark);
    ctx.expect(
        said.is_empty(),
        "delete-says-nothing",
        format!("the app said {said:?}"),
    );
}

fn undo_works_after_a_restore_from_the_keyboard(ctx: &mut Ctx<'_>) {
    let Some((ui, index, numbers)) = trials_of(ctx, 1) else {
        return;
    };
    let Some(&first) = numbers.first() else {
        return;
    };
    let kept = tier_angle(&ui, index);
    set_angle(&ui, index, kept.parse().unwrap_or(40.0) + 0.5);
    let changed = tier_angle(&ui, index);
    ui.global::<TrialsModel>().invoke_select(first);
    pump(400);

    let clicked = click_field(ctx.app, "Trial Note");
    let mut at_restore = false;
    for _ in 0..8 {
        driving::stroke(ui.window(), Key::Tab);
        // The path of `harness_support` names types; an element's own name needs the ids.
        at_restore = pleochroma_cut_ui_units::focus_path(&ui)
            .iter()
            .any(|name| name == "TrialsView::restore-button");
        if at_restore {
            break;
        }
    }
    ctx.expect(
        clicked && at_restore,
        "tab-to-restore",
        format!("focus at {:?}", pleochroma_cut_ui_units::focus_path(&ui)),
    );
    driving::stroke(ui.window(), Key::Return);
    pump(600);
    let path = harness_support::focus_path(ui.window());
    ctx.expect(
        tier_angle(&ui, index) == kept && path.iter().any(|name| name == "TrialLine"),
        "focus-returns-to-the-row",
        format!("angle {}, focus at {path:?}", tier_angle(&ui, index)),
    );
    stroke_held(ui.window(), Key::Control, "z", 600);
    ctx.expect(
        tier_angle(&ui, index) == changed,
        "undo-takes-the-restore-back",
        format!("angle {}, expected {changed}", tier_angle(&ui, index)),
    );
    ctx.check_health("restore from the keyboard");
}
