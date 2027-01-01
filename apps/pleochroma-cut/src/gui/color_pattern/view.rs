//! Pushes the session into the Color Pattern window's `ColorPatternModel`.
//!
//! Everything the window shows comes from here; it holds only what is typed. [`present`] sets
//! every property from the session, so a handler changes the session and calls it once. The
//! stage's pictures, the render state and the handles are set by `preview.rs`, the picker's values
//! by `picker.rs` and the gallery's tiles by `gallery.rs`.
//!
//! The layer list shows the top layer first and the base last, the mirror of the stored order
//! (`order.rs`); `selected_row` is a list row, and a callback about a layer sends its id.

use super::{
    colors::{ZoneSwatch, pattern_swatches},
    session::Session,
};
use crate::{
    ColorPatternModel, ColorPatternWindow, PatternColorTile, PatternParamRow, PatternZoneRow,
    gui::model_sync::{kept_id, push_rows, set_options, sync_rows},
};
use pleochroma_cut_core::material::pattern::{MAX_PATTERN_ZONES, PatternColor};
use pleochroma_editor::color_pattern::{
    form::{is_legacy, rank_text, tile_specs},
    model::{
        ADD_ZONE_HINT, axis_labels, f32_of, is_narrow, param_specs, shape_icon, shape_label,
        no_size_words, size_spec, softness_to_slider, subtitle, tilt_turn_deg, zone_summary,
        zone_title,
    },
    order::{LayerId, flip, stored_to_row},
    presets::typical_section,
    simple::HiddenShape,
    variants::variant_menu,
    zone_rows::ShapeKind,
};
use slint::{Color, ComponentHandle, Model, ModelRc, SharedString, VecModel};

/// A swatch color as Slint paints it.
const fn paint(rgb: [u8; 3]) -> Color {
    Color::from_rgb_u8(rgb[0], rgb[1], rgb[2])
}

/// Whether `window` is narrow right now.
pub(super) fn window_narrow(window: &ColorPatternWindow) -> bool {
    is_narrow(window.window().size().width, window.window().scale_factor())
}

/// The rows of the layer list: the top layer first, the base last.
fn zone_rows(session: &Session, swatches: &[ZoneSwatch]) -> Vec<PatternZoneRow> {
    let pattern = session.core.pattern();
    let selected = session.core.selected();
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
                id: session
                    .core
                    .layer_at(index)
                    .unwrap_or(LayerId::BASE)
                    .number(),
                title: zone_title(index).into(),
                name: zone.name.as_str().into(),
                shape: shape_label(index, zone).into(),
                summary: zone_summary(index, zone, pattern.relative_to_stone).into(),
                swatch: paint(swatch.primary),
                swatch_across: paint(swatch.across),
                dichroic: swatch.dichroic,
                selected: index == selected,
                hidden: session.core.is_hidden(index),
                shape_icon: shape_icon(index, zone),
                is_base: index == 0,
            }
        })
        .collect()
}

/// The Advanced parameter rows of the selected zone.
fn param_rows(session: &Session) -> Vec<PatternParamRow> {
    let selected = session.core.selected();
    if selected == 0 {
        return Vec::new();
    }
    let Some(zone) = session.core.pattern().zone(selected) else {
        return Vec::new();
    };
    param_specs(
        zone,
        session.core.pattern().relative_to_stone,
        session.stone_width_mm,
    )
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
}

/// Why Done is off, one sentence; empty while it can store the pattern. A lost target comes
/// first, then what the pattern lacks, then an open color picker.
pub(super) fn save_refusal(session: &Session) -> String {
    if let Some(lost) = &session.target_lost {
        return lost.clone();
    }
    let message = session.message();
    if !message.is_empty() {
        return message;
    }
    if session.picker.is_some() {
        "Finish or cancel the color picker first.".to_owned()
    } else {
        String::new()
    }
}

/// What Done does, for its hint.
const fn done_hint(stone: bool, targets_design: bool) -> &'static str {
    match (stone, targets_design) {
        (false, _) => "Store the pattern with the material and close this window.",
        (true, true) => "Use the pattern only on this stone and close this window.",
        (true, false) => {
            "Show the pattern on this preview and close this window. It is not saved."
        }
    }
}

