//! The Preview Backdrop choice (`SettingsModel.thumbnail_backdrop_selected`): the tray
//! catalogue previews render on, shown in Render & Output and in the preview offer.

use super::offer_quality::OfferRecount;
use crate::{
    MainWindow, SettingsModel,
    bridge::preview_render::set_thumbnail_backdrop,
    gui::optics::draft_session::DraftSession,
    settings::{
        SettingsPersister,
        model::{Backdrop, offered_thumbnail_backdrop},
    },
};
use slint::ComponentHandle;
use std::{rc::Rc, sync::Arc};

/// Shows `backdrop` as the chosen one and draws every later preview on it. A backdrop the
/// pictures do not offer is taken as the default ([`offered_thumbnail_backdrop`]).
pub(in crate::gui) fn apply_thumbnail_backdrop(ui: &MainWindow, backdrop: Backdrop) {
    let backdrop = offered_thumbnail_backdrop(backdrop);
    ui.global::<SettingsModel>()
        .set_thumbnail_backdrop_index(backdrop.index());
    set_thumbnail_backdrop(backdrop);
}

/// Draws the open pictures again that stand on the Preview Backdrop.
pub(in crate::gui) fn redraw_on_new_backdrop(drafts: &DraftSession) {
    crate::gui::editor::compare_backdrop_changed();
    crate::gui::color_pattern::backdrop_changed(drafts);
}

/// Wires the pills: a pick is saved, applied, makes an open offer count again and calls
/// `redraw` for the open pictures.
pub(super) fn setup_thumbnail_backdrop(
    ui: &MainWindow,
    settings_store: &Arc<SettingsPersister>,
    recount: &Rc<OfferRecount>,
    redraw: impl Fn() + 'static,
) {
    let store = Arc::clone(settings_store);
    let recount = Rc::clone(recount);
    let weak = ui.as_weak();
    ui.global::<SettingsModel>()
        .on_thumbnail_backdrop_selected(move |index| {
            let backdrop = offered_thumbnail_backdrop(Backdrop::from_index(index));
            store.update(|file| file.settings.thumbnail_backdrop = backdrop);
            if let Some(ui) = weak.upgrade() {
                apply_thumbnail_backdrop(&ui, backdrop);
            }
            recount.quality_changed();
            redraw();
        });
}

#[cfg(test)]
mod tests {
    use super::{OfferRecount, apply_thumbnail_backdrop, setup_thumbnail_backdrop};
    use crate::{
        MainWindow, SettingsModel,
        bridge::preview_render::PreviewOptics,
        settings::{
            SettingsPersister,
            model::{Backdrop, SettingsFile},
        },
    };
    use pleochroma_cut_ui_units::on_ui_thread;
    use pleochroma_vault::db::sqlite::Database;
    use slint::ComponentHandle;
    use std::{
        cell::Cell,
        rc::Rc,
        sync::{Arc, Mutex},
    };

    /// A pick of the pills calls the redraw once. Grey is picked, the value the program's
    /// store holds already.
    #[test]
    fn picking_a_backdrop_redraws_what_stands_on_it() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window builds");
            let folder = tempfile::tempdir().expect("a folder");
            let store = Arc::new(SettingsPersister::spawn(
                folder.path().join("settings.toml"),
                SettingsFile::default(),
            ));
            let db = Arc::new(Mutex::new(
                Database::new(Some(":memory:")).expect("in-memory database opens"),
            ));
            let recount = OfferRecount::new(&ui, &db, &store);
            let redraws = Rc::new(Cell::new(0));
            let counter = Rc::clone(&redraws);
            setup_thumbnail_backdrop(&ui, &store, &recount, move || {
                counter.set(counter.get() + 1);
            });
            ui.global::<SettingsModel>()
                .invoke_thumbnail_backdrop_selected(1);
            assert_eq!(redraws.get(), 1);
            assert_eq!(ui.global::<SettingsModel>().get_thumbnail_backdrop_index(), 1);
            assert_eq!(
                store.snapshot().settings.thumbnail_backdrop,
                Backdrop::Grey
            );
        });
    }

    /// Index 0, As Lit, is neither stored nor shown. Both calls end in Grey, the value the
    /// program's store holds already.
    #[test]
    fn a_pick_never_stores_a_backdrop_the_screen_does_not_offer() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window builds");
            let folder = tempfile::tempdir().expect("a folder");
            let store = Arc::new(SettingsPersister::spawn(
                folder.path().join("settings.toml"),
                SettingsFile::default(),
            ));
            let db = Arc::new(Mutex::new(
                Database::new(Some(":memory:")).expect("in-memory database opens"),
            ));
            let recount = OfferRecount::new(&ui, &db, &store);
            setup_thumbnail_backdrop(&ui, &store, &recount, || {});
            let check = || {
                assert_eq!(
                    store.snapshot().settings.thumbnail_backdrop,
                    Backdrop::Grey
                );
                assert_eq!(ui.global::<SettingsModel>().get_thumbnail_backdrop_index(), 1);
                assert_eq!(PreviewOptics::current().backdrop(), Backdrop::Grey);
            };
            ui.global::<SettingsModel>()
                .invoke_thumbnail_backdrop_selected(0);
            check();
            apply_thumbnail_backdrop(&ui, Backdrop::AsLit);
            check();
        });
    }

    /// Applying a backdrop marks its pill. Only Grey is applied: the renderer's value is shared
    /// with the tests that run beside this one, and Grey is what it holds already.
    #[test]
    fn applying_a_backdrop_shows_it_in_the_window() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window builds");
            ui.global::<SettingsModel>().set_thumbnail_backdrop_index(3);
            apply_thumbnail_backdrop(&ui, Backdrop::Grey);
            assert_eq!(ui.global::<SettingsModel>().get_thumbnail_backdrop_index(), 1);
            assert_eq!(PreviewOptics::current().backdrop(), Backdrop::Grey);
        });
    }
}
