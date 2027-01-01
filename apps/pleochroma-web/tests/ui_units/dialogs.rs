//! The Angle Sweep dialog: the buttons of Two Tiers stay in reach, and the legend of One
//! Tier shows the range of every line.

use pleochroma_web_ui_units::{
    AccessibleRole, Calls, DesignSettingsModel, ElementHandle, SweepLegendItem, SweepModel,
    WebDesignSettingsUnit, WebSweepDialogUnit, click, click_at, exists, find, keys, on_ui_thread,
    pump, resize,
};
use slint::{ComponentHandle as _, LogicalPosition, ModelRc, VecModel, platform::WindowEvent};

const BUTTONS: [&str; 5] = [
    "Use These Angles",
    "Refine Around This",
    "Copy CSV",
    "Save CSV...",
    "Close",
];

/// The left, top, width and height of an element.
#[derive(Clone, Copy, Debug)]
struct Place {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
}

fn place(element: &ElementHandle) -> Place {
    let position = element.absolute_position();
    let size = element.size();
    Place {
        x: position.x,
        y: position.y,
        width: size.width,
        height: size.height,
    }
}

/// The content of the card in a window of `width` by `height`: 48 px less than the window
/// and at most 1000 by 800, in its middle, less 16 px on each side.
fn content(width: f32, height: f32) -> Place {
    let card_width = (width - 48.0).min(1000.0);
    let card_height = (height - 48.0).min(800.0);
    Place {
        x: (width - card_width) / 2.0 + 16.0,
        y: (height - card_height) / 2.0 + 16.0,
        width: card_width - 32.0,
        height: card_height - 32.0,
    }
}

fn assert_inside(part: Place, frame: Place, label: &str) {
    assert!(
        part.x >= frame.x - 0.5
            && part.y >= frame.y - 0.5
            && part.x + part.width <= frame.x + frame.width + 0.5
            && part.y + part.height <= frame.y + frame.height + 0.5,
        "{label}: {part:?} is not inside {frame:?}"
    );
}

/// The lowest button named `label`: the footer's, where the header has one of the name.
fn button(ui: &WebSweepDialogUnit, label: &str) -> ElementHandle {
    ElementHandle::find_by_accessible_label(ui, label)
        .filter(|found| found.accessible_role() == Some(AccessibleRole::Button))
        .max_by(|a, b| a.absolute_position().y.total_cmp(&b.absolute_position().y))
        .unwrap_or_else(|| panic!("no button {label:?} is in view"))
}

/// Turns the wheel by `delta_y` over the point `(x, y)` and lets the scrolling end.
fn scroll(ui: &WebSweepDialogUnit, (x, y): (f32, f32), delta_y: f32) {
    ui.window().dispatch_event(WindowEvent::PointerScrolled {
        position: LogicalPosition::new(x, y),
        delta_x: 0.0,
        delta_y,
    });
    pump(500);
}

/// The dialog in Two Tiers with a finished sweep and a selected pair.
fn two_tiers(width: f32, height: f32) -> WebSweepDialogUnit {
    let ui = WebSweepDialogUnit::new().expect("the unit is built");
    let model = ui.global::<SweepModel>();
    model.set_mode(1);
    model.set_has_results_2d(true);
    model.set_result_title_2d("15 pairs".into());
    model.set_cells_usable(true);
    model.set_cell_selected(true);
    model.set_status("Done.".into());
    resize!(ui, width, height);
    ui
}

#[test]
fn the_buttons_of_two_tiers_stay_in_a_low_window() {
    on_ui_thread(|| {
        for (width, height) in [(1200.0, 480.0), (1040.0, 480.0), (1200.0, 900.0)] {
            let ui = two_tiers(width, height);
            let frame = content(width, height);
            let places = BUTTONS.map(|label| place(&button(&ui, label)));
            for (part, label) in places.iter().zip(BUTTONS) {
                assert_inside(*part, frame, label);
                assert!(
                    (part.y - places[0].y).abs() < 0.5,
                    "{label} at {width} x {height}: {places:?}"
                );
            }
            let status = place(&find(&ui, AccessibleRole::Text, "Done."));
            assert!(
                status.y + status.height <= places[0].y + 0.5,
                "{status:?} {places:?}"
            );
            // The footer keeps its own height; a tall window gives the rest to the body.
            assert!(status.height < 20.0, "{width} x {height}: {status:?}");
        }

        let ui = two_tiers(1200.0, 480.0);
        let closed = Calls::<()>::default();
        let sink = closed.sink();
        ui.global::<SweepModel>().on_close(move || sink(()));
        click(&button(&ui, "Close"));
        assert_eq!(closed.take().len(), 1);
    });
}

#[test]
fn a_phone_scrolls_the_buttons_of_two_tiers_with_the_map() {
    on_ui_thread(|| {
        let ui = two_tiers(375.0, 700.0);
        assert!(!exists(&ui, "Refine Around This"));
        scroll(&ui, (187.5, 350.0), -4000.0);
        let refine = place(&button(&ui, "Refine Around This"));
        assert_inside(refine, content(375.0, 700.0), "Refine Around This");
        let first = place(&button(&ui, "Use These Angles"));
        assert!((refine.y - first.y).abs() > 1.0, "{first:?} {refine:?}");
    });
}

