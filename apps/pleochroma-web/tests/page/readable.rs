//! What a visitor has to be able to read: the menu bar against the page, the whole hint under
//! the Solid toolbar, the tier table and the Retarget dialog's table, on a wide window and at
//! phone width.

use pleochroma_web::{
    ManipulateModel, PreferencesModel, RetargetModel,
    harness::{Browser, Page},
};
use slint::{ComponentHandle, Model};

use crate::{
    designs::{center_points, open},
    screens::{PHONE, WIDE, look_at_the_table},
    stones::{propose_quartz, sapphire_stone},
};

/// The room `text` takes on one line when a character runs `advance` px on average.
fn length_of(text: &str, advance: f32) -> f32 {
    text.chars().map(|_| advance).sum()
}

/// Fails when the menu bar follows a light system: its text is then as dark as the page.
#[test]
fn the_menu_bar_stands_out_from_the_page() {
    Browser::new().page(|page| {
        page.resize(WIDE.0, WIDE.1);
        let brightest = page.brightest_in((0, 0, 260, 38));
        assert!(
            brightest > 180,
            "the brightest point of the menu is {brightest}"
        );
    });
}

/// The hint shown now has the lines its sentence needs. 11 px text runs a little over 5 px a
/// character, and a line is 14 px high in a strip with 8 px of padding.
fn reads_in_full(page: &Page, width: u32) {
    let hint = page
        .ui()
        .global::<ManipulateModel>()
        .get_hint_text()
        .to_string();
    assert!(!hint.is_empty(), "a hint shows");
    let (_, _, room, height) = page.rects_of(&hint)[0];
    let lines = ((height - 8.0) / 14.0).floor();
    let needed = length_of(&hint, 5.2);
    assert!(
        lines * room >= needed,
        "at {width} px {hint:?} takes about {needed} px and has {lines} lines of {room} px"
    );
}

/// Fails when the strip under the Solid toolbar cuts its sentence off on a narrow view, with a
/// selected tier or with the Slice tool and its button, or takes a second line on a wide one.
#[test]
fn the_solid_hint_is_shown_in_full_at_every_width() {
    Browser::new().page(|page| {
        page.resize(WIDE.0, WIDE.1);
        look_at_the_table(page);
        let manipulate = page.ui().global::<ManipulateModel>();
        let hint = manipulate.get_hint_text().to_string();
        reads_in_full(page, WIDE.0);
        let (_, _, _, one_line) = page.rects_of(&hint)[0];
        assert!(
            one_line < 30.0,
            "one line on a wide view, not {one_line} px"
        );
        page.resize(PHONE.0, PHONE.1);
        page.wait_ms(400);
        reads_in_full(page, PHONE.0);

        manipulate.set_slice_mode(true);
        manipulate.invoke_slice_toggled();
        page.settle();
        assert_ne!(manipulate.get_hint_text(), hint.as_str(), "the Slice hint");
        reads_in_full(page, PHONE.0);
        assert_eq!(page.count("Symmetric"), 1);
    });
}

/// Fails when a tier's meet, mast or solve text is drawn wider than its column, so that it runs
/// into the column beside it.
#[test]
fn the_tier_table_keeps_each_text_in_its_column() {
    Browser::new().page(|page| {
        page.resize(WIDE.0, WIDE.1);
        page.ui()
            .global::<PreferencesModel>()
            .set_simple_mode(false);
        open(page, &center_points(41.0));
        page.wait_ms(400);
        page.workers().finish_solves();
        page.wait_ms(300);
        let meet = "\u{2192} center point";
        let (heading, _, column, _) = page.rects_of("MEETS")[0];
        let cells = page.rects_of(meet);
        assert_eq!(cells.len(), 2, "two tiers meet at the center point");
        for (x, _, width, _) in cells {
            assert!(
                x >= heading - 1.0 && x + width <= heading + column + 1.0,
                "{meet:?} lies at {x} px, {width} px wide, under a heading at {heading} px of {column} px"
            );
            assert!(width >= length_of(meet, 5.2), "{meet:?} is cut off");
        }
    });
}

/// The rows of the open Retarget dialog's table as they are drawn.
fn check_table(page: &Page, width: u32) {
    let model = page.ui().global::<RetargetModel>();
    let rows: Vec<_> = model.get_rows().iter().collect();
    let estimate = rows
        .iter()
        .find(|row| row.margin.ends_with(" est."))
        .expect("the crown's margin is an estimate");
    let (_, _, margin, _) = page.rects_of(&estimate.margin)[0];
    let needed = length_of(&estimate.margin, 5.4);
    assert!(
        margin >= needed,
        "at {width} px {:?} has {margin} px of about {needed}",
        estimate.margin
    );

    let kept = "Not changed";
    let (x, y, risk, height) = page.rects_of(kept)[0];
    let needed = length_of(kept, 6.6);
    assert!(
        risk >= needed,
        "at {width} px {kept:?} has {risk} px of about {needed}"
    );
    let whole = |pixels: f32| pleochroma::cast::f32_to_u32(pixels.floor());
    let brightest = page.brightest_in((whole(x), whole(y), whole(risk), whole(height)));
    assert!(
        brightest > 100,
        "at {width} px {kept:?} is drawn at {brightest}, as dark as the card"
    );

    // Each row's new angle stands under its heading, the rows close under each other.
    let (heading, _, _, _) = page.rects_of("NEW")[0];
    let tops: Vec<f32> = rows
        .iter()
        .map(|row| {
            page.rects_of(&row.new_angle)
                .into_iter()
                .find(|(x, _, _, _)| (x - heading).abs() < 1.0)
                .unwrap_or_else(|| panic!("{:?} does not stand under NEW", row.new_angle))
                .1
        })
        .collect();
    assert!(tops.len() > 2, "a table of several rows: {tops:?}");
    assert!(
        tops.windows(2)
            .all(|pair| (10.0..30.0).contains(&(pair[1] - pair[0]))),
        "at {width} px the rows stand at {tops:?}"
    );
}

/// Fails when the mark of an estimated margin or the "Not changed" of a kept tier is cut off,
/// when that text has the card's own darkness, when a column leaves its heading, or when a short
/// table is spread over the dialog's height.
#[test]
fn the_retarget_table_can_be_read() {
    Browser::new().page(|page| {
        page.resize(WIDE.0, WIDE.1);
        open(page, &sapphire_stone());
        propose_quartz(page);
        page.wait_ms(600);
        page.workers().finish_solves();
        for (width, height) in [WIDE, (780, 900), PHONE] {
            page.resize(width, height);
            page.wait_ms(400);
            check_table(page, width);
        }
    });
}
