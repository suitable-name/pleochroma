//! Persistent thumbnail controls, used by Preferences and the preview batch dialog.

use super::{
    offer_quality::OfferRecount,
    thumbnail_backdrop::{redraw_on_new_backdrop, setup_thumbnail_backdrop},
};
use crate::{
    MainWindow, SettingsModel,
    gui::optics::draft_session::DraftSession,
    settings::{
        SettingsPersister,
        model::{PREVIEW_SAMPLES_RANGE, PREVIEW_SIZE_RANGE},
    },
};
use pleochroma_vault::db::sqlite::Database;
use slint::ComponentHandle;
use std::{
    rc::Rc,
    sync::{Arc, Mutex},
};

fn preview_value(value: i32, range: (u32, u32)) -> u16 {
    let clamped = u32::try_from(value)
        .unwrap_or_default()
        .clamp(range.0, range.1);
    u16::try_from(clamped).unwrap_or(u16::MAX)
}

pub(super) fn setup(
    ui: &MainWindow,
    db: &Arc<Mutex<Database>>,
    settings_store: &Arc<SettingsPersister>,
    drafts: &DraftSession,
) {
    // The preview size and samples are plain settings writes. They affect only the next
    // batch's `PreviewJob`, never the live viewport.
    //
    // The same two callbacks serve the confirm step's "Picture Quality" sliders
    // (`preview_batch_dialog.slint`); after storing a value they ask an open offer to count
    // again (`offer_quality`).
    let recount = OfferRecount::new(ui, db, settings_store);
    let settings_store_size = Arc::clone(settings_store);
    let recount_size = Rc::clone(&recount);
    let size_ui = ui.as_weak();
    ui.global::<SettingsModel>()
        .on_preview_size_changed(move |size| {
            let size = preview_value(size, PREVIEW_SIZE_RANGE);
            settings_store_size.update(|s| s.settings.preview_size = u32::from(size));
            if let Some(ui) = size_ui.upgrade() {
                ui.global::<SettingsModel>()
                    .set_preview_size_val(f32::from(size));
            }
            recount_size.quality_changed();
        });
    let renderer_store = Arc::clone(settings_store);
    let renderer_recount = Rc::clone(&recount);
    let renderer_ui = ui.as_weak();
    ui.global::<SettingsModel>()
        .set_thumbnail_renderer_index(i32::from(
            settings_store
                .snapshot()
                .settings
                .thumbnail_renderer
                .index(),
        ));
    ui.global::<SettingsModel>()
        .on_thumbnail_renderer_selected(move |index| {
            let renderer = pleochroma::renderer::engine::RenderEngine::from_index(
                u8::try_from(index).unwrap_or_default(),
            );
            renderer_store.update(|file| file.settings.thumbnail_renderer = renderer);
            if let Some(ui) = renderer_ui.upgrade() {
                ui.global::<SettingsModel>()
                    .set_thumbnail_renderer_index(i32::from(renderer.index()));
            }
            renderer_recount.quality_changed();
        });
    let drafts = drafts.clone();
    setup_thumbnail_backdrop(ui, settings_store, &recount, move || {
        redraw_on_new_backdrop(&drafts);
    });
    let settings_store_spp = Arc::clone(settings_store);
    let spp_ui = ui.as_weak();
    ui.global::<SettingsModel>()
        .on_preview_spp_changed(move |spp| {
            let spp = preview_value(spp, PREVIEW_SAMPLES_RANGE);
            settings_store_spp.update(|s| s.settings.preview_spp = u32::from(spp));
            if let Some(ui) = spp_ui.upgrade() {
                ui.global::<SettingsModel>()
                    .set_preview_spp_val(f32::from(spp));
            }
            recount.quality_changed();
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_values_use_the_same_bounds_as_the_picker() {
        assert_eq!(preview_value(i32::MIN, PREVIEW_SIZE_RANGE), 96);
        assert_eq!(preview_value(i32::MAX, PREVIEW_SIZE_RANGE), 256);
        assert_eq!(preview_value(143, PREVIEW_SIZE_RANGE), 143);
        assert_eq!(preview_value(0, PREVIEW_SAMPLES_RANGE), 32);
        assert_eq!(preview_value(i32::MAX, PREVIEW_SAMPLES_RANGE), 512);
        assert_eq!(preview_value(79, PREVIEW_SAMPLES_RANGE), 79);
    }
}
