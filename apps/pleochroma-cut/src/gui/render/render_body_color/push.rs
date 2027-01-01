//! Writes the list and the state of the control into the window's model.

use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use super::{ControlView, ListView, RowView};
use crate::{MainWindow, ViewportModel};

/// Where the color picker starts while the control shows "Material Default".
const PICKER_START: slint::Color = slint::Color::from_rgb_u8(0xc0, 0x39, 0x2b);

/// Pushes the grouped list into the Slint model.
pub(super) fn push_list(ui: &MainWindow, view: &ListView, note: &str) {
    let model = ui.global::<ViewportModel>();
    let strings = |rows: &[&RowView], pick: fn(&RowView) -> &str| -> ModelRc<SharedString> {
        ModelRc::new(VecModel::from(
            rows.iter()
                .map(|row| SharedString::from(pick(row)))
                .collect::<Vec<_>>(),
        ))
    };
    let dot = |row: &RowView| {
        row.swatch
            .map_or(slint::Color::from_argb_u8(0, 0, 0, 0), |[r, g, b]| {
                slint::Color::from_rgb_u8(r, g, b)
            })
    };
    let index = |row: &RowView| i32::try_from(row.index).unwrap_or(i32::MAX);

    let rows: Vec<&RowView> = view.rows.iter().collect();
    model.set_render_color_row_labels(strings(&rows, |row| row.label.as_str()));
    model.set_render_color_row_tips(strings(&rows, |row| row.tip.as_str()));
    model.set_render_color_row_swatches(ModelRc::new(VecModel::from(
        rows.iter().map(|row| dot(row)).collect::<Vec<_>>(),
    )));
    model.set_render_color_row_has_swatch(ModelRc::new(VecModel::from(
        rows.iter()
            .map(|row| row.swatch.is_some())
            .collect::<Vec<_>>(),
    )));
    model.set_render_color_row_indexes(ModelRc::new(VecModel::from(
        rows.iter().map(|row| index(row)).collect::<Vec<_>>(),
    )));

    let presets: Vec<&RowView> = view.presets.iter().collect();
    model.set_render_color_preset_labels(strings(&presets, |row| row.label.as_str()));
    model.set_render_color_preset_tips(strings(&presets, |row| row.tip.as_str()));
    model.set_render_color_preset_swatches(ModelRc::new(VecModel::from(
        presets.iter().map(|row| dot(row)).collect::<Vec<_>>(),
    )));
    model.set_render_color_preset_first(presets.first().map_or(-1, |row| index(row)));

    model.set_render_color_legacy_index(view.legacy.as_ref().map_or(-1, index));
    model.set_render_color_legacy_label(
        view.legacy
            .as_ref()
            .map_or("", |row| row.label.as_str())
            .into(),
    );
    model.set_render_color_legacy_tip(
        view.legacy
            .as_ref()
            .map_or("", |row| row.tip.as_str())
            .into(),
    );
    model.set_render_color_legacy_swatch(
        view.legacy
            .as_ref()
            .map_or(slint::Color::from_argb_u8(0, 0, 0, 0), dot),
    );
    model.set_render_color_custom_index(view.custom.as_ref().map_or(-1, index));
    model.set_render_color_custom_tip(
        view.custom
            .as_ref()
            .map_or("", |row| row.tip.as_str())
            .into(),
    );
    model.set_render_color_legacy_note(note.into());
}

/// Pushes `view` into the Slint model.
pub(super) fn push_view(ui: &MainWindow, view: &ControlView) {
    let model = ui.global::<ViewportModel>();
    model.set_render_color_index(i32::try_from(view.choice).unwrap_or(0));
    model.set_render_color_summary(view.summary.as_str().into());
    model.set_render_color_has_swatch(view.swatch.is_some());
    model.set_render_color_current(
        view.swatch
            .map_or(PICKER_START, |[r, g, b]| slint::Color::from_rgb_u8(r, g, b)),
    );
    model.set_render_color_enabled(view.enabled());
    model.set_render_color_colors_enabled(view.colors_enabled());
    model.set_render_color_physics(view.physics);
    model.set_render_color_zoned(view.zoned);
    model.set_render_color_targets_design(view.targets_design);
}
