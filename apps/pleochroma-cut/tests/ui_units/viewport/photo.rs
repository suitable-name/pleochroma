//! The photo on which marks are set: the pointer and the keyboard share one cross.

use pleochroma_cut_ui_units::{
    AccessibleLiveness, AccessibleRole, Calls, CanvasInk, PhotoCanvasUnit, Theme, click, click_at,
    exists, find, find_id, holds_focus, keys, on_ui_thread, pump, wheel,
};
use slint::ComponentHandle as _;

/// The focus scope of the photo.
const KEYS: &str = "PhotoView::keys";

/// The description of a canvas that shows a photo.
const HOW_TO: &str = "Arrow keys move the cross, with Shift in small steps. \
                      Enter uses the chosen tool at the cross.";

/// A 400 by 300 photo that fills the unit at zoom 1, and what its clicks report.
fn photo(zoom: i32) -> (PhotoCanvasUnit, Calls<(f32, f32)>) {
    let ui = PhotoCanvasUnit::new().expect("the unit is built");
    let marked = Calls::<(f32, f32)>::default();
    let sink = marked.sink();
    ui.on_marked(move |fx, fy| sink((fx, fy)));
    ui.set_image_w(400);
    ui.set_image_h(300);
    ui.set_has_photo(true);
    ui.set_zoom(zoom);
    pump(0);
    (ui, marked)
}

/// Presses Tab until the photo has the keyboard, at most three times.
fn tab_to_photo(ui: &PhotoCanvasUnit) {
    for _ in 0..3 {
        if holds_focus(ui, KEYS) {
            break;
        }
        keys(ui, "Tab");
    }
    assert!(holds_focus(ui, KEYS));
}

fn repeat(ui: &PhotoCanvasUnit, key: &str, times: usize) {
    for _ in 0..times {
        keys(ui, key);
    }
}

/// Exactly one mark, at `expected`.
#[track_caller]
fn assert_mark(marked: &Calls<(f32, f32)>, expected: (f32, f32)) {
    let marks = marked.take();
    assert_eq!(marks.len(), 1, "{marks:?}");
    let (x, y) = marks[0];
    assert!(
        (x - expected.0).abs() < 0.0005 && (y - expected.1).abs() < 0.0005,
        "{marks:?}, expected {expected:?}"
    );
}

#[test]
fn a_mark_is_set_with_the_keyboard() {
    on_ui_thread(|| {
        let (ui, marked) = photo(1);
        tab_to_photo(&ui);
        keys(&ui, "Return");
        assert_mark(&marked, (0.5, 0.5));
        repeat(&ui, "Right", 3);
        repeat(&ui, "Down", 1);
        keys(&ui, "Return");
        assert_mark(&marked, (0.575, 0.5333));
        keys(&ui, "Shift+Left");
        keys(&ui, "Space");
        assert_mark(&marked, (0.5725, 0.5333));
        repeat(&ui, "Left", 60);
        repeat(&ui, "Up", 60);
        keys(&ui, "Return");
        assert_mark(&marked, (0.0, 0.0));
        repeat(&ui, "Right", 100);
        repeat(&ui, "Down", 100);
        keys(&ui, "Return");
        assert_mark(&marked, (1.0, 1.0));

        let before = ui.get_missed();
        keys(&ui, "A");
        keys(&ui, "Escape");
        assert_eq!(marked.take(), [] as [(f32, f32); 0]);
        assert_eq!(ui.get_missed(), before + 2);

        ui.set_enabled(false);
        pump(0);
        keys(&ui, "Return");
        keys(&ui, "Left");
        assert_eq!(marked.take(), [] as [(f32, f32); 0]);
        ui.set_enabled(true);
        pump(0);
        keys(&ui, "Return");
        assert_mark(&marked, (1.0, 1.0));
    });
}

#[test]
fn a_click_puts_the_cross_and_the_arrows_refine_it() {
    on_ui_thread(|| {
        let (ui, marked) = photo(1);
        click_at(&ui, 100.0, 75.0);
        assert_mark(&marked, (0.25, 0.25));
        assert!(holds_focus(&ui, KEYS));
        assert!(exists(&ui, "25 % across, 25 % down"));

        repeat(&ui, "Right", 2);
        keys(&ui, "Return");
        assert_mark(&marked, (0.30, 0.25));
        let place = find(&ui, AccessibleRole::Text, "30 % across, 25 % down");
        assert_eq!(
            place.accessible_live_region(),
            Some(AccessibleLiveness::Polite)
        );

        keys(&ui, "Tab");
        assert!(!holds_focus(&ui, KEYS));
        assert!(!exists(&ui, "25 % across, 25 % down"));
        assert!(!exists(&ui, "30 % across, 25 % down"));
    });
}

