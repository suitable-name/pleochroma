//! Scenarios: the file dialogs and the files named at the start.

use super::{
    super::{
        Scenario,
        editor::{
            Card, duplicate_first_tier, expect_template_replacement, show_edit_tab, shown_design,
            template_design, tier_count, tier_signature,
        },
        existing_install,
    },
    expect_design_file, save_as,
};
use crate::support::{Ctx, app::pump, library_designs};
use pleochroma_cut::{
    EditorModel, ExportModel, LibraryModel, RemoteWorkerModel, RoughPlanModel, ViewportModel,
    harness_support,
};
use pleochroma_formats::native::design::DESIGN_EXTENSION;
use slint::{ComponentHandle, Model};
use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

mod folders;
mod recent_card;
mod saving_twice;
mod start_up;

const ALREADY_OPEN: &str = "A file dialog is already open. Answer it first.";
const BOUND: Duration = Duration::from_secs(20);

/// The scenarios of this file.
pub(super) fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "a_design_named_at_the_start_opens_in_the_first_turn",
            seed: existing_install,
            run: start_up::a_design_named_at_the_start_opens_in_the_first_turn,
        },
        Scenario {
            name: "a_second_file_dialog_is_refused_until_the_first_is_answered",
            seed: existing_install,
            run: a_second_file_dialog_is_refused_until_the_first_is_answered,
        },
        Scenario {
            name: "the_close_hands_the_open_file_to_the_restart",
            seed: existing_install,
            run: the_close_hands_the_open_file_to_the_restart,
        },
        Scenario {
            name: "browse_asks_no_disk_on_the_window_thread",
            seed: existing_install,
            run: browse_asks_no_disk_on_the_window_thread,
        },
        Scenario {
            name: "nothing_is_saved_or_exported_without_a_design",
            seed: existing_install,
            run: nothing_is_saved_or_exported_without_a_design,
        },
        Scenario {
            name: "a_reopened_file_saves_into_its_library_entry",
            seed: existing_install,
            run: a_reopened_file_saves_into_its_library_entry,
        },
        Scenario {
            name: "a_save_as_to_a_drive_without_hard_links_marks_the_design_saved",
            seed: existing_install,
            run: a_save_as_to_a_drive_without_hard_links_marks_the_design_saved,
        },
        Scenario {
            name: "saving_twice_quickly_saves_the_last_edit",
            seed: existing_install,
            run: saving_twice::saving_twice_quickly_saves_the_last_edit,
        },
        Scenario {
            name: "an_export_keeps_the_typed_name",
            seed: existing_install,
            run: an_export_keeps_the_typed_name,
        },
        Scenario {
            name: "an_export_does_not_read_as_saved",
            seed: existing_install,
            run: an_export_does_not_read_as_saved,
        },
        Scenario {
            name: "save_as_writes_what_is_on_screen_when_the_name_is_picked",
            seed: existing_install,
            run: save_as_writes_what_is_on_screen_when_the_name_is_picked,
        },
        Scenario {
            name: "the_start_up_check_is_silent_about_saved_designs",
            seed: existing_install,
            run: start_up::the_start_up_check_is_silent_about_saved_designs,
        },
        Scenario {
            name: "a_folder_that_does_not_answer_does_not_hold_the_window",
            seed: existing_install,
            run: folders::a_folder_that_does_not_answer_does_not_hold_the_window,
        },
        Scenario {
            name: "the_recent_card_in_the_wired_app",
            seed: existing_install,
            run: recent_card::the_recent_card_in_the_wired_app,
        },
    ]
}

