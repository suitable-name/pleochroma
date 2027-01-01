//! Scenarios: a Save or export that cannot create its folder or cannot start its thread.

mod close_save;
mod replaced_file;

use super::{
    Scenario,
    editor::{Card, duplicate_first_tier, show_edit_tab, template_design},
    existing_install,
    files::save_as,
    vault_held_save::select_saved_row,
};
use crate::support::{Ctx, app::pump};
use pleochroma_cut::{EditorModel, LibraryModel, MainWindow, RawTextModel, harness_support};
use pleochroma_cut_core::native::design_from_str;
use pleochroma_formats::native::design::DESIGN_EXTENSION;
use slint::{ComponentHandle, Model, platform::WindowEvent};
use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

/// How long a step is waited for.
const STEP_BOUND: Duration = Duration::from_secs(15);

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "save_names_a_folder_that_cannot_be_created",
            seed: existing_install,
            run: save_names_a_folder_that_cannot_be_created,
        },
        Scenario {
            name: "a_refused_solve_is_told_once",
            seed: existing_install,
            run: a_refused_solve_is_told_once,
        },
        Scenario {
            name: "a_refused_thread_fails_only_its_action",
            seed: existing_install,
            run: a_refused_thread_fails_only_its_action,
        },
        Scenario {
            name: "every_end_of_a_close_save_brings_the_prompt_back",
            seed: existing_install,
            run: close_save::every_end_of_a_close_save_brings_the_prompt_back,
        },
        Scenario {
            name: "the_keyboard_works_after_a_file_was_replaced",
            seed: existing_install,
            run: replaced_file::the_keyboard_works_after_a_file_was_replaced,
        },
        Scenario {
            name: "a_deleted_design_is_reported_as_gone",
            seed: existing_install,
            run: a_deleted_design_is_reported_as_gone,
        },
    ]
}

/// A template design saved to `file_name`; `None` records the finding.
fn saved_template(ctx: &mut Ctx<'_>, file_name: &str) -> Option<PathBuf> {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return None;
    }
    save_as(ctx, file_name)
}

/// Waits for the overwrite question, puts a file where `folder` was, answers "Replace File" and
/// expects the sentence that names the folder.
fn replace_after_folder_became_a_file(ctx: &mut Ctx<'_>, ui: &MainWindow, folder: &Path) -> bool {
    let editor = ui.global::<EditorModel>();
    if !ctx.wait_for("the overwrite question opens", STEP_BOUND, || {
        editor.get_write_confirm_open()
    }) {
        return false;
    }
    let swapped = fs::remove_dir_all(folder).and_then(|()| fs::write(folder, b"not a folder"));
    if !ctx.expect(
        swapped.is_ok(),
        "folder-swap",
        format!("{} could not be replaced by a file", folder.display()),
    ) {
        return false;
    }
    let mark = harness_support::message_mark();
    editor.invoke_write_confirm_accept();
    ctx.expect_message(mark, "error", &format!("Could not create {}", folder.display()))
}

