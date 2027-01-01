//! Pushes the open session into the Color Pattern dialog's `ColorPatternModel`: the port of
//! the desktop `apps/pleochroma-cut/src/gui/color_pattern/view.rs` and the gallery thumbnail
//! push of its `gallery.rs`.
//!
//! The layer list shows the top layer first and the base last, the mirror of the stored order
//! (`order.rs`). A callback about a layer takes its id (`PatternZoneRow.id`); `selected_row` is
//! a position, only for drawing.

use crate::{
    ColorPatternModel, PatternColorTile, PatternParamRow, PatternTile, PatternZoneRow, app::Ctx,
};
use pleochroma_cut_core::material::pattern::{ColorPattern, MAX_PATTERN_ZONES, PatternColor};
use pleochroma_editor::color_pattern::{
    colors::{SwatchStone, ZoneSwatch, pattern_swatches},
    form::{is_legacy, rank_text, tile_specs},
    gallery::{GallerySource, GalleryTile, gallery},
    layer_actions::row_of,
    model::{
        ADD_ZONE_HINT, axis_labels, f32_of, no_size_words, param_specs, shape_icon, shape_label,
        size_spec, softness_to_slider, subtitle, tilt_turn_deg, zone_summary, zone_title,
    },
    order::{LayerId, flip, stored_to_row},
    pictures::TileThumbs,
    presets::typical_section,
    raster::Rgba,
    session::PatternTarget,
    text,
    thumbs::{pattern_thumbnail, thumbnail_key},
    variants::variant_menu,
    zone_rows::ShapeKind,
};
use pleochroma_ui_kit::rows::{kept_id, push_rows, set_options, sync_rows};
use slint::{Color, ComponentHandle, Image, ModelRc, SharedString, VecModel};

use super::{Open, context, with_open};

/// The edge of a gallery thumbnail, pixels.
const THUMB_PX: usize = 96;

/// The list that never changes: the shapes of the Shape row and of the Add menu.
pub(super) fn present_constants(model: &ColorPatternModel<'_>) {
    let names: Vec<SharedString> = ShapeKind::ALL
        .iter()
        .map(|kind| SharedString::from(kind.name()))
        .collect();
    model.set_shape_options(ModelRc::new(VecModel::from(names)));
}

/// A swatch color as Slint paints it.
const fn paint(rgb: [u8; 3]) -> Color {
    Color::from_rgb_u8(rgb[0], rgb[1], rgb[2])
}

/// An RGBA raster as a Slint image.
pub(super) fn raster_image(rgba: &Rgba) -> Image {
    let width = u32::try_from(rgba.width).unwrap_or(1);
    let height = u32::try_from(rgba.height).unwrap_or(1);
    crate::render::rgba_image(width, height, &rgba.data)
}

/// The stone the swatches are drawn for.
const fn swatch_stone(open: &Open) -> SwatchStone<'_> {
    SwatchStone {
        path_mm: open.path_mm,
        width_mm: open.stone_width_mm,
        host: Some(&open.host),
    }
}

// ---- present ---------------------------------------------------------------------------------

/// Sets every property of the dialog's `ColorPatternModel` that follows from the open session.
pub(super) fn present(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let advanced = ui.global::<crate::GuideModel>().invoke_shows_advanced();
    let narrow = super::window_narrow(&ui);
    let model = ui.global::<ColorPatternModel>();
    let _ = with_open(|open| present_open(open, &model, advanced, narrow));
}

/// [`present`] on the borrowed dialog.
fn present_open(open: &mut Open, model: &ColorPatternModel<'_>, advanced: bool, narrow: bool) {
    let swatches = pattern_swatches(open.session.pattern(), &swatch_stone(open));
    present_header(open, model, &swatches, advanced, narrow);
    present_gallery_stage(open, model);
    present_layers(open, model, &swatches);
    present_zone_geometry(open, model);
    present_zone_color(open, model, swatches.get(open.session.selected()).copied());
    present_pattern_settings(open, model);
    model.set_picker_open(open.picker.is_some());
    let message = {
        let pctx = context(open);
        open.session.message(&pctx)
    };
    model.set_message(message.into());
    model.set_can_undo(open.session.can_undo());
    model.set_can_redo(open.session.can_redo());
    if open.session.gallery_open() {
        present_gallery(open, model);
    }
}

