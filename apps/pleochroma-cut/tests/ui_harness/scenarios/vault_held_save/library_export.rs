//! Scenarios: the exports of the library's header. One runs at a time, a selection that moved
//! before the write ends it with a sentence, and the result of a write is always told.

use std::{fs, path::Path, time::Duration};

use pleochroma_cut::{EditorModel, LibraryModel, MainWindow, RemoteWorkerModel, harness_support};
use slint::{ComponentHandle, Model};

use super::{
    super::{Scenario, existing_install},
    HOLD_LIMIT,
};
use crate::support::{Ctx, app::pump};

/// How long a step is waited for.
const BOUND: Duration = Duration::from_secs(30);

/// The scenarios of this file.
pub(super) fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "the_result_of_a_write_is_told_although_another_design_is_selected",
            seed: existing_install,
            run: the_result_of_a_write_is_told_although_another_design_is_selected,
        },
        Scenario {
            name: "an_export_after_a_moved_selection_says_so",
            seed: existing_install,
            run: an_export_after_a_moved_selection_says_so,
        },
        Scenario {
            name: "a_stored_asc_of_a_frosted_design_asks_and_is_saved_byte_for_byte",
            seed: existing_install,
            run: a_stored_asc_of_a_frosted_design_asks_and_is_saved_byte_for_byte,
        },
        Scenario {
            name: "a_remote_design_with_an_asc_can_be_exported_from_the_header",
            seed: existing_install,
            run: a_remote_design_with_an_asc_can_be_exported_from_the_header,
        },
    ]
}

/// The `.asc` text of a closed stone called `title`.
fn design_text(title: &str) -> String {
    format!(
        "GemCad 5.0\ng 96 0.0\ny 4 y\nI 1.72\nH {title}\n\
         a -41.000000 0.64991234 96 n 1 72 48 24\n\
         a -90.000000 1.0 96 n G 72 48 24\n\
         a 0.000000 0.3 96 n T\n"
    )
}

/// Imports the design `title` through the picker.
fn import(ctx: &mut Ctx<'_>, ui: &MainWindow, title: &str) -> bool {
    let file = ctx.scratch_file(&format!("library-export/{title}.asc"));
    let written = file
        .parent()
        .map(fs::create_dir_all)
        .and_then(Result::ok)
        .and_then(|()| fs::write(&file, design_text(title)).ok());
    if !ctx.expect(written.is_some(), "library-export", "no file to import") {
        return false;
    }
    let library = ui.global::<LibraryModel>();
    let before = library.get_total_count();
    harness_support::clear_picker_answers();
    harness_support::queue_picker_path(file);
    library.invoke_pick_asc_file();
    ctx.wait_for("the design is imported", BOUND, || {
        library.get_total_count() > before && !library.get_import_running()
    })
}

/// Selects the row `index` of the list and waits for its detail; gives its id.
fn select_row(ctx: &mut Ctx<'_>, ui: &MainWindow, index: usize) -> Option<i32> {
    let library = ui.global::<LibraryModel>();
    let row = library.get_diagram_list().row_data(index)?;
    library.invoke_select_diagram(row.id);
    ctx.wait_for("the design is the committed selection", BOUND, || {
        library.get_current_detail().id == row.id && library.get_current_files().row_count() > 0
    })
    .then_some(row.id)
}

/// Writes `old` to `target` and queues it as the answer of the next save dialog, so that the
/// export has to ask before it replaces it.
fn queue_existing(ctx: &mut Ctx<'_>, target: &Path) -> bool {
    let written = fs::write(target, b"old").is_ok();
    harness_support::clear_picker_answers();
    harness_support::queue_picker_path(target.to_path_buf());
    ctx.expect(written, "library-export", "the target cannot be written")
}

