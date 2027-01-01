//! Scenarios: Edit as Text stays open while the design is replaced or moved under it, a
//! comparison that was left early is never reported as shown, and Escape goes back one step.

use super::{
    Scenario,
    dialogs::press_last_or_report,
    editor::{Card, show_edit_tab, template_design},
    existing_install,
    files::save_as,
    keyboard_home::press_scoped_by_keys,
    raw_text_dialog::with_moved_first_angle,
    design_helpers::open_tier_form,
};
use crate::support::{Ctx, app::pump, effects::Credit, stays};
use uiprobe::AccessibleRole;
use pleochroma_cut::{
    EditorModel, MainWindow, RawTextModel, harness_routes::control::Control, harness_support,
};
use pleochroma_editor::raw_text::view::OTHER_DESIGN_TEXT;
use pleochroma_formats::native::design::DESIGN_EXTENSION;
use slint::{ComponentHandle, Model};
use std::{
    fmt::Write as _,
    path::{Path, PathBuf},
    time::Duration,
};

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "an_unedited_text_follows_the_design",
            seed: existing_install,
            run: unedited_text_follows,
        },
        Scenario {
            name: "an_edited_text_stays_and_says_that_the_design_changed",
            seed: existing_install,
            run: edited_text_stays,
        },
        Scenario {
            name: "the_selected_tier_stays_selected_when_a_text_is_applied",
            seed: existing_install,
            run: selected_tier_stays,
        },
        Scenario {
            name: "a_comparison_left_early_is_not_reported_as_shown",
            seed: existing_install,
            run: left_comparison_is_not_shown,
        },
        Scenario {
            name: "escape_leaves_the_comparison_and_returns_to_the_text",
            seed: existing_install,
            run: escape_leaves_the_comparison,
        },
        Scenario {
            name: "escape_in_edit_as_text_takes_one_step_back",
            seed: existing_install,
            run: escape_takes_one_step_back,
        },
    ]
}

const RAW_DIALOG: &str = "RawTextDialog";

/// Whether the named control in Edit as Text holds the keyboard.
fn raw_focus(ctx: &Ctx<'_>, control: Control<'_>) -> bool {
    control.inside_component(RAW_DIALOG).find_all(&ctx.app.main_view()).iter().any(|element| {
        harness_support::focus_is_in(ctx.app.ui().window(), element)
    })
}

fn box_has_keyboard(ctx: &Ctx<'_>) -> bool {
    raw_focus(ctx, Control::named("Cutting instructions as .asc text").role(AccessibleRole::TextInput))
}

/// Presses the button that starts with `label` and lets the dialog settle.
fn press_button(ctx: &mut Ctx<'_>, label: &str) -> Option<Credit> {
    let pressed = press_last_or_report(ctx, &[label], "raw-escape-button");
    pump(150);
    pressed
}

/// Compares with the saved file and waits for the rows.
fn compare_with_saved(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let Some(row) = press_button(ctx, "Compare With") else {
        return false;
    };
    let Some(source) = press_button(ctx, "Saved File on Disk") else {
        row.failed();
        return false;
    };
    let raw = ui.global::<RawTextModel>();
    let shown = ctx.wait_for("the comparison shows", Duration::from_secs(30), || {
        raw.get_compare_open() && !raw.get_compare_busy()
    });
    pump(150);
    row.judge(shown);
    source.judge(shown);
    shown && ctx.expect(
        raw_focus(ctx, Control::named("Back to the Text").role(AccessibleRole::Button)),
        "raw-compare-focus",
        format!("the comparison's Back button did not get focus: {:?}", harness_support::focus_path(ui.window())),
    )
}

fn escape_leaves_the_comparison(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    let ui = ctx.app.ui().clone_strong();
    if saved_template(ctx, Card::First, "escape_compare").is_none() || open_text(ctx, &ui).is_none() {
        return;
    }
    if !compare_with_saved(ctx, &ui) {
        return;
    }
    let raw = ui.global::<RawTextModel>();
    ctx.press("Escape");
    pump(150);
    ctx.expect(
        raw.get_is_open() && !raw.get_compare_open() && box_has_keyboard(ctx),
        "raw-escape-back",
        "one Escape did not lead from the comparison back to the text",
    );
    raw.invoke_close();
    ctx.check_health("Edit as Text Escape leaves the comparison");
}

