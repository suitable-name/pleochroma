//! The plan export's file dialog in the wired window: cancelled, and opened a second time for
//! a completed name whose file exists.

use super::{EXPORT_SUFFIX, PLAN_FORMAT_LINE};
use crate::support::{Ctx, app::pump};
use pleochroma_cut::{RoughPlanModel, RoughPlannerWindow, harness_kit::said, harness_support};
use slint::ComponentHandle;
use std::{fs, time::Duration};

/// A cancelled dialog exports nothing. A name without `.psrd` whose file exists opens the
/// dialog again on the full name, and the file is replaced only after that answer.
pub(super) fn the_second_export_dialog(ctx: &mut Ctx<'_>, window: &RoughPlannerWindow, id: i32) {
    let model = window.global::<RoughPlanModel>();
    let existing = ctx.scratch_file(&format!("q{EXPORT_SUFFIX}"));
    let bare = existing.with_extension("");
    let written = fs::write(&existing, "old");
    if !ctx.expect(written.is_ok(), "export-ask-setup", "no old file to replace") {
        return;
    }
    let unchanged = || fs::read_to_string(&existing).is_ok_and(|text| text == "old");

    let mark = harness_support::message_mark();
    let status = model.get_status_text();
    harness_support::queue_picker_cancel();
    model.invoke_export_saved(id);
    pump(500);
    ctx.expect(
        unchanged()
            && !bare.exists()
            && model.get_status_text() == status
            && harness_support::messages_since(mark).is_empty()
            && harness_support::pending_picker_answers() == 0,
        "export-cancelled",
        "a cancelled export dialog wrote a file or said something",
    );

    // With one answer only, the second dialog finds none and reports what it suggested.
    harness_support::queue_picker_path(&bare);
    model.invoke_export_saved(id);
    let mut dialogs = Vec::new();
    if !ctx.wait_for("the export asks again", Duration::from_secs(15), || {
        dialogs.extend(said::picker_failures());
        !dialogs.is_empty()
    }) {
        return;
    }
    let suggested = format!("suggested name Some(\"q{EXPORT_SUFFIX}\")");
    let asked = said::joined(&dialogs, &ctx.private_words);
    ctx.expect(
        dialogs.len() == 1 && dialogs[0].holds(&suggested) && unchanged(),
        "export-second-dialog",
        format!("the second dialog does not suggest the file in question: {asked}"),
    );

    harness_support::queue_picker_path(&bare);
    harness_support::queue_picker_path(&existing);
    model.invoke_export_saved(id);
    if !ctx.wait_for(
        "the file asked about is replaced",
        Duration::from_secs(15),
        || {
            fs::read_to_string(&existing)
                .is_ok_and(|text| text.lines().any(|line| line.trim() == PLAN_FORMAT_LINE))
        },
    ) {
        return;
    }
    ctx.expect(
        harness_support::pending_picker_answers() == 0 && !bare.exists(),
        "export-second-answer",
        "the two dialogs did not take both answers, or the bare name was written",
    );
}