/// One `.gcs` export to `file_name` with the library held during the write and the selection
/// moved to row 1 meanwhile. With `fail` a folder takes the file's place before the write.
/// Gives the message mark taken before the write once the write is told.
fn write_round(ctx: &mut Ctx<'_>, ui: &MainWindow, file_name: &str, fail: bool) -> Option<usize> {
    let library = ui.global::<LibraryModel>();
    let editor = ui.global::<EditorModel>();
    let target = ctx.scratch_file(file_name);
    if select_row(ctx, ui, 0).is_none() || !queue_existing(ctx, &target) {
        return None;
    }
    library.invoke_export_gcs();
    if !ctx.wait_for("the overwrite question opens", BOUND, || {
        editor.get_write_confirm_open()
    }) {
        return None;
    }
    let Some(hold) = harness_support::hold_design_library(HOLD_LIMIT) else {
        ctx.expect(false, "library-hold", "the design library could not be held");
        return None;
    };
    let reads = harness_support::export_vault_reads();
    let mark = harness_support::message_mark();
    editor.invoke_write_confirm_accept();
    if !ctx.wait_for("the write reaches its vault read", BOUND, || {
        harness_support::export_vault_reads() > reads
    }) {
        return None;
    }
    if let Some(row) = library.get_diagram_list().row_data(1) {
        library.invoke_select_diagram(row.id);
    }
    if fail {
        let blocked = fs::remove_file(&target).and_then(|()| fs::create_dir(&target));
        if !ctx.expect(blocked.is_ok(), "library-export", "the target cannot be blocked") {
            return None;
        }
    }
    drop(hold);
    ctx.wait_for("the write is told", BOUND, || {
        harness_support::messages_since(mark)
            .iter()
            .any(|message| message.text.contains(file_name))
    })
    .then_some(mark)
}

fn the_result_of_a_write_is_told_although_another_design_is_selected(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let library = ui.global::<LibraryModel>();
    if !import(ctx, &ui, "First") || !import(ctx, &ui, "Second") {
        return;
    }
    if write_round(ctx, &ui, "told-first.gcs", false).is_none() {
        return;
    }
    let message = ui.get_toast_message();
    let line = library.get_transfer_status();
    ctx.expect(
        ui.get_toast_type().as_str() == "success" && line == message,
        "export-told",
        format!("the message is {message:?}, the Transfer line {line:?}"),
    );
    let Some(mark) = write_round(ctx, &ui, "told-second.gcs", true) else {
        return;
    };
    let message = ui.get_toast_message();
    let line = library.get_transfer_status();
    ctx.expect(
        ui.get_toast_type().as_str() == "error"
            && line == message
            && !line.contains("told-first.gcs"),
        "export-failure-told",
        format!("the message is {message:?}, the Transfer line {line:?}"),
    );
    ctx.expect_message(mark, "error", &message);
}

/// A second click while the overwrite question is open starts nothing; a selection that moved
/// ends the export with a sentence and no file, and the next export works.
fn an_export_after_a_moved_selection_says_so(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let library = ui.global::<LibraryModel>();
    let editor = ui.global::<EditorModel>();
    if !import(ctx, &ui, "First") || !import(ctx, &ui, "Second") {
        return;
    }
    let target = ctx.scratch_file("moved.gcs");
    if select_row(ctx, &ui, 0).is_none() || !queue_existing(ctx, &target) {
        return;
    }
    library.invoke_export_gcs();
    if !ctx.wait_for("the overwrite question opens", BOUND, || {
        editor.get_write_confirm_open()
    }) {
        return;
    }
    let mark = harness_support::message_mark();
    library.invoke_export_gcs();
    let second = harness_support::messages_since(mark);
    ctx.expect(
        second
            .iter()
            .any(|message| message.text == "A library export is still open. Finish or cancel it first."),
        "one-export",
        format!("the second click said {second:?}"),
    );
    if select_row(ctx, &ui, 1).is_none() {
        return;
    }
    let mark = harness_support::message_mark();
    editor.invoke_write_confirm_accept();
    ctx.expect_message(
        mark,
        "warning",
        "The library selection changed. Export the design again.",
    );
    pump(300);
    ctx.expect(
        fs::read(&target).is_ok_and(|bytes| bytes == b"old") && !editor.get_write_confirm_open(),
        "moved-export",
        "the file was written or a second question is waiting",
    );
    let next = ctx.scratch_file("after-moved.gcs");
    harness_support::clear_picker_answers();
    harness_support::queue_picker_path(next.clone());
    library.invoke_export_gcs();
    ctx.wait_for("the next export writes its file", BOUND, move || next.exists());
}

