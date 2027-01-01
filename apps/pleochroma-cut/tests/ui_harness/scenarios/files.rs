//! Scenarios: files -- Save As and reopen, a cancelled picker and `.asc` import.
//!
//! File pickers never open: every scenario queues the picker's answer first
//! (`harness_support::queue_picker_path` / `queue_picker_cancel`) and checks afterwards that the
//! queue was consumed. Files are written only below `ctx.scratch_file(..)` and the profile's
//! settings directory.

mod dialogs;
mod export_opens;
mod restore;

use super::{
    Scenario,
    editor::{
        Card, duplicate_first_tier, expect_template_replacement, show_edit_tab, shown_design,
        template_design, tier_count, tier_signature,
    },
    existing_install,
};
use crate::support::{
    Ctx,
    app::{pump, settle, wait_until},
    effects::Credit,
    library_designs,
};
use pleochroma_cut::{EditorModel, LibraryModel, MainWindow, harness_support};
use pleochroma_formats::native::design::{
    DESIGN_EXTENSION, FileKind, detect_kind, detect_kind_of_path,
};
use slint::{ComponentHandle, Model};
use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

/// File names directly inside `dir` (no recursion), empty when it cannot be read.
fn names_in(dir: &Path) -> Vec<String> {
    fs::read_dir(dir).map_or_default(|entries| {
        entries
            .filter_map(Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect()
    })
}

/// Queues `path` for the next picker, runs Save As and waits until the file exists. Records a
/// finding and returns `None` when it never appears.
pub(super) fn save_as(ctx: &mut Ctx<'_>, file_name: &str) -> Option<PathBuf> {
    let path = ctx.scratch_file(file_name);
    // Over a file that is there Save As asks first, which nothing here answers.
    if !ctx.expect(
        !path.exists(),
        "save-target-new",
        format!("{file_name} is there before the Save As that should write it"),
    ) {
        return None;
    }
    harness_support::queue_picker_path(path.clone());
    let credit = Credit::callback("EditorModel.save_native_as");
    ctx.app.ui().global::<EditorModel>().invoke_save_native_as();
    let target = path.clone();
    let written = ctx.wait_for(
        &format!("Save As writes {file_name}"),
        Duration::from_secs(15),
        move || target.exists(),
    );
    // The file appears before the save is finished: the catalogue write-back still runs on the
    // writer thread and the UI tail (`finish_save_native_success`: dirty flag, saved path) lands
    // afterwards. Wait for that tail, or the next step replaces the design under a save that is
    // still in flight and the late tail marks the wrong design.
    let finished = if written {
        let ui = ctx.app.ui().clone_strong();
        let wanted = path.display().to_string();
        let landed = wait_until(Duration::from_secs(15), || {
            ui.global::<EditorModel>().get_last_saved_path().as_str() == wanted
        });
        if !landed {
            report_unfinished_save(ctx, &ui, file_name);
        }
        landed
    } else {
        false
    };
    pump(300);
    credit.judge(finished);
    written.then_some(path)
}

/// The file of a Save As is there, but the window never recorded it. A save among the
/// `holders` is still running; without one it has landed and was dropped (another document,
/// an older order) or failed, which the message then says.
fn report_unfinished_save(ctx: &mut Ctx<'_>, ui: &MainWindow, file_name: &str) {
    let editor = ui.global::<EditorModel>();
    let holders: Vec<&str> = harness_support::live_holders()
        .into_iter()
        .filter(|holder| holder.contains("native_io::save"))
        .collect();
    ctx.expect(
        false,
        "timeout",
        format!(
            "Save As of {file_name} finishes: not reached within 15000 ms; holders {holders:?}, \
             last saved {:?}, dirty {}, write question open {}, message ({}) {:?}, design {:?}",
            editor.get_last_saved_path(),
            editor.get_is_dirty(),
            editor.get_write_confirm_open(),
            ui.get_toast_type(),
            ui.get_toast_message(),
            editor.get_design_label()
        ),
    );
}

/// Expects `path` to hold a design file: its header says so and its name says so.
fn expect_design_file(ctx: &mut Ctx<'_>, path: &Path) {
    let bytes = fs::read(path).unwrap_or_default();
    ctx.expect(
        !bytes.is_empty() && detect_kind(&bytes) == FileKind::Design,
        "saved-file-header",
        format!("{} does not start with the design header", path.display()),
    );
    ctx.expect(
        detect_kind_of_path(path) == FileKind::Design,
        "saved-file-name",
        format!("{} is not named like a design file", path.display()),
    );
}

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    let mut all = vec![
        Scenario {
            name: "save_psdd_and_reopen",
            seed: existing_install,
            run: save_psdd_and_reopen,
        },
        Scenario {
            name: "save_as_writer_blocked_keeps_save_time_design",
            seed: existing_install,
            run: save_as_writer_blocked_keeps_save_time_design,
        },
        Scenario {
            name: "save_cancelled_changes_nothing",
            seed: existing_install,
            run: save_cancelled_changes_nothing,
        },
        Scenario {
            name: "import_asc",
            seed: existing_install,
            run: import_asc,
        },
    ];
    all.extend(export_opens::scenarios());
    let mut start_up = restore::scenarios();
    let later = start_up.split_off(1);
    all.extend(start_up);
    all.extend(dialogs::scenarios());
    all.extend(later);
    all
}

