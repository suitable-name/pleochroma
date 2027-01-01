//! The "Start From..." gallery: the tiles of the typical patterns, templates and presets, and
//! their thumbnails.
//!
//! Which entries the sections list, the thumbnails and their cache key are the shared rules of
//! `pleochroma_editor::color_pattern`. A thumbnail is the pattern as picking the tile would make
//! it (with this window's axis and size rule), drawn in this stone's swatches. The session keeps
//! one thumbnail per tile, with the key of what it shows, so a changed color, width or light path
//! draws it again and nothing else does. The missing ones are drawn by the picture worker
//! (`pictures.rs`) and fill their rows when they arrive.

use super::{
    colors::pattern_swatches,
    pictures::{self, PictureJob, TileJob},
    session::Host,
};
use crate::{ColorPatternModel, PatternTile, gui::model_sync::sync_rows};
use pleochroma_editor::color_pattern::{
    gallery::{GallerySource, GalleryTile, gallery},
    thumbs::thumbnail_key,
};
use slint::{ComponentHandle, Image};
use std::{collections::HashMap, sync::Arc};

/// Brings the typical, template and preset lists up to date, keeping the rows that stay.
fn show_lists(model: &ColorPatternModel<'_>, [typical, templates, presets]: [Vec<PatternTile>; 3]) {
    let row_id = |row: &PatternTile| row.id.clone();
    sync_rows(&model.get_typical_tiles(), typical, row_id, |rows| {
        model.set_typical_tiles(rows);
    });
    sync_rows(&model.get_template_tiles(), templates, row_id, |rows| {
        model.set_template_tiles(rows);
    });
    sync_rows(&model.get_preset_tiles(), presets, row_id, |rows| {
        model.set_preset_tiles(rows);
    });
}

/// The row the window draws for `entry`, with its thumbnail `image`.
fn tile_row(entry: &GalleryTile, typical: bool, image: Image) -> PatternTile {
    PatternTile {
        id: entry.id.as_str().into(),
        label: entry.label.as_str().into(),
        image,
        typical,
        key: entry.key.as_str().into(),
        unreadable: entry.unreadable,
        built_in: entry.built_in,
    }
}