fn escape_takes_one_step_back(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    let ui = ctx.app.ui().clone_strong();
    if saved_template(ctx, Card::First, "escape_steps").is_none() {
        return;
    }
    let Some(original) = open_text(ctx, &ui) else {
        return;
    };
    let Some((edited, _)) = with_moved_first_angle(&original) else {
        ctx.expect(false, "raw-escape-grammar", "the text has no tier line");
        return;
    };
    let raw = ui.global::<RawTextModel>();
    raw.set_text(edited.as_str().into());
    raw.invoke_text_edited(edited.as_str().into());
    pump(100);

    let Some(row) = press_button(ctx, "Compare With") else {
        return;
    };
    row.judge(ctx.expect(
        raw.get_choosing_source(),
        "raw-escape-button",
        "Compare With opened no row",
    ));
    ctx.press("Escape");
    pump(150);
    let kept = raw.get_text() == edited.as_str();
    ctx.expect(
        kept && raw.get_is_open() && !raw.get_choosing_source() && !raw.get_confirm_discard()
            && box_has_keyboard(ctx),
        "raw-escape-row",
        format!("Escape did not leave just the row and return to the text: {:?}", harness_support::focus_path(ui.window())),
    );
    ctx.press("Escape");
    pump(150);
    ctx.expect(
        raw.get_is_open() && raw.get_confirm_discard(),
        "raw-escape-asks",
        "Escape on an edited text did not ask",
    );
    ctx.press("Escape");
    pump(150);
    ctx.expect(
        raw.get_is_open() && !raw.get_confirm_discard(),
        "raw-escape-question",
        "Escape did not answer the question with Keep Editing",
    );

    escape_under_a_comparison(ctx, &ui, &edited);
    cancel_by_keyboard(ctx, &ui, &edited);
    raw.invoke_close();
    ctx.check_health("Edit as Text Escape takes one step back");
}

/// The question over a comparison goes first, the comparison second.
fn escape_under_a_comparison(ctx: &mut Ctx<'_>, ui: &MainWindow, edited: &str) {
    if !compare_with_saved(ctx, ui) {
        return;
    }
    let Some(close) = press_button(ctx, "Close Edit as Text") else {
        return;
    };
    let raw = ui.global::<RawTextModel>();
    close.judge(ctx.expect(
        raw.get_confirm_discard(),
        "raw-escape-question-first",
        "the header close on an edited text did not ask",
    ));
    ctx.press("Escape");
    pump(150);
    ctx.expect(
        raw.get_compare_open() && !raw.get_confirm_discard(),
        "raw-escape-question-first",
        "Escape did not leave the question before the comparison",
    );
    ctx.press("Escape");
    pump(150);
    ctx.expect(
        raw.get_is_open() && !raw.get_compare_open() && raw.get_text() == edited,
        "raw-escape-compare-second",
        "the second Escape did not leave the comparison",
    );
}

/// The keyboard alone: Tab to Compare With..., then Tab to Cancel.
fn cancel_by_keyboard(ctx: &mut Ctx<'_>, ui: &MainWindow, edited: &str) {
    let raw = ui.global::<RawTextModel>();
    let bound = Duration::from_secs(10);
    if !press_scoped_by_keys(ctx, RAW_DIALOG, "Compare With...")
        || !ctx.wait_for("Space on Compare With opens the source choices", bound, || raw.get_choosing_source())
        || !press_scoped_by_keys(ctx, RAW_DIALOG, "Cancel")
        || !ctx.wait_for("Cancel leaves the source choices", bound, || !raw.get_choosing_source())
    {
        return;
    }
    ctx.expect(
        raw.get_is_open() && !raw.get_compare_open() && !raw.get_confirm_discard()
            && box_has_keyboard(ctx) && raw.get_text() == edited,
        "raw-escape-cancel-home",
        format!("after Cancel the edited text did not get the keyboard: {:?}", harness_support::focus_path(ui.window())),
    );
}

/// A template design saved as `name`.
fn saved_template(ctx: &mut Ctx<'_>, card: Card, name: &str) -> Option<PathBuf> {
    if !template_design(ctx, card) {
        return None;
    }
    save_as(ctx, &format!("{name}.{DESIGN_EXTENSION}"))
}

