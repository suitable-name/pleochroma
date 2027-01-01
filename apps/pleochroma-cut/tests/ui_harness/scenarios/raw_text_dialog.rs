//! Scenarios: Edit as Text. Nothing typed is lost without a question, a late check describes
//! the text in the box, and only Apply changes the design.

use super::{
    Scenario,
    dialogs::press_last_or_report,
    editor::{Card, template_design},
    existing_install,
};
use crate::support::{Ctx, app::pump, driving};
use pleochroma_cut::{EditorModel, RawTextModel, harness_routes::control::Control};
use slint::ComponentHandle;
use std::time::Duration;

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "raw_text_revert_asks",
            seed: existing_install,
            run: raw_text_revert_asks_first,
        },
        Scenario {
            name: "raw_text_close_while_check_pending",
            seed: existing_install,
            run: raw_text_close_while_check_pending,
        },
        Scenario {
            name: "raw_text_valid_edit_dismissal_routes",
            seed: existing_install,
            run: raw_text_valid_edit_dismissal_routes,
        },
        Scenario {
            name: "raw_text_header_close_and_stale_verdict",
            seed: existing_install,
            run: raw_text_header_close_and_stale_verdict,
        },
    ]
}

/// Presses `label`, pumps `settle` ms and ends the credit with `seen`, the check `check`.
///
/// `false` when there is no such button, which is the finding `check` too.
fn press_then(
    ctx: &mut Ctx<'_>,
    label: &str,
    check: &str,
    settle: u64,
    detail: impl Into<String>,
    seen: impl FnOnce() -> bool,
) -> bool {
    let Some(credit) = press_last_or_report(ctx, &[label], check) else {
        return false;
    };
    pump(settle);
    credit.judge(ctx.expect(seen(), check, detail));
    true
}

/// A substantive edit followed by an immediate close request, before the 250 ms validation ran.
/// The close asks first (the text differs synchronously), Keep Editing retains the exact draft,
/// the late validation then flags the draft on the still-open dialog, Discard Edits closes, and a
/// reopened dialog shows the design's text with no stale verdict. A trailing line break alone is
/// the control: it is not an edit and closes at once.
fn raw_text_close_while_check_pending(ctx: &mut Ctx<'_>) {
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
    if !ctx.expect(
        ready,
        "raw-close-pending-ready",
        format!(
            "Edit as Text did not show its text: {:?}",
            raw.get_load_error()
        ),
    ) {
        return;
    }
    let original = raw.get_text().to_string();

    // Control: a trailing line break is not an edit.
    let newline_only = format!("{original}\n");
    raw.set_text(newline_only.as_str().into());
    raw.invoke_text_edited(newline_only.as_str().into());
    ctx.expect(
        !raw.get_text_differs(),
        "raw-close-pending-newline-control",
        "a trailing line break alone marked the text as edited",
    );

    // A substantive edit, closed before the validation pause elapsed (no pump in between).
    let edited = format!("{original}\nthis line was typed by the test\n");
    raw.set_text(edited.as_str().into());
    raw.invoke_text_edited(edited.as_str().into());
    ctx.expect(
        raw.get_text_differs() && !raw.get_can_apply(),
        "raw-close-pending-sync-state",
        "the edit did not mark the text as different and dim Apply at once",
    );
    raw.invoke_request_close();
    let draft_kept = raw.get_text() == edited.as_str();
    ctx.expect(
        raw.get_is_open() && raw.get_confirm_discard() && draft_kept,
        "raw-close-pending-asks",
        "an immediate close of an edited text did not ask, or it already dropped the draft",
    );
    if !press_then(
        ctx,
        "Keep Editing",
        "raw-close-pending-cancel-keeps-draft",
        100,
        "Keep Editing did not retain the exact draft",
        || {
            raw.get_is_open()
                && !raw.get_confirm_discard()
                && raw.get_text_differs()
                && raw.get_text() == edited.as_str()
        },
    ) {
        return;
    }
    // The pause elapses now: the late verdict describes the draft, which is not valid text.
    let flagged = ctx.wait_for(
        "the late validation flags the draft",
        Duration::from_secs(8),
        || raw.get_status_kind() == 2,
    );
    ctx.expect(
        flagged && !raw.get_can_apply() && raw.get_text() == edited.as_str(),
        "raw-close-pending-late-verdict",
        "the late validation did not flag the draft, enabled Apply, or touched the text",
    );
    raw.invoke_request_close();
    pump(50);
    if !press_then(
        ctx,
        "Discard Edits",
        "raw-close-pending-discard",
        100,
        "Discard Edits did not close the dialog",
        || !raw.get_is_open() && !raw.get_confirm_discard(),
    ) {
        return;
    }

    a_reopened_text_is_clean(ctx, &raw, &original);
}

