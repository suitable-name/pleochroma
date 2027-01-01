//! Where a shortcut is held back: Ctrl+O behind the unsaved-changes question, the main chords
//! behind a modal overlay, and plain keys inside a text field.

use super::{
    super::{
        dialogs,
        editor::{Card, template_design},
    },
    reset,
};
use crate::support::{
    Ctx,
    app::{pump, wait_until},
    effects::Credit,
};
use pleochroma_cut::{
    CommandPaletteModel, EditorModel, MainWindow, PreferencesModel, ShortcutsModel,
    SolidPreviewModel, harness_support,
};
use slint::ComponentHandle;
use std::time::Duration;

/// Ctrl+O on the (unsaved) template design: the "discard the unsaved changes?" confirm appears and
/// the picker is not asked yet; Discard then asks the file picker (answered cancel).
pub(super) fn ctrl_o_opens_picker(ctx: &mut Ctx<'_>) {
    reset(ctx);
    harness_support::queue_picker_cancel();
    pump(100);
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    ctx.press("Ctrl+O");
    let asked = wait_until(Duration::from_secs(3), || editor.get_unsaved_dialog_open());
    ctx.expect(
        asked,
        "shortcut-effect",
        "Ctrl+O should ask whether to discard the unsaved design before opening a file",
    );
    // The picker is asked only after the discard answer; an early
    // picker (before the guard answered) would have consumed the queued answer already.
    ctx.expect(
        !asked || harness_support::pending_picker_answers() == 1,
        "shortcut-picker-order",
        "Ctrl+O asked the file picker before the unsaved-changes question was answered",
    );
    let credit = Credit::callback("EditorModel.open_native");
    if asked {
        editor.invoke_unsaved_dialog_discard();
    }
    let picked = wait_until(Duration::from_secs(3), || {
        harness_support::pending_picker_answers() == 0
    });
    ctx.expect(
        picked,
        "shortcut-effect",
        "Ctrl+O (after Discard) should ask the file picker (Open)",
    );
    credit.judge(asked && picked);
    harness_support::clear_picker_answers();
    editor.set_unsaved_dialog_open(false);
    pump(150);
    ctx.check_health("shortcut Ctrl+O");
}

/// In the Simple interface Ctrl+Shift+F says why there is no tier filter and changes nothing.
pub(super) fn the_filter_key_says_why_in_simple(ctx: &mut Ctx<'_>) {
    const SAID: &str =
        "Filter Tiers is not available right now. Switch to the Advanced interface first.";
    reset(ctx);
    let ui = ctx.app.ui().clone_strong();
    let preferences = ui.global::<PreferencesModel>();
    let editor = ui.global::<EditorModel>();
    preferences.set_simple_mode(true);
    editor.set_tier_table_collapsed(true);
    pump(200);
    let pulse = editor.get_filter_focus_pulse();
    let mark = harness_support::message_mark();
    ctx.press("Ctrl+Shift+F");
    pump(200);
    let said = harness_support::messages_since(mark);
    ctx.expect(
        said.iter().any(|message| message.text == SAID),
        "filter-key-simple",
        "Ctrl+Shift+F in the Simple interface did not say why",
    );
    ctx.expect(
        editor.get_filter_focus_pulse() == pulse && editor.get_tier_table_collapsed(),
        "filter-key-simple-unchanged",
        "Ctrl+Shift+F in the Simple interface changed the window",
    );
    preferences.set_simple_mode(false);
    editor.set_tier_table_collapsed(false);
    pump(200);
    ctx.check_health("shortcut Ctrl+Shift+F in Simple");
}

/// What a modal overlay swallows: with `open` showing, the main chords do nothing; Esc closes it.
fn modal_guard(
    ctx: &mut Ctx<'_>,
    name: &str,
    open: fn(&MainWindow),
    is_open: fn(&MainWindow) -> bool,
) {
    reset(ctx);
    let ui = ctx.app.ui().clone_strong();
    open(&ui);
    pump(250);
    ctx.expect(is_open(&ui), "modal-opens", format!("{name}: did not open"));
    ctx.press("Ctrl+2");
    ctx.press("Ctrl+N");
    ctx.press("Ctrl+K");
    ctx.press("3");
    let leaked = ui.get_active_tab() != 0
        || ui.global::<EditorModel>().get_new_dialog_open()
        || ui.global::<CommandPaletteModel>().get_open()
        || ui.global::<SolidPreviewModel>().get_view_mode() != 0;
    ctx.expect(
        !leaked,
        "modal-swallows-chords",
        format!(
            "{name} is open, yet Ctrl+2 / Ctrl+N / Ctrl+K / 3 reached the main window's shortcuts"
        ),
    );
    ctx.press("Escape");
    pump(150);
    ctx.expect(
        !is_open(&ui),
        "modal-closes",
        format!("{name}: Esc did not close it"),
    );
    ctx.check_health(&format!("{name} swallows main chords"));
}

/// A text field that has the keyboard keeps plain digits and "?" (they are typed, not
/// shortcuts).
fn text_field_guard(ctx: &mut Ctx<'_>) {
    reset(ctx);
    let ui = ctx.app.ui().clone_strong();
    let view = ctx.app.main_view();
    let Some(field) = view.try_find("Search the Library") else {
        ctx.expect(false, "text-field", "no library search field to type into");
        return;
    };
    dialogs::click_center(&ui, &field);
    ctx.press("3");
    ctx.press("?");
    pump(200);
    let typed = field.accessible_value().map_or_default(|v| v.to_string());
    let mode = ui.global::<SolidPreviewModel>().get_view_mode();
    let overlay = ui.global::<ShortcutsModel>().get_open();
    ctx.expect(
        mode == 0 && !overlay,
        "text-field-keeps-keys",
        format!("typing 3 and ? in the library search switched the Solid view to {mode} or opened the shortcuts ({overlay})"),
    );
    ctx.expect(
        typed == "3?",
        "text-field-types",
        format!("the library search holds {typed:?} after typing 3 and ?"),
    );
    field.set_accessible_value("");
    pump(300);
    ui.global::<ShortcutsModel>().set_open(false);
    ctx.check_health("text field keeps digits");
}

/// Two guards. A modal overlay (Preferences, the shortcuts overlay) swallows the main chords
/// (Ctrl+2, Ctrl+N, Ctrl+K, a digit) and closes on Esc. A focused text field (the library
/// search, focused with a pointer click) keeps "3" and "?" as typed text.
pub(super) fn shortcut_modal_and_text_guards(ctx: &mut Ctx<'_>) {
    if !template_design(ctx, Card::First) {
        return;
    }
    modal_guard(
        ctx,
        "Preferences",
        |ui| ui.global::<PreferencesModel>().set_dialog_open(true),
        |ui| ui.global::<PreferencesModel>().get_dialog_open(),
    );
    modal_guard(
        ctx,
        "Keyboard shortcuts overlay",
        |ui| ui.global::<ShortcutsModel>().set_open(true),
        |ui| ui.global::<ShortcutsModel>().get_open(),
    );
    text_field_guard(ctx);
    reset(ctx);
}