/// Template design -> Save As `a.psdd` -> a different design -> Open `a.psdd`. Proves the file is
/// a design file, and that reopening restores the same tier table and title. The
/// reopened design also keeps its metadata (`shown_design`).
fn save_psdd_and_reopen(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    let tiers = tier_count(&ui);
    let signature = tier_signature(&ui);
    let design_before = shown_design(&ui);
    let title = editor.get_design_title().to_string();
    // Equality of two empty identities proves nothing.
    if !ctx.expect(
        !signature.is_empty() && !title.is_empty() && tiers > 0,
        "document-identity",
        format!("the saved design has no identity: title {title:?}, {tiers} tier(s)"),
    ) {
        return;
    }
    let Some(path) = save_as(ctx, &format!("a.{DESIGN_EXTENSION}")) else {
        return;
    };
    let saved_bytes = fs::read(&path).unwrap_or_default();
    expect_design_file(ctx, &path);
    ctx.expect(
        harness_support::pending_picker_answers() == 0,
        "picker-consumed",
        "Save As did not ask the file picker",
    );
    ctx.expect(
        !editor.get_is_dirty(),
        "clean-after-save",
        "the design is still dirty after Save As",
    );
    ctx.check_health("Save As");

    // Replace the design, then open the file.
    if !expect_template_replacement(ctx, Card::Last, "replacement-differs") {
        return;
    }
    // A replacement that equals the saved design would let the reopen
    // check pass without the file ever being read.
    ctx.expect(
        tier_signature(&ui) != signature,
        "replacement-differs",
        "the replacement design equals the saved one",
    );
    harness_support::queue_picker_path(path.clone());
    let credit = Credit::callback("EditorModel.open_native");
    editor.invoke_open_native();
    pump(150);
    // The replacement design is unsaved, so Open first asks whether to discard it
    // (`setup_open_native_callback`); the picker is asked only after the answer.
    if editor.get_unsaved_dialog_open() {
        editor.invoke_unsaved_dialog_discard();
        pump(150);
    }
    let restored = ctx.wait_for(
        "Open restores the saved tier table",
        Duration::from_secs(15),
        || tier_signature(&ui) == signature,
    );
    if restored {
        ctx.expect(
            shown_design(&ui) == design_before,
            "reopen-metadata",
            "the reopened design lost metadata or extras the saved design had",
        );
    }
    credit.judge(restored);
    pump(300);
    // Replacing the design must not rewrite the originating file, and
    // the reopened design is the saved one, not a dirty edit of it.
    ctx.expect(
        fs::read(&path).unwrap_or_default() == saved_bytes,
        "saved-bytes-unchanged",
        "the saved file changed while the design was replaced and reopened",
    );
    ctx.expect(
        !editor.get_is_dirty(),
        "reopen-clean",
        "the reopened design is dirty",
    );
    ctx.expect(
        tier_count(&ui) == tiers,
        "reopen-tier-count",
        format!("{} tier(s) after Open, saved {tiers}", tier_count(&ui)),
    );
    ctx.expect(
        editor.get_design_title().as_str() == title,
        "reopen-title",
        format!(
            "title {:?} after Open, saved {title:?}",
            editor.get_design_title()
        ),
    );
    ctx.expect(
        harness_support::pending_picker_answers() == 0,
        "picker-consumed",
        "Open did not ask the file picker",
    );
    ctx.check_health("Open");
    ctx.sweep_main_at_sizes("Design place after reopening a saved design");
}

