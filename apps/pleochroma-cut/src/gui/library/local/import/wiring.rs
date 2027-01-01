//! Wires the Import dialog's buttons to the [`Importer`] of the window.

use super::{folder_memory::spawn_save_folder_rescan, importer::Importer};
use crate::{
    LibraryModel, MainWindow, bridge::library::source::LibrarySource, gui::pickers::PickerKind,
    settings::SettingsPersister,
};
use pleochroma_vault::db::sqlite::Database;
use slint::ComponentHandle;
use std::{
    rc::Rc,
    sync::{Arc, Mutex},
};

/// Wires up the Import dialog (`import_dialog.slint`'s "Choose File...", "Choose Folder..."
/// and "Cancel") to the one [`Importer`] of the window, which the callbacks keep.
///
/// The folder picker's `recurse` flag is the "Include Subfolders" switch, read when the button
/// is clicked. Cancelling the file dialog does nothing and the dialog stays open.
///
/// Also calls [`spawn_save_folder_rescan`]. It runs once per session because this
/// function is only called once, from `gui::build_main_window`.
///
/// Always writes to the local database, whichever library is being browsed; the list of a
/// remote library is left as it is.
pub fn setup_import_callback(
    ui: &MainWindow,
    db: &Arc<Mutex<Database>>,
    source: &Arc<Mutex<LibrarySource>>,
    settings_store: &Arc<SettingsPersister>,
) {
    let importer = Importer::new(
        ui,
        Arc::clone(db),
        Arc::clone(source),
        Arc::clone(settings_store),
    );
    let model = ui.global::<LibraryModel>();
    let file = Rc::clone(&importer);
    model.on_pick_asc_file(move || file.start(PickerKind::OpenFile, false));
    let folder = Rc::clone(&importer);
    // `recurse` is read when "Choose Folder..." is clicked: the import may start in this
    // same callback, so the switch must already be set.
    model.on_pick_asc_folder(move |recurse| folder.start(PickerKind::PickFolder, recurse));
    model.on_cancel_import(move || importer.cancel());

    spawn_save_folder_rescan(ui.as_weak(), Arc::clone(db), Arc::clone(settings_store));
}