/// A reopened dialog is not altered by anything the closed one left pending.
fn a_reopened_text_is_clean(ctx: &mut Ctx<'_>, raw: &RawTextModel<'_>, original: &str) {
    raw.invoke_open();
    let reopened = ctx.wait_for(
        "Edit as Text shows the text again",
        Duration::from_secs(30),
        || raw.get_is_open() && !raw.get_busy() && !raw.get_text().is_empty(),
    );
    pump(600);
    ctx.expect(
        reopened
            && raw.get_text() == original
            && !raw.get_text_differs()
            && !raw.get_can_apply()
            && raw.get_status_kind() != 2,
        "raw-close-pending-reopen-clean",
        "the reopened dialog shows a stale draft or a stale verdict of the closed one",
    );
    raw.invoke_request_close();
    pump(50);
    ctx.expect(
        !raw.get_is_open() && !raw.get_confirm_discard(),
        "raw-close-pending-unedited-closes",
        "an unedited text asked before closing",
    );
    ctx.check_health("Edit as Text close while the check is pending");
}

/// `text` with the angle of its first tier line (`a <angle> <ratio> <indices> n <name>`, the
/// `.asc` grammar of `pleochroma_editor::raw_text::parse_text`) moved by half a degree: a valid
/// edit that `plan_apply` turns into one changed tier. `None` when the text has no tier line.
pub(super) fn with_moved_first_angle(text: &str) -> Option<(String, f64)> {
    let mut moved = None;
    let lines: Vec<String> = text
        .lines()
        .map(|line| {
            let tokens: Vec<&str> = line.split_whitespace().collect();
            if moved.is_none()
                && tokens.len() > 2
                && tokens[0] == "a"
                && let Ok(angle) = tokens[1].parse::<f64>()
            {
                let new_angle = angle + 0.5;
                moved = Some(new_angle);
                return format!("a {new_angle} {}", tokens[2..].join(" "));
            }
            line.to_owned()
        })
        .collect();
    moved.map(|angle| (lines.join("\n") + "\n", angle))
}

/// Whether some tier row of the editor shows `angle` (parsed, so "42.5" equals "42.50"); the
/// row shows the angle's magnitude and its side separately.
fn some_tier_has_angle(ui: &pleochroma_cut::MainWindow, angle: f64) -> bool {
    use slint::Model;
    let tiers = ui.global::<EditorModel>().get_tiers();
    (0..tiers.row_count())
        .filter_map(|i| tiers.row_data(i))
        .any(|row| {
            row.angle_full
                .parse::<f64>()
                .is_ok_and(|shown| (shown - angle.abs()).abs() < 1e-6)
        })
}

/// The valid-edit half. A valid edit (one tier angle moved) closed at once through the real
/// Close button and through the real Escape key asks, keeps the exact draft on Keep Editing, and
/// is then validated late as ready (Apply enabled); Discard Edits closes without touching the
/// design; the last round applies the text through the real Apply button, which must use the
/// late verdict of this text and change the design's tier angle.
fn raw_text_valid_edit_dismissal_routes(ctx: &mut Ctx<'_>) {
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let raw = ui.global::<RawTextModel>();
    let before = super::editor::tier_signature(&ui);
    for route in ["Close", "Escape"] {
        raw.invoke_open();
        let ready = ctx.wait_for(
            "Edit as Text shows the text",
            Duration::from_secs(30),
            || raw.get_is_open() && !raw.get_busy() && !raw.get_text().is_empty(),
        );
        if !ready {
            ctx.expect(
                false,
                "raw-valid-ready",
                format!("{route}: no text: {:?}", raw.get_load_error()),
            );
            return;
        }
        let original = raw.get_text().to_string();
        let Some((edited, _)) = with_moved_first_angle(&original) else {
            ctx.expect(
                false,
                "raw-valid-grammar",
                "the text has no tier line `a <angle> ...`",
            );
            return;
        };
        raw.set_text(edited.as_str().into());
        raw.invoke_text_edited(edited.as_str().into());
        let close = if route == "Close" {
            let Some(close) = press_last_or_report(ctx, &["Close"], "raw-valid-route") else {
                return;
            };
            Some(close)
        } else {
            ctx.press("Escape");
            None
        };
        pump(50);
        let draft_kept = raw.get_text() == edited.as_str();
        let asked = ctx.expect(
            raw.get_is_open() && raw.get_confirm_discard() && draft_kept,
            "raw-valid-asks",
            format!("{route} on a valid edit did not ask, or it already dropped the draft"),
        );
        if let Some(close) = close {
            close.judge(asked);
        }
        if !press_then(
            ctx,
            "Keep Editing",
            "raw-valid-cancel-keeps-draft",
            100,
            format!("{route}: Keep Editing did not retain the exact draft"),
            || raw.get_is_open() && raw.get_text() == edited.as_str(),
        ) {
            return;
        }
        let ready_late = ctx.wait_for(
            "the late validation accepts the edit",
            Duration::from_secs(8),
            || raw.get_status_kind() == 1 && raw.get_can_apply(),
        );
        ctx.expect(
            ready_late && raw.get_text() == edited.as_str(),
            "raw-valid-late-verdict",
            format!("{route}: the late validation did not accept the valid edit"),
        );
        raw.invoke_request_close();
        pump(50);
        if !press_then(
            ctx,
            "Discard Edits",
            "raw-valid-discard",
            100,
            format!("{route}: Discard Edits did not close the dialog, or the design changed"),
            || !raw.get_is_open() && super::editor::tier_signature(&ui) == before,
        ) {
            return;
        }
    }

    // Apply: the real button uses the verdict of the text in the box, and the design changes.
    apply_the_valid_edit(ctx, &ui, &before);
}

