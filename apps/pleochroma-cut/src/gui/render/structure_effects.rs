//! The Slint glue of the Stone tab's Play-of-Color group (Schiller for labradorite): reading
//! its controls from `RenderEffectsModel` and writing them back.
//!
//! What the controls hold, how they convert to and from the design and what a change or a
//! Reseed does are `pleochroma_editor::structure_card`'s, the same rules the browser uses. The
//! callbacks are wired in [`super::physics_effects_ui`].

use crate::{MainWindow, RenderEffectsModel};
use pleochroma_editor::structure_card::StructureControls;
use slint::{ComponentHandle, SharedString};

/// Reads the Play-of-Color controls.
#[must_use]
pub(in crate::gui) fn read_controls(ui: &MainWindow) -> StructureControls {
    let model = ui.global::<RenderEffectsModel>();
    StructureControls {
        on: model.get_structure_on(),
        pattern: model.get_structure_pattern(),
        size_auto: model.get_structure_size_auto(),
        size: model.get_structure_size(),
        low_nm: model.get_structure_low_nm(),
        high_nm: model.get_structure_high_nm(),
        purity: model.get_structure_purity(),
        coverage: model.get_structure_coverage(),
        seed: model.get_structure_seed().to_string(),
    }
}

/// Shows `controls` in the Play-of-Color controls. Setting a property from Rust fires no
/// callback.
pub(in crate::gui) fn write_controls(ui: &MainWindow, controls: &StructureControls) {
    let model = ui.global::<RenderEffectsModel>();
    model.set_structure_on(controls.on);
    model.set_structure_pattern(controls.pattern);
    model.set_structure_size_auto(controls.size_auto);
    model.set_structure_size(controls.size);
    model.set_structure_low_nm(controls.low_nm);
    model.set_structure_high_nm(controls.high_nm);
    model.set_structure_purity(controls.purity);
    model.set_structure_coverage(controls.coverage);
    model.set_structure_seed(SharedString::from(controls.seed.as_str()));
}
