//! The editor's figures card: its place under the toolbar, and a view with less room than the
//! open card takes.

use pleochroma_web::harness::{Browser, Page};

use crate::{
    designs::{center_points, open},
    drags::solid_tab,
    popover_values::{card_figures, drive},
};

/// The last block of the open card: a cell of "Brilliance by distance".
const LADDER_CELL: &str = "16\u{b0} \u{b7} 30 cm ";

fn shows_the_ladder(page: &Page) -> bool {
    page.labels()
        .iter()
        .any(|label| label.starts_with(LADDER_CELL))
}

/// The card starts below the toolbar's last row in each layout of the rows. Fails when it lies
/// over one of them.
#[test]
fn the_card_starts_below_the_toolbar() {
    Browser::new().page(|page| {
        page.resize(1600, 1000);
        solid_tab(page);
        open(page, &center_points(41.0));
        for size in [(1600, 1000), (1200, 900), (390, 844)] {
            page.resize(size.0, size.1);
            page.wait_ms(300);
            let rows_end = ["Snap", "Fit"]
                .iter()
                .flat_map(|pill| page.rects_of(pill))
                .map(|(_, y, _, height)| y + height)
                .fold(0.0, f32::max);
            let cards = page.rects_of("Copy the Figures");
            let [(_, top, ..)] = cards[..] else {
                panic!("{size:?}: the view has one figures card: {cards:?}");
            };
            assert!(
                rows_end > 0.0 && top >= rows_end,
                "{size:?}: the rows end at {rows_end}, the card starts at {top}"
            );
        }
    });
}

/// Opened by hand in a short view, the card ends inside the window and the wheel brings its last
/// block up; in a tall window it stands whole. Fails when the card runs out of the view or its
/// end cannot be reached.
#[test]
fn the_open_card_scrolls_in_a_short_view() {
    Browser::new().page(|page| {
        page.resize(1600, 2800);
        page.click("Advanced Interface");
        solid_tab(page);
        open(page, &center_points(41.0));
        assert!(drive(page, &card_figures()).is_none());
        page.wait_ms(300);
        assert!(shows_the_ladder(page), "a tall window shows the whole card");

        page.resize(1600, 520);
        page.wait_ms(300);
        if page.has("Show Figures") {
            page.click_control("Show Figures");
            page.wait_ms(300);
        }
        let cards = page.rects_of("Copy the Figures");
        let [(x, y, width, height)] = cards[..] else {
            panic!("the view has one figures card: {cards:?}");
        };
        assert!(y + height <= 520.0, "the card ends at {}", y + height);
        assert!(!shows_the_ladder(page), "the view is short");
        page.scroll(x + width / 2.0, y + height / 2.0, 0.0, -2000.0);
        assert!(shows_the_ladder(page), "the wheel reaches the card's end");
    });
}