/// The header: title, subtitle, the swatch chip and the mode flags.
fn present_header(
    open: &Open,
    model: &ColorPatternModel<'_>,
    swatches: &[ZoneSwatch],
    advanced: bool,
    narrow: bool,
) {
    let pattern = open.session.pattern();
    model.set_title(open.title.as_str().into());
    model.set_subtitle(subtitle(pattern).into());
    let base = swatches.first().map_or([128; 3], |swatch| swatch.blend);
    let first = swatches.get(1).map_or(base, |swatch| swatch.blend);
    model.set_header_along(paint(base));
    model.set_header_across(paint(first));
    model.set_show_advanced(advanced);
    model.set_dirty(open.session.dirty());
    model.set_solving_colors(open.session.solving());
    model.set_confirm_discard(open.session.confirm_discard());
    model.set_narrow(narrow);
    let stone = matches!(open.session.target(), PatternTarget::Stone);
    model.set_stone_target(stone);
    model.set_targets_design(stone);
    model.set_design_preview_available(open.design_on_view);
}

/// The gallery's open flags, its delete bar, the stage view and the render hint.
fn present_gallery_stage(open: &Open, model: &ColorPatternModel<'_>) {
    model.set_gallery_open(open.session.gallery_open());
    model.set_preset_naming(open.session.naming_preset());
    model.set_preset_replaces(open.session.replaces_preset());
    let delete_prompt = open.session.delete_prompt();
    model.set_preset_delete_prompt(
        delete_prompt.map_or_else(SharedString::new, |prompt| prompt.sentence.as_str().into()),
    );
    model.set_preset_delete_allowed(delete_prompt.is_some_and(|prompt| prompt.can_delete));
    model.set_typical_section(typical_section(&open.host.name).into());
    model.set_view(open.session.view());
    model.set_slice_pos(open.session.slice_pos());
    model.set_render_hint(render_hint(open).into());
}

/// The tooltip of the render status chip: why a render failed and where a pattern shows.
pub(super) fn render_hint(open: &Open) -> String {
    [open.messages.failure(), Some(text::PREVIEW_NOTE)]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" ")
}

/// The layer list and the buttons that change it.
fn present_layers(open: &Open, model: &ColorPatternModel<'_>, swatches: &[ZoneSwatch]) {
    let pattern = open.session.pattern();
    let zones = pattern.zones.len();
    sync_rows(
        &model.get_zone_rows(),
        zone_rows(open, swatches),
        |row| row.id,
        |rows| model.set_zone_rows(rows),
    );
    model.set_rename_id(kept_id(
        model.get_rename_id(),
        &model.get_zone_rows(),
        |row| row.id,
    ));
    model.set_drag_id(kept_id(
        model.get_drag_id(),
        &model.get_zone_rows(),
        |row| row.id,
    ));
    model.set_menu_id(kept_id(
        model.get_menu_id(),
        &model.get_zone_rows(),
        |row| row.id,
    ));
    let menu_row = row_of(&open.session, model.get_menu_id());
    model.set_menu_row(menu_row.and_then(|row| i32::try_from(row).ok()).unwrap_or(-1));
    let row = stored_to_row(open.session.selected(), zones);
    model.set_selected_row(i32::try_from(row).unwrap_or(0));
    let can_add = zones < MAX_PATTERN_ZONES;
    model.set_can_add_zone(can_add);
    let add_hint = if can_add { "" } else { ADD_ZONE_HINT };
    model.set_add_zone_hint(add_hint.into());
}

