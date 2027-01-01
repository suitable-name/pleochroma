//! The Design panel's persisted state: whether the panel is expanded and which tab shows.
//!
//! The panel itself is Slint (`ui/components/design_panel.slint`, state in
//! `ui/models/parameters.slint`'s `ParametersModel`). This module pushes the saved state into
//! `ParametersModel` at start-up, offers [`show_panel`] as the one Rust way to open a tab, and
//! writes the state back through the debounced settings writer on every change. The tabs' own
//! controls keep their existing wiring (`gui::render::*`); nothing here touches them.

use crate::{
    MainWindow, ParametersModel,
    settings::{SettingsPersister, model::STONE_FOLD_BITS},
};
use slint::ComponentHandle;
use std::sync::Arc;

/// The number of tabs of the panel: Tiers, Stone, Lighting & Environment, Render & Output.
const TAB_COUNT: u8 = 4;

/// A tab of the Design panel; the value is `ParametersModel.panel_tab`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::gui) enum PanelTab {
    /// The tier list (the editor dock, or the read-only list of a library design).
    Tiers = 0,
    /// The Stone tab.
    Stone = 1,
    /// The Lighting & Environment tab.
    Lighting = 2,
    /// The Render & Output tab.
    Render = 3,
}

impl PanelTab {
    /// The Slint `panel_tab` index of this tab.
    const fn index(self) -> i32 {
        self as i32
    }

    /// The tab's name as its segment reads.
    pub(in crate::gui) const fn label(self) -> &'static str {
        match self {
            Self::Tiers => "Tiers",
            Self::Stone => "Stone",
            Self::Lighting => "Lighting",
            Self::Render => "Render",
        }
    }
}

/// Opens `tab` in the Design panel and expands the panel.
pub(in crate::gui) fn show_panel(ui: &MainWindow, tab: PanelTab) {
    ui.global::<ParametersModel>()
        .invoke_show_panel(tab.index());
}

/// The Slint `panel_tab` index for a persisted value: anything past the last tab is Tiers.
fn tab_from_saved(saved: u8) -> i32 {
    if saved < TAB_COUNT {
        i32::from(saved)
    } else {
        0
    }
}

/// The persisted value for a Slint `panel_tab` index (out-of-range indices are saved as Tiers).
fn tab_to_saved(index: i32) -> u8 {
    u8::try_from(index)
        .ok()
        .filter(|tab| *tab < TAB_COUNT)
        .unwrap_or(0)
}

/// The `(tiers_shown, active_tab)` pair of `ParametersModel` that shows `panel_tab`.
const fn model_state_for(panel_tab: i32) -> (bool, i32) {
    if panel_tab <= 0 {
        (true, 0)
    } else {
        (false, panel_tab - 1)
    }
}

/// The fold mask of the Stone tab's cards with `bit` set or cleared; bits outside the four cards
/// are dropped.
fn fold_mask_with(mask: i32, bit: i32, open: bool) -> i32 {
    let bit = bit & i32::from(STONE_FOLD_BITS);
    let mask = mask & i32::from(STONE_FOLD_BITS);
    if open { mask | bit } else { mask & !bit }
}

/// Applies the saved dock state to `ParametersModel` and wires `layout_changed` to save every
/// later change. Called once from `main_window::callbacks::setup_render_callbacks`, before the
/// window is shown.
///
/// The assignments below queue `ParametersModel`'s own `changed` handlers, so `layout_changed`
/// fires once after the first layout pass with the values just applied. That write stores what
/// is already stored; it is harmless, so no first-firing guard is needed.
pub(super) fn setup_parameters_dock(ui: &MainWindow, settings_store: &Arc<SettingsPersister>) {
    let saved = settings_store.snapshot().settings;
    let model = ui.global::<ParametersModel>();
    let (tiers_shown, active_tab) = model_state_for(tab_from_saved(saved.design_panel_tab));
    model.set_tiers_shown(tiers_shown);
    model.set_active_tab(active_tab);
    model.set_open(!saved.layout_flags.design_panel_folded);

    model.set_stone_folds(i32::from(saved.stone_folds_open));

    // The Stone tab's folding cards: one bit each, saved on every change.
    let fold_store = Arc::clone(settings_store);
    let fold_weak = ui.as_weak();
    model.on_stone_fold_set(move |bit: i32, open: bool| {
        let Some(ui) = fold_weak.upgrade() else {
            return;
        };
        let model = ui.global::<ParametersModel>();
        let mask = fold_mask_with(model.get_stone_folds(), bit, open);
        model.set_stone_folds(mask);
        fold_store.update(|s| s.settings.stone_folds_open = u8::try_from(mask).unwrap_or(0));
    });

    let settings_store = Arc::clone(settings_store);
    let ui_weak = ui.as_weak();
    model.on_layout_changed(move || {
        let Some(ui) = ui_weak.upgrade() else {
            return;
        };
        let model = ui.global::<ParametersModel>();
        let folded = !model.get_open();
        let tab = tab_to_saved(model.get_panel_tab());
        settings_store.update(|s| {
            s.settings.layout_flags.design_panel_folded = folded;
            s.settings.design_panel_tab = tab;
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_tab_maps_to_its_slint_index_and_back() {
        for tab in 0..TAB_COUNT {
            assert_eq!(tab_to_saved(tab_from_saved(tab)), tab);
        }
    }

    #[test]
    fn the_panel_tabs_carry_the_slint_indices() {
        assert_eq!(PanelTab::Tiers.index(), 0);
        assert_eq!(PanelTab::Stone.index(), 1);
        assert_eq!(PanelTab::Lighting.index(), 2);
        assert_eq!(PanelTab::Render.index(), 3);
    }

    #[test]
    fn a_panel_tab_splits_into_the_tiers_flag_and_the_look_tab() {
        assert_eq!(model_state_for(0), (true, 0));
        assert_eq!(model_state_for(1), (false, 0));
        assert_eq!(model_state_for(2), (false, 1));
        assert_eq!(model_state_for(3), (false, 2));
    }

    #[test]
    fn a_fold_bit_opens_and_folds_one_card_only() {
        assert_eq!(fold_mask_with(0, 2, true), 2);
        assert_eq!(fold_mask_with(2, 4, true), 6);
        assert_eq!(fold_mask_with(6, 2, false), 4);
        assert_eq!(fold_mask_with(0, 0b1_0000, true), 0);
        assert_eq!(fold_mask_with(i32::from(u8::MAX), 1, false), 0b1110);
        assert_eq!(STONE_FOLD_BITS, 0b1111);
    }

    #[test]
    fn a_tab_out_of_range_is_the_tiers_tab() {
        assert_eq!(tab_from_saved(4), 0);
        assert_eq!(tab_from_saved(200), 0);
        assert_eq!(tab_to_saved(-1), 0);
        assert_eq!(tab_to_saved(4), 0);
    }
}