#[test]
fn the_cross_stays_in_sight_when_the_photo_is_larger_than_its_frame() {
    on_ui_thread(|| {
        let (ui, _marked) = photo(4);
        let assert_view = |ui: &PhotoCanvasUnit, x: f32, y: f32| {
            let at = find_id(ui, "PhotoView::picture").absolute_position();
            assert!(
                (at.x - x).abs() < 0.5 && (at.y - y).abs() < 0.5,
                "{at:?}, expected ({x}, {y})"
            );
        };
        assert_view(&ui, 0.0, 0.0);
        tab_to_photo(&ui);
        assert_view(&ui, -428.0, -328.0);
        repeat(&ui, "Right", 20);
        repeat(&ui, "Down", 30);
        assert_view(&ui, -628.0, -628.0);
        repeat(&ui, "Left", 200);
        assert_view(&ui, 0.0, -628.0);

        let (whole, _marked) = photo(1);
        tab_to_photo(&whole);
        assert_view(&whole, 0.0, 0.0);
        repeat(&whole, "Right", 100);
        assert_view(&whole, 0.0, 0.0);
    });
}

/// A click marks only on an enabled canvas with a photo; the wheel scrolls also when it is off.
#[test]
fn a_photo_that_is_switched_off_takes_no_mark_and_still_scrolls() {
    on_ui_thread(|| {
        let ui = PhotoCanvasUnit::new().expect("the unit is built");
        let marked = Calls::<(f32, f32)>::default();
        let sink = marked.sink();
        ui.on_marked(move |fx, fy| sink((fx, fy)));
        ui.set_image_w(40);
        ui.set_image_h(30);
        let press = || {
            pump(600);
            click(&find_id(&ui, "PhotoCanvasUnit::canvas"));
        };

        press();
        assert_eq!(marked.take(), [] as [(f32, f32); 0], "no photo");
        ui.set_has_photo(true);
        press();
        let marks = marked.take();
        assert_eq!(marks.len(), 1, "{marks:?}");
        assert!(
            (marks[0].0 - 0.5).abs() < 0.02 && (marks[0].1 - 0.5).abs() < 0.02,
            "{marks:?}"
        );
        ui.set_enabled(false);
        press();
        assert_eq!(marked.take(), [] as [(f32, f32); 0], "switched off");

        ui.set_enabled(true);
        ui.set_zoom(2);
        press();
        let before = marked.take();
        ui.set_enabled(false);
        pump(0);
        wheel(&find_id(&ui, "PhotoCanvasUnit::canvas"), -60.0);
        ui.set_enabled(true);
        press();
        let after = marked.take();
        assert_eq!((before.len(), after.len()), (1, 1), "{before:?} {after:?}");
        let moved = after[0].1 - before[0].1;
        assert!((0.05..0.15).contains(&moved), "{moved}");
    });
}

/// `CanvasInk` gives every kind of path (0 to 4) its own color, in both palettes.
#[test]
fn each_kind_of_path_has_its_own_color() {
    on_ui_thread(|| {
        let (ui, _marked) = photo(1);
        for high_contrast in [false, true] {
            ui.global::<Theme>().set_high_contrast(high_contrast);
            pump(0);
            let theme = ui.global::<Theme>();
            let expected = [
                theme.get_text_primary(),
                theme.get_accent_cyan(),
                theme.get_accent_emerald(),
                theme.get_success(),
                theme.get_accent_purple(),
            ];
            for (kind, color) in (0..).zip(expected) {
                let ink = ui.global::<CanvasInk>().invoke_path(kind);
                assert_eq!(ink, color, "kind {kind}, high contrast {high_contrast}");
                let same = expected.iter().filter(|&&other| other == color).count();
                assert_eq!(same, 1, "kind {kind}");
            }
        }
    });
}

#[test]
fn the_photo_has_a_name_and_says_how_it_is_used() {
    on_ui_thread(|| {
        let (ui, marked) = photo(1);
        for (has_photo, enabled, description) in [
            (false, true, ""),
            (true, true, HOW_TO),
            (true, false, HOW_TO),
        ] {
            ui.set_has_photo(has_photo);
            ui.set_enabled(enabled);
            pump(0);
            let canvas = find(&ui, AccessibleRole::Image, "Photo, Front");
            let said = canvas.accessible_description().unwrap_or_default();
            assert_eq!(said.as_str(), description);
            if has_photo && enabled {
                continue;
            }
            for _ in 0..3 {
                keys(&ui, "Tab");
                assert!(!holds_focus(&ui, KEYS), "{has_photo} {enabled}");
                keys(&ui, "Return");
            }
            // Neither does a click: there is no photo, or it is switched off.
            click_at(&ui, 100.0, 75.0);
            assert_eq!(marked.take(), [] as [(f32, f32); 0]);
        }
    });
}