/// The rows of the layer list: the top layer first, the base last.
fn zone_rows(open: &Open, swatches: &[ZoneSwatch]) -> Vec<PatternZoneRow> {
    let pattern = open.session.pattern();
    let selected = open.session.selected();
    let zones = pattern.zones.len();
    (0..=zones)
        .map(|row| {
            let index = flip(row, zones);
            let zone = pattern.zone(index).unwrap_or(&pattern.base);
            let swatch = swatches
                .get(index)
                .copied()
                .unwrap_or(ZoneSwatch::uniform([128; 3]));
            PatternZoneRow {
                id: open
                    .session
                    .layer_at(index)
                    .unwrap_or(LayerId::BASE)
                    .number(),
                title: zone_title(index).into(),
                name: zone.name.as_str().into(),
                shape: shape_label(index, zone).into(),
                summary: zone_summary(index, zone, pattern.relative_to_stone).into(),
                swatch: paint(swatch.primary),
                swatch_across: paint(swatch.across),
                swatch_mid: paint(swatch.beta),
                dichroic: swatch.dichroic,
                selected: index == selected,
                hidden: open.session.is_hidden(index),
                shape_icon: shape_icon(index, zone),
                is_base: index == 0,
            }
        })
        .collect()
}

/// The shape and size controls of the selected zone.
fn present_zone_geometry(open: &Open, model: &ColorPatternModel<'_>) {
    let pattern = open.session.pattern();
    let relative = pattern.relative_to_stone;
    let selected = open.session.selected();
    let width = open.stone_width_mm;
    let zone = pattern.zone(selected).unwrap_or(&pattern.base);
    model.set_shape_index(shape_icon(selected, zone).max(0));
    model.set_shape_enabled(selected > 0);
    let rows: Vec<PatternParamRow> = if selected == 0 {
        Vec::new()
    } else {
        param_specs(zone, relative, width)
            .into_iter()
            .map(|spec| PatternParamRow {
                text: spec.text().into(),
                label: spec.label.into(),
                value: f32_of(spec.value),
                min: f32_of(spec.min),
                max: f32_of(spec.max),
                step: f32_of(spec.step),
                unit: spec.unit.into(),
                enabled: true,
                hint: spec.hint.into(),
            })
            .collect()
    };
    push_rows(&model.get_param_rows(), rows, |rows| model.set_param_rows(rows));
    if let Some(size) = (selected > 0)
        .then(|| size_spec(&zone.shape, relative, width))
        .flatten()
    {
        model.set_size_min(f32_of(size.min));
        model.set_size_max(f32_of(size.max));
        model.set_size_step(f32_of(size.step));
        model.set_size_value(f32_of(size.value));
        model.set_size_text(size.text.into());
        model.set_size_label(size.label.into());
        model.set_size_hint(size.hint.into());
        model.set_size_enabled(true);
    } else {
        model.set_size_text("".into());
        let (label, hint) = no_size_words(selected == 0);
        model.set_size_label(label.into());
        model.set_size_hint(hint.into());
        model.set_size_enabled(false);
    }
}

/// The color tiles of the selected zone, by what its color has.
fn color_tiles(color: &PatternColor, swatch: ZoneSwatch) -> Vec<PatternColorTile> {
    let from_variant = matches!(color, PatternColor::Variant { .. });
    tile_specs(color)
        .into_iter()
        .map(|spec| PatternColorTile {
            caption: spec.caption.into(),
            color: paint(swatch.part(spec.part)),
            slot: spec.slot,
            from_variant,
        })
        .collect()
}

/// The color of the selected zone: its tiles, its variant and the legacy notice.
fn present_zone_color(open: &Open, model: &ColorPatternModel<'_>, swatch: Option<ZoneSwatch>) {
    let pattern = open.session.pattern();
    let color = &pattern
        .zone(open.session.selected())
        .unwrap_or(&pattern.base)
        .color;
    let swatch = swatch.unwrap_or(ZoneSwatch::uniform([128; 3]));
    push_rows(
        &model.get_color_tiles(),
        color_tiles(color, swatch),
        |rows| model.set_color_tiles(rows),
    );
    model.set_rank_text(rank_text(open.rank).into());
    model.set_legacy_notice(is_legacy(open.rank, color));
    // "Custom color" first, then the material's variants; the entry the zone has is selected.
    let (labels, index) = variant_menu(&open.variants, color);
    let labels: Vec<SharedString> = std::iter::once("Custom color".to_owned())
        .chain(labels)
        .map(SharedString::from)
        .collect();
    set_options(&model.get_variant_labels(), &labels, |list| {
        model.set_variant_labels(list);
    });
    model.set_variant_index(if index < 0 { 0 } else { index + 1 });
    let caption = match color {
        PatternColor::Variant { label, .. } => format!("From {label}"),
        _ => String::new(),
    };
    model.set_variant_caption(caption.into());
}

