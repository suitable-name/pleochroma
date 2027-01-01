//! The gear lists of the New Design dialog and Design Settings come from the shared crate.

use pleochroma_editor::material::gear_option_labels;
use pleochroma_web::{DesignSettingsModel, NewDesignModel, harness::Browser};
use slint::{ComponentHandle, Model, ModelRc, SharedString};

/// The entries of a combo's model.
fn entries(model: &ModelRc<SharedString>) -> Vec<String> {
    model.iter().map(|entry| entry.to_string()).collect()
}

#[test]
fn the_gear_combos_offer_the_shared_gears() {
    Browser::new().page(|page| {
        let new_design = page.ui().global::<NewDesignModel>();
        assert_eq!(entries(&new_design.get_gear_options()), gear_option_labels());
        assert_eq!(new_design.get_gear_custom_index(), 6);
        let settings = page.ui().global::<DesignSettingsModel>();
        assert_eq!(entries(&settings.get_gear_options()), gear_option_labels());
        assert_eq!(settings.get_gear_custom_index(), 6);
    });
}