// ---- Design Settings -------------------------------------------------------------------------

/// Fails when a way out of the dialog tells Rust nothing, or opening it does.
#[test]
fn design_settings_reports_each_way_out() {
    on_ui_thread(|| {
        let ui = WebDesignSettingsUnit::new().expect("the unit is built");
        let model = ui.global::<DesignSettingsModel>();
        let closed = Calls::<()>::default();
        let sink = closed.sink();
        model.on_closed(move || sink(()));
        let open = || {
            ui.global::<DesignSettingsModel>().set_open(true);
            pump(0);
        };
        let ways: [(&str, &dyn Fn()); 4] = [
            ("Escape", &|| keys(&ui, "Escape")),
            ("a click beside the card", &|| click_at(&ui, 5.0, 5.0)),
            ("Close", &|| {
                click(&find(&ui, AccessibleRole::Button, "Close"));
            }),
            ("Rust", &|| {
                ui.global::<DesignSettingsModel>().set_open(false);
            }),
        ];
        for (way, close) in ways {
            open();
            assert_eq!(closed.take().len(), 0, "{way}");
            close();
            pump(0);
            assert!(!model.get_open(), "{way}");
            assert_eq!(closed.take().len(), 1, "{way}");
        }
        open();
        assert_eq!(closed.take().len(), 0);
    });
}

// ---- the legend of One Tier ------------------------------------------------------------------

/// The text of the legend's entry `n`: 21 bytes, so 189 px in the test font.
fn entry_text(n: u8) -> String {
    format!("Fire 71.10 to 79.6{n} %")
}

/// The dialog in One Tier with `entries` entries under the chart, scrolled until all of them
/// and the readout are in view.
fn one_tier(width: f32, height: f32, entries: u8) -> WebSweepDialogUnit {
    let ui = WebSweepDialogUnit::new().expect("the unit is built");
    let model = ui.global::<SweepModel>();
    model.set_has_results(true);
    model.set_legend(ModelRc::new(VecModel::from(
        (0..entries)
            .map(|n| SweepLegendItem {
                text: entry_text(n).into(),
                series: i32::from(n),
            })
            .collect::<Vec<_>>(),
    )));
    model.set_readout_text("At 41.00".into());
    resize!(ui, width, height);
    pump(600);
    for _ in 0..40 {
        if legend_entries(&ui).len() == usize::from(entries) && exists(&ui, "At 41.00") {
            break;
        }
        scroll(&ui, (width / 2.0, height / 2.0), -40.0);
    }
    ui
}

fn legend_entries(ui: &WebSweepDialogUnit) -> Vec<ElementHandle> {
    ElementHandle::find_by_element_id(ui, "SweepChart::legend-entry").collect()
}

#[test]
fn every_entry_of_the_sweep_legend_shows_its_range() {
    on_ui_thread(|| {
        for (width, per_line) in [(1200.0, 5_u8), (375.0, 1)] {
            let ui = one_tier(width, 1000.0, 10);
            let found = legend_entries(&ui);
            assert_eq!(found.len(), 10, "{width}");
            let places: Vec<Place> = (0..10)
                .map(|n| {
                    let text = entry_text(n);
                    let entry = found
                        .iter()
                        .find(|entry| {
                            entry
                                .accessible_label()
                                .is_some_and(|label| label.as_str() == text.as_str())
                        })
                        .unwrap_or_else(|| panic!("no entry {text:?} at {width}"));
                    place(entry)
                })
                .collect();
            for (n, part) in (0_u8..).zip(&places) {
                assert!((part.width - 189.0).abs() < 0.5, "{width} {n}: {part:?}");
                assert!(part.height <= 13.5, "{width} {n}: {part:?}");
                let x = f32::from(n % per_line).mul_add(190.0, places[0].x);
                let y = f32::from(n / per_line).mul_add(13.0, places[0].y);
                assert!(
                    (part.x - x).abs() < 0.5 && (part.y - y).abs() < 0.5,
                    "{width} {n}: {part:?}, wanted {x} {y}"
                );
            }
            let readout = place(&find(&ui, AccessibleRole::Text, "At 41.00"));
            let last = places[9].y + 13.0;
            assert!(readout.y >= last - 0.5, "{width}: {readout:?} {last}");
        }
    });
}

/// The room between the axis caption and the readout under `entries` legend entries.
fn legend_room(entries: u8) -> f32 {
    let ui = one_tier(1200.0, 1000.0, entries);
    let axis = place(&find(&ui, AccessibleRole::Text, "Angle (Degrees)"));
    let readout = place(&find(&ui, AccessibleRole::Text, "At 41.00"));
    readout.y - (axis.y + axis.height)
}

#[test]
fn the_legend_has_as_many_lines_as_it_needs() {
    on_ui_thread(|| {
        let none = legend_room(0);
        for (entries, height) in [(1, 13.0), (5, 13.0), (6, 26.0), (10, 26.0)] {
            let added = legend_room(entries) - none;
            assert!((added - height).abs() < 0.5, "{entries}: {added}");
        }
    });
}