/// Opens Edit as Text and waits for its text.
pub(super) fn open_text(ctx: &mut Ctx<'_>, ui: &MainWindow) -> Option<String> {
    let raw = ui.global::<RawTextModel>();
    raw.invoke_open();
    ctx.wait_for(
        "Edit as Text shows the text",
        Duration::from_secs(30),
        || raw.get_is_open() && !raw.get_busy() && !raw.get_text().is_empty(),
    )
    .then(|| raw.get_text().to_string())
}

/// Open Recent of `path`; a dirty design answers Discard.
fn open_recent(ui: &MainWindow, path: &Path) {
    ui.invoke_open_recent_native_file(path.display().to_string().into());
    pump(100);
    let editor = ui.global::<EditorModel>();
    if editor.get_unsaved_dialog_open() {
        editor.invoke_unsaved_dialog_discard();
        pump(100);
    }
}

/// Waits until the box holds `text` again.
fn shows(ctx: &mut Ctx<'_>, ui: &MainWindow, text: &str, what: &str) -> bool {
    let raw = ui.global::<RawTextModel>();
    let shown = ctx.wait_for(what, Duration::from_secs(30), || {
        !raw.get_busy() && raw.get_text() == text && !raw.get_text_differs()
    });
    ctx.expect(shown, "raw-follows", format!("{what}: the box kept another text"))
}

fn unedited_text_follows(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    let ui = ctx.app.ui().clone_strong();
    let Some(first) = saved_template(ctx, Card::First, "follow_a") else {
        return;
    };
    let Some(first_text) = open_text(ctx, &ui) else {
        return;
    };
    ui.global::<RawTextModel>().invoke_close();
    if saved_template(ctx, Card::Last, "follow_b").is_none() || open_text(ctx, &ui).is_none() {
        return;
    }
    open_recent(&ui, &first);
    if !shows(ctx, &ui, &first_text, "Open Recent writes the new design's text") {
        return;
    }

    let editor = ui.global::<EditorModel>();
    let raw = ui.global::<RawTextModel>();
    editor.invoke_nudge_angle(0, 0.5);
    let moved = ctx.wait_for("an edit writes the text again", Duration::from_secs(30), || {
        !raw.get_busy() && !raw.get_text().is_empty() && raw.get_text() != first_text.as_str()
    });
    ctx.expect(moved, "raw-follows-edit", "the box kept the text before the edit");
    editor.invoke_undo();
    shows(ctx, &ui, &first_text, "Undo writes the undone text");
    ctx.check_health("Edit as Text follows the design");
}

fn edited_text_stays(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    let ui = ctx.app.ui().clone_strong();
    let Some(other) = saved_template(ctx, Card::Last, "stay_other") else {
        return;
    };
    if saved_template(ctx, Card::First, "stay_own").is_none() {
        return;
    }
    let editor = ui.global::<EditorModel>();
    editor.invoke_nudge_angle(0, 0.5);
    pump(300);
    let Some(original) = open_text(ctx, &ui) else {
        return;
    };
    let Some((edited, _)) = with_moved_first_angle(&original) else {
        ctx.expect(false, "raw-stays-grammar", "the text has no tier line");
        return;
    };
    let raw = ui.global::<RawTextModel>();
    raw.set_text(edited.as_str().into());
    raw.invoke_text_edited(edited.as_str().into());

    editor.invoke_undo();
    let told = ctx.wait_for("the check says the design changed", Duration::from_secs(8), || {
        raw.get_status_kind() == 2 && raw.get_status().contains("Revert")
    });
    ctx.expect(
        told && raw.get_text() == edited.as_str() && raw.get_text_differs(),
        "raw-stays-undo",
        "Undo changed the typed text, or the dialog did not say that the design changed",
    );
    editor.invoke_redo();
    let applies = ctx.wait_for("Redo allows Apply", Duration::from_secs(8), || {
        raw.get_can_apply()
    });
    ctx.expect(
        applies && raw.get_text() == edited.as_str(),
        "raw-stays-redo",
        "after Redo the typed text cannot be applied",
    );

    open_recent(&ui, &other);
    pump(300);
    let mark = harness_support::message_mark();
    raw.invoke_compare(0);
    ctx.expect_message(mark, "info", OTHER_DESIGN_TEXT);
    ctx.expect(
        !raw.get_compare_open(),
        "raw-stays-other-design",
        "the comparison of another design opened",
    );
    raw.invoke_close();
    ctx.check_health("Edit as Text keeps an edited text");
}

