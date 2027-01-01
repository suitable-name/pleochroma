//! The "Remote Lanes for Batches" spin box in the remote coordinator panel.
//!
//! It sets how many pictures a preview batch, and how many designs a tilt or RI range batch,
//! keeps on the coordinator at once (`remote_worker_dialog.slint`), persisted as
//! `AppSettings::remote_batch_lanes`.
//!
//! The sibling "Pictures per Preview Request" spin box persists
//! `AppSettings::remote_preview_batch_size` the same way.
//!
//! All three batches read the number fresh from the settings snapshot each time one starts
//! (`gui::batch::preview::wiring`, `gui::batch::tilt::wiring`,
//! `gui::batch::ri_range::wiring`), so a change takes effect on the next batch of pictures or
//! designs and never touches one already running.

use crate::{MainWindow, RemoteWorkerModel, settings::SettingsPersister};
use slint::ComponentHandle;
use std::sync::Arc;

/// A stored `u32` setting as the `int` of a spin box, saturating (the stored values are
/// limited to small counts, so this never actually saturates).
fn spin_box_value(value: u32) -> i32 {
    i32::try_from(value).unwrap_or(i32::MAX)
}

/// Shows the saved lane count in the spin box and persists every change the user makes.
///
/// The count is limited to `1..=32` by `AppSettings::set_remote_batch_lanes`; the stored
/// value is written back to the spin box so it can never show a count the batches would
/// not use. Called once, at startup.
pub fn setup_remote_batch_lanes(ui: &MainWindow, settings_store: &Arc<SettingsPersister>) {
    ui.global::<RemoteWorkerModel>()
        .set_remote_batch_lanes(spin_box_value(
            settings_store.snapshot().settings.remote_batch_lanes,
        ));

    ui.global::<RemoteWorkerModel>()
        .set_remote_preview_batch_size(spin_box_value(
            settings_store.snapshot().settings.remote_preview_batch_size,
        ));
    let size_store = Arc::clone(settings_store);
    let size_ui_weak = ui.as_weak();
    ui.global::<RemoteWorkerModel>()
        .on_remote_preview_batch_size_changed(move |size: i32| {
            size_store.update(|s| {
                s.settings
                    .set_remote_preview_batch_size(size.max(1).cast_unsigned());
            });
            let stored = spin_box_value(size_store.snapshot().settings.remote_preview_batch_size);
            if let Some(ui) = size_ui_weak.upgrade()
                && ui
                    .global::<RemoteWorkerModel>()
                    .get_remote_preview_batch_size()
                    != stored
            {
                ui.global::<RemoteWorkerModel>()
                    .set_remote_preview_batch_size(stored);
            }
        });

    ui.global::<RemoteWorkerModel>()
        .set_remote_batch_lanes_chosen(
            settings_store
                .snapshot()
                .settings
                .remote_flags
                .remote_batch_lanes_user_set,
        );

    let automatic_store = Arc::clone(settings_store);
    let automatic_ui_weak = ui.as_weak();
    ui.global::<RemoteWorkerModel>()
        .on_remote_batch_lanes_automatic(move || {
            automatic_store.update(|s| s.settings.clear_remote_batch_lanes());
            if let Some(ui) = automatic_ui_weak.upgrade() {
                show_lanes(&ui, &automatic_store);
            }
        });

    let settings_store = Arc::clone(settings_store);
    let ui_weak = ui.as_weak();
    ui.global::<RemoteWorkerModel>()
        .on_remote_batch_lanes_changed(move |lanes: i32| {
            // A spin box never goes below its own minimum; `max(1)` keeps a stray
            // negative from wrapping into a huge unsigned count before the limit runs.
            settings_store.update(|s| {
                s.settings
                    .set_remote_batch_lanes(lanes.max(1).cast_unsigned());
            });
            if let Some(ui) = ui_weak.upgrade() {
                show_lanes(&ui, &settings_store);
            }
        });
}

/// Writes the stored lane count and whether the cutter chose it back to the dialog.
fn show_lanes(ui: &MainWindow, settings_store: &SettingsPersister) {
    let snapshot = settings_store.snapshot();
    let model = ui.global::<RemoteWorkerModel>();
    let stored = spin_box_value(snapshot.settings.remote_batch_lanes);
    if model.get_remote_batch_lanes() != stored {
        model.set_remote_batch_lanes(stored);
    }
    model.set_remote_batch_lanes_chosen(
        snapshot.settings.remote_flags.remote_batch_lanes_user_set,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::model::{DEFAULT_REMOTE_BATCH_LANES, SettingsFile};

    /// Choosing a count marks it as chosen, also when it is the usual number, and "Automatic"
    /// takes the choice back.
    #[test]
    fn an_automatic_lane_count_forgets_the_choice() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let folder = tempfile::TempDir::new().expect("a temporary folder");
            let store = Arc::new(SettingsPersister::spawn(
                folder.path().join("settings.toml"),
                SettingsFile::default(),
            ));
            let ui = MainWindow::new().expect("the window is built");
            setup_remote_batch_lanes(&ui, &store);
            let model = ui.global::<RemoteWorkerModel>();
            assert!(!model.get_remote_batch_lanes_chosen());

            model.invoke_remote_batch_lanes_changed(4);
            assert!(model.get_remote_batch_lanes_chosen());

            model.invoke_remote_batch_lanes_automatic();
            assert!(!model.get_remote_batch_lanes_chosen());
            let stored = store.snapshot();
            assert_eq!(stored.settings.remote_batch_lanes, DEFAULT_REMOTE_BATCH_LANES);
            assert!(!stored.settings.remote_flags.remote_batch_lanes_user_set);
            assert_eq!(model.get_remote_batch_lanes(), 4);
        });
    }
}
