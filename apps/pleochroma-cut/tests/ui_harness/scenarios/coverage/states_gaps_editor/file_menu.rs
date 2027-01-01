//! The items of the editor's File menu, each checked by what it changes.

use super::super::{
    super::dialogs,
    overlay_states::{Base, edit_tab, open_with},
    overlays,
    setups::wait_editor_design,
};
use crate::support::{Ctx, app::pump, driving, effects::Credit, reach};
use pleochroma_cut::{
    EditorModel, LibraryModel,
    harness_effects::judges::{
        files::{OpenDesign, SavedNow, load_problem, save_problem},
        states::other_entry,
    },
    harness_routes::control::Control,
    harness_support,
};
use slint::{ComponentHandle, Model};
use std::time::Duration;

/// The library entry the piece loads, as it was when it was opened.
struct Picked {
    id: i32,
    title: String,
    stored: Option<String>,
}

/// Presses the File menu's items one after the other and checks what each one changes: Load
/// Selected brings the stored design back over an edited one, New Design... opens its dialog,
/// Open... asks for a file, Save writes the file and clears the unsaved mark, Export Edited
/// .asc... writes its file.
pub(super) fn file_menu_items(ctx: &mut Ctx<'_>) {
    if let Err(message) =
        overlays::launch_base(&mut *ctx.app, ctx.profile, &ctx.seed, Base::Library)
    {
        ctx.report
            .add_simple("-", "launch", format!("file menu: cannot start: {message}"));
        return;
    }
    edit_tab(ctx.app);
    let Some(picked) = select_distinct_entry(ctx) else {
        return;
    };
    edit_tab(ctx.app);
    if !load_selected_brings_the_stored_design_back(ctx, &picked) {
        return;
    }
    new_design_item(ctx);
    open_item(ctx);
    save_item(ctx);
    export_asc_item(ctx);
}

/// Opens the editor's File menu and presses `label`'s item; the caller ends the credit after its
/// check. A missing menu or item is a finding.
fn file_item(ctx: &mut Ctx<'_>, label: &str) -> Option<Credit> {
    let pressed = open_with(ctx.app, Control::named("File"), label)
        .and_then(|()| driving::press(ctx.app, Control::named(label)));
    match pressed {
        Ok(credit) => Some(credit),
        Err(why) => {
            ctx.expect(false, "file-menu-item", format!("{label:?}: {why}"));
            None
        }
    }
}

/// Selects a library entry other than the open design's (a distinct id and a distinct title) and
/// lets its design open. `None` (with a finding) when the fixture library has no such entry.
fn select_distinct_entry(ctx: &mut Ctx<'_>) -> Option<Picked> {
    let ui = ctx.app.ui().clone_strong();
    let (library, editor) = (ui.global::<LibraryModel>(), ui.global::<EditorModel>());
    let open_title = editor.get_design_title().to_string();
    let selected = library.get_selected_entry_id();
    let list = library.get_diagram_list();
    let rows: Vec<(i32, String)> = list
        .iter()
        .map(|row| (row.id, row.title.to_string()))
        .collect();
    let place = match other_entry(&rows, selected, &open_title) {
        Ok(place) => place,
        Err(why) => {
            ctx.expect(false, "file-menu-load-selected-identity", why);
            return None;
        }
    };
    let other = list.row_data(place)?;
    library.invoke_select_diagram(other.id);
    let chosen = ctx.wait_for(
        "the picked library entry is selected",
        Duration::from_secs(5),
        || library.get_selected_entry_id() == other.id,
    ) && ctx.wait_for(
        "the picked library design is the open one",
        Duration::from_secs(15),
        || editor.get_design_title() == other.title,
    );
    if !chosen {
        return None;
    }
    if let Err(why) = wait_editor_design(&ui) {
        ctx.expect(false, "file-menu-load-selected-identity", why);
        return None;
    }
    Some(Picked {
        id: other.id,
        title: other.title.to_string(),
        stored: harness_support::editor_design_dump(),
    })
}

/// Why the open design is not the stored one of `picked`; `None` when it is.
fn load_left(ctx: &Ctx<'_>, picked: &Picked) -> Option<String> {
    let ui = ctx.app.ui();
    let editor = ui.global::<EditorModel>();
    let dump = harness_support::editor_design_dump();
    let title = editor.get_design_title();
    load_problem(
        &OpenDesign {
            dirty: editor.get_is_dirty(),
            dump: dump.as_deref(),
            title: &title,
            selected: ui.global::<LibraryModel>().get_selected_entry_id(),
        },
        &OpenDesign {
            dirty: false,
            dump: picked.stored.as_deref(),
            title: &picked.title,
            selected: picked.id,
        },
    )
}