/// A Save and an attachment export whose folder cannot be
/// created say which folder. Fails for Save if the writer ignores the folder error again (the
/// sentence is then about a stage file). The attachment export passes through the same function
/// and guards that it keeps doing so.
fn save_names_a_folder_that_cannot_be_created(ctx: &mut Ctx<'_>) {
    let Some(path) = saved_template(ctx, &format!("blocked/held.{DESIGN_EXTENSION}")) else {
        return;
    };
    let Some(folder) = path.parent().map(Path::to_path_buf) else {
        return;
    };
    if let Err(why) = duplicate_first_tier(ctx.app) {
        ctx.expect(false, "duplicate-tier", why);
        return;
    }
    pump(300);
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    harness_support::queue_picker_path(path.clone());
    editor.invoke_save_native_as();
    if !replace_after_folder_became_a_file(ctx, &ui, &folder) {
        return;
    }
    ctx.expect(
        editor.get_is_dirty() && fs::read(&folder).is_ok_and(|bytes| bytes == b"not a folder"),
        "save-folder-refused",
        "the failed Save marked the design as saved or changed the file in the way",
    );
    // Control: with the folder gone, the same Save creates it and writes.
    let _ = fs::remove_file(&folder);
    editor.invoke_save_native();
    if !ctx.wait_for("the next Save writes the file", STEP_BOUND, || {
        path.exists() && !editor.get_is_dirty()
    }) {
        return;
    }
    pump(300);

    if !select_saved_row(ctx, &ui) {
        return;
    }
    let library = ui.global::<LibraryModel>();
    let Some(file) = library.get_current_files().row_data(0) else {
        return;
    };
    let target = ctx.scratch_file("blocked-attachment/out.bin");
    let Some(folder) = target.parent().map(Path::to_path_buf) else {
        return;
    };
    let prepared =
        fs::create_dir_all(&folder).and_then(|()| fs::write(&target, b"an existing file"));
    if !ctx.expect(
        prepared.is_ok(),
        "attachment-folder",
        "the destination of the attachment export could not be prepared",
    ) {
        return;
    }
    harness_support::clear_picker_answers();
    harness_support::queue_picker_path(target);
    library.invoke_export_file(file.id);
    replace_after_folder_became_a_file(ctx, &ui, &folder);
}

/// Refuses the next start of the thread `name`, runs `start` and waits for `sentence`.
fn refused(
    ctx: &mut Ctx<'_>,
    name: &'static str,
    sentence: &str,
    start: impl FnOnce(),
) -> bool {
    let mark = harness_support::message_mark();
    let fault = harness_support::refuse_next_thread(name);
    start();
    let said = ctx.expect_message(mark, "error", sentence);
    ctx.expect(
        fault.reached(),
        "refused-thread",
        format!("{name}: no start was refused"),
    ) && said
}

/// A Save asked for by the close question, with the thread `name` refused: the design stays
/// dirty, nothing is written, and the window asks again instead of closing.
fn refused_close_save(ctx: &mut Ctx<'_>, ui: &MainWindow, path: &Path, name: &'static str) -> bool {
    let editor = ui.global::<EditorModel>();
    let before = fs::read(path).unwrap_or_default();
    ui.window().dispatch_event(WindowEvent::CloseRequested);
    if !ctx.wait_for("the close question opens", STEP_BOUND, || {
        ui.get_close_confirm_open()
    }) {
        return false;
    }
    if !refused(ctx, name, "Could not start saving (", || {
        ui.invoke_close_confirm_save();
    }) {
        return false;
    }
    pump(300);
    ctx.expect(
        editor.get_is_dirty()
            && ui.window().is_visible()
            && ui.get_close_confirm_open()
            && fs::read(path).unwrap_or_default() == before,
        "refused-save",
        format!("after the refused {name} thread the design or the close question is wrong"),
    );
    ui.set_close_confirm_open(false);
    true
}

/// A Save As asked for by the close question, with the look at its destination refused:
/// nothing is written and the window asks again instead of closing.
fn refused_close_save_as(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let editor = ui.global::<EditorModel>();
    let target = ctx.scratch_file(&format!("no-close.{DESIGN_EXTENSION}"));
    harness_support::clear_picker_answers();
    harness_support::queue_picker_path(target.clone());
    ui.window().dispatch_event(WindowEvent::CloseRequested);
    if !ctx.wait_for("the close question opens", STEP_BOUND, || {
        ui.get_close_confirm_open()
    }) {
        return false;
    }
    let sentence = "The destination could not be checked";
    if !refused(ctx, "destination-check", sentence, || {
        ui.invoke_close_confirm_save();
    }) {
        return false;
    }
    pump(300);
    ctx.expect(
        editor.get_is_dirty()
            && ui.window().is_visible()
            && ui.get_close_confirm_open()
            && !target.exists(),
        "refused-save",
        "after the refused destination check the design or the close question is wrong",
    );
    ui.set_close_confirm_open(false);
    harness_support::clear_picker_answers();
    true
}