/// The valid edit applied through the real Apply button: the dialog closes, and the design's
/// tier angle moves to the typed value, away from the tier signature `before`.
fn apply_the_valid_edit(ctx: &mut Ctx<'_>, ui: &pleochroma_cut::MainWindow, before: &str) {
    let raw = ui.global::<RawTextModel>();
    raw.invoke_open();
    let ready = ctx.wait_for(
        "Edit as Text shows the text",
        Duration::from_secs(30),
        || raw.get_is_open() && !raw.get_busy() && !raw.get_text().is_empty(),
    );
    let original = raw.get_text().to_string();
    let Some((edited, angle)) = with_moved_first_angle(&original).filter(|_| ready) else {
        ctx.expect(
            false,
            "raw-valid-apply-ready",
            "the dialog did not reopen with a tier line",
        );
        return;
    };
    raw.set_text(edited.as_str().into());
    raw.invoke_text_edited(edited.as_str().into());
    ctx.wait_for("the edit is ready to apply", Duration::from_secs(8), || {
        raw.get_can_apply()
    });
    let Some(applied) = press_last_or_report(ctx, &["Apply"], "raw-valid-apply") else {
        return;
    };
    let changed = ctx.wait_for("Apply changes the design", Duration::from_secs(15), || {
        !raw.get_is_open() && some_tier_has_angle(ui, angle)
    });
    applied.judge(ctx.expect(
        changed && super::editor::tier_signature(ui) != before,
        "raw-valid-apply",
        "Apply did not close the dialog and move the tier angle to the typed value",
    ));
    ctx.check_health("Edit as Text valid edit routes");
}

/// Keeps the draft at the question the header close raised, then closes again and discards it
/// before the late verdict of the valid text ran; `false` when a button is not there.
fn keep_then_discard(ctx: &mut Ctx<'_>, raw: &RawTextModel<'_>, valid: &str) -> bool {
    if !press_then(
        ctx,
        "Keep Editing",
        "raw-header-keeps-draft",
        100,
        "Keep Editing after the header close did not retain the exact draft",
        || raw.get_is_open() && raw.get_text() == valid,
    ) {
        return false;
    }
    raw.invoke_request_close();
    pump(50);
    press_then(
        ctx,
        "Discard Edits",
        "raw-header-discard",
        50,
        "Discard Edits did not close the dialog",
        || !raw.get_is_open(),
    )
}

