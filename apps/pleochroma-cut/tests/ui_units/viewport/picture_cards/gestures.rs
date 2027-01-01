//! Sizing and layout of the gestures card as rows and notes change.

use pleochroma_cut_ui_units::{
    AccessibleRole, ElementHandle, GestureRow, GesturesUnit, click, find, on_ui_thread, pump,
};

/// The open card of seven rows, of which the first `shown` are drawn, with `room_above` px over
/// the button.
fn open_card(shown: u8, room_above: f32, use_platform_font: bool) -> GesturesUnit {
    let ui = GesturesUnit::new().expect("the unit is built");
    ui.set_use_platform_font(use_platform_font);
    let rows: Vec<GestureRow> = (0..7_u8)
        .map(|row| GestureRow {
            k: format!("Key {row}").into(),
            v: "Does it".into(),
            shown: row < shown,
        })
        .collect();
    ui.set_items(slint::ModelRc::new(slint::VecModel::from(rows)));
    ui.set_rows(i32::from(shown));
    ui.set_room_above(room_above);
    pump(0);
    click(&find(&ui, AccessibleRole::Button, "Gestures"));
    ui
}

fn card_height(ui: &GesturesUnit) -> f32 {
    find(ui, AccessibleRole::Groupbox, "Mouse gestures")
        .size()
        .height
}

/// Fails when a row that is not shown takes room, or the two sizes of the card change.
#[test]
fn the_card_grows_by_one_row_height_per_row() {
    on_ui_thread(|| {
        for (room_above, step) in [(1000.0_f32, 27.0_f32), (100.0, 24.0)] {
            let heights = [5, 6, 7].map(|shown| card_height(&open_card(shown, room_above, false)));
            for pair in heights.windows(2) {
                let grown = pair[1] - pair[0];
                assert!((grown - step).abs() < 0.5, "{room_above}: {heights:?}");
            }
        }
    });
}

/// Fails when the tight threshold ignores either the row count or the measured note.
#[test]
fn the_card_turns_tight_when_the_room_runs_out() {
    const SHORT: &str = "Drag to orbit.";
    const TWO_LINES: &str = "Drag to orbit.\nScroll to zoom.";
    const WRAPPED: &str = "Drag the picture to orbit the stone. Drag the picture to orbit the stone. Drag the picture to orbit the stone.";
    on_ui_thread(|| {
        for shown in [6, 7] {
            // FixedTestFont only recognizes explicit newlines. The platform font exercises
            // Slint's real width-constrained line layout with the same production component.
            let ui = open_card(shown, 1000.0, true);
            let bare_loose = card_height(&ui);
            ui.set_room_above(100.0);
            pump(0);
            let bare_tight = card_height(&ui);
            let last = format!("Key {}", shown - 1);
            let heights = ["", SHORT, TWO_LINES, WRAPPED].map(|note| {
                ui.set_room_above(1000.0);
                ui.set_extra_line(note.into());
                pump(0);
                let measured = card_height(&ui);
                ui.set_room_above(measured + 8.0);
                pump(0);
                let loose = assert_gesture_layout(&ui, &last, note, bare_loose, 7.0, 27.0);
                ui.set_room_above(measured + 7.0);
                pump(0);
                let tight = assert_gesture_layout(&ui, &last, note, bare_tight, 4.0, 24.0);
                [loose, tight]
            });
            let [_, single, hard_break, wrapped] = heights;
            for ((single, hard_break), wrapped) in single.into_iter().zip(hard_break).zip(wrapped) {
                assert!(single > 0.0 && hard_break > single, "expected two measured lines");
                assert!(wrapped > single && wrapped >= hard_break, "the paragraph must wrap without a newline");
            }
        }
    });
}

fn assert_gesture_layout(
    ui: &GesturesUnit,
    last_row: &str,
    note: &str,
    bare: f32,
    gap: f32,
    row_step: f32,
) -> f32 {
    let card = find(ui, AccessibleRole::Groupbox, "Mouse gestures");
    let close = find(ui, AccessibleRole::Button, "Got It");
    assert_inside_card(&card, &close);
    let zero = find(ui, AccessibleRole::Text, "Key 0");
    let one = find(ui, AccessibleRole::Text, "Key 1");
    let apart = one.absolute_position().y - zero.absolute_position().y;
    assert!((apart - row_step).abs() < 0.5, "{note:?}: row step {apart}, expected {row_step}");
    let last = find(ui, AccessibleRole::Text, last_row);
    assert_inside_card(&card, &last);
    let last_bottom = last.absolute_position().y + last.size().height;
    let close_top = close.absolute_position().y;
    let height = if note.is_empty() {
        assert!(last_bottom <= close_top + 0.5);
        0.0
    } else {
        let text = find(ui, AccessibleRole::Text, note);
        assert_eq!(ElementHandle::find_by_accessible_label(ui, note).count(), 1);
        assert_inside_card(&card, &text);
        let note_top = text.absolute_position().y;
        assert!(last_bottom <= note_top + 0.5 && note_top + text.size().height <= close_top + 0.5);
        text.size().height
    };
    let growth = if note.is_empty() { 0.0 } else { height + gap };
    assert!((card.size().height - bare - growth).abs() < 0.5, "{note:?}: the card must grow by the note and its gap");
    height
}

fn assert_inside_card(card: &ElementHandle, content: &ElementHandle) {
    let (outer, size) = (card.absolute_position(), card.size());
    let (inner, content_size) = (content.absolute_position(), content.size());
    assert!(inner.x + 0.5 >= outer.x && inner.y + 0.5 >= outer.y);
    assert!(inner.x + content_size.width <= outer.x + size.width + 0.5);
    assert!(inner.y + content_size.height <= outer.y + size.height + 0.5);
}
