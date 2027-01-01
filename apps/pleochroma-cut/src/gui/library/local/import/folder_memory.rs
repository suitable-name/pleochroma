//! Remembers where the cutter last imported/saved to, and quietly checks that
//! folder for new `.asc`/`.gem`/`.gcs`/`.psdd` files once per session.

use crate::gui::messages::MessageKind;
use super::confirm::count_pending_collisions;
use crate::{
    LibraryModel, MainWindow,
    gui::{
        show_toast,
        thread_start::{refusal_sentence, start_thread},
    },
    settings::SettingsPersister,
};
use pleochroma_vault::db::sqlite::Database;
use slint::{ComponentHandle, Weak};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

/// The folder of the most recent native save or open, the first entry of
/// `AppSettings::recent_native_files`. `None` when there is no such entry, or its path has
/// no parent directory.
pub(super) fn last_save_folder(settings_store: &Arc<SettingsPersister>) -> Option<PathBuf> {
    settings_store
        .snapshot()
        .settings
        .recent_native_files
        .first()
        .map(PathBuf::from)
        .and_then(|p| p.parent().map(Path::to_path_buf))
}

/// Checks the last save folder once per session for design files not yet in the catalogue.
///
/// If it finds any, it toasts a pointer to the "Choose Folder..." picker. It never imports by
/// itself, because filename collisions must never be resolved silently (see
/// `super::confirm::confirm_collisions_then`). It runs off the UI thread, so startup never waits
/// on catalogue I/O.
pub(super) fn spawn_save_folder_rescan(
    ui_weak: Weak<MainWindow>,
    db: Arc<Mutex<Database>>,
    settings_store: Arc<SettingsPersister>,
) {
    let ui_refused = ui_weak.clone();
    let started = start_thread("save-folder-rescan", move || {
        let Some(folder) = last_save_folder(&settings_store) else {
            return;
        };
        let (collisions, total) = count_pending_collisions(&db, &folder, false);
        let Some(message) = new_files_message(total - collisions) else {
            return;
        };
        let _ = ui_weak.upgrade_in_event_loop(move |ui| {
            show_toast(&ui, &message, MessageKind::Info);
        });
    });
    if let Err(error) = started
        && let Some(ui) = ui_refused.upgrade()
    {
        let what = "Could not check your last save folder for new designs";
        show_toast(&ui, &refusal_sentence(what, &error), MessageKind::Error);
    }
}

/// The message about `new_files` design files of the last save folder that the library lacks;
/// `None` for none.
fn new_files_message(new_files: usize) -> Option<String> {
    match new_files {
        0 => None,
        1 => Some(
            "1 design file in your last save folder is not in the library. Import > Choose \
             Folder... brings it in."
                .to_owned(),
        ),
        count => Some(format!(
            "{count} design files in your last save folder are not in the library. Import > \
             Choose Folder... brings them in."
        )),
    }
}

/// The folder of the last import, as a picker's start folder.
///
/// `None` when nothing was imported yet. It need not exist: the dialog's thread looks.
pub(super) fn last_import_directory(settings_store: &Arc<SettingsPersister>) -> Option<PathBuf> {
    let remembered = settings_store.snapshot().settings.last_import_directory;
    (!remembered.is_empty()).then(|| PathBuf::from(remembered))
}

/// Records where the cutter just imported from, so the next picker opens there.
/// A `None` directory (a path with no parent, which a picked file should never
/// have) leaves the previous value alone rather than clearing it.
pub(super) fn remember_import_directory(
    settings_store: &Arc<SettingsPersister>,
    directory: Option<&Path>,
) {
    let Some(directory) = directory else {
        return;
    };
    let as_string = directory.to_string_lossy().into_owned();
    settings_store.update(|s| s.settings.last_import_directory.clone_from(&as_string));
}

/// Clears the progress readout before a new import, so the last import's finished state
/// does not show while the next one is checked.
pub(super) fn reset_import_progress(ui: &MainWindow) {
    ui.global::<LibraryModel>().set_import_done(0);
    ui.global::<LibraryModel>().set_import_total(0);
    ui.global::<LibraryModel>().set_import_progress(0.0);
}

#[cfg(test)]
mod tests {
    use super::new_files_message;

    #[test]
    fn the_start_up_message_is_right_for_one_and_for_many() {
        assert_eq!(new_files_message(0), None);
        assert_eq!(
            new_files_message(1).as_deref(),
            Some(
                "1 design file in your last save folder is not in the library. Import > Choose \
                 Folder... brings it in."
            )
        );
        assert_eq!(
            new_files_message(3).as_deref(),
            Some(
                "3 design files in your last save folder are not in the library. Import > Choose \
                 Folder... brings them in."
            )
        );
    }
}