/// Save As with the real writer blocked. The design is edited and then
/// replaced while the writer waits; after the release the file must hold the design as it was
/// when Save As started, and opening it restores exactly that design.
fn save_as_writer_blocked_keeps_save_time_design(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    let signature = tier_signature(&ui);
    let title = editor.get_design_title().to_string();
    if !ctx.expect(
        !signature.is_empty() && !title.is_empty(),
        "document-identity",
        "the design to save has no identity",
    ) {
        return;
    }
    let gate = harness_support::NATIVE_WRITERS.block();
    let path = ctx.scratch_file(&format!("blocked.{DESIGN_EXTENSION}"));
    harness_support::queue_picker_path(path.clone());
    editor.invoke_save_native_as();
    let parked = ctx.wait_for(
        "the Save As writer is parked on the gate",
        Duration::from_secs(15),
        || gate.waiting() == 1,
    );
    if !parked {
        return;
    }
    ctx.expect(
        !path.exists(),
        "writer-blocked-no-file",
        "the file exists although the writer is blocked",
    );
    // Edit, then replace the design, while the writer waits.
    if let Err(why) = duplicate_first_tier(ctx.app) {
        ctx.expect(false, "duplicate-tier", why);
        return;
    }
    pump(200);
    // The edit is unsaved, so Create asks first; the Discard button answers.
    if !expect_template_replacement(ctx, Card::Last, "replacement-differs") {
        return;
    }
    ctx.expect(
        tier_signature(&ui) != signature,
        "replacement-differs",
        "the design was not replaced while the writer was blocked",
    );
    gate.release();
    let target = path.clone();
    if !ctx.wait_for(
        "the released writer writes the file",
        Duration::from_secs(15),
        move || target.exists() && gate.waiting() == 0,
    ) {
        return;
    }
    pump(300);
    expect_design_file(ctx, &path);
    harness_support::queue_picker_path(path.clone());
    editor.invoke_open_native();
    pump(150);
    if editor.get_unsaved_dialog_open() {
        editor.invoke_unsaved_dialog_discard();
        pump(150);
    }
    ctx.wait_for(
        "Open restores the design as it was at Save As",
        Duration::from_secs(15),
        || tier_signature(&ui) == signature,
    );
    pump(300);
    ctx.expect(
        editor.get_design_title().as_str() == title,
        "save-time-title",
        format!(
            "title {:?} after Open, at save time {title:?}",
            editor.get_design_title()
        ),
    );
    ctx.expect(
        harness_support::pending_picker_answers() == 0,
        "picker-consumed",
        "Save As or Open left a picker answer unused",
    );
    ctx.check_health("Save As with a blocked writer");
}