/// Save As takes the design when the name is picked: an edit made while the dialog is open is
/// in the file, and another design opened meanwhile is said.
fn save_as_writes_what_is_on_screen_when_the_name_is_picked(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    let path = ctx.scratch_file(&format!("picked-late.{DESIGN_EXTENSION}"));
    harness_support::clear_picker_answers();
    harness_support::queue_picker_path(path.clone());
    let held = harness_support::FILE_DIALOGS.block();
    editor.invoke_save_native_as();
    if !ctx.wait_for("the Save dialog is open", BOUND, || held.waiting() == 1) {
        return;
    }
    if let Err(why) = duplicate_first_tier(ctx.app) {
        ctx.expect(false, "duplicate-tier", why);
        return;
    }
    pump(300);
    let tiers = tier_count(&ui);
    held.release();
    let wanted = path.display().to_string();
    if !ctx.wait_for("the Save As lands", BOUND, || {
        editor.get_last_saved_path().as_str() == wanted
    }) {
        return;
    }
    pump(300);
    let written = fs::read_to_string(&path)
        .ok()
        .and_then(|text| pleochroma_cut_core::native::design_from_str(&text).ok());
    ctx.expect(
        written.is_some_and(|read| read.design.tiers.len() == tiers) && !editor.get_is_dirty(),
        "save-as-screen",
        "the file does not hold the tier added while the dialog was open",
    );

    let other = ctx.scratch_file(&format!("replaced.{DESIGN_EXTENSION}"));
    harness_support::queue_picker_path(other.clone());
    let held = harness_support::FILE_DIALOGS.block();
    editor.invoke_save_native_as();
    if !ctx.wait_for("the Save dialog is open again", BOUND, || {
        held.waiting() == 1
    }) {
        return;
    }
    template_design(ctx, Card::Last);
    let mark = harness_support::message_mark();
    held.release();
    ctx.expect_message(
        mark,
        "warning",
        "Another design was opened while the Save dialog was open. Nothing was saved.",
    );
    pump(300);
    ctx.expect(
        !other.exists(),
        "save-as-replaced",
        "a file was written for a replaced design",
    );
}

/// A dot in a typed name is no extension: the export adds its own.
fn an_export_keeps_the_typed_name(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let typed = ctx.scratch_file("ring v1.5");
    let written = ctx.scratch_file("ring v1.5.asc");
    let cut = ctx.scratch_file("ring v1.asc");
    harness_support::queue_picker_path(typed);
    ctx.app.ui().global::<EditorModel>().invoke_export_asc();
    let target = written;
    ctx.wait_for("the export writes ring v1.5.asc", BOUND, move || {
        target.exists()
    });
    ctx.expect(
        !cut.exists(),
        "typed-name",
        "the typed name was cut at its dot",
    );
}

/// Exports the design to `name` in the scratch folder and waits for the message.
fn export_asc_to(ctx: &mut Ctx<'_>, name: &str) -> PathBuf {
    let path = ctx.scratch_file(name);
    harness_support::queue_picker_path(path.clone());
    let mark = harness_support::message_mark();
    ctx.app.ui().global::<EditorModel>().invoke_export_asc();
    let said = format!("Exported the edited design to {}", path.display());
    ctx.expect_message(mark, "success", &said);
    path
}

/// An export is remembered for Open Exports Folder and never read as a save of the design.
fn an_export_does_not_read_as_saved(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    let exports = ui.global::<ExportModel>();
    let first = export_asc_to(ctx, "unsaved.asc");
    ctx.expect(
        editor.get_last_saved_path().is_empty() && editor.get_is_dirty(),
        "export-is-no-save",
        format!("the last saved path is {:?}", editor.get_last_saved_path()),
    );
    ctx.expect(
        exports.get_last_export_path().as_str() == first.display().to_string(),
        "last-export",
        format!("the last export is {:?}", exports.get_last_export_path()),
    );
    let Some(design) = save_as(ctx, &format!("exported-then-saved.{DESIGN_EXTENSION}")) else {
        return;
    };
    let saved = design.display().to_string();
    ctx.expect(
        editor.get_last_saved_path().as_str() == saved,
        "saved-path",
        format!("the last saved path is {:?}", editor.get_last_saved_path()),
    );
    let second = export_asc_to(ctx, "saved.asc");
    ctx.expect(
        editor.get_last_saved_path().as_str() == saved
            && exports.get_last_export_path().as_str() == second.display().to_string(),
        "export-after-save",
        format!("saved {:?}", editor.get_last_saved_path()),
    );
}