/// The header: title, subtitle, the swatch chip, mode flags and what the window may offer.
fn present_header(
    model: &ColorPatternModel<'_>,
    window: &ColorPatternWindow,
    session: &Session,
    swatches: &[ZoneSwatch],
    advanced: bool,
) {
    // The bare name: the window adds "Color Pattern \u{2014}" itself.
    model.set_title(session.material_name.as_str().into());
    model.set_subtitle(subtitle(session.core.pattern()).into());
    // The chip: the base color and the first zone's.
    let base = swatches.first().map_or([128; 3], |swatch| swatch.blend);
    let first = swatches.get(1).map_or(base, |swatch| swatch.blend);
    model.set_header_along(paint(base));
    model.set_header_across(paint(first));
    model.set_show_advanced(advanced);
    model.set_dirty(session.core.dirty());
    model.set_solving_colors(session.core.solving());
    model.set_confirm_discard(session.core.confirm_discard());
    model.set_narrow(window_narrow(window));
    model.set_stone_target(session.stone_apply.is_some());
    model.set_targets_design(session.targets_design);
    model.set_design_preview_available(session.shown.is_some());
    model.set_session_note(session.note.as_deref().unwrap_or_default().into());
    model.set_target_lost(session.target_lost.as_deref().unwrap_or_default().into());
    model.set_save_refusal(save_refusal(session).into());
    model.set_done_hint(done_hint(session.stone_apply.is_some(), session.targets_design).into());
}

/// The gallery's state (its tile lists are `gallery.rs`'s) and the stage's view and hint.
fn present_gallery_and_stage(model: &ColorPatternModel<'_>, session: &Session) {
    let core = &session.core;
    model.set_gallery_open(core.gallery_open());
    model.set_preset_naming(core.naming_preset());
    model.set_preset_name_problem(core.preset_name_refusal().unwrap_or_default().into());
    model.set_preset_replaces(core.replaces_preset());
    model.set_preset_delete_prompt(
        core.delete_prompt()
            .map_or_else(Default::default, |prompt| prompt.sentence.as_str().into()),
    );
    model.set_preset_delete_allowed(core.delete_prompt().is_some_and(|p| p.can_delete));
    model.set_typical_section(typical_section(&session.base_material.name).into());
    model.set_view(core.view());
    model.set_slice_pos(core.slice_pos());
    model.set_render_hint(session.render_hint().into());
}

/// The layer list and the buttons that change it.
fn present_layers(model: &ColorPatternModel<'_>, session: &Session, swatches: &[ZoneSwatch]) {
    let zones = session.core.pattern().zones.len();
    sync_rows(
        &model.get_zone_rows(),
        zone_rows(session, swatches),
        |row| row.id,
        |rows| model.set_zone_rows(rows),
    );
    // A rename whose layer is gone closes, and a drag of it ends.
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
    let row = stored_to_row(session.core.selected(), zones);
    model.set_selected_row(i32::try_from(row).unwrap_or(0));
    let can_add = zones < MAX_PATTERN_ZONES;
    model.set_can_add_zone(can_add);
    let add_hint = if can_add { "" } else { ADD_ZONE_HINT };
    model.set_add_zone_hint(add_hint.into());
}

/// Whether the selected layer holds a shape value the Simple interface has no control for.
fn advanced_in_use(session: &Session) -> bool {
    let selected = session.core.selected();
    if selected == 0 {
        return false;
    }
    let pattern = session.core.pattern();
    pattern.zone(selected).is_some_and(|zone| {
        HiddenShape::of(
            &zone.shape,
            pattern.relative_to_stone,
            session.stone_width_mm,
        )
        .in_use(&session.offered)
    })
}

