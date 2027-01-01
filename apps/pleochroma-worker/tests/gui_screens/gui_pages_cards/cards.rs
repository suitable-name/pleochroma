//! The Library card, the "THIS COMPUTER" card and the Devices row at the smallest window: every
//! element of a card lies inside the card's own geometry, with long values.
//!
//! A card that is too short shows as an element whose bottom edge lies below the card's bottom
//! edge (or whose right edge lies beyond the card's), so the checks compare positions and sizes
//! the window reports, never pixels. Scroll to expose the lower Library card at both heights.

use crate::{
    SCALE,
    gui_parts::{expect, labelled, window},
    model, s,
};
use pleochroma_worker::{
    control::backend::CoordinatorState,
    gui::{
        app::{ActiveBackend, AppWindow, DeviceRowData, DevicesState, LibraryState, RenderState},
        pages::library,
    },
    test_support::gui::FakeBackend,
};
use slint::{ComponentHandle, LogicalPosition, platform::WindowEvent};
use std::sync::Arc;
use uiprobe::{ElementHandle, prelude::*, screenshot};

/// A library path with no room on a line at the smallest window.
const LONG_PATH: &str = "D:/Gem Libraries/Studio Archive/2026/Customer Designs With A Very Long Folder Name/Master Collection Of Faceted Stones/library-of-all-the-designs-ever-made.sqlite";

/// A graphics card line and a state line no row of the card has room for.
const LONG_HARDWARE: &str = "Studio render workstation with the extra long computer name 7 (NVIDIA GeForce RTX 5090 Laptop GPU, 24 GB)";
const LONG_STATE: &str = "Rendering · Phone with a long name · Live view of a design";

/// Left, top, right and bottom edge of an element, in window coordinates.
type Edges = (f32, f32, f32, f32);

/// The edges of `element`.
fn edges(element: &ElementHandle) -> Edges {
    let at = element.absolute_position();
    let size = element.size();
    (at.x, at.y, at.x + size.width, at.y + size.height)
}

/// Gives `window` the size `(width, height)`.
fn resize(window: &AppWindow, width: u32, height: u32) {
    screenshot::set_window_size(window.window(), (width, height), SCALE);
    pump(300);
}

/// Find the card through its required contents, independently of any coordinates.
/// The Slint tree supplies all visible descendants, including those outside the card.
fn check_card(window: &AppWindow, labels: &[&str], what: &str) -> Result<(), Finding> {
    let cards = ElementHandle::find_by_element_type_name(window, "KitCard");
    for card in cards {
        let children = card.query_descendants().find_all();
        if !labels.iter().all(|label| {
            children.iter().any(|child| {
                child
                    .accessible_label()
                    .is_some_and(|text| text.as_str() == *label)
                    && child.size().width > 0.0
                    && child.size().height > 0.0
            })
        }) {
            continue;
        }
        let bounds = edges(&card);
        let slack = 0.5;
        for child in children {
            let at = edges(&child);
            // Empty layout spacers have no visible area.
            if child.size().width <= 0.0 || child.size().height <= 0.0 {
                continue;
            }
            expect(
                at.0 >= bounds.0 - slack
                    && at.1 >= bounds.1 - slack
                    && at.2 <= bounds.2 + slack
                    && at.3 <= bounds.3 + slack,
                &format!(
                    "{what}: {:?} {:?} at {at:?} exceeds {bounds:?}",
                    child.type_name(),
                    child.accessible_label()
                ),
            )?;
        }
        return Ok(());
    }
    Err(Finding::simple(
        "cards",
        format!("{what}: no card with visible {labels:?}"),
    ))
}

/// The Library page with a long path, showing the card of a library that is served.
fn library_page() -> Result<AppWindow, Finding> {
    let window = window(4)?;
    let active = ActiveBackend::new(Arc::new(FakeBackend::new(CoordinatorState::Running)));
    library::wire(&window, &active);
    let state = window.global::<LibraryState>();
    state.set_loaded(true);
    state.set_has_library(true);
    state.set_read_only(true);
    state.set_path(s(LONG_PATH));
    state.set_designs_text(s("4,812"));
    state.set_denied_reason(s(
        "Only the owner of this coordinator changes its library, and a remote coordinator is managed from its own computer.",
    ));
    Ok(window)
}

