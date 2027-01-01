//! Scenarios of Open: two Opens in flight where the older one completes after the newer one, a
//! question or a cancelled dialog while a file is read, and a reader that fails or takes long.

use super::{
    Scenario,
    editor::{
        Card, duplicate_first_tier, show_edit_tab, shown_design, template_design, tier_signature,
    },
    existing_install,
    files::save_as,
};
use crate::support::{Ctx, app::pump};
use pleochroma_cut::{EditorModel, MainWindow, harness_support};
use pleochroma_formats::native::design::DESIGN_EXTENSION;
use slint::{ComponentHandle, Model};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "superseded_open_has_no_effects",
            seed: existing_install,
            run: superseded_open_has_no_effects,
        },
        Scenario {
            name: "a_panic_while_reading_is_told_and_open_works_again",
            seed: existing_install,
            run: a_panic_while_reading_is_told_and_open_works_again,
        },
        Scenario {
            name: "an_asc_is_measured_off_the_window_thread",
            seed: existing_install,
            run: an_asc_is_measured_off_the_window_thread,
        },
        Scenario {
            name: "the_file_already_chosen_opens_after_the_question",
            seed: existing_install,
            run: the_file_already_chosen_opens_after_the_question,
        },
        Scenario {
            name: "a_cancelled_dialog_leaves_a_running_load_alone",
            seed: existing_install,
            run: a_cancelled_dialog_leaves_a_running_load_alone,
        },
    ]
}

/// A saved design file and the tiers it holds.
struct Saved {
    path: PathBuf,
    tiers: String,
}

/// Saves the first template as `first` and the last one as `second`, which stays open and
/// clean.
fn two_saved_designs(ctx: &mut Ctx<'_>, first: &str, second: &str) -> Option<(Saved, Saved)> {
    show_edit_tab(ctx.app);
    let a = save_template(ctx, Card::First, first)?;
    let b = save_template(ctx, Card::Last, second)?;
    Some((a, b))
}

fn save_template(ctx: &mut Ctx<'_>, card: Card, stem: &str) -> Option<Saved> {
    if !template_design(ctx, card) {
        return None;
    }
    let tiers = tier_signature(ctx.app.ui());
    save_as(ctx, &format!("{stem}.{DESIGN_EXTENSION}")).map(|path| Saved { path, tiers })
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map_or_default(|name| name.to_string_lossy().into_owned())
}

/// A reader that panics is told once and changes nothing, and the next Open shows the file.
fn a_panic_while_reading_is_told_and_open_works_again(ctx: &mut Ctx<'_>) {
    let Some((a, _b)) = two_saved_designs(ctx, "panic_a", "panic_b") else {
        return;
    };
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    let before = harness_support::editor_design_dump();
    let mark = harness_support::message_mark();
    let fault = harness_support::panic_next_open_read();
    harness_support::queue_picker_path(a.path.clone());
    editor.invoke_open_native();
    let errors = || {
        harness_support::messages_since(mark)
            .into_iter()
            .filter(|message| message.kind == "error")
            .collect::<Vec<_>>()
    };
    if !ctx.wait_for("the failed read is told", Duration::from_secs(15), || {
        !errors().is_empty()
    }) {
        return;
    }
    ctx.expect(fault.reached(), "open-panic", "the reader did not panic");
    let told = errors();
    let refused = "'panic_a.psdd' could not be opened: the work stopped because of an internal error.";
    let exact = ctx.expect(
        matches!(told.as_slice(), [message] if message.window == "MainWindow" && message.text == refused),
        "open-panic-message",
        format!("expected one sentence about the file, got {told:?}"),
    );
    if !exact || !ctx.expect_message(mark, "error", refused) {
        return;
    }
    ctx.expect(
        harness_support::editor_design_dump() == before,
        "open-panic-design",
        "the failed read changed the design",
    );

    let revision = harness_support::design_revision();
    harness_support::queue_picker_path(a.path.clone());
    editor.invoke_open_native();
    let expected = file_name(&a.path);
    if !ctx.wait_for("the second Open shows the file", Duration::from_secs(15), || {
        harness_support::design_revision().map(|(epoch, _)| epoch) != revision.map(|(epoch, _)| epoch)
            && ui.get_loaded_design_name() == expected.as_str()
            && tier_signature(&ui) == a.tiers
            && harness_support::pending_picker_answers() == 0
    }) {
        return;
    }
    ctx.check_health("Open after a panic of the reader");
}