/// Edits the opened design, runs Load Selected, discards the changes and expects the stored design
/// back. `false` (with a finding) when a step failed.
fn load_selected_brings_the_stored_design_back(ctx: &mut Ctx<'_>, picked: &Picked) -> bool {
    if !dialogs::edit_design(ctx) {
        return false;
    }
    let Some(item) = file_item(ctx, "Load Selected") else {
        return false;
    };
    let ui = ctx.app.ui().clone_strong();
    let asked = ctx.wait_for(
        "Load Selected asks about the changes",
        Duration::from_secs(5),
        || ui.global::<EditorModel>().get_unsaved_dialog_open(),
    );
    if !asked {
        item.judge(false);
        return false;
    }
    let discard = match driving::press(
        ctx.app,
        Control::named("Discard").inside_component("ConfirmActionDialog"),
    ) {
        Ok(credit) => credit,
        Err(why) => {
            item.judge(false);
            ctx.expect(false, "file-menu-load-selected", why);
            return false;
        }
    };
    let back = reach("the stored design is back", Duration::from_secs(15), || {
        load_left(ctx, picked).is_none()
    })
    .is_ok();
    if let Some(problem) = load_left(ctx, picked) {
        ctx.expect(false, "file-menu-load-selected", problem);
    }
    item.judge(back);
    discard.judge(back);
    ctx.check_health("File > Load Selected");
    back
}

/// New Design... opens its dialog, which is closed again.
fn new_design_item(ctx: &mut Ctx<'_>) {
    if let Some(item) = file_item(ctx, "New Design...") {
        let opened = ctx.app.ui().global::<EditorModel>().get_new_dialog_open();
        ctx.expect(
            opened,
            "file-menu-new-design",
            "New Design... did not open the New Design dialog",
        );
        item.judge(opened);
        ctx.app
            .ui()
            .global::<EditorModel>()
            .set_new_dialog_open(false);
        pump(200);
    }
    ctx.check_health("File > New Design...");
}

/// Open... asks for a file (answered with a cancel); the design is clean, so no question comes
/// and the design stays as it was.
fn open_item(ctx: &mut Ctx<'_>) {
    harness_support::queue_picker_cancel();
    let before = harness_support::pending_picker_answers();
    let dump = harness_support::editor_design_dump();
    if let Some(item) = file_item(ctx, "Open") {
        let asked = ctx.wait_for("Open... asks for a file", Duration::from_secs(5), || {
            harness_support::pending_picker_answers() < before
        });
        let question = ctx.app.ui().global::<EditorModel>().get_unsaved_dialog_open();
        ctx.expect(
            !question,
            "file-menu-open",
            "Open... asks about unsaved changes over a clean design",
        );
        let unchanged = harness_support::editor_design_dump() == dump;
        ctx.expect(
            unchanged,
            "file-menu-open",
            "the design changed after a cancelled Open...",
        );
        item.judge(asked && !question && unchanged);
    }
    harness_support::clear_picker_answers();
    ctx.check_health("File > Open...");
}

/// Save writes an edited design to the file the dialog answers with: a library design has no
/// file of its own yet.
fn save_item(ctx: &mut Ctx<'_>) {
    if !dialogs::edit_design(ctx) {
        return;
    }
    let saved = ctx.scratch_file("harness_file_menu.psdd");
    // A file left over from an earlier run would satisfy the check.
    if saved.exists()
        && let Err(error) = std::fs::remove_file(&saved)
    {
        ctx.expect(false, "file-menu-save", error.to_string());
        return;
    }
    harness_support::queue_picker_path(saved.clone());
    if let Some(item) = file_item(ctx, "Save") {
        let ui = ctx.app.ui().clone_strong();
        let wanted = saved.to_string_lossy().into_owned();
        let left = || {
            let editor = ui.global::<EditorModel>();
            let path = editor.get_last_saved_path();
            save_problem(
                &SavedNow {
                    path: &path,
                    bytes: std::fs::metadata(&saved).map_or(0, |meta| meta.len()),
                    dirty: editor.get_is_dirty(),
                },
                &wanted,
            )
        };
        let written = reach("Save writes the design", Duration::from_secs(15), || {
            left().is_none()
        })
        .is_ok();
        if let Some(problem) = left() {
            ctx.expect(false, "file-menu-save", problem);
        }
        item.judge(written);
    }
    harness_support::clear_picker_answers();
    ctx.check_health("File > Save");
}

/// Export Edited .asc gets a path and must write a non-empty file there.
fn export_asc_item(ctx: &mut Ctx<'_>) {
    let exported = ctx.scratch_file("harness_file_menu.asc");
    if exported.exists()
        && let Err(error) = std::fs::remove_file(&exported)
    {
        ctx.expect(false, "file-menu-export-asc", error.to_string());
        return;
    }
    harness_support::queue_picker_path(exported.clone());
    harness_support::queue_picker_cancel();
    if let Some(item) = file_item(ctx, "Export Edited .asc") {
        let written = ctx.wait_for(
            "Export Edited .asc writes its file",
            Duration::from_secs(10),
            || std::fs::metadata(&exported).is_ok_and(|meta| meta.len() > 0),
        );
        item.judge(written);
    }
    harness_support::clear_picker_answers();
    ctx.check_health("File > Export Edited .asc...");
}