/// The header close button (the "x", which calls `request_close`) on a valid edit asks, and Keep
/// Editing keeps the draft; then a valid edit closed and discarded before its validation ran must
/// not leave a verdict that enables Apply in the reopened dialog: the reopened box holds an
/// invalid edit, Apply stays off and pressing it changes nothing.
fn raw_text_header_close_and_stale_verdict(ctx: &mut Ctx<'_>) {
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let raw = ui.global::<RawTextModel>();
    let before = super::editor::tier_signature(&ui);
    raw.invoke_open();
    let ready = ctx.wait_for(
        "Edit as Text shows the text",
        Duration::from_secs(30),
        || raw.get_is_open() && !raw.get_busy() && !raw.get_text().is_empty(),
    );
    let original = raw.get_text().to_string();
    let Some((valid, _)) = with_moved_first_angle(&original).filter(|_| ready) else {
        ctx.expect(
            false,
            "raw-header-ready",
            "the dialog did not open with a tier line",
        );
        return;
    };
    raw.set_text(valid.as_str().into());
    raw.invoke_text_edited(valid.as_str().into());
    let close = match driving::press(ctx.app, Control::starting("Close Edit as Text")) {
        Ok(close) => close,
        Err(why) => {
            ctx.expect(false, "raw-header-close", why);
            return;
        }
    };
    pump(50);
    let draft_kept = raw.get_text() == valid.as_str();
    let asked = ctx.expect(
        raw.get_is_open() && raw.get_confirm_discard() && draft_kept,
        "raw-header-asks",
        "the header close on a valid edit did not ask, or it already dropped the draft",
    );
    close.judge(asked);
    if !keep_then_discard(ctx, &raw, &valid) {
        return;
    }

    // The reopened dialog holds an invalid edit; the old text's verdict must not reach it.
    raw.invoke_open();
    let reopened = ctx.wait_for(
        "Edit as Text shows the text again",
        Duration::from_secs(30),
        || raw.get_is_open() && !raw.get_busy() && !raw.get_text().is_empty(),
    );
    let invalid = format!("{}\nthis line was typed by the test\n", raw.get_text());
    raw.set_text(invalid.as_str().into());
    raw.invoke_text_edited(invalid.as_str().into());
    pump(600);
    ctx.expect(
        reopened && !raw.get_can_apply() && raw.get_status_kind() != 1,
        "raw-stale-verdict",
        "a verdict of the closed dialog's text enabled Apply in the reopened dialog",
    );
    // Apply is off, so it cannot be pressed, and the design stays as it was.
    let apply = driving::press(
        ctx.app,
        Control::named("Apply").inside_component("RawTextDialog"),
    );
    ctx.expect(
        apply.is_err(),
        "raw-stale-apply-off",
        "Apply can be pressed on a text that has a problem",
    );
    if let Ok(credit) = apply {
        credit.failed();
    }
    pump(300);
    ctx.expect(
        super::editor::tier_signature(&ui) == before,
        "raw-stale-apply-no-change",
        "Apply after a reopen with an invalid edit changed the design",
    );
    raw.invoke_request_close();
    pump(50);
    press_then(
        ctx,
        "Discard Edits",
        "raw-stale-discard",
        100,
        "Discard Edits did not close the dialog",
        || !raw.get_is_open(),
    );
    ctx.check_health("Edit as Text header close and stale verdict");
}

/// Revert with edited text opens a question; Keep Editing leaves the edit in the box; the
/// question's Revert writes the design's own text again.
fn raw_text_revert_asks_first(ctx: &mut Ctx<'_>) {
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
    if !ctx.expect(
        ready,
        "revert-ready",
        format!(
            "Edit as Text did not show its text: {:?}",
            raw.get_load_error()
        ),
    ) {
        return;
    }
    let original = raw.get_text().to_string();
    let edited = format!("{original}\nthis line was typed by the test\n");
    raw.set_text(edited.as_str().into());
    raw.invoke_text_edited(edited.as_str().into());
    pump(200);
    ctx.expect(
        raw.get_text_differs(),
        "revert-edit-differs",
        "an edit of the text did not mark the text as different",
    );
    let asked = press_then(
        ctx,
        "Revert",
        "revert-asks",
        200,
        "Revert did not ask first, or it already threw the edit away",
        || raw.get_confirm_revert() && raw.get_text() == edited.as_str(),
    ) && press_then(
        ctx,
        "Keep Editing",
        "revert-keep-editing",
        200,
        "Keep Editing did not leave the edited text in the box",
        || !raw.get_confirm_revert() && raw.get_text() == edited.as_str(),
    ) && press_then(
        ctx,
        "Revert",
        "revert-asks-again",
        200,
        "the second Revert did not ask again",
        || raw.get_confirm_revert(),
    );
    if !asked {
        return;
    }
    ctx.sweep_main_at_sizes("Edit as Text with the Revert question");
    let Some(confirmed) = press_last_or_report(ctx, &["Revert"], "revert-confirmed") else {
        return;
    };
    let rewritten = ctx.wait_for(
        "the design's text is written again",
        Duration::from_secs(30),
        || !raw.get_busy() && raw.get_text() == original.as_str(),
    );
    confirmed.judge(ctx.expect(
        rewritten && !raw.get_confirm_revert(),
        "revert-confirmed",
        "the confirmed Revert did not write the design's own text again",
    ));
    raw.invoke_close();
    pump(100);
    ctx.check_health("Edit as Text revert");
}