/// The window handles events while an `.asc` is being read and measured.
fn an_asc_is_measured_off_the_window_thread(ctx: &mut Ctx<'_>) {
    const TEXT: &str = "GemCad 5.0\ng 4 0.0\ny 1 n\nI 1.62\na 90.000000 1.00000000 0 1 2 3 G Set stone size.\na 0.000000 0.60000000 G Set stone size.\na -0.000000 0.55000000 G Set stone size.\n";
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    if save_as(ctx, &format!("held_base.{DESIGN_EXTENSION}")).is_none() {
        return;
    }
    let path = ctx.scratch_file("held.asc");
    if !ctx.expect(
        std::fs::write(&path, TEXT).is_ok(),
        "asc-file",
        "the .asc could not be written",
    ) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let before = tier_signature(&ui);
    let held = harness_support::OPEN_READS.block_only("held.asc");
    harness_support::queue_picker_path(path);
    ui.global::<EditorModel>().invoke_open_native();
    if !ctx.wait_for(
        "the read of the .asc is parked on the gate",
        Duration::from_secs(15),
        || held.waiting() == 1,
    ) {
        return;
    }
    let handled = Arc::new(AtomicBool::new(false));
    let marker = Arc::clone(&handled);
    let posted = slint::invoke_from_event_loop(move || marker.store(true, Ordering::SeqCst));
    ctx.expect(posted.is_ok(), "asc-event", "no event could be posted");
    if !ctx.wait_for(
        "an event is handled while the read is held",
        Duration::from_secs(15),
        || handled.load(Ordering::SeqCst),
    ) {
        return;
    }
    ctx.expect(
        tier_signature(&ui) == before,
        "asc-early",
        "the design changed before the read was let go",
    );
    held.release();
    ctx.wait_for("the .asc is the open design", Duration::from_secs(15), || {
        ui.get_loaded_design_name().as_str() == "held.asc" && tier_signature(&ui) != before
    });
    ctx.check_health("Open of an .asc");
}

/// After "the design was edited while opening a file", Discard and Save open the file that was
/// chosen, without a second dialog.
fn the_file_already_chosen_opens_after_the_question(ctx: &mut Ctx<'_>) {
    let Some((a, b)) = two_saved_designs(ctx, "chosen_a", "chosen_b") else {
        return;
    };
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    // b is open: choosing a answers with Discard, then choosing b over a answers with Save.
    for (target, save) in [(&a, false), (&b, true)] {
        let held = harness_support::OPEN_READS.block_only(&file_name(&target.path));
        harness_support::queue_picker_path(target.path.clone());
        editor.invoke_open_native();
        if !ctx.wait_for(
            "the read of the chosen file is parked",
            Duration::from_secs(15),
            || held.waiting() == 1,
        ) {
            return;
        }
        if let Err(why) = duplicate_first_tier(ctx.app) {
            ctx.expect(false, "duplicate-tier", why);
            return;
        }
        pump(200);
        held.release();
        if !ctx.wait_for("the question comes up", Duration::from_secs(15), || {
            editor.get_unsaved_dialog_open()
        }) {
            return;
        }
        // An answer no dialog may take.
        harness_support::queue_picker_cancel();
        if save {
            editor.invoke_unsaved_dialog_save();
        } else {
            editor.invoke_unsaved_dialog_discard();
        }
        if !ctx.wait_for("the chosen file opens", Duration::from_secs(20), || {
            tier_signature(&ui) == target.tiers && !editor.get_unsaved_dialog_open()
        }) {
            return;
        }
        ctx.expect(
            harness_support::pending_picker_answers() == 1,
            "second-dialog",
            format!("the Open dialog came up again (save {save})"),
        );
        harness_support::clear_picker_answers();
    }
    ctx.check_health("Open after the question");
}

/// A dialog that is cancelled does not stop a file that is still being read.
fn a_cancelled_dialog_leaves_a_running_load_alone(ctx: &mut Ctx<'_>) {
    let Some((a, _b)) = two_saved_designs(ctx, "running_a", "running_b") else {
        return;
    };
    let ui = ctx.app.ui().clone_strong();
    let held = harness_support::OPEN_READS.block_only(&file_name(&a.path));
    ctx.expect(
        !open_recent(&ui, &a.path),
        "cancel-question",
        "a clean design was asked about",
    );
    if !ctx.wait_for("the read is parked", Duration::from_secs(15), || {
        held.waiting() == 1
    }) {
        return;
    }
    harness_support::queue_picker_cancel();
    ui.global::<EditorModel>().invoke_open_native();
    if !ctx.wait_for("the dialog is cancelled", Duration::from_secs(15), || {
        harness_support::pending_picker_answers() == 0
    }) {
        return;
    }
    pump(300);
    held.release();
    ctx.wait_for("the running load lands", Duration::from_secs(15), || {
        tier_signature(&ui) == a.tiers
    });
    ctx.check_health("a cancelled Open dialog");
}

/// Open Recent of `path` through the real callback; a dirty design answers Discard. Returns
/// whether the unsaved-changes question came up.
fn open_recent(ui: &MainWindow, path: &Path) -> bool {
    ui.invoke_open_recent_native_file(path.display().to_string().into());
    pump(100);
    let editor = ui.global::<EditorModel>();
    let asked = editor.get_unsaved_dialog_open();
    if asked {
        editor.invoke_unsaved_dialog_discard();
        pump(100);
    }
    asked
}

