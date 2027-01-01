//! Scenarios of the Design place that need a solved design to react to: the vanished-facet notice
//! and Edit as Text.

use super::{
    Card, cut_facets_away, redo, show_edit_tab, template_design, tier_signature, undo,
};
use crate::{
    scenarios::presses::press_and_see,
    support::{Ctx, app::pump, effects::Credit},
};
use pleochroma_cut::{
    EditorModel, MainWindow, RawTextModel, VerdictModel, harness_routes::control::Control,
};
use slint::ComponentHandle;
use std::time::Duration;

/// An edit that cuts facets away shows the notice among the picture's banners; Undo hides it, and
/// so does its cross. Proves the notice appears once the verdict lands, names a tier, leaves on
/// Undo, comes back on Redo and leaves on its cross.
///
/// The edit sets the first pavilion tier near vertical: it is cut after the girdle tiers, so its
/// plane takes their facets away.
pub(super) fn vanished_facet_notice(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    let verdict = ui.global::<VerdictModel>();
    ctx.wait_for(
        "the new design's first solve ends",
        Duration::from_secs(30),
        || !editor.get_solve_running(),
    );
    // The first verdict of the document only sets the baseline.
    ctx.wait_for("the first verdict lands", Duration::from_secs(30), || {
        verdict.get_level() >= 0 && !verdict.get_stale()
    });
    ctx.expect(
        !verdict.get_vanish_notice_shown(),
        "notice-not-at-open",
        "the notice is showing for a design that was just opened",
    );

    if let Err(why) = cut_facets_away(&ui) {
        ctx.expect(false, "pavilion-angle", why);
        return;
    }
    pump(100);
    ctx.expect(
        !verdict.get_vanish_notice_shown(),
        "notice-waits-for-verdict",
        "the notice showed before the verdict of the edit landed",
    );
    let shown = ctx.wait_for("the notice appears", Duration::from_secs(30), || {
        verdict.get_vanish_notice_shown()
    });
    if !ctx.expect(
        shown,
        "notice-shown",
        "an edit that cut facets away raised no notice",
    ) {
        return;
    }
    ctx.expect(
        verdict
            .get_vanish_notice_text()
            .starts_with("This cut away")
            && verdict.get_vanish_notice_tier() >= 0
            && !verdict.get_vanish_notice_tier_label().is_empty(),
        "notice-words",
        format!(
            "text {:?}, tier {}, label {:?}",
            verdict.get_vanish_notice_text(),
            verdict.get_vanish_notice_tier(),
            verdict.get_vanish_notice_tier_label()
        ),
    );
    pump(200);
    ctx.check_health("vanished-facet notice");
    ctx.sweep_main_at_sizes("Design place with the vanished-facet notice");
    notice_leaves_and_returns(ctx, &ui);
}

/// The second half of [`vanished_facet_notice`]: Undo takes the edit back and hides the notice,
/// Redo brings it again and its cross dismisses it.
fn notice_leaves_and_returns(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let verdict = ui.global::<VerdictModel>();
    // Undo takes the edit back and hides the notice at once.
    undo(ctx, || !verdict.get_vanish_notice_shown());
    ctx.wait_for(
        "the verdict after Undo lands",
        Duration::from_secs(30),
        || !verdict.get_stale(),
    );
    ctx.expect(
        !verdict.get_vanish_notice_shown(),
        "notice-not-raised-by-undo",
        "Undo raised the notice",
    );

    // Redo cuts the facets away again; the cross dismisses the notice.
    redo(ctx, || verdict.get_vanish_notice_shown());
    if verdict.get_vanish_notice_shown() {
        verdict.invoke_vanish_notice_dismiss();
        pump(100);
        ctx.expect(
            !verdict.get_vanish_notice_shown(),
            "notice-hidden-by-cross",
            "the notice is still showing after its cross",
        );
    }
    ctx.check_health("vanished-facet notice dismissed");
}

/// Edit as Text: opens it, applies the unchanged text, then a broken text. Proves the unchanged
/// apply changes nothing and raises no error, the broken text is reported inside the dialog and
/// refused, and closing asks before dropping the edit.
pub(super) fn edit_as_text_round_trip(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let raw = ui.global::<RawTextModel>();
    let signature = tier_signature(&ui);
    let open = Credit::callback("RawTextModel.open");
    raw.invoke_open();
    // The text is written after a background solve (`native_io::resolve_solved_then`),
    // so the dialog is open and busy first. A load error ends the wait too: it is the finding.
    let ready = ctx.wait_for(
        "Edit as Text shows the text",
        Duration::from_secs(30),
        || {
            raw.get_is_open()
                && !raw.get_busy()
                && (!raw.get_text().is_empty() || !raw.get_load_error().is_empty())
        },
    );
    open.judge(ready && raw.get_load_error().is_empty());
    if !ready {
        ctx.report.note(format!(
            "edit_as_text_round_trip: is_open={}, busy={}, load_error={:?}",
            raw.get_is_open(),
            raw.get_busy(),
            raw.get_load_error()
        ));
        return;
    }
    if !ctx.expect(
        raw.get_load_error().is_empty(),
        "raw-text-load",
        format!("the text could not be shown: {}", raw.get_load_error()),
    ) {
        return;
    }
    ctx.check_health("Edit as Text open");
    ctx.sweep_main_at_sizes("Edit as Text dialog");

    raw.invoke_apply();
    pump(300);
    ctx.expect(
        tier_signature(&ui) == signature,
        "raw-text-unchanged",
        "applying the unchanged text changed the design",
    );
    ctx.check_health("apply unchanged text");

    let broken = "this is not a cutting design\n";
    raw.set_text(broken.into());
    let typed = Credit::callback("RawTextModel.text_edited");
    raw.invoke_text_edited(broken.into());
    typed.judge(
        ctx.wait_for("the broken text is flagged", Duration::from_secs(8), || {
            raw.get_status_kind() == 2
        }),
    );
    ctx.expect(
        !raw.get_can_apply() && !raw.get_status().is_empty(),
        "raw-text-problem",
        format!(
            "broken text: can_apply={}, status {:?}",
            raw.get_can_apply(),
            raw.get_status()
        ),
    );
    ctx.sweep_main_at_sizes("Edit as Text dialog with a problem");
    raw.invoke_apply();
    pump(300);
    ctx.expect(
        raw.get_is_open() && tier_signature(&ui) == signature,
        "raw-text-refused",
        "applying a broken text closed the dialog or changed the design",
    );

    // Closing with an unapplied edit asks first; "Discard Edits" then closes.
    raw.invoke_request_close();
    pump(100);
    ctx.expect(
        raw.get_confirm_discard(),
        "raw-text-close-asks",
        "closing with an unapplied edit did not ask",
    );
    press_and_see(
        ctx,
        Control::named("Discard Edits"),
        "raw-text-discard-button",
        |ui| {
            let raw = ui.global::<RawTextModel>();
            raw.set_confirm_discard(false);
            raw.invoke_close();
        },
        || !raw.get_is_open(),
    );
    ctx.check_health("Edit as Text closed");
}
