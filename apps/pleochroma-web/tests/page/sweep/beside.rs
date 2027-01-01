//! What a click beside the card does in each state of the dialog.

use super::{held_answer, open_dialog, pavilion_form, waiting_sweep};
use pleochroma_web::{
    SweepModel,
    harness::{Browser, Page},
};
use slint::ComponentHandle;

/// Whether the dialog is open.
fn dialog_open(page: &Page) -> bool {
    page.ui().global::<SweepModel>().get_dialog_open()
}

/// A click beside the card.
fn click_beside(page: &Page) {
    // Left of the card, at its middle height: the top of the window is the menu bar, which
    // lies above the backdrop.
    let (left, top, _, height) = page.rect_of_id("SweepDialog::card");
    page.click_at((left / 2.0, height.mul_add(0.5, top)));
    page.wait_ms(100);
}

/// Fails when a click beside the card closes a sweep that runs or shows results, or keeps an
/// empty form open.
#[test]
fn the_sweep_stays_open_beside_its_results() {
    Browser::new().page(|page| {
        pavilion_form(page);
        click_beside(page);
        assert!(!dialog_open(page), "an empty form closes");

        open_dialog(page);
        page.click("Run Sweep");
        page.wait_ms(100);
        let (worker, _, _) = waiting_sweep(page);
        let held = held_answer(page, worker);
        click_beside(page);
        assert!(dialog_open(page), "a running sweep stays");

        page.workers().deliver(held);
        page.wait_ms(300);
        assert!(page.ui().global::<SweepModel>().get_has_results());
        click_beside(page);
        assert!(dialog_open(page), "its results stay");
        assert!(page.ui().global::<SweepModel>().get_has_results());

        page.click_control("Two Tiers");
        click_beside(page);
        assert!(dialog_open(page), "the results stay in the other mode too");

        page.press("Escape");
        page.wait_ms(100);
        assert!(!dialog_open(page), "Escape closes");

        // A finished two-tier map alone keeps the dialog too.
        open_dialog(page);
        let model = page.ui().global::<SweepModel>();
        model.set_has_results(false);
        model.set_has_results_2d(true);
        page.wait_ms(100);
        click_beside(page);
        assert!(dialog_open(page), "a map stays");
    });
}
