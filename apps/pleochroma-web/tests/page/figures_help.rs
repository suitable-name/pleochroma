//! The browser's popover "How the Figures Are Measured", opened by the editor card.

use pleochroma_web::{
    BaselineModel, SolidModel,
    harness::{Browser, Page},
};
use slint::ComponentHandle;

use crate::{
    designs::{center_points, open},
    drags::solid_tab,
    screens::PHONE,
};

/// The terms of the definition list.
const TERMS: [&str; 12] = [
    "Brilliance",
    "Glare",
    "Head shadow",
    "Leak",
    "Dark sky",
    "Windowing",
    "Extinction",
    "Fire",
    "Scintillation",
    "Contrast",
    "Zones",
    "Dark",
];
/// The zone diagram's label that also starts with a term.
const DIAGRAM_DARK: &str = "Dark: below that plane";

fn solve_all(page: &Page) {
    page.workers().finish_solves();
    page.wait_ms(1500);
    page.workers().finish_solves();
}

/// One definition of each term, and the paragraph that names the caption of the card that is
/// there. Fails when a term is missing or defined twice, when the popover is not handed the
/// card's caption, or when it grows a block "For comparison".
#[test]
fn definitions_follow_the_opener() {
    Browser::new().page(|page| {
        // The popover belongs to the card of the Solid view; the page starts on Render.
        solid_tab(page);
        open(page, &center_points(41.0));
        solve_all(page);
        page.resize(1600, 2800);
        page.wait_ms(600);
        solve_all(page);
        page.ui().global::<SolidModel>().set_figures_help_open(true);
        page.wait_ms(300);

        let shown = page.labels();
        for term in TERMS {
            let start = format!("{term}: ");
            let defined = shown
                .iter()
                .filter(|label| label.starts_with(&start) && *label != DIAGRAM_DARK)
                .count();
            assert_eq!(defined, 1, "{term}");
        }
        let caption = page.ui().global::<BaselineModel>().get_card_subtitle();
        assert_eq!(
            caption.as_str(),
            "Under the grading tray, head shadow 16\u{b0}"
        );
        assert!(page.has(
            "The figures add up those lists. This card: Under the grading tray, head shadow \
             16\u{b0}."
        ));
        assert!(!page.has("For comparison"));
    });
}

/// The camera's pose, which every pill of the toolbar's first rows sets.
fn camera(page: &Page) -> [u32; 3] {
    let view = &page.app().view;
    [view.yaw, view.pitch, view.distance].map(f32::to_bits)
}

/// The middles of the toolbar's pills that lie inside the open popover; none without one (a
/// view too low for the figures card has no popover either).
fn pills_under_popover(page: &Page) -> Vec<(f32, f32)> {
    let title = "How the Figures Are Measured";
    if !page.has(title) {
        return Vec::new();
    }
    let Some((left, top, width, height)) = page
        .rects_of(title)
        .into_iter()
        .max_by(|one, other| one.3.total_cmp(&other.3))
    else {
        return Vec::new();
    };
    ["Front", "Top", "Bottom", "Left", "Fit", "Reset"]
        .into_iter()
        .filter(|pill| page.has(pill))
        .flat_map(|pill| page.rects_of(pill))
        .map(|(x, y, pill_width, pill_height)| (x + pill_width / 2.0, y + pill_height / 2.0))
        .filter(|(x, y)| (left..left + width).contains(x) && (top..top + height).contains(y))
        .collect()
}

/// On a phone the popover rises over the toolbar. Fails when the toolbar's rows lie over it: a
/// press on the popover then turns the stone.
#[test]
fn the_popover_lies_over_the_toolbar_on_a_phone() {
    Browser::new().page(|page| {
        solid_tab(page);
        open(page, &center_points(41.0));
        solve_all(page);
        let solid = page.ui().global::<SolidModel>();
        let mut pressed = 0;
        // The lower the view, the higher the popover rises above its card.
        for height in [844, 760, 680, 600, 520, 460] {
            page.resize(PHONE.0, height);
            page.wait_ms(600);
            solve_all(page);
            solid.set_figures_help_open(true);
            page.wait_ms(300);
            let pose = camera(page);
            for point in pills_under_popover(page) {
                page.click_at(point);
                page.wait_ms(100);
                assert_eq!(camera(page), pose, "a press at {point:?} turned the stone");
                assert!(
                    solid.get_figures_help_open(),
                    "a press at {point:?} closed it"
                );
                pressed += 1;
            }
            solid.set_figures_help_open(false);
            page.wait_ms(100);
        }
        assert!(pressed > 0, "the popover reaches over the toolbar nowhere");
    });
}

/// The popover draws the zones' ranges and names the plane they are measured from.
/// Fails when a label or a range is missing or drawn twice in a wide or a narrow window.
#[test]
fn the_popover_names_the_plane_of_the_zones_at_every_width() {
    Browser::new().page(|page| {
        solid_tab(page);
        open(page, &center_points(41.0));
        solve_all(page);
        for width in [1600, 390] {
            page.resize(width, 2800);
            page.wait_ms(600);
            solve_all(page);
            page.ui().global::<SolidModel>().set_figures_help_open(true);
            page.wait_ms(300);
            assert!(page.has("How the Figures Are Measured"), "{width}");
            for said in [
                "plane across your line of sight (0\u{b0})",
                "Dark: below that plane",
                "Green 0\u{2013}45\u{b0}",
                "Red 45\u{2013}75\u{b0}",
                "Blue 75\u{2013}90\u{b0}",
            ] {
                assert_eq!(page.count(said), 1, "{said} at {width}");
            }
            page.ui()
                .global::<SolidModel>()
                .set_figures_help_open(false);
            page.wait_ms(100);
        }
    });
}