/// Fills the gallery's three tile lists (and the typical section's title) from the session.
pub(super) fn push(host: &Host) {
    let Ok(mut guard) = host.session.try_borrow_mut() else {
        return;
    };
    let Some(session) = guard.as_mut() else {
        return;
    };
    let stone = session.swatch_stone();
    let listed = gallery(&GallerySource {
        current: session.core.pattern(),
        material_name: &session.base_material.name,
        stone_width_mm: session.stone_width_mm,
        rank: session.rank,
        own: session.core.own(),
        variants: &session.variants,
        saved_presets: &session.saved_presets,
        unreadable_presets: &session.unreadable_presets,
    });
    let mut keys = HashMap::new();
    let mut missing = Vec::new();
    let thumbs = &session.thumbs;
    let mut tiles = |entries: Vec<GalleryTile>, typical: bool| -> Vec<PatternTile> {
        entries
            .into_iter()
            .map(|entry| {
                let image = if entry.unreadable {
                    Image::default()
                } else {
                    let wanted = thumbnail_key(
                        &entry.pattern,
                        &pattern_swatches(&entry.pattern, &stone),
                        &stone,
                    );
                    keys.insert(entry.id.clone(), wanted);
                    thumbs.held(&entry.id, wanted).unwrap_or_else(|| {
                        missing.push(TileJob {
                            id: entry.id.clone(),
                            key: wanted,
                            pattern: entry.pattern.clone(),
                        });
                        Image::default()
                    })
                };
                tile_row(&entry, typical, image)
            })
            .collect()
    };
    let typical_tiles = tiles(listed.typical, true);
    let template_tiles = tiles(listed.templates, false);
    let preset_tiles = tiles(listed.presets, false);
    let section = listed.typical_section;
    session
        .thumbs
        .drop_unlisted(&keys.keys().map(String::as_str).collect::<Vec<_>>());
    session.thumb_keys = keys;
    let id = session.id;
    let job = (!missing.is_empty()).then(|| PictureJob::Tiles {
        session: id,
        tiles: missing,
        host: Arc::clone(&session.base_material),
        path_mm: session.path_mm,
        width_mm: session.stone_width_mm,
    });
    drop(guard);
    let model = host.window.global::<ColorPatternModel>();
    model.set_typical_section(section.into());
    show_lists(&model, [typical_tiles, template_tiles, preset_tiles]);
    if let Some(job) = job
        && let Err(sentence) = host.preview.pictures.submit(job)
    {
        pictures::not_drawn(host, id, &sentence);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::color_pattern::{
        colors::SolveWorker, pictures::Picture, preview::PreviewWorker, session::with_session,
        test_host,
    };
    use pleochroma_cut_core::material::pattern::{PatternAxis, TemplateId, template};
    use pleochroma_cut_ui_units::on_ui_thread;
    use pleochroma_editor::color_pattern::presets::PresetState;
    use slint::{Model, Rgba8Pixel, SharedPixelBuffer};

    #[test]
    fn a_gallery_row_carries_every_fact_of_its_tile() {
        let mut entry = GalleryTile {
            id: "preset:Ametrine".to_owned(),
            label: "Ametrine".to_owned(),
            pattern: template(TemplateId::Split, PatternAxis::TABLE_NORMAL),
            key: "Ametrine".to_owned(),
            unreadable: false,
            built_in: true,
        };
        let row = tile_row(&entry, false, Image::default());
        assert_eq!(row.id, "preset:Ametrine");
        assert_eq!(row.label, "Ametrine");
        assert_eq!(row.key, "Ametrine");
        assert!(row.built_in);
        assert!(!row.unreadable);
        assert!(!row.typical);
        entry.built_in = false;
        entry.unreadable = true;
        let row = tile_row(&entry, true, Image::default());
        assert_eq!(row.id, "preset:Ametrine");
        assert!(!row.built_in);
        assert!(row.unreadable);
        assert!(row.typical);
    }

    fn thumb() -> SharedPixelBuffer<Rgba8Pixel> {
        SharedPixelBuffer::new(96, 96)
    }

    fn open_with_idle_pictures() -> test_host::TestHost {
        test_host::open_with(test_host::solved_session(), |_| {
            (
                SolveWorker::without_thread(),
                PreviewWorker::with_idle_pictures(),
            )
        })
    }

    #[test]
    fn a_tile_gets_its_picture_and_the_lists_stay() {
        on_ui_thread(|| {
            let t = open_with_idle_pictures();
            let m = t.model();
            let id = t.read(|s| s.id);
            m.invoke_open_gallery();
            let lists = (
                m.get_typical_tiles(),
                m.get_template_tiles(),
                m.get_preset_tiles(),
            );
            assert!(
                (0..lists.1.row_count())
                    .filter_map(|at| lists.1.row_data(at))
                    .all(|row| row.image.size().width == 0)
            );
            let first = lists.1.row_data(0).expect("a template");
            let tile = first.id.to_string();
            let key = t.read(|s| s.thumb_keys[&tile]);
            let land = |id_of: &str, key| {
                pictures::land(
                    &t.host,
                    id,
                    Picture::Tile {
                        id: id_of.to_owned(),
                        key,
                    },
                    thumb(),
                );
            };
            land(&tile, key);
            let width = || lists.1.row_data(0).expect("a template").image.size().width;
            assert_eq!(width(), 96);
            assert_eq!(m.get_template_tiles(), lists.1);
            assert_eq!(m.get_typical_tiles(), lists.0);
            assert_eq!(m.get_preset_tiles(), lists.2);
            land(&tile, key.wrapping_add(1));
            land("nobody", key);
            assert_eq!(width(), 96);
            assert_eq!(t.read(|s| s.thumbs.len()), 1);
            m.invoke_close_gallery();
            m.invoke_open_gallery();
            assert_eq!(
                m.get_template_tiles().row_data(0).map(|r| r.image.size().width),
                Some(96)
            );

            let t = open_with_idle_pictures();
            with_session(&t.host, |session| {
                session.unreadable_presets = vec![("Old".into(), PresetState::Damaged)];
            });
            t.model().invoke_open_gallery();
            let presets = t.model().get_preset_tiles();
            let old = (0..presets.row_count())
                .filter_map(|at| presets.row_data(at))
                .find(|row| row.unreadable)
                .expect("the unreadable tile");
            assert_eq!(old.image.size().width, 0);
            assert!(t.read(|s| !s.thumb_keys.contains_key(old.id.as_str())));
        });
    }

    #[test]
    fn a_deleted_preset_leaves_no_thumbnail() {
        on_ui_thread(|| {
            let t = open_with_idle_pictures();
            let id = t.read(|s| s.id);
            with_session(&t.host, |session| {
                session.saved_presets = vec![("X".into(), test_host::solved_pattern())];
            });
            t.model().invoke_open_gallery();
            // The built-in presets stand before the saved ones.
            let tile = t
                .model()
                .get_preset_tiles()
                .iter()
                .find(|row| row.key.as_str() == "X")
                .expect("the saved preset")
                .id
                .to_string();
            let key = t.read(|s| s.thumb_keys[&tile]);
            pictures::land(
                &t.host,
                id,
                Picture::Tile {
                    id: tile.clone(),
                    key,
                },
                thumb(),
            );
            let held_before = t.read(|s| s.thumbs.len());
            with_session(&t.host, |session| session.saved_presets.clear());
            push(&t.host);
            assert_eq!(t.read(|s| s.thumbs.len()), held_before - 1);
            assert!(t.read(|s| s.thumbs.held(&tile, key).is_none()));
        });
    }
}