/// Picks a new file, runs `start`, waits for the file and expects that the window thread did
/// no work that may block.
fn written_off_the_window_thread(
    ctx: &mut Ctx<'_>,
    file_name: &str,
    start: impl FnOnce(),
) {
    let target = ctx.scratch_file(file_name);
    harness_support::clear_picker_answers();
    harness_support::queue_picker_path(target.clone());
    let _ = harness_support::take_window_thread_work();
    start();
    if !ctx.wait_for("the file is written", STEP_BOUND, || target.exists()) {
        return;
    }
    pump(300);
    let work = harness_support::take_window_thread_work();
    ctx.expect(
        work.is_empty(),
        "destination-on-window-thread",
        format!("writing {file_name} did this on the window thread: {work:?}"),
    );
}

/// An attachment export, an `.asc` export and a Save As look at their destinations on a
/// worker.
fn destinations_are_checked_off_the_window_thread(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let editor = ui.global::<EditorModel>();
    let library = ui.global::<LibraryModel>();
    if let Some(file) = library.get_current_files().row_data(0) {
        written_off_the_window_thread(ctx, "checked-attachment.bin", || {
            library.invoke_export_file(file.id);
        });
    }
    written_off_the_window_thread(ctx, "checked.asc", || editor.invoke_export_asc());
    let name = format!("checked.{DESIGN_EXTENSION}");
    written_off_the_window_thread(ctx, &name, || editor.invoke_save_native_as());
    let path = ctx.scratch_file(&name);
    if close_save::save_landed(ctx, ui, &path, "the checked Save As lands before quick Save") {
        close_save::quick_save_off_the_window_thread(ctx, ui, &path);
    }
}