/// With a library marked as remote, a design with a stored `.asc` saves that file from the
/// header, and the `.gcs` export it has no file for says why it cannot run.
fn a_remote_design_with_an_asc_can_be_exported_from_the_header(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let library = ui.global::<LibraryModel>();
    let remote = ui.global::<RemoteWorkerModel>();
    if !import(ctx, &ui, "First") || !import(ctx, &ui, "Second") {
        return;
    }
    if select_row(ctx, &ui, 0).is_none() {
        return;
    }
    // The next detail is loaded and installed as one of a remote library.
    remote.set_library_is_remote(true);
    let selected = select_row(ctx, &ui, 1).is_some()
        && ctx.wait_for("the detail says what can be exported", BOUND, || {
            !library.get_gcs_export_reason().is_empty()
        });
    if selected {
        export_from_a_remote_library(ctx, &ui);
    }
    remote.set_library_is_remote(false);
}

fn export_from_a_remote_library(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let library = ui.global::<LibraryModel>();
    let asc_reason = library.get_asc_export_reason();
    ctx.expect(
        asc_reason.is_empty(),
        "remote-asc-enabled",
        format!("the stored .asc cannot be exported: {asc_reason}"),
    );
    let mark = harness_support::message_mark();
    library.invoke_export_gcs();
    ctx.expect_message(mark, "warning", &library.get_gcs_export_reason());
    let title = library.get_current_detail().title;
    let target = ctx.scratch_file("remote.asc");
    harness_support::clear_picker_answers();
    harness_support::queue_picker_path(target.clone());
    library.invoke_export_asc();
    let written = target.clone();
    if !ctx.wait_for("the stored file is saved", BOUND, move || written.exists()) {
        return;
    }
    pump(300);
    ctx.expect(
        fs::read(&target).is_ok_and(|bytes| bytes == design_text(&title).into_bytes()),
        "remote-stored-asc",
        format!("the saved file is not the stored one of {title:?}"),
    );
}

/// The header saves the stored `.asc` of a frosted design after asking about the frosting.
fn a_stored_asc_of_a_frosted_design_asks_and_is_saved_byte_for_byte(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let library = ui.global::<LibraryModel>();
    let editor = ui.global::<EditorModel>();
    if !import(ctx, &ui, "Frosted") || select_row(ctx, &ui, 0).is_none() {
        return;
    }
    // The imported text holds no frosting, which the library keeps beside the file.
    library.set_detail_frosted_tiers(1);
    let target = ctx.scratch_file("frosted.asc");
    harness_support::clear_picker_answers();
    harness_support::queue_picker_path(target.clone());
    library.invoke_export_asc();
    if !ctx.wait_for("the question about frosting opens", BOUND, || {
        editor.get_write_confirm_open()
    }) {
        return;
    }
    ctx.expect(
        editor.get_write_confirm_heading() == "Frosting Is Not Part of This Format",
        "frosting-question",
        format!("the question is {:?}", editor.get_write_confirm_heading()),
    );
    editor.invoke_write_confirm_accept();
    let written = target.clone();
    if !ctx.wait_for("the stored file is saved", BOUND, move || written.exists()) {
        return;
    }
    pump(300);
    ctx.expect(
        fs::read(&target).is_ok_and(|bytes| bytes == design_text("Frosted").into_bytes()),
        "stored-asc",
        "the saved file is not the stored one",
    );
}