/// Open A, then Open B; B lands first, then A's real completion runs. The
/// design, its file name, the recent list, history, dirty flag, toast and dialogs stay as B left
/// them, from a clean and from a dirty document. Fails if `dispatch_picked` goes on with a
/// superseded request: A then replaces B.
fn superseded_open_has_no_effects(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    let ui = ctx.app.ui().clone_strong();

    if !template_design(ctx, Card::First) {
        return;
    }
    let a_signature = tier_signature(&ui);
    let Some(a) = save_as(ctx, &format!("super_a.{DESIGN_EXTENSION}")) else {
        return;
    };
    if !template_design(ctx, Card::Last) {
        return;
    }
    let b_signature = tier_signature(&ui);
    let Some(b) = save_as(ctx, &format!("super_b.{DESIGN_EXTENSION}")) else {
        return;
    };

    for dirty in [false, true] {
        // A third design on screen, so B's landing can be observed.
        if !template_design(ctx, Card::First) {
            return;
        }
        if let Err(why) = duplicate_first_tier(ctx.app) {
            ctx.expect(false, "duplicate-tier", why);
            return;
        }
        pump(200);
        let name = format!("super_c{}.{DESIGN_EXTENSION}", u8::from(dirty));
        if save_as(ctx, &name).is_none() {
            return;
        }
        if dirty {
            if let Err(why) = duplicate_first_tier(ctx.app) {
                ctx.expect(false, "duplicate-tier", why);
                return;
            }
            pump(200);
        }
        let current = tier_signature(&ui);
        ctx.expect(
            ui.global::<EditorModel>().get_is_dirty() == dirty
                && current != a_signature
                && current != b_signature,
            "supersede-start",
            format!("the document to open over is not set up (dirty {dirty})"),
        );
        check_one_round(ctx, &ui, (&a, &b), &b_signature, dirty);
    }
}

fn check_one_round(
    ctx: &mut Ctx<'_>,
    ui: &MainWindow,
    (a, b): (&Path, &Path),
    b_signature: &str,
    dirty: bool,
) {
    let editor = ui.global::<EditorModel>();
    let delivered = harness_support::open_reads_delivered();
    let gate = harness_support::OPEN_READS.block_only(&format!("super_a.{DESIGN_EXTENSION}"));
    ctx.expect(
        open_recent(ui, a) == dirty,
        "supersede-question-a",
        format!("Open A asked about unsaved changes unexpectedly (dirty {dirty})"),
    );
    if !ctx.wait_for(
        "the read of A is parked on the gate",
        Duration::from_secs(15),
        || gate.waiting() == 1,
    ) {
        return;
    }
    ctx.expect(
        open_recent(ui, b) == dirty,
        "supersede-question-b",
        format!("Open B asked about unsaved changes unexpectedly (dirty {dirty})"),
    );
    if !ctx.wait_for("B lands first", Duration::from_secs(15), || {
        harness_support::open_reads_delivered() == delivered + 1
            && tier_signature(ui) == b_signature
    }) {
        return;
    }
    pump(300);
    // The state after B alone: A's completion must leave all of it as it is.
    let after_b = shown_design(ui);
    let toast = ui.get_toast_message();
    drop(gate);
    if !ctx.wait_for("A's completion runs last", Duration::from_secs(15), || {
        harness_support::open_reads_delivered() == delivered + 2
    }) {
        return;
    }
    pump(300);

    let b_name = b
        .file_name()
        .map_or_default(|name| name.to_string_lossy().into_owned());
    ctx.expect(
        tier_signature(ui) == b_signature && shown_design(ui) == after_b,
        "superseded-design",
        format!("A's late completion changed the design (dirty {dirty})"),
    );
    ctx.expect(
        ui.get_loaded_design_name().as_str() == b_name,
        "superseded-path",
        format!(
            "the open design is {:?}, expected {b_name} (dirty {dirty})",
            ui.get_loaded_design_name()
        ),
    );
    let newest = ui.get_recent_native_files().row_data(0);
    ctx.expect(
        newest.is_some_and(|path| path.ends_with(b_name.as_str())),
        "superseded-recent",
        format!("A's late completion reordered the recent files (dirty {dirty})"),
    );
    ctx.expect(
        !editor.get_unsaved_dialog_open() && !editor.get_is_dirty() && !editor.get_can_undo(),
        "superseded-state",
        format!("A's late completion left a question, edits or history (dirty {dirty})"),
    );
    ctx.expect(
        ui.get_toast_message() == toast,
        "superseded-toast",
        format!("A's late completion showed a message (dirty {dirty})"),
    );
    ctx.check_health("superseded Open");
}