/// The Library's export of a row that another program deleted says that the design is gone.
fn a_deleted_design_is_reported_as_gone(ctx: &mut Ctx<'_>) {
    if saved_template(ctx, &format!("gone.{DESIGN_EXTENSION}")).is_none() {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    if !select_saved_row(ctx, &ui) {
        return;
    }
    let library = ui.global::<LibraryModel>();
    let id = library.get_selected_entry_id();
    let deleted = rusqlite::Connection::open(harness_support::database_path())
        .map_err(anyhow::Error::from)
        .and_then(|other| {
            pleochroma_vault::db::sqlite::register_sql_functions(&other)?;
            Ok(other.execute("DELETE FROM diagram_entries WHERE id = ?1", [id])?)
        });
    if !ctx.expect(matches!(deleted, Ok(1)), "row-deleted", format!("{deleted:?}")) {
        return;
    }
    let mark = harness_support::message_mark();
    library.invoke_export_gcs();
    ctx.expect_message(mark, "error", "This design is no longer in the library.");
}

/// An export to a new file with the thread `name` refused: the sentence shows and no file.
fn refused_export(
    ctx: &mut Ctx<'_>,
    name: &'static str,
    file_name: &str,
    sentence: &str,
    start: impl FnOnce(),
) {
    let target = ctx.scratch_file(file_name);
    harness_support::clear_picker_answers();
    harness_support::queue_picker_path(target.clone());
    refused(ctx, name, sentence, start);
    pump(300);
    ctx.expect(
        !target.exists(),
        "refused-export",
        format!("{file_name} was written although the {name} thread was refused"),
    );
    harness_support::clear_picker_answers();
}

/// A thread the system refuses fails its own action with a
/// sentence. Save keeps the design dirty and answers a pending close, and the next Save works.
/// Fails if a site starts its thread with `std::thread::spawn` again (no refusal is seen), or
/// drops the close receipt or the parked continuation.
fn a_refused_thread_fails_only_its_action(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    if let Err(why) = duplicate_first_tier(ctx.app) {
        ctx.expect(false, "duplicate-tier", why);
        return;
    }
    pump(300);
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    // A design without a file: the close question's Save is a Save As.
    if !refused_close_save_as(ctx, &ui) {
        return;
    }
    let Some(path) = save_as(ctx, &format!("refused.{DESIGN_EXTENSION}")) else {
        return;
    };
    if let Err(why) = duplicate_first_tier(ctx.app) {
        ctx.expect(false, "duplicate-tier", why);
        return;
    }
    pump(300);
    for name in ["save-preparation", "save-write"] {
        if !refused_close_save(ctx, &ui, &path, name) {
            return;
        }
    }
    let before = fs::read(&path).unwrap_or_default();
    editor.invoke_save_native();
    if !ctx.wait_for("the next Save writes the file", STEP_BOUND, || {
        fs::read(&path).is_ok_and(|bytes| bytes != before) && !editor.get_is_dirty()
    }) {
        return;
    }
    pump(300);
    editor_actions_refused(ctx, &ui, &path);
    recovery_check_refused(ctx);
    if select_saved_row(ctx, &ui) {
        library_actions_refused(ctx, &ui);
        destinations_are_checked_off_the_window_thread(ctx, &ui);
    }
    ctx.check_health("refused threads");
}

/// A refused solve thread is told once: one message for a Save As, one error in the dialog of
/// Edit as Text and no message beside it.
fn a_refused_solve_is_told_once(ctx: &mut Ctx<'_>) {
    const UNSOLVED: &str = "could not be solved";
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    // An edit that is not solved yet, so that the write asks the solve worker.
    let _held = harness_support::hold_auto_solve_off();
    if let Err(why) = duplicate_first_tier(ctx.app) {
        ctx.expect(false, "duplicate-tier", why);
        return;
    }
    pump(300);
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    let target = ctx.scratch_file(&format!("unsolved.{DESIGN_EXTENSION}"));
    harness_support::clear_picker_answers();
    harness_support::queue_picker_path(target.clone());
    let mark = harness_support::message_mark();
    let fault = harness_support::refuse_next_thread("editor-solve");
    editor.invoke_save_native_as();
    if !ctx.wait_for("the refused Save is told", STEP_BOUND, || {
        harness_support::messages_since(mark)
            .iter()
            .any(|message| message.text.contains(UNSOLVED))
    }) {
        return;
    }
    pump(300);
    let told: Vec<String> = harness_support::messages_since(mark)
        .into_iter()
        .filter(|message| message.text.contains(UNSOLVED))
        .map(|message| message.text)
        .collect();
    ctx.expect(
        fault.reached()
            && told.len() == 1
            && told[0].ends_with("Nothing was written; save again.")
            && !target.exists(),
        "refused-solve-save",
        format!("the refused Save said {told:?}"),
    );
    ctx.expect_message(mark, "error", "The design could not be solved");
    harness_support::clear_picker_answers();

    // The refused worker never started, so the next request asks for its thread again.
    let raw = ui.global::<RawTextModel>();
    let mark = harness_support::message_mark();
    let fault = harness_support::refuse_next_thread("editor-solve");
    // A worker of the pictures may have filed the masts of this design meanwhile, and Edit as
    // Text would then ask for no solve at all.
    harness_support::forget_picture_solve();
    raw.invoke_open();
    if !ctx.wait_for("Edit as Text shows the reason", STEP_BOUND, || {
        !raw.get_load_error().is_empty()
    }) {
        return;
    }
    pump(300);
    ctx.expect(
        fault.reached()
            && raw.get_load_error().contains(UNSOLVED)
            && harness_support::messages_since(mark).is_empty(),
        "refused-solve-text",
        "the dialog of Edit as Text does not speak alone",
    );
    raw.invoke_close();
    save_after_the_refusal(ctx, &ui, &target);
}

/// With no fault the wired lane solves once more and the Save As writes a finished design.
fn save_after_the_refusal(ctx: &mut Ctx<'_>, ui: &MainWindow, target: &Path) {
    let before = harness_support::solve_entries().write_time;
    harness_support::clear_picker_answers();
    harness_support::queue_picker_path(target.to_path_buf());
    ui.global::<EditorModel>().invoke_save_native_as();
    if !ctx.wait_for("the Save without the fault writes the file", STEP_BOUND, || {
        target.exists()
    }) {
        return;
    }
    pump(300);
    let solves = harness_support::solve_entries().write_time - before;
    let draft = fs::read_to_string(target)
        .ok()
        .and_then(|text| design_from_str(&text).ok())
        .map(|loaded| loaded.draft);
    ctx.expect(
        solves == 1 && draft == Some(false),
        "save-after-refused-solve",
        format!("{solves} write-time solves, draft {draft:?}"),
    );
    harness_support::clear_picker_answers();
}

/// The recovery files that lie beside the settings file.
fn recovery_files() -> Vec<PathBuf> {
    let Some(folder) = harness_support::settings_path()
        .parent()
        .map(Path::to_path_buf)
    else {
        return Vec::new();
    };
    fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.to_string_lossy().ends_with(".autosave.psdd"))
        .collect()
}