/// On a fresh start every Save and export is refused: nothing is picked, written or remembered.
fn nothing_is_saved_or_exported_without_a_design(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    let target = ctx.scratch_file("no-design.psdd");
    let presses: [(&str, &dyn Fn()); 7] = [
        ("save", &|| editor.invoke_save_native()),
        ("save as", &|| editor.invoke_save_native_as()),
        ("export asc", &|| editor.invoke_export_asc()),
        ("export gcs", &|| editor.invoke_export_gcs()),
        ("cutting sheet", &|| editor.invoke_export_cutting_sheet()),
        ("cutting sheet PDF", &|| {
            editor.invoke_export_cutting_sheet_pdf();
        }),
        ("diagram", &|| editor.invoke_export_diagram()),
    ];
    for (name, press) in presses {
        harness_support::clear_picker_answers();
        harness_support::queue_picker_path(target.clone());
        let mark = harness_support::message_mark();
        press();
        pump(200);
        let told = harness_support::messages_since(mark)
            .iter()
            .any(|message| message.text == "Open or create a design first.");
        ctx.expect(told, "no-design-message", format!("{name} gives no reason"));
        ctx.expect(
            harness_support::pending_picker_answers() == 1,
            "no-design-dialog",
            format!("{name} opened a file dialog"),
        );
    }
    harness_support::clear_picker_answers();
    ctx.expect(!target.exists(), "no-design-file", "a file was written");
    ctx.expect(
        ui.get_recent_native_files().row_count() == 0,
        "no-design-recent",
        "Open Recent is not empty",
    );
}

/// A saved file that is opened again, edited and saved updates the entry of the first Save.
fn a_reopened_file_saves_into_its_library_entry(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    let signature = tier_signature(&ui);
    let Some(path) = save_as(ctx, "own-entry.psdd") else {
        return;
    };
    // The list is read on a worker: wait until it holds what its status line states.
    let library = ui.global::<LibraryModel>();
    ctx.wait_for("the library list settles", Duration::from_secs(15), || {
        library
            .get_status_message()
            .strip_prefix("Library loaded: ")
            .and_then(|rest| rest.split_whitespace().next())
            .and_then(|count| count.parse::<usize>().ok())
            .is_some_and(|count| library.get_diagram_list().row_count() == count)
    });
    pump(300);
    let rows = library.get_diagram_list().row_count();

    if !template_design(ctx, Card::Last) {
        return;
    }
    harness_support::queue_picker_path(path);
    editor.invoke_open_native();
    pump(150);
    if editor.get_unsaved_dialog_open() {
        editor.invoke_unsaved_dialog_discard();
        pump(150);
    }
    if !ctx.wait_for(
        "Open restores the saved tier table",
        Duration::from_secs(15),
        || tier_signature(&ui) == signature,
    ) {
        return;
    }
    let mark = harness_support::message_mark();
    if let Err(why) = duplicate_first_tier(ctx.app) {
        ctx.expect(false, "duplicate-tier", why);
        return;
    }
    editor.invoke_save_native();
    ctx.wait_for("the second Save lands", Duration::from_secs(15), || {
        !editor.get_is_dirty()
    });
    pump(300);
    let messages = harness_support::messages_since(mark);
    ctx.expect(
        messages
            .iter()
            .any(|message| message.text.starts_with("Saved '")),
        "saved-message",
        "the second Save says nothing",
    );
    ctx.expect(
        messages
            .iter()
            .all(|message| !message.text.contains("library was not updated")),
        "own-entry",
        "the second Save left its own library entry alone",
    );
    ctx.expect(
        library.get_diagram_list().row_count() == rows,
        "library-rows",
        "the second Save changed the number of library entries",
    );
    ctx.expect(
        harness_support::pending_picker_answers() == 0,
        "picker-consumed",
        "a queued picker answer is left",
    );
}

/// Save As writes a new file on a drive that refuses hard links, and the design is clean.
fn a_save_as_to_a_drive_without_hard_links_marks_the_design_saved(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let file_name = format!("no-links.{DESIGN_EXTENSION}");
    let folder = ctx
        .scratch_file(&file_name)
        .parent()
        .map_or_default(Path::to_path_buf);
    let links = harness_support::refuse_hard_links_in(&folder);
    let Some(path) = save_as(ctx, &file_name) else {
        return;
    };
    expect_design_file(ctx, &path);
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    ctx.expect(
        !editor.get_is_dirty(),
        "clean-after-save",
        "the design is still dirty after Save As",
    );
    ctx.expect(
        editor.get_last_saved_path().as_str() == path.display().to_string(),
        "saved-path",
        format!("the last saved path is {:?}", editor.get_last_saved_path()),
    );
    ctx.expect(
        links.refused() > 0,
        "links-refused",
        "Save As made its own hard link instead of asking the shared writer",
    );
}