/// The Library page's cards hold everything they show, with a long library path, at the smallest
/// window width: the card takes its height from its content.
pub(super) fn library_cards_hold_their_content() -> Result<(), Finding> {
    for height in [480, 760] {
        let window = library_page()?;
        resize(&window, 640, height);
        check_card(
            &window,
            &[
                "Design library",
                &format!("Library file: {LONG_PATH}"),
                "Change…",
            ],
            &format!("Library at 640 x {height}"),
        )?;
        let position = LogicalPosition::new(360.0, 250.0);
        window
            .window()
            .dispatch_event(WindowEvent::PointerMoved { position });
        window
            .window()
            .dispatch_event(WindowEvent::PointerScrolled {
                position,
                delta_x: 0.0,
                delta_y: -800.0,
            });
        pump(300);
        check_card(
            &window,
            &[
                "Rendering only (no library)",
                "Devices can send renders, but they cannot search or open designs on this coordinator.",
            ],
            &format!("Rendering only at 640 x {height}"),
        )?;
    }
    Ok(())
}

/// The "THIS COMPUTER" card holds everything it shows, with a long graphics card name and a long
/// state, at the smallest window width.
pub(super) fn this_computer_card_holds_its_content() -> Result<(), Finding> {
    let window = window(2)?;
    let state = window.global::<RenderState>();
    state.set_loaded(true);
    state.set_own_hardware(s(LONG_HARDWARE));
    state.set_own_state(s(LONG_STATE));
    state.set_own_level(1);
    for height in [480, 760] {
        resize(&window, 640, height);
        check_card(
            &window,
            &["Render on this computer", LONG_HARDWARE, LONG_STATE],
            &format!("THIS COMPUTER at 640 x {height}"),
        )?;
    }
    Ok(())
}

/// A device row at the smallest window shows its "since" column inside the row: the column the
/// page always shows (the page is never narrower than the minimum, so no width test hides it).
pub(super) fn device_row_shows_its_since_column_at_the_smallest_window() -> Result<(), Finding> {
    // A runtime check alone cannot distinguish the old always-true >= 560px branches.
    let source = include_str!("../../../ui/pages/devices.slint");
    let compact: String = source
        .lines()
        .map(|line| line.split("//").next().unwrap_or_default())
        .flat_map(str::split_whitespace)
        .collect();
    for comparison in ["width>=", "width>", "width<=", "width<"] {
        for tail in compact.split(comparison).skip(1) {
            if let Some((threshold, _)) = tail.split_once("px")
                && let Ok(px) = threshold.parse::<f32>()
            {
                expect(
                    px > 584.0,
                    &format!("unreachable Devices layout below {px}px"),
                )?;
            }
        }
    }
    let window = window(1)?;
    let row = DeviceRowData {
        name: s("Pixel"),
        kind: s("Phone · Android"),
        icon: 0,
        online: true,
        since: s("Connected since 14:02"),
        ..DeviceRowData::default()
    };
    window
        .global::<DevicesState>()
        .set_devices(model(vec![row]));
    for (width, height) in [(640, 480), (640, 760)] {
        resize(&window, width, height);
        let rows = labelled(
            &window,
            "Pixel, Phone · Android, online, Connected since 14:02",
        );
        let Some(row) = rows.first() else {
            return Err(Finding::simple(
                "devices",
                format!("the device row is not on screen at {width} x {height}"),
            ));
        };
        let row = edges(row);
        let since: Vec<Edges> = labelled(&window, "Connected since 14:02")
            .iter()
            .map(edges)
            .filter(|text| text.1 >= row.1 - 0.5 && text.3 <= row.3 + 0.5)
            .collect();
        expect(
            since
                .iter()
                .any(|text| text.2 - text.0 > 1.0 && text.0 >= row.0 && text.2 <= row.2 + 0.5),
            &format!("the since column is missing or outside its row at {width} x {height}"),
        )?;
    }
    Ok(())
}
