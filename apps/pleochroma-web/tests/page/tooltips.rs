//! A tooltip opens over the control it explains, one at a time.
//!
//! Slint shows a tooltip only where a move of the pointer reaches it: a click area declared
//! after it takes the move first (`pleochroma-web-core`'s `slint_mirror::tooltips` reads that
//! order in the sources).

use pleochroma_web::harness::{Browser, Page};

use crate::{
    designs::{center_points, open},
    drags::solid_tab,
    popover_values::{card_figures, drive},
};

/// Longer than a tooltip waits before it opens.
const DELAY_MS: u64 = 900;

/// Rests the pointer on the one element labelled `label` and counts the tooltips that open.
fn opened_over(page: &Page, label: &str) -> usize {
    let (x, y) = page.place_of(label);
    page.pointer_move(1.0, 1.0);
    page.wait_ms(100);
    page.pointer_move(x, y);
    page.wait_ms(DELAY_MS);
    page.open_tooltips()
}

/// The mode switch (its tooltip covers both halves) and a button of the dock. Fails when a
/// click area hides the tooltip, or when it stays after the pointer has gone elsewhere.
#[test]
fn a_tooltip_opens_over_a_switch_and_a_button() {
    Browser::new().page(|page| {
        page.resize(1600, 1000);
        open(page, &center_points(41.0));
        page.wait_ms(300);
        for label in ["Advanced Interface", "+ Add Tier"] {
            assert_eq!(opened_over(page, label), 1, "{label}");
            page.pointer_move(1.0, 1.0);
            page.wait_ms(100);
            assert_eq!(page.open_tooltips(), 0, "{label} was left");
        }
    });
}

/// The figures card, its distances and its "?" have one tooltip each, its fold button none.
/// Fails when the card's click area hides its tooltip or when it opens over another one.
#[test]
fn the_figures_card_shows_one_tooltip_at_a_time() {
    Browser::new().page(|page| {
        page.resize(1600, 2800);
        page.click("Advanced Interface");
        solid_tab(page);
        open(page, &center_points(41.0));
        assert!(
            drive(page, &card_figures()).is_none(),
            "the Solid tab measures no view"
        );
        page.wait_ms(300);
        let labels = page.labels();
        let starting = |start: &str| {
            labels
                .iter()
                .find(|label| label.starts_with(start))
                .unwrap_or_else(|| panic!("nothing is labelled {start:?}"))
                .as_str()
        };
        for (label, wanted) in [
            (starting("Windowing "), 1),
            (starting("16\u{b0} \u{b7} 30 cm "), 1),
            ("How these figures are measured", 1),
            ("Fold Figures", 0),
        ] {
            assert_eq!(opened_over(page, label), wanted, "{label}");
        }
    });
}
