//! The Stone tab's Inclusions group: moving its controls in and out of `RenderEffectsModel`.
//!
//! What the controls mean (the design's choice, the material's presets, which of them wait for a
//! Second Axis and the sentences under them) is `pleochroma_editor::inclusions`, shared with the
//! browser. The controls are the authority while the tab shows; the Slint wiring is in
//! [`super::physics_effects_ui`].

use crate::{MainWindow, RenderEffectsModel};
use pleochroma_editor::inclusions::InclusionControls;
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

/// Reads the Inclusions controls.
#[must_use]
pub(in crate::gui) fn read_controls(ui: &MainWindow) -> InclusionControls {
    let model = ui.global::<RenderEffectsModel>();
    InclusionControls {
        preset: model.get_inclusion_preset().to_string(),
        density: model.get_inclusion_density(),
        turn_set: model.get_inclusion_turn_set(),
        turn_deg: model.get_inclusion_turn_deg(),
        sheen: model.get_inclusion_sheen(),
        color: model.get_inclusion_color(),
    }
}

/// Shows `controls` in the Inclusions controls. Setting a property from Rust fires no callback.
pub(in crate::gui) fn write_controls(ui: &MainWindow, controls: &InclusionControls) {
    let model = ui.global::<RenderEffectsModel>();
    model.set_inclusion_preset(SharedString::from(controls.preset.as_str()));
    model.set_inclusion_density(controls.density);
    model.set_inclusion_turn_set(controls.turn_set);
    model.set_inclusion_turn_deg(controls.turn_deg);
    model.set_inclusion_sheen(controls.sheen);
    model.set_inclusion_color(controls.color);
}

/// Shows the preset rows, leaving the models alone when they already show them (a refresh per
/// slider tick must not rebuild the buttons).
pub(in crate::gui) fn show_preset_rows(ui: &MainWindow, rows: &[(&str, bool)]) {
    let model = ui.global::<RenderEffectsModel>();
    let shown: Vec<(String, bool)> = model
        .get_inclusion_preset_names()
        .iter()
        .zip(model.get_inclusion_preset_blocked().iter())
        .map(|(name, blocked)| (name.to_string(), blocked))
        .collect();
    let same = shown.len() == rows.len()
        && shown
            .iter()
            .zip(rows)
            .all(|((a, ab), (b, bb))| a.as_str() == *b && ab == bb);
    if same {
        return;
    }
    model.set_inclusion_preset_names(ModelRc::new(VecModel::from(
        rows.iter()
            .map(|(name, _)| SharedString::from(*name))
            .collect::<Vec<_>>(),
    )));
    model.set_inclusion_preset_blocked(ModelRc::new(VecModel::from(
        rows.iter().map(|(_, blocked)| *blocked).collect::<Vec<_>>(),
    )));
}
