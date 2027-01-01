//! A folder that does not answer: the buttons that open one.

use super::BOUND;
use crate::support::{Ctx, stays};
use pleochroma_cut::{EditorModel, ExportModel, harness_support};
use slint::ComponentHandle;
use std::{
    fs,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

/// The probe runs on a worker: the window goes on while the disk does not answer, a second
/// press opens the folder once, and a folder that is gone is named.
pub(super) fn a_folder_that_does_not_answer_does_not_hold_the_window(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    let export = ui.global::<ExportModel>();
    let folder = ctx.scratch_file("folder-probe");
    if let Err(error) = fs::create_dir_all(&folder) {
        ctx.expect(false, "fixtures", format!("cannot make the folder: {error}"));
        return;
    }
    drop(harness_support::take_opened());
    // Nothing is saved yet: nothing is asked. A probe answers late, so wait for silence: one
    // that did run would open a folder or say that there is none.
    let unsaved = harness_support::message_mark();
    editor.invoke_reveal_last_saved_path();
    let quiet = stays(
        "nothing is asked before the first save",
        Duration::from_millis(500),
        || {
            harness_support::take_opened().is_empty()
                && !harness_support::messages_since(unsaved)
                    .iter()
                    .any(|message| message.text.contains("does not exist."))
        },
    );
    ctx.expect(
        quiet.is_ok(),
        "reveal-unsaved",
        "a folder was looked for before the first save",
    );

    let text = folder.to_string_lossy().into_owned();
    let held = harness_support::FOLDER_PROBES.block();
    export.invoke_open_exports_folder(text.as_str().into());
    export.invoke_open_exports_folder(text.as_str().into());
    if !ctx.wait_for("both folder probes wait", BOUND, || held.waiting() == 2) {
        return;
    }
    let ran = Arc::new(AtomicBool::new(false));
    let marker = Arc::clone(&ran);
    let posted = slint::invoke_from_event_loop(move || marker.store(true, Ordering::SeqCst));
    ctx.expect(posted.is_ok(), "marker-posted", "the marker was not posted");
    ctx.wait_for("the window goes on", BOUND, || ran.load(Ordering::SeqCst));
    held.release();
    let mut opened = Vec::new();
    ctx.wait_for("the folder is opened", BOUND, || {
        opened.extend(harness_support::take_opened());
        !opened.is_empty()
    });
    let once = stays("the folder is opened once", Duration::from_millis(500), || {
        opened.extend(harness_support::take_opened());
        opened.len() == 1
    });
    ctx.expect(
        once.is_ok() && opened.first().is_some_and(|first| Path::new(first) == folder),
        "folder-once",
        format!("two presses opened {opened:?}"),
    );

    let gone = ctx.scratch_file("folder-gone");
    editor.set_last_saved_path(gone.join("ring.asc").to_string_lossy().as_ref().into());
    let mark = harness_support::message_mark();
    editor.invoke_reveal_last_saved_path();
    ctx.expect_message(mark, "error", &format!("{} does not exist.", gone.display()));
}