/// The shape and size controls of the selected zone.
fn present_zone_geometry(model: &ColorPatternModel<'_>, session: &Session) {
    let pattern = session.core.pattern();
    let relative = pattern.relative_to_stone;
    let selected = session.core.selected();
    let zone = pattern.zone(selected).unwrap_or(&pattern.base);
    model.set_shape_index(shape_icon(selected, zone).max(0));
    model.set_shape_enabled(selected > 0);
    push_rows(&model.get_param_rows(), param_rows(session), |rows| {
        model.set_param_rows(rows);
    });
    if let Some(size) = (selected > 0)
        .then(|| size_spec(&zone.shape, relative, session.stone_width_mm))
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
    model.set_advanced_in_use(advanced_in_use(session));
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
fn present_zone_color(
    model: &ColorPatternModel<'_>,
    session: &Session,
    swatch: Option<ZoneSwatch>,
) {
    let pattern = session.core.pattern();
    let color = &pattern
        .zone(session.core.selected())
        .unwrap_or(&pattern.base)
        .color;
    let swatch = swatch.unwrap_or(ZoneSwatch::uniform([128; 3]));
    push_rows(
        &model.get_color_tiles(),
        color_tiles(color, swatch),
        |rows| model.set_color_tiles(rows),
    );
    model.set_rank_text(rank_text(session.rank).into());
    model.set_legacy_notice(is_legacy(session.rank, color));
    // "Custom color" first, then the material's variants; the entry the zone has is selected.
    let (names, index) = variant_menu(&session.variants, color);
    let labels: Vec<SharedString> = std::iter::once("Custom color".to_owned())
        .chain(names)
        .map(SharedString::from)
        .collect();
    set_options(&model.get_variant_labels(), &labels, |rows| {
        model.set_variant_labels(rows);
    });
    model.set_variant_index(if index < 0 { 0 } else { index + 1 });
    let caption = match color {
        PatternColor::Variant { label, .. } => format!("From {label}"),
        _ => String::new(),
    };
    model.set_variant_caption(caption.into());
}

/// The pattern's own settings: axis, size rule and softness.
fn present_pattern_settings(model: &ColorPatternModel<'_>, session: &Session) {
    let pattern = session.core.pattern();
    let relative = pattern.relative_to_stone;
    let labels: Vec<SharedString> = axis_labels(&pattern.axis)
        .into_iter()
        .map(SharedString::from)
        .collect();
    set_options(&model.get_axis_options(), &labels, |list| {
        model.set_axis_options(list);
    });
    model.set_axis_index(session.core.axis_menu_index());
    let (tilt, turn) = tilt_turn_deg(&pattern.axis);
    model.set_tilt_deg(f32_of(tilt));
    model.set_turn_deg(f32_of(turn));
    model.set_scales_with_stone(relative);
    model.set_softness(softness_to_slider(
        pattern.softness,
        relative,
        session.stone_width_mm,
    ));
}

/// The lists that never change: the shapes of the Shape row and of the Add menu.
pub(super) fn present_constants(window: &ColorPatternWindow) {
    let names: Vec<SharedString> = ShapeKind::ALL
        .iter()
        .map(|kind| kind.name().into())
        .collect();
    window
        .global::<ColorPatternModel>()
        .set_shape_options(ModelRc::new(VecModel::from(names)));
}

/// What a handle drag changes: the summary of the dragged layer's row, and its shape and size
/// controls. Everything else comes with the full [`present`] at the release.
pub(super) fn present_drag(window: &ColorPatternWindow, session: &Session) {
    let model = window.global::<ColorPatternModel>();
    let pattern = session.core.pattern();
    let selected = session.core.selected();
    if let Some(layer) = session.core.layer_at(selected)
        && let Some(zone) = pattern.zone(selected)
    {
        let rows = model.get_zone_rows();
        let summary: SharedString =
            zone_summary(selected, zone, pattern.relative_to_stone).into();
        if let Some(at) = rows.iter().position(|row| row.id == layer.number())
            && let Some(mut row) = rows.row_data(at)
            && row.summary != summary
        {
            row.summary = summary;
            rows.set_row_data(at, row);
        }
    }
    present_zone_geometry(&model, session);
}

/// Sets every property of `window`'s `ColorPatternModel` that follows from `session`.
/// `advanced` is whether the Advanced controls are shown (`GuideModel.shows_advanced()` of the
/// main window).
pub(super) fn present(window: &ColorPatternWindow, session: &Session, advanced: bool) {
    let model = window.global::<ColorPatternModel>();
    let swatches = pattern_swatches(session.core.pattern(), &session.swatch_stone());
    present_header(&model, window, session, &swatches, advanced);
    present_gallery_and_stage(&model, session);
    present_layers(&model, session, &swatches);
    present_zone_geometry(&model, session);
    present_zone_color(
        &model,
        session,
        swatches.get(session.core.selected()).copied(),
    );
    present_pattern_settings(&model, session);
    model.set_picker_open(session.picker.is_some());

    // Validation and history.
    model.set_message(session.message().into());
    model.set_can_undo(session.core.can_undo());
    model.set_can_redo(session.core.can_redo());
}

#[cfg(test)]
mod tests {
    use super::super::{
        picker::PickerState,
        session::{Session, with_session},
        test_host,
    };
    use super::{present_gallery_and_stage, present_layers, save_refusal};
    use crate::{
        ColorPatternModel, ColorPatternWindow, PatternZoneRow,
        gui::color_pattern::colors::pattern_swatches,
    };
    use pleochroma::optics::materials::GemMaterial;
    use pleochroma_cut_core::material::pattern::{
        OwnColor, PatternAxis, PatternColor, TemplateId, ZoneColor, template,
    };
    use pleochroma_cut_ui_units::on_ui_thread;
    use pleochroma_editor::color_pattern::{
        model::{f32_of, param_specs, size_spec, zone_summary},
        picker_draft::PickerDrafts,
        session::PatternAction,
        text,
    };
    use slint::{ComponentHandle, Model, ModelRc};
    use std::{cell::Cell, rc::Rc};

    mod geometry;

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3
    }

    #[test]
    fn a_present_keeps_the_lists_it_does_not_change() {
        on_ui_thread(|| {
            let t = test_host::open(test_host::solved_session());
            let m = t.model();
            m.invoke_select_layer(t.layer_id(0));
            let held = (
                m.get_param_rows(),
                m.get_color_tiles(),
                m.get_shape_options(),
                m.get_axis_options(),
                m.get_zone_rows(),
            );
            let same = || {
                m.get_param_rows() == held.0
                    && m.get_color_tiles() == held.1
                    && m.get_shape_options() == held.2
                    && m.get_axis_options() == held.3
                    && m.get_zone_rows() == held.4
            };
            let first = m.get_param_rows().row_data(0).expect("a row");
            let value = || m.get_param_rows().row_data(0).expect("a row").value;

            m.invoke_param_changed(0, first.value - first.step);
            assert!(same() && close(value(), first.value - first.step));
            m.invoke_undo();
            assert!(same() && close(value(), first.value));
            m.invoke_param_changed(0, first.value - first.step);
            assert!(same() && close(value(), first.value - first.step));
            let two_down = (-2.0_f32).mul_add(first.step, first.value);
            m.invoke_param_changed(0, two_down);
            assert!(same() && close(value(), two_down));
            m.invoke_toggle_layer(t.layer_id(0));
            assert!(same() && close(value(), two_down));
        });
    }

    #[test]
    fn a_list_of_another_length_is_still_right() {
        on_ui_thread(|| {
            let t = test_host::open(test_host::solved_session());
            let m = t.model();
            let count = |stored: usize| {
                t.read(|session| {
                    let pattern = session.core.pattern();
                    param_specs(
                        pattern.zone(stored).expect("a layer"),
                        pattern.relative_to_stone,
                        session.stone_width_mm,
                    )
                    .len()
                })
            };
            assert_eq!(count(3), 2, "the slab");
            // The first rows bring the list that every later selection writes into.
            m.invoke_select_layer(t.layer_id(0));
            let held = m.get_param_rows();
            for (row, expected, enabled) in [(0, count(3), true), (2, count(1), true), (3, 0, false)]
            {
                m.invoke_select_layer(t.layer_id(row));
                assert_eq!(m.get_param_rows().row_count(), expected, "row {row}");
                assert_eq!(m.get_shape_enabled(), enabled, "row {row}");
                assert_eq!(m.get_color_tiles().row_count(), 1, "row {row}");
                assert!(m.get_param_rows() == held, "row {row}");
            }
        });
    }

    #[test]
    fn the_axis_list_is_replaced_only_when_its_entries_differ() {
        on_ui_thread(|| {
            let t = test_host::open(test_host::solved_session());
            let m = t.model();
            let shapes = m.get_shape_options();
            let axes = m.get_axis_options();
            let names: Vec<String> = shapes.iter().map(|name| name.to_string()).collect();
            assert_eq!(
                names,
                ["Half Space", "Slab", "Cylinder", "Prism", "Sector"]
            );
            assert_eq!(axes.row_count(), 5);

            m.invoke_axis_changed(1);
            assert_eq!(m.get_axis_options(), axes);
            assert_eq!(m.get_axis_index(), 1);

            let mut pattern = test_host::solved_pattern();
            pattern.axis = PatternAxis::Frame {
                rotation: [0.0, 0.0, 0.0, 1.0],
                translation: [0.0; 3],
            };
            *t.host.session.borrow_mut() = Some(Session::blank(
                pattern,
                GemMaterial::sapphire(),
                OwnColor::single([50.0, 30.0, 100.0]),
            ));
            super::super::actions::refresh_all(&t.host);
            assert_ne!(m.get_axis_options(), axes);
            assert_eq!(m.get_axis_options().row_count(), 6);
            assert_eq!(
                m.get_axis_options()
                    .row_data(5)
                    .map(|name| name.to_string())
                    .as_deref(),
                Some("Imported")
            );
            assert_eq!(m.get_axis_index(), 5);
            assert_eq!(m.get_shape_options(), shapes);
        });
    }

    #[test]
    fn done_names_the_first_reason_it_is_off() {
        let mut session = test_host::solved_session();
        assert_eq!(save_refusal(&session), "");
        let picker = || {
            Some(PickerState {
                zone: 0,
                which: 0,
                lch: [50.0, 30.0, 100.0],
                from_variant: false,
                failed: false,
                last: None,
                drafts: PickerDrafts::default(),
            })
        };
        session.picker = picker();
        assert_eq!(
            save_refusal(&session),
            "Finish or cancel the color picker first."
        );
        session.picker = None;
        let mut unsolved = test_host::solved_pattern();
        unsolved.base.color =
            PatternColor::Single(ZoneColor::unsolved([55.0, 35.0, 140.0]));
        let mut session = Session::blank(
            unsolved,
            GemMaterial::sapphire(),
            OwnColor::single([50.0, 30.0, 100.0]),
        );
        session.picker = picker();
        assert_ne!(session.message(), "");
        assert_eq!(save_refusal(&session), session.message());
        session.target_lost = Some("The stone or its material changed.".to_owned());
        assert_eq!(save_refusal(&session), "The stone or its material changed.");

        on_ui_thread(|| {
            let t = test_host::open(test_host::solved_session());
            let calls = Rc::new(Cell::new(0));
            let counted = Rc::clone(&calls);
            with_session(&t.host, |session| {
                session.target_lost = Some("Lost.".to_owned());
                session.stone_apply = Some(Rc::new(move |_| {
                    counted.set(counted.get() + 1);
                    Ok(true)
                }));
            });
            t.model().invoke_save();
            assert_eq!(calls.get(), 0);
            assert!(with_session(&t.host, |_| ()).is_some());
        });
    }

    #[test]
    fn the_window_says_what_the_pattern_is_for() {
        on_ui_thread(|| {
            let rows = [
                (
                    true,
                    true,
                    Some(text::STONE_NOTE),
                    "Use the pattern only on this stone and close this window.",
                ),
                (
                    true,
                    false,
                    Some(text::PREVIEW_ONLY_NOTE),
                    "Show the pattern on this preview and close this window. It is not saved.",
                ),
                (
                    false,
                    false,
                    None,
                    "Store the pattern with the material and close this window.",
                ),
            ];
            for (stone, targets_design, note, hint) in rows {
                let t = test_host::open(test_host::solved_session());
                with_session(&t.host, |session| {
                    if stone {
                        session.stone_apply = Some(Rc::new(|_| Ok(true)));
                    }
                    session.targets_design = targets_design;
                    session.note = note.map(str::to_owned);
                });
                super::super::actions::refresh_all(&t.host);
                let m = t.model();
                assert_eq!(m.get_session_note(), note.unwrap_or_default());
                assert_eq!(m.get_done_hint(), hint);
                if let Some(note) = note {
                    assert!(!m.get_render_hint().contains(note));
                }
            }
        });
    }

    #[test]
    fn a_drag_step_writes_one_row_and_the_geometry() {
        on_ui_thread(|| {
            let t = test_host::open(test_host::solved_session());
            let m = t.model();
            m.invoke_select_layer(t.layer_id(2));
            let handle = m.get_handle_points().row_data(0).expect("a handle");
            let (x, y) = (handle.x, handle.y);
            let held = (
                m.get_color_tiles(),
                m.get_variant_labels(),
                m.get_zone_rows(),
            );
            let summaries = || {
                m.get_zone_rows()
                    .iter()
                    .map(|row| row.summary.to_string())
                    .collect::<Vec<_>>()
            };
            let before = summaries();
            m.set_message("untouched".into());
            m.invoke_viewport_pointer(x, y, 0);
            for step in [0.05, 0.1, 0.1] {
                m.invoke_viewport_pointer(x + step, y, 1);
                let (summary, size, value) = t.read(|session| {
                    let pattern = session.core.pattern();
                    let selected = session.core.selected();
                    let zone = pattern.zone(selected).expect("a layer");
                    let relative = pattern.relative_to_stone;
                    let width = session.stone_width_mm;
                    (
                        zone_summary(selected, zone, relative),
                        size_spec(&zone.shape, relative, width).map(|size| size.text),
                        param_specs(zone, relative, width)
                            .first()
                            .map(|spec| f32_of(spec.value)),
                    )
                });
                let after = summaries();
                assert_eq!(after[2], summary);
                for at in [0, 1, 3] {
                    assert_eq!(after[at], before[at]);
                }
                assert_eq!(m.get_size_text(), size.unwrap_or_default());
                assert_eq!(m.get_param_rows().row_data(0).map(|row| row.value), value);
                assert!(
                    m.get_color_tiles() == held.0
                        && m.get_variant_labels() == held.1
                        && m.get_zone_rows() == held.2
                );
                assert_eq!(m.get_message(), "untouched");
                assert!(!m.get_can_undo());
            }
            m.invoke_viewport_pointer(x + 0.1, y, 2);
            assert_eq!(m.get_message(), "");
            assert!(m.get_can_undo() && m.get_dirty());
        });
    }

    #[test]
    fn the_name_form_gets_its_refusal_and_its_button() {
        on_ui_thread(|| {
            let window = ColorPatternWindow::new().expect("the window is built");
            let model = window.global::<ColorPatternModel>();
            let pattern = super::super::store_tests::solved(TemplateId::Uniform);
            let mut session = Session::blank(
                pattern.clone(),
                GemMaterial::diamond(),
                OwnColor::single([50.0, 30.0, 100.0]),
            );
            session.saved_presets = vec![("Mine".to_owned(), pattern)];
            session.apply(PatternAction::OpenGallery, 0.0);
            session.apply(PatternAction::SavePreset, 0.0);
            session.apply(PatternAction::PresetNameCommitted("Mine".to_owned()), 0.0);
            present_gallery_and_stage(&model, &session);
            assert_eq!(
                model.get_preset_name_problem(),
                "A preset called 'Mine' exists already. Press Replace to overwrite it."
            );
            assert!(model.get_preset_replaces());

            session.core.preset_name_edited();
            present_gallery_and_stage(&model, &session);
            assert_eq!(model.get_preset_name_problem(), "");
            assert!(!model.get_preset_replaces());
        });
    }

    #[test]
    fn the_marks_of_a_gone_layer_are_dropped_when_the_rows_are_shown() {
        on_ui_thread(|| {
            let window = ColorPatternWindow::new().expect("the window is built");
            let model = window.global::<ColorPatternModel>();
            let mut session = Session::blank(
                template(TemplateId::Banded, PatternAxis::TABLE_NORMAL),
                GemMaterial::diamond(),
                OwnColor::single([50.0, 30.0, 100.0]),
            );
            let show = |session: &Session| {
                let swatches = pattern_swatches(session.core.pattern(), &session.swatch_stone());
                present_layers(&model, session, &swatches);
            };
            let marks = || (model.get_rename_id(), model.get_drag_id());
            show(&session);
            let id = model.get_zone_rows().row_data(1).expect("a row").id;
            model.set_rename_id(id);
            model.set_drag_id(id);

            session.apply(PatternAction::MoveRow(1, 1), 0.0);
            show(&session);
            assert_eq!(marks(), (id, id));

            session.apply(PatternAction::DeleteRow(2), 0.0);
            show(&session);
            assert_eq!(marks(), (-1, -1));
            show(&session);
            assert_eq!(marks(), (-1, -1));
        });
    }

    #[test]
    fn a_reordered_card_keeps_its_row() {
        on_ui_thread(|| {
            let t = test_host::open(test_host::solved_session());
            let m = t.model();
            let ids = |list: &ModelRc<PatternZoneRow>| {
                list.iter().map(|row| row.id).collect::<Vec<_>>()
            };
            let list = m.get_zone_rows();
            let first = ids(&list);
            assert_eq!(first.len(), 4);
            assert_eq!(first[3], 0, "the base is the last row");

            m.invoke_reorder_layer(t.layer_id(2), 0);
            let moved = ids(&m.get_zone_rows());
            assert_eq!(m.get_zone_rows(), list);
            assert_ne!(moved, first);
            let sorted = |mut all: Vec<i32>| {
                all.sort_unstable();
                all
            };
            assert_eq!(sorted(moved), sorted(first.clone()));

            m.invoke_undo();
            assert_eq!(ids(&m.get_zone_rows()), first);
        });
    }
}
