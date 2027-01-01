//! What the status line says in each mode, and why the greyed-out use button is off.

use super::{click_angle, pavilion_form, run_one};
use pleochroma_web::{SweepModel, harness::Browser};
use slint::ComponentHandle;

/// Fails when a mode shows the other mode's status line, or Cancel names the wrong mode's
/// state.
#[test]
fn the_browser_keeps_the_status_with_its_mode() {
    Browser::new().page(|page| {
        pavilion_form(page);
        let model = page.ui().global::<SweepModel>();
        assert_eq!(model.get_status().as_str(), "");
        run_one(page);
        let done = model.get_status().to_string();
        assert!(done.starts_with("Done: 5 angles, "), "{done}");

        page.click_control("Two Tiers");
        assert_eq!(model.get_status().as_str(), "");
        page.click_control("One Tier");
        assert_eq!(model.get_status().as_str(), done);

        page.click("Run Sweep");
        page.wait_ms(100);
        page.click_control("Cancel");
        assert_eq!(model.get_status().as_str(), "Cancelling...");
        page.workers().finish_solves();
        page.wait_ms(300);

        page.click_control("Two Tiers");
        page.click_control("Run");
        page.wait_ms(100);
        page.click_control("Cancel");
        assert_eq!(model.get_status().as_str(), "Stopping...");
        page.workers().finish_solves();
        page.wait_ms(300);
    });
}

/// Fails when the use button of the design's own row asks for an angle to be selected.
#[test]
fn the_browser_says_why_the_current_angle_cannot_be_used() {
    Browser::new().page(|page| {
        pavilion_form(page);
        run_one(page);
        click_angle(page, "41.00");
        assert_eq!(
            page.description_of("Use This Angle"),
            "The design already has this angle. Select another one."
        );
    });
}