/// The text of the Tier form's name field, `None` when it is not on screen.
fn form_name(ctx: &Ctx<'_>) -> Option<String> {
    ctx.app
        .main_view()
        .by_label("Facet Name")
        .into_iter()
        .find(|e| e.accessible_role() == Some(AccessibleRole::TextInput))
        .and_then(|field| field.accessible_value())
        .map(|text| text.to_string())
}

/// Puts `edited` into the open Edit as Text box and applies it.
fn apply_edited(ctx: &mut Ctx<'_>, ui: &MainWindow, edited: &str) -> bool {
    let raw = ui.global::<RawTextModel>();
    raw.set_text(edited.into());
    raw.invoke_text_edited(edited.into());
    raw.invoke_apply();
    pump(300);
    ctx.expect(
        !raw.get_is_open(),
        "raw-apply",
        format!("Apply did not close the dialog: {}", raw.get_status()),
    )
}

fn selected_tier_stays(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_tier_form(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    editor.set_selected_tier_index(3);
    pump(300);
    let name = editor
        .get_tiers()
        .row_data(3)
        .map_or_default(|row| row.name.to_string());
    if !ctx.expect(
        !name.is_empty(),
        "raw-selected-name",
        "the template has no named fourth tier",
    ) {
        return;
    }

    let Some(text) = open_text(ctx, &ui) else {
        return;
    };
    let Some((edited, _)) = with_moved_first_angle(&text) else {
        ctx.expect(false, "raw-selected-grammar", "the text has no tier line");
        return;
    };
    if !apply_edited(ctx, &ui, &edited) {
        return;
    }
    ctx.expect(
        editor.get_selected_tier_index() == 3 && form_name(ctx) == Some(name.clone()),
        "raw-selected-kept",
        format!(
            "after Apply: row {}, form name {:?}, expected {name:?}",
            editor.get_selected_tier_index(),
            form_name(ctx)
        ),
    );

    let Some(text) = open_text(ctx, &ui) else {
        return;
    };
    let without: String = text
        .lines()
        .filter(|line| {
            let tokens: Vec<&str> = line.split_whitespace().collect();
            !tokens
                .windows(2)
                .any(|pair| pair[0] == "n" && pair[1] == name)
        })
        .fold(String::new(), |mut kept, line| {
            // Writing into a String cannot fail.
            let _ = writeln!(kept, "{line}");
            kept
        });
    if !apply_edited(ctx, &ui, &without) {
        return;
    }
    ctx.expect(
        editor.get_selected_tier_index() == -1 && form_name(ctx).is_none_or(|n| n.is_empty()),
        "raw-selected-removed",
        format!(
            "after the tier was removed: row {}, form name {:?}",
            editor.get_selected_tier_index(),
            form_name(ctx)
        ),
    );
    ctx.check_health("Edit as Text keeps the selected tier");
}

/// How often the comparison was reported as shown.
fn shown_events() -> usize {
    harness_support::tutorial_events()
        .iter()
        .filter(|event| event.as_str() == "raw_text_diff_shown")
        .count()
}

fn left_comparison_is_not_shown(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    let ui = ctx.app.ui().clone_strong();
    if saved_template(ctx, Card::First, "left_early").is_none() || open_text(ctx, &ui).is_none() {
        return;
    }
    let raw = ui.global::<RawTextModel>();
    let before = shown_events();
    raw.invoke_compare(0);
    let Some(back) = press_last_or_report(ctx, &["Back to the Text"], "raw-left-button") else {
        return;
    };
    let quiet = stays(
        "no comparison arrives after Back",
        Duration::from_secs(1),
        || shown_events() == before && raw.get_diff_rows().row_count() == 0,
    );
    back.judge(ctx.expect(
        quiet.is_ok() && !raw.get_compare_open(),
        "raw-left-silent",
        format!("a comparison landed after Back: {quiet:?}"),
    ));

    raw.invoke_compare(0);
    let landed = ctx.wait_for("the second comparison lands", Duration::from_secs(30), || {
        !raw.get_compare_busy() && raw.get_diff_rows().row_count() > 0
    });
    ctx.expect(
        landed && shown_events() == before + 1,
        "raw-left-second",
        "the second comparison gave no rows or no event",
    );
    raw.invoke_close();
    ctx.check_health("Edit as Text comparison left early");
}