/// A cancelled Save As leaves the design dirty, writes no file and raises no error.
fn save_cancelled_changes_nothing(ctx: &mut Ctx<'_>) {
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
    ctx.expect(
        editor.get_is_dirty(),
        "dirty-before-save",
        "the design is not dirty after adding a tier",
    );
    let probe = ctx.scratch_file(&format!("cancelled.{DESIGN_EXTENSION}"));
    // The scratch directory is shared by the scenarios of the run: only files that appear after
    // the cancelled Save As count (an earlier scenario leaves `a.psdd` there).
    let before = probe.parent().map_or_else(Vec::new, names_in);
    harness_support::queue_picker_cancel();
    editor.invoke_save_native_as();
    // Wait until the picker has consumed the cancel, then pause briefly: "nothing is written"
    // cannot be observed directly.
    ctx.wait_for(
        "the file dialog took the cancel",
        Duration::from_secs(5),
        || harness_support::pending_picker_answers() == 0,
    );
    settle(200);
    let suffix = format!(".{DESIGN_EXTENSION}");
    let written = probe.parent().map_or_else(Vec::new, |dir| {
        names_in(dir)
            .into_iter()
            .filter(|n| n.ends_with(&suffix) && !before.contains(n))
            .collect::<Vec<_>>()
    });
    ctx.expect(
        written.is_empty(),
        "cancelled-save-wrote",
        format!("a cancelled Save As left files behind: {written:?}"),
    );
    ctx.expect(
        editor.get_is_dirty() && editor.get_last_saved_path().is_empty(),
        "cancelled-save-state",
        "a cancelled Save As changed the dirty flag or the last saved path",
    );
    ctx.check_health("cancelled Save As");
}

/// Import of an `.asc` fixture through the picker. Proves a new library row appears.
fn import_asc(ctx: &mut Ctx<'_>) {
    let designs = library_designs();
    let Some(first) = designs.first() else {
        ctx.expect(false, "import-fixture", "there is no design to import");
        return;
    };
    let source = ctx.scratch_file(first.file_name);
    if let Err(e) = fs::write(&source, &first.asc) {
        ctx.expect(
            false,
            "fixtures",
            format!("cannot write the .asc fixture: {e}"),
        );
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let library = ui.global::<LibraryModel>();
    // The start-up list load lands on a worker thread: count the rows only once it has settled
    // (two reads 500 ms of real time apart agree), or the import is compared with a partial list.
    // The start-up load first sets "Library loaded: N ..." and then lists the rows on a second
    // worker: wait for both, so `before` is the library as it stands, not an empty first read.
    if !ctx.wait_for(
        "the library list is settled",
        Duration::from_secs(15),
        || {
            let status = library.get_status_message();
            let listed = status
                .strip_prefix("Library loaded: ")
                .and_then(|rest| rest.split_whitespace().next())
                .and_then(|n| n.parse::<usize>().ok());
            listed.is_some_and(|n| library.get_diagram_list().row_count() == n)
        },
    ) {
        return;
    }
    let mut before = library.get_diagram_list().row_count();
    for _ in 0..20 {
        // The status above has settled; a re-read 100 ms later catches a straggler.
        settle(100);
        pump(50);
        let now = library.get_diagram_list().row_count();
        if now == before {
            break;
        }
        before = now;
    }
    harness_support::queue_picker_path(source);
    let credit = Credit::callback("LibraryModel.pick_asc_file");
    library.invoke_pick_asc_file();
    let listed = ctx.wait_for(
        "the imported design appears in the library",
        Duration::from_secs(15),
        || library.get_diagram_list().row_count() > before,
    );
    credit.judge(listed);
    pump(300);
    ctx.expect(
        library.get_diagram_list().row_count() == before + 1,
        "import-row",
        format!(
            "{} row(s) after the import, {before} before",
            library.get_diagram_list().row_count()
        ),
    );
    ctx.expect(
        harness_support::pending_picker_answers() == 0,
        "picker-consumed",
        "Import did not ask the file picker",
    );
    ctx.check_health("import .asc");
    ctx.sweep_main_at_sizes("library after importing an .asc");
}