/// The pattern's own settings: axis, size rule and softness.
fn present_pattern_settings(open: &Open, model: &ColorPatternModel<'_>) {
    let pattern = open.session.pattern();
    let relative = pattern.relative_to_stone;
    let labels: Vec<SharedString> = axis_labels(&pattern.axis)
        .into_iter()
        .map(SharedString::from)
        .collect();
    set_options(&model.get_axis_options(), &labels, |list| {
        model.set_axis_options(list);
    });
    model.set_axis_index(open.session.axis_menu_index());
    let (tilt, turn) = tilt_turn_deg(&pattern.axis);
    model.set_tilt_deg(f32_of(tilt));
    model.set_turn_deg(f32_of(turn));
    model.set_scales_with_stone(relative);
    model.set_softness(softness_to_slider(
        pattern.softness,
        relative,
        open.stone_width_mm,
    ));
}

// ---- gallery thumbnails -----------------------------------------------------------------------

/// The thumbnail of `pattern` for tile `id`, from the cache or drawn and kept.
fn thumbnail(
    thumbs: &mut TileThumbs<Image>,
    id: String,
    pattern: &ColorPattern,
    stone: &SwatchStone<'_>,
) -> Image {
    let key = thumbnail_key(pattern, &pattern_swatches(pattern, stone), stone);
    if let Some(image) = thumbs.held(&id, key) {
        return image;
    }
    let image = raster_image(&pattern_thumbnail(pattern, stone, THUMB_PX));
    thumbs.keep(id, key, image.clone());
    image
}

/// Fills the gallery's three tile lists from the session.
fn present_gallery(open: &mut Open, model: &ColorPatternModel<'_>) {
    let listed = gallery(&GallerySource {
        current: open.session.pattern(),
        material_name: &open.host.name,
        stone_width_mm: open.stone_width_mm,
        rank: open.rank,
        own: &open.own,
        variants: &open.variants,
        saved_presets: &open.saved_presets,
        unreadable_presets: &open.unreadable_presets,
    });
    let ids: Vec<String> = [&listed.typical, &listed.templates, &listed.presets]
        .into_iter()
        .flatten()
        .map(|entry| entry.id.clone())
        .collect();
    let mut thumbs = std::mem::take(&mut open.thumbs);
    let (typical_tiles, template_tiles, preset_tiles) = {
        let stone = swatch_stone(open);
        let mut tiles = |entries: Vec<GalleryTile>, typical: bool| -> Vec<PatternTile> {
            entries
                .into_iter()
                .map(|entry| PatternTile {
                    label: entry.label.as_str().into(),
                    image: if entry.unreadable {
                        Image::default()
                    } else {
                        thumbnail(&mut thumbs, entry.id, &entry.pattern, &stone)
                    },
                    typical,
                    key: entry.key.as_str().into(),
                    unreadable: entry.unreadable,
                    built_in: entry.built_in,
                })
                .collect()
        };
        (
            tiles(listed.typical, true),
            tiles(listed.templates, false),
            tiles(listed.presets, false),
        )
    };
    thumbs.drop_unlisted(&ids.iter().map(String::as_str).collect::<Vec<_>>());
    open.thumbs = thumbs;
    model.set_typical_section(listed.typical_section.into());
    push_rows(&model.get_typical_tiles(), typical_tiles, |rows| {
        model.set_typical_tiles(rows);
    });
    push_rows(&model.get_template_tiles(), template_tiles, |rows| {
        model.set_template_tiles(rows);
    });
    push_rows(&model.get_preset_tiles(), preset_tiles, |rows| {
        model.set_preset_tiles(rows);
    });
}
