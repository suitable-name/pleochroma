//! The names of the two layers of a rock map, and what the verdict chip says.

use pleochroma_cut_ui_units::{
    AccessibleRole, ElementHandle, PatternMapPairUnit, VerdictChipUnit, find, on_ui_thread, pump,
};

/// Each map names its own layer, and the verdict chip gives its reason to a screen reader.
#[test]
fn the_two_layers_of_a_rock_map_have_two_names() {
    on_ui_thread(|| {
        let ui = PatternMapPairUnit::new().expect("the unit is built");
        ui.set_left_label("Your design".into());
        ui.set_right_label("Path 2".into());
        for (layer, name) in [(0, "Static When Rocked"), (1, "Viewer's Reflection")] {
            ui.set_layer(layer);
            pump(0);
            for side in ["Your design", "Path 2"] {
                let label = format!("{side}, {name}");
                let _ = find(&ui, AccessibleRole::Image, &label);
            }
        }

        let chip = VerdictChipUnit::new().expect("the unit is built");
        for (level, reason, label) in [
            (-1, "", None),
            (0, "", Some("Within")),
            (1, "0.4 above the usual range", Some("Near")),
            (2, "x", Some("Outside")),
        ] {
            chip.set_level(level);
            chip.set_reason(reason.into());
            pump(0);
            for name in ["Within", "Near", "Outside"] {
                let count = ElementHandle::find_by_accessible_label(&chip, name).count();
                assert_eq!(count, usize::from(label == Some(name)), "{level} {name}");
            }
            if let Some(label) = label {
                let said = find(&chip, AccessibleRole::Text, label).accessible_description();
                assert_eq!(said.unwrap_or_default().as_str(), reason, "{level}");
            }
        }
    });
}
