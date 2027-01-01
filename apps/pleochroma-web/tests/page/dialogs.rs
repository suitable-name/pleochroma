//! Dialogs cover what is under them, and say what their controls are.

use pleochroma_web::{ConfirmModel, PreferencesModel, harness::Browser};
use slint::ComponentHandle;

use crate::designs::{center_points, design_text, open, type_pavilion_angle};

/// Fails when a screen reader hears no hint of a switch of the Preferences, a key does not
/// flip it, or a card of the Interface section is named by its whole explanation.
#[test]
fn the_preferences_are_read_out_with_state_and_hint() {
    Browser::new().page(|page| {
        page.press("Ctrl+,");
        let said = page.description_of("High Contrast");
        for wanted in [
            "Near-black surfaces, white text and bright accents.",
            "It takes effect at once.",
        ] {
            assert!(said.contains(wanted), "{said}");
        }
        for _ in 0..20 {
            if page.focused_label().as_deref() == Some("High Contrast") {
                break;
            }
            page.press("Tab");
        }
        assert_eq!(page.focused_label().as_deref(), Some("High Contrast"));
        let on = || page.ui().global::<PreferencesModel>().get_high_contrast();
        page.press("Space");
        assert!(on());
        page.press("Return");
        assert!(!on());
        assert_eq!(page.control_enabled("Simple"), Some(true));
    });
}

#[test]
fn a_click_on_a_control_under_an_open_dialog_changes_nothing() {
    Browser::new().page(|page| {
        open(page, &center_points(41.0));
        let original = design_text(page);
        type_pavilion_angle(page, "43");
        page.workers().finish_solves();
        let edited = design_text(page);
        let undo = page.place_of("Undo");

        // Opening another design now asks about the unsaved change.
        page.open_design(&center_points(44.0));
        assert!(page.ui().global::<ConfirmModel>().get_open());
        page.click_at(undo);
        assert_eq!(design_text(page), edited, "Undo is covered");

        if page.ui().global::<ConfirmModel>().get_open() {
            page.press("Escape");
        }
        assert!(!page.ui().global::<ConfirmModel>().get_open());
        // The same place without the dialog is the Undo button.
        page.click_at(undo);
        assert_eq!(design_text(page), original);
    });
}