/// One dialog at a time: a held Open refuses a second Open and the planner's import, in the
/// window that asked, and the held one still lands; a refused dialog thread is told in the
/// planner.
fn a_second_file_dialog_is_refused_until_the_first_is_answered(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let Some(path) = save_as(ctx, &format!("held-dialog.{DESIGN_EXTENSION}")) else {
        return;
    };
    let ui = ctx.app.ui().clone_strong();
    let saved = shown_design(&ui);
    // A second saved design, so that Open asks nothing about unsaved changes.
    if !template_design(ctx, Card::Last) {
        return;
    }
    let Some(other) = save_as(ctx, &format!("held-second.{DESIGN_EXTENSION}")) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    if !ctx.expect(
        harness_support::pending_picker_answers() == 0,
        "picker-setup",
        "an older picker reply is queued",
    ) {
        return;
    }
    harness_support::queue_picker_path(path);
    let hold = harness_support::FILE_DIALOGS.block();
    editor.invoke_open_native();
    if !ctx.wait_for("the first file dialog is held", BOUND, || {
        hold.waiting() == 1
    }) {
        return;
    }
    let mark = harness_support::message_mark();
    editor.invoke_open_native();
    ctx.expect_message(mark, "info", ALREADY_OPEN);

    ui.global::<RoughPlanModel>().invoke_open();
    if !ctx.wait_for("the planner opens", BOUND, || {
        harness_support::rough_planner_window().is_some()
    }) {
        return;
    }
    let Some(planner) = harness_support::rough_planner_window() else {
        return;
    };
    let mark = harness_support::message_mark();
    planner.global::<RoughPlanModel>().invoke_import_saved();
    pump(200);
    let told = harness_support::messages_since(mark)
        .iter()
        .any(|message| message.window == "RoughPlannerWindow" && message.text == ALREADY_OPEN);
    ctx.expect(
        told,
        "planner-refusal",
        "the planner does not say that a dialog is open",
    );

    hold.release();
    if !ctx.wait_for("the first Open lands", BOUND, || {
        shown_design(&ui) == saved && harness_support::pending_picker_answers() == 0
    }) {
        return;
    }

    if retry_planner_dialog(ctx, &ui, &planner) {
        held_retry_opens_other_design(ctx, &ui, &other);
    }
}

fn retry_planner_dialog(
    ctx: &mut Ctx<'_>,
    ui: &pleochroma_cut::MainWindow,
    planner: &pleochroma_cut::RoughPlannerWindow,
) -> bool {
    let model = planner.global::<RoughPlanModel>();
    let prior = harness_support::editor_design_dump();
    let plans = model.get_results().row_count();
    let fault = harness_support::refuse_next_thread("file-dialog");
    harness_support::queue_picker_cancel();
    let mark = harness_support::message_mark();
    model.invoke_import_saved();
    let refused = "The file dialog could not be opened: the worker thread could not be created (refused by the UI harness).";
    let told = ctx.wait_for(
        "the planner reports the refused dialog thread",
        BOUND,
        || {
            harness_support::message_after(mark, "error", refused).is_some_and(|message| {
                message.window == "RoughPlannerWindow" && message.text == refused
            })
        },
    );
    let reached = fault.reached();
    let pending = harness_support::pending_picker_answers();
    let intact = ctx.expect(
        reached && pending == 1,
        "planner-thread",
        format!("injected refusal reached {reached}, queued Cancel answers {pending}"),
    );
    if !told || !ctx.expect_message(mark, "error", refused) || !intact {
        return false;
    }
    drop(fault);
    model.invoke_import_saved();
    if !ctx.wait_for("the retried dialog accepts Cancel", BOUND, || {
        harness_support::pending_picker_answers() == 0
    }) {
        return false;
    }
    ctx.expect(
        prior.is_some()
            && harness_support::editor_design_dump() == prior
            && model.get_results().row_count() == plans
            && !ui.global::<EditorModel>().get_is_dirty(),
        "planner-dialog-retry-keeps-data",
        "refusing or cancelling the import changed the open design or the layouts",
    )
}

