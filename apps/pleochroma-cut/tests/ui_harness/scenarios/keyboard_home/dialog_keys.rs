//! The keys of a dialog and of the questions over it: Tab stays inside, Enter and Escape act on
//! what is on top, and the start-up questions wait.

use super::{
    super::{
        dialogs::{
            Overlay, edit_design, open_overlay, overlay_sets, prepare_behind,
            press_last_or_report, scroll_dialog_until_visible,
        },
        editor::{Card, show_edit_tab, template_design},
    },
    focus_is_within, palette,
};
use crate::support::{
    Ctx,
    app::pump,
    driving::{stroke_for, stroke_held, type_text},
};
use pleochroma_cut::{
    BatchModel, EditorModel, GuideModel, JobEditModel, MainWindow, PreferencesModel,
    ShortcutsModel, SolidPreviewModel, TutorialsModel, UpdateModel,
    harness_support::{editor_design_dump, focus_path},
};
use slint::{ComponentHandle, Model, platform::Key};
use std::{cell::Cell, rc::Rc};

fn open_clear_question(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let preferences = ui.global::<PreferencesModel>();
    preferences.set_path_cache_available(true);
    preferences.set_dialog_open(true);
    pump(150);
    scroll_dialog_until_visible(ctx.app, "PreferencesDialog", "Clear Path Cache");
    let check = "clear-cache-question";
    let Some(clear) = press_last_or_report(ctx, &["Clear Path Cache"], check) else {
        return false;
    };
    pump(150);
    let shown = ctx.app.main_view().has("Clear");
    let asked = ctx.expect(shown, check, "Clear Path Cache did not open its question.");
    clear.judge(asked);
    asked
}

fn question_returns_focus(ctx: &mut Ctx<'_>, ui: &MainWindow, component: &str) {
    ctx.press("Escape");
    pump(150);
    ctx.expect(
        focus_is_within(ui, component),
        "keyboard-returns-to-dialog",
        format!("{component}: focus is {:?}.", focus_path(ui.window())),
    );
    ctx.press("Escape");
}

pub(super) fn a_question_gives_the_keyboard_back_to_its_dialog(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let job = ui.global::<JobEditModel>();
    job.set_open(true);
    pump(150);
    job.set_requeue_question_open(true);
    pump(150);
    question_returns_focus(ctx, &ui, "JobEditDialog");
    ctx.expect(
        !job.get_open() && !job.get_requeue_question_open(),
        "edit-job-closes",
        "Escape should close the requeue question and then Edit Job.",
    );
    job.set_requeue_question_open(false);
    job.set_open(false);

    if open_clear_question(ctx, &ui) {
        question_returns_focus(ctx, &ui, "PreferencesDialog");
        ctx.expect(
            !ui.global::<PreferencesModel>().get_dialog_open(),
            "preferences-closes",
            "The second Escape did not close Preferences.",
        );
    }
    palette::the_palette_gives_the_keyboard_back_to_its_dialog(ctx);
}

/// 60 presses in each of the three forms of Tab. The first press after which the keyboard is
/// outside `component`, in words.
fn first_tab_leak(ui: &MainWindow, component: &str) -> Option<String> {
    let window = ui.window();
    for (key, shift, label) in [
        (Key::Tab, false, "Tab"),
        (Key::Backtab, false, "Backtab"),
        (Key::Tab, true, "Shift+Tab"),
    ] {
        for press in 1..=60 {
            if shift {
                stroke_held(window, Key::Shift, key, 0);
            } else {
                stroke_for(window, key, 0);
            }
            if !focus_is_within(ui, component) {
                return Some(format!("{label} press {press}: focus is {:?}", focus_path(window)));
            }
        }
    }
    None
}

fn check_dialog_keys(ctx: &mut Ctx<'_>, ui: &MainWindow, overlay: &Overlay) {
    if let Some(leak) = first_tab_leak(ui, overlay.component) {
        ctx.expect(false, "tab-stays-in-dialog", format!("{}: {leak}", overlay.name));
        return;
    }
    let before = editor_design_dump();
    let editor = ui.global::<EditorModel>();
    let mode = ui.global::<SolidPreviewModel>();
    let state = || (editor.get_can_redo(), editor.get_solve_running(), mode.get_view_mode());
    let saved = state();
    for shortcut in ["Ctrl+S", "Ctrl+Z", "F5", "3"] {
        ctx.press(shortcut);
    }
    ctx.expect(
        editor_design_dump() == before && state() == saved,
        "dialog-blocks-editor-shortcuts",
        format!("{} let a shortcut act on the design behind the dialog.", overlay.name),
    );
}

