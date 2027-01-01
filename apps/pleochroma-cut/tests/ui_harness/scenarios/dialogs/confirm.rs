//! Scenarios: the first-run questions and the confirm questions (Unsaved Changes, window-close
//! guard).

use super::{edit_design, press_last_or_report, request_main_close};
use crate::scenarios::editor::{Card, show_edit_tab, start_template, template_design};
use crate::support::{
    Ctx,
    app::{pump, wait_until},
};
use pleochroma_cut::{EditorModel, MainWindow, PreferencesModel, UpdateModel, harness_support};
use slint::ComponentHandle;
use std::time::Duration;

/// Whether the Welcome dialog is pending and on screen; a finding when not.
fn welcome_is_up(ctx: &mut Ctx<'_>) -> bool {
    let pending = ctx
        .app
        .ui()
        .global::<PreferencesModel>()
        .get_first_run_tour_pending();
    let shown = ctx.app.main_view().has("Not Now");
    ctx.expect(
        pending && shown,
        "welcome-pending",
        "no settings file, but the Welcome dialog is not on screen",
    )
}

/// The Welcome dialog (first run) closes with "Not Now", and the new-version question that follows
/// closes with "Don't Check" (never "Check Daily").
pub(super) fn dialogs_first_run_buttons(ctx: &mut Ctx<'_>) {
    if !welcome_is_up(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    ctx.sweep_main_at_sizes("Welcome dialog");
    let Some(not_now) = press_last_or_report(ctx, &["Not Now"], "welcome-button") else {
        return;
    };
    let not_now = not_now.drives("TutorialsModel.tour_dismiss");
    pump(300);
    let still = ui.global::<PreferencesModel>().get_first_run_tour_pending();
    not_now.judge(ctx.expect(
        !still,
        "welcome-closes",
        "the Welcome dialog is still pending after Not Now",
    ));
    consent_question(ctx, &ui, true);
    ctx.check_health("first-run questions");
}

/// The Welcome dialog closes with Esc, and the new-version question closes with Esc too (asked
/// again next start, so it must disappear for this session).
pub(super) fn dialogs_first_run_escape(ctx: &mut Ctx<'_>) {
    if !welcome_is_up(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    ctx.press("Escape");
    pump(300);
    let still = ui.global::<PreferencesModel>().get_first_run_tour_pending();
    ctx.expect(
        !still,
        "welcome-closes-esc",
        "the Welcome dialog is still pending after Esc",
    );
    consent_question(ctx, &ui, false);
    ctx.check_health("first-run questions with Esc");
}

/// The "Check for New Versions?" question: expected on screen, swept, then answered with
/// "Don't Check" (`by_button`) or dismissed with Esc; it must be gone afterwards.
fn consent_question(ctx: &mut Ctx<'_>, ui: &MainWindow, by_button: bool) {
    let update = ui.global::<UpdateModel>();
    ctx.expect(
        update.get_consent_pending(),
        "consent-pending",
        "the new-version question is not pending on a first run",
    );
    let view = ctx.app.main_view();
    let shown = view.has("Don't Check");
    ctx.expect(
        shown,
        "consent-shown",
        "the new-version question is not on screen after the Welcome dialog closed",
    );
    if !shown {
        return;
    }
    ctx.sweep_main_at_sizes("new-version question");
    let answer = if by_button {
        let Some(dont) = press_last_or_report(ctx, &["Don't Check"], "consent-button") else {
            return;
        };
        Some(dont.drives("UpdateModel.consent_answered"))
    } else {
        ctx.press("Escape");
        None
    };
    pump(300);
    let gone = !ctx.app.main_view().has("Don't Check");
    ctx.expect(
        gone,
        "consent-closes",
        format!(
            "the new-version question is still on screen after {}",
            if by_button { "Don't Check" } else { "Esc" }
        ),
    );
    if let Some(dont) = answer {
        let kept = !update.get_consent_pending() && !update.get_check_enabled();
        dont.judge(ctx.expect(
            kept,
            "consent-answer-kept",
            "after Don't Check the question is still pending or the daily check is on",
        ));
    }
}

// ---------------------------------------------------------------------------------------------
// Confirm questions and popups
// ---------------------------------------------------------------------------------------------

/// The confirm questions reachable without special data. New Design over a dirty design asks
/// "Unsaved Changes": Cancel keeps the design, Discard replaces it. Closing the window with a
/// dirty design raises the close guard: Cancel keeps the window and the design, Discard closes.
pub(super) fn confirm_dialogs(ctx: &mut Ctx<'_>) {
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    // What a Discard brings back: the same template, same options.
    let fresh = harness_support::editor_design_dump();
    if !ctx.expect(fresh.is_some(), "confirm-design", "there is no design to keep") {
        return;
    }
    if !edit_design(ctx) {
        return;
    }
    let edited = harness_support::editor_design_dump();
    ctx.expect(
        ui.global::<EditorModel>().get_is_dirty(),
        "dirty-after-edit",
        "an edited design is not marked dirty",
    );
    unsaved_changes_question(ctx, &ui, edited.as_deref(), fresh.as_deref());
    window_close_guard(ctx, &ui);
}

/// New Design over a dirty design: the "Unsaved Changes" question, Cancel then Discard.
fn unsaved_changes_question(
    ctx: &mut Ctx<'_>,
    ui: &MainWindow,
    edited: Option<&str>,
    fresh: Option<&str>,
) {
    let editor = ui.global::<EditorModel>();
    show_edit_tab(ctx.app);
    if let Err(why) = start_template(ctx.app, Card::First) {
        ctx.expect(false, "unsaved-question", why);
        return;
    }
    pump(300);
    let asked = editor.get_unsaved_dialog_open();
    ctx.expect(
        asked,
        "unsaved-question",
        "New Design over a dirty design did not ask the Unsaved Changes question",
    );
    if !asked {
        return;
    }
    ctx.sweep_main_at_sizes("Unsaved Changes question");
    let Some(cancel) = press_last_or_report(ctx, &["Cancel"], "unsaved-cancel-button") else {
        return;
    };
    pump(300);
    cancel.judge(ctx.expect(
        !editor.get_unsaved_dialog_open()
            && harness_support::editor_design_dump().as_deref() == edited,
        "unsaved-cancel-keeps",
        "Cancel on the Unsaved Changes question closed it but did not keep the edited design",
    ));
    if let Err(why) = start_template(ctx.app, Card::First) {
        ctx.expect(false, "unsaved-question", why);
        return;
    }
    pump(300);
    if !editor.get_unsaved_dialog_open() {
        ctx.expect(
            false,
            "unsaved-question-again",
            "the question did not come back",
        );
        return;
    }
    let Some(discard) = press_last_or_report(ctx, &["Discard"], "unsaved-discard-button") else {
        return;
    };
    let discard = discard.drives("EditorModel.unsaved_dialog_discard");
    let replaced = wait_until(Duration::from_secs(10), || {
        !editor.get_unsaved_dialog_open()
            && harness_support::editor_design_dump().as_deref() == fresh
    });
    discard.judge(ctx.expect(
        replaced,
        "unsaved-discard-acts",
        "Discard did not replace the edited design with the new template",
    ));
    ctx.check_health("Unsaved Changes question");
}

/// The window-close guard: dirty design, Cancel then Discard.
fn window_close_guard(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    if !edit_design(ctx) {
        return;
    }
    let edited = harness_support::editor_design_dump();
    request_main_close(ui);
    let raised = ui.get_close_confirm_open() && ui.window().is_visible();
    ctx.expect(
        raised,
        "close-guard",
        "closing a dirty design did not raise the close guard (or the window closed anyway)",
    );
    if !raised {
        return;
    }
    ctx.sweep_main_at_sizes("window-close guard");
    let Some(cancel) = press_last_or_report(ctx, &["Cancel"], "close-cancel-button") else {
        return;
    };
    pump(250);
    cancel.judge(ctx.expect(
        !ui.get_close_confirm_open()
            && ui.window().is_visible()
            && harness_support::editor_design_dump() == edited,
        "close-guard-cancel",
        "Cancel on the close guard did not keep the window and the design",
    ));
    request_main_close(ui);
    let Some(discard) = press_last_or_report(ctx, &["Discard"], "close-discard-button") else {
        return;
    };
    let closed = wait_until(Duration::from_secs(5), || !ui.window().is_visible());
    discard.judge(ctx.expect(
        closed,
        "close-guard-discard",
        "Discard on the close guard did not close the window",
    ));
    ctx.check_health("window-close guard");
}