fn held_retry_opens_other_design(ctx: &mut Ctx<'_>, ui: &pleochroma_cut::MainWindow, other: &Path) {
    const REFUSED: &str = "The file dialog could not be opened: the worker thread could not be created (refused by the UI harness).";
    let before = harness_support::design_revision();
    let receipts = harness_support::opened_designs().len();
    let editor = ui.global::<EditorModel>();
    let gate = harness_support::FILE_DIALOGS.block();
    let fault = harness_support::refuse_next_thread("file-dialog");
    let mark = harness_support::message_mark();
    harness_support::queue_picker_path(other);
    editor.invoke_open_native();
    let told = ctx.wait_for("the held Open reports its thread refusal", BOUND, || {
        harness_support::message_after(mark, "error", REFUSED)
            .is_some_and(|message| message.window == "MainWindow" && message.text == REFUSED)
    });
    let intact = ctx.expect(
        fault.reached()
            && gate.waiting() == 0
            && harness_support::pending_picker_answers() == 1
            && harness_support::opened_designs().len() == receipts,
        "held-dialog-refusal",
        format!(
            "fault reached {}, workers waiting {}, answers pending {}",
            fault.reached(),
            gate.waiting(),
            harness_support::pending_picker_answers()
        ),
    );
    if !told || !ctx.expect_message(mark, "error", REFUSED) || !intact {
        return;
    }
    drop(fault);
    editor.invoke_open_native();
    if !ctx.wait_for(
        "the retry takes the same file and parks the real reply",
        BOUND,
        || {
            gate.waiting() == 1
                && harness_support::pending_picker_answers() == 0
                && harness_support::opened_designs().len() == receipts
                && harness_support::design_revision() == before
        },
    ) {
        return;
    }
    gate.release();
    let chosen = other.display().to_string();
    ctx.wait_for(
        "the held reply opens the exact second design",
        BOUND,
        || {
            gate.waiting() == 0
                && !editor.get_is_dirty()
                && before
                    .zip(harness_support::design_revision())
                    .is_some_and(|((old, _), (new, _))| old != new)
                && harness_support::opened_designs().get(receipts..)
                    == Some(std::slice::from_ref(&chosen))
        },
    );
}

/// A restart opens the design that is open: its design file, else the `.asc` it was opened
/// from, else nothing.
fn the_close_hands_the_open_file_to_the_restart(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let Some(saved) = save_as(ctx, &format!("restart.{DESIGN_EXTENSION}")) else {
        return;
    };
    let read = harness_support::restart_design_file();
    ctx.expect(
        read.as_deref() == Some(saved.as_path()),
        "restart-design-file",
        format!("after Save As a restart would open {read:?}"),
    );

    let designs = library_designs();
    let Some(first) = designs.first() else {
        ctx.expect(false, "import-fixture", "there is no design to open");
        return;
    };
    let source = ctx.scratch_file("restart.asc");
    if let Err(error) = fs::write(&source, &first.asc) {
        ctx.expect(
            false,
            "fixtures",
            format!("cannot write the .asc fixture: {error}"),
        );
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    harness_support::queue_picker_path(source.clone());
    editor.invoke_open_native();
    pump(150);
    if editor.get_unsaved_dialog_open() {
        editor.invoke_unsaved_dialog_discard();
        pump(150);
    }
    ctx.wait_for(
        "a restart would open the .asc file",
        Duration::from_secs(15),
        || harness_support::restart_design_file().as_deref() == Some(source.as_path()),
    );

    if !expect_template_replacement(ctx, Card::Last, "restart-design-file") {
        return;
    }
    let read = harness_support::restart_design_file();
    ctx.expect(
        read.is_none(),
        "restart-design-file",
        format!("after New Design a restart would open {read:?}"),
    );
}

/// Neither "Browse..." of the coordinator form nor "Choose..." of the HDR map row asks the
/// disk in the click.
fn browse_asks_no_disk_on_the_window_thread(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let _ = harness_support::take_window_thread_work();

    harness_support::queue_picker_cancel();
    ui.global::<RemoteWorkerModel>()
        .invoke_pick_cert_dir("//gone/share/certs".into());
    pump(300);
    harness_support::queue_picker_cancel();
    ui.global::<ViewportModel>().invoke_env_map_choose();
    pump(300);

    let work = harness_support::take_window_thread_work();
    ctx.expect(
        work.is_empty(),
        "window-thread-disk",
        format!("asked on the window thread: {work:?}"),
    );
}