/// Every dialog of the overlay tables keeps Tab, and no shortcut acts behind it.
pub(super) fn tab_stays_in_the_dialog(ctx: &mut Ctx<'_>) {
    for (behind, overlays) in overlay_sets() {
        if !prepare_behind(ctx, behind) {
            continue;
        }
        for overlay in overlays.iter().filter(|overlay| !overlay.component.is_empty()) {
            if !open_overlay(ctx, overlay) {
                continue;
            }
            let ui = ctx.app.ui().clone_strong();
            check_dialog_keys(ctx, &ui, overlay);
            (overlay.force_close)(&ui);
            pump(200);
        }
    }
}

pub(super) fn enter_in_a_dialog_field_confirms_once(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let prefs = ui.global::<PreferencesModel>();
    let calls = Rc::new(Cell::new(0));
    let clear = Rc::clone(&calls);
    prefs.on_clear_path_cache(move || clear.set(clear.get() + 1));
    if open_clear_question(ctx, &ui) {
        ctx.press("Return");
        ctx.expect(
            prefs.get_dialog_open() && calls.get() == 1,
            "cache-clear-once",
            format!("Clear was called {} times.", calls.get()),
        );
    }
    prefs.set_dialog_open(false);
    let tutorials = ui.global::<TutorialsModel>();
    tutorials.invoke_open_browser();
    pump(150);
    type_text(ui.window(), "qqqq");
    pump(150);
    ctx.expect(tutorials.get_rows().row_count() == 0, "tutorial-query", "The search should match no tutorials.");
    ctx.press("Return");
    ctx.expect(
        tutorials.get_browser_open() && !ui.global::<GuideModel>().get_open(),
        "no-tutorial-started",
        "Enter should leave the empty tutorial search open.",
    );
}

pub(super) fn a_dialog_that_opens_under_a_question_takes_no_key(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) || !edit_design(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    let shortcuts = ui.global::<ShortcutsModel>();
    let saves = Rc::new(Cell::new(0));
    let save = Rc::clone(&saves);
    editor.on_unsaved_dialog_save(move || save.set(save.get() + 1));
    for key in ["Return", "Escape"] {
        editor.invoke_open_native();
        pump(150);
        if !ctx.expect(editor.get_unsaved_dialog_open(), "unsaved-question-opens", "Opening another design should ask about changes.") {
            return;
        }
        shortcuts.set_open(true);
        pump(150);
        ctx.press(key);
        ctx.expect(
            shortcuts.get_open() && saves.get() == 1,
            "question-keeps-keys",
            format!("{key}: the shortcuts dialog must stay open and Save must be called only by Return."),
        );
        if key == "Escape" {
            ctx.expect(!editor.get_unsaved_dialog_open(), "question-escapes", "Escape did not dismiss Unsaved Changes.");
        }
        if editor.get_unsaved_dialog_open() {
            editor.invoke_unsaved_dialog_cancel();
        }
        shortcuts.set_open(false);
        pump(150);
    }
}

pub(super) fn start_up_questions_wait_for_every_dialog(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let batch = ui.global::<BatchModel>();
    let update = ui.global::<UpdateModel>();
    update.set_consent_pending(true);
    pump(150);
    ctx.expect(ctx.app.main_view().has("Check Daily"), "consent-shows", "Check Daily did not appear in the idle window.");
    batch.set_preview_confirming(true);
    batch.set_preview_offer_count(2);
    batch.set_preview_visible(true);
    pump(150);
    ctx.expect(
        !ctx.app.main_view().has("Check Daily"),
        "consent-waits",
        "Check Daily stayed over the preview offer.",
    );
    ctx.press("Escape");
    pump(150);
    ctx.expect(ctx.app.main_view().has("Check Daily"), "consent-returns", "Check Daily did not appear after the offer closed.");
    ctx.expect(!batch.get_preview_batch_running(), "no-hidden-batch", "Escape on the offer started a preview batch.");
    update.set_consent_pending(false);
}

pub(super) fn the_welcome_dialog_opens_when_preferences_close(ctx: &mut Ctx<'_>) {
    const WELCOME_BUTTON: &str = "Take the 2-Minute Tour";
    let ui = ctx.app.ui().clone_strong();
    let preferences = ui.global::<PreferencesModel>();
    preferences.set_dialog_open(true);
    pump(150);
    scroll_dialog_until_visible(ctx.app, "PreferencesDialog", "Show the Welcome Tour Again");
    let check = "welcome-waits";
    let Some(again) = press_last_or_report(ctx, &["Show the Welcome Tour Again"], check) else {
        return;
    };
    pump(150);
    let waits = !ctx.app.main_view().has(WELCOME_BUTTON);
    ctx.expect(waits, check, "The welcome dialog opened over Preferences.");
    let Some(done) = press_last_or_report(ctx, &["Done"], "welcome-opens") else {
        again.failed();
        return;
    };
    pump(150);
    let shown = ctx.app.main_view().has(WELCOME_BUTTON);
    let opened = ctx.expect(
        !preferences.get_dialog_open() && shown,
        "welcome-opens",
        "Closing Preferences did not open the welcome dialog.",
    );
    again.judge(waits && opened);
    done.judge(opened);
}