/// The look for a vanished recovery file with its thread refused: the snapshot stays and
/// nothing is said.
fn recovery_check_refused(ctx: &mut Ctx<'_>) {
    if let Err(why) = duplicate_first_tier(ctx.app) {
        ctx.expect(false, "duplicate-tier", why);
        return;
    }
    pump(121_000);
    if !ctx.wait_for("the autosave writes a recovery file", STEP_BOUND, || {
        !recovery_files().is_empty()
    }) {
        return;
    }
    pump(300);
    let before = recovery_files();
    let mark = harness_support::message_mark();
    let fault = harness_support::refuse_next_thread("recovery-check");
    pump(121_000);
    // The tick reads the materials' revision on a worker first; the look comes after its answer.
    ctx.wait_for("the look for the recovery file starts", STEP_BOUND, || {
        fault.reached()
    });
    pump(300);
    ctx.expect(
        fault.reached(),
        "refused-recovery-check",
        "no look for the recovery file was started",
    );
    ctx.expect(
        recovery_files() == before && harness_support::messages_since(mark).is_empty(),
        "refused-recovery-check",
        "the recovery file is gone or a message was shown",
    );
}

fn editor_actions_refused(ctx: &mut Ctx<'_>, ui: &MainWindow, saved: &Path) {
    let editor = ui.global::<EditorModel>();
    refused_export(
        ctx,
        "file-dialog",
        &format!("never.{DESIGN_EXTENSION}"),
        "The file dialog could not be opened: ",
        || editor.invoke_save_native_as(),
    );
    harness_support::queue_picker_path(saved);
    let not_opened = format!(
        "'{}' could not be opened: the worker thread could not be created (",
        saved.file_name().unwrap_or_default().to_string_lossy()
    );
    refused(ctx, "open-read", &not_opened, || editor.invoke_open_native());
    harness_support::clear_picker_answers();
    refused_export(
        ctx,
        "destination-check",
        "no-check.asc",
        "The destination could not be checked",
        || editor.invoke_export_asc(),
    );
    let exported = "Could not start the export (";
    refused_export(ctx, "source-stamp", "no-stamp.asc", exported, || {
        editor.invoke_export_asc();
    });
    refused_export(
        ctx,
        "export-schedule",
        "no-schedule.asc",
        exported,
        || {
            editor.invoke_export_asc();
        },
    );
    refused_export(
        ctx,
        "export-diagram",
        "no-diagram.png",
        exported,
        || {
            editor.invoke_export_diagram();
        },
    );
    refused_export(ctx, "export-sheet", "no-sheet.html", exported, || {
        editor.invoke_export_cutting_sheet();
    });
}

/// The Library's exports of the saved row: the `.gcs` is built, the `.asc` is the stored
/// attachment.
fn library_actions_refused(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let library = ui.global::<LibraryModel>();
    for name in [
        "library-export-read",
        "library-export-check",
        "library-export",
    ] {
        let sentence = "The design could not be exported: the worker thread could not be created (";
        refused_export(ctx, name, "no-library.gcs", sentence, || {
            library.invoke_export_gcs();
        });
    }
    for (name, sentence) in [
        ("library-attachment-check", "The export could not start"),
        (
            "library-attachment-export",
            "The file could not be exported",
        ),
    ] {
        refused_export(ctx, name, "no-attachment.asc", sentence, || {
            library.invoke_export_asc();
        });
    }
}
