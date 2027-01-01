//! A delete of the recovery file that fails or meets a changed file.

use super::{
    super::{
        super::editor::{Card, show_edit_tab, template_design},
        save_as,
    },
    press_answer, relaunch_with_leftover_autosave,
};
use crate::support::Ctx;
use pleochroma_cut::{EditorModel, harness_support};
use slint::ComponentHandle;
use std::{fs, time::Duration};

/// A delete that fails keeps the question; a changed file is kept and said so.
pub(super) fn a_failed_delete_keeps_the_offer(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let Some(source) = save_as(ctx, "delete_source.psdd") else {
        return;
    };
    let Ok(contents) = fs::read(&source) else {
        ctx.expect(false, "fixtures", "the native file could not be read");
        return;
    };
    let mut changed_bytes = contents.clone();
    changed_bytes.extend_from_slice(b"\n# changed by another editor\n");
    for changed in [false, true] {
        let Some(leftover) = relaunch_with_leftover_autosave(ctx, &contents) else {
            return;
        };
        let ui = ctx.app.ui().clone_strong();
        let editor = ui.global::<EditorModel>();
        if !ctx.wait_for("the recovery file is offered", Duration::from_secs(5), || {
            !editor.get_startup_restore_path().is_empty()
        }) {
            return;
        }
        if changed {
            if !ctx.expect(
                fs::write(&leftover, &changed_bytes).is_ok(),
                "fixtures",
                "the autosave cannot be rewritten",
            ) {
                return;
            }
        } else {
            let offered = editor.get_startup_restore_path();
            let fault = harness_support::refuse_next_thread("recovery-delete");
            let mark = harness_support::message_mark();
            let refused = "The recovery file could not be deleted: the worker thread could not be created (refused by the UI harness).";
            let Some(credit) = press_answer(ctx, "Delete") else {
                return;
            };
            let told = ctx.wait_for("the failed delete is told", Duration::from_secs(10), || {
                exact_message(mark, "error", refused)
            });
            let intact = ctx.expect(
                fault.reached() && editor.get_startup_restore_path() == offered
                    && fs::read(&leftover).is_ok_and(|bytes| bytes == contents),
                "refused-delete", "the refusal did not reach the worker or it changed the offer or bytes",
            );
            let dismissed = told && ctx.expect_message(mark, "error", refused);
            credit.judge(intact && dismissed);
            if !intact || !dismissed {
                return;
            }
        }
        let mark = harness_support::message_mark();
        let Some(credit) = press_answer(ctx, "Delete") else {
            return;
        };
        let closed = ctx.wait_for("the question closes", Duration::from_secs(10), || {
            editor.get_startup_restore_path().is_empty()
        });
        if changed {
            let refused = "The recovery file was not deleted: it changed after it was offered. \
                           The next start offers it again.";
            let told = ctx.wait_for("the changed file is told", Duration::from_secs(10), || {
                exact_message(mark, "warning", refused)
            });
            let kept = ctx.expect(
                fs::read(&leftover).is_ok_and(|bytes| bytes == changed_bytes),
                "restore-file", "the changed recovery bytes did not survive",
            );
            let dismissed = told && ctx.expect_message(mark, "warning", refused);
            credit.judge(closed && kept && dismissed);
            if !closed || !kept || !dismissed {
                return;
            }
        } else {
            let removed = ctx.expect(!leftover.exists(), "restore-file", "the retry left the file in place");
            credit.judge(closed && removed);
            if !closed || !removed {
                return;
            }
        }
        ctx.check_health("after answering the recovery delete");
    }
}

fn exact_message(mark: usize, kind: &str, sentence: &str) -> bool {
    harness_support::message_after(mark, kind, sentence)
        .is_some_and(|message| message.window == "MainWindow" && message.text == sentence)
}
