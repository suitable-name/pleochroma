//! The split handle: the size it reports for the pointer and the keys, its limits, and what a
//! screen reader hears of it. The command palette: its list shows every row whole and a page
//! is the rows it shows. The cover of a place on its way: what the place keeps, and its size.
//! A wrapped note: it is as high as its lines.

use pleochroma_cut_ui_units::{
    AccessibleLiveness, AccessibleRole, Calls, CommandPaletteModel, CommandPaletteUnit,
    ElementHandle, MessageLineUnit, PaletteRow, PreviewCoverUnit, SplitHandleUnit, Theme,
    WrapTextHeightUnit, click, exists, find, find_id, holds_focus, keys, on_ui_thread, pump,
    step_focus, type_text,
};
use slint::{
    ComponentHandle as _, LogicalPosition, ModelRc, SharedString, VecModel,
    platform::{Key, PointerEventButton, WindowEvent},
};

use crate::wrapping::wraps_at_words;

/// The message line of a photo window is as wide as the window's content, wraps its text and
/// keeps the height of one line for a short one.
#[test]
fn a_long_message_wraps_under_the_rig_row() {
    const LONG: &str = "A new rig with the default eight views. Edit them to match your rig, then \
                        press Save Rig.";
    on_ui_thread(|| {
        let ui = MessageLineUnit::new().expect("the unit is built");
        pleochroma_cut_ui_units::resize!(ui, 880.0, 200.0);
        ui.set_status_text(LONG.into());
        pump(0);
        assert!((ui.get_line_width() - 880.0).abs() < 0.1);
        // The test font breaks a text only at its line breaks: two lines show that the line
        // grows with them, the source that it wraps at its words.
        ui.set_status_text("A new rig with the default eight views.\nPress Save Rig.".into());
        pump(0);
        assert!(ui.get_line_height() >= 22.0, "{}", ui.get_line_height());
        assert!(wraps_at_words(
            "../../crates/pleochroma-ui-kit/ui/components/kit/wrap_text.slint",
            "note"
        ));
        ui.set_status_text("Saved the rig B.".into());
        pump(0);
        assert!(
            (ui.get_line_height() - 16.0).abs() < 0.1,
            "{}",
            ui.get_line_height()
        );
    });
}

/// The line is as high as its text and at least one line, and pushes what follows it down.
#[test]
fn a_long_message_wraps_and_pushes_the_photo_down() {
    // The test font breaks a text only at its line breaks.
    const LONG: &str = "Marks restored. If the alignment is shown as not used,\n\
                        align the mesh to the rig again; otherwise press Solve\n\
                        to solve them again.";
    on_ui_thread(|| {
        let ui = MessageLineUnit::new().expect("the unit is built");
        for short in ["", "Reading the photo..."] {
            ui.set_status_text(short.into());
            pump(0);
            assert!((ui.get_line_height() - 16.0).abs() < 0.1, "{short}");
            assert!((ui.get_body_y() - 16.0).abs() < 0.1, "{short}");
        }
        ui.set_status_text(LONG.into());
        pump(0);
        assert!(ui.get_line_height() > 22.0, "{}", ui.get_line_height());
        assert!((ui.get_body_y() - ui.get_line_height()).abs() < 0.1);
        assert!((ui.get_line_width() - 880.0).abs() < 0.1);
    });
}

/// The job comes before the error and the error before the status, each in its color.
#[test]
fn the_message_line_shows_the_job_then_the_error_then_the_status() {
    const TEXTS: [&str; 3] = ["Aligning...", "No rig.", "Ready."];
    on_ui_thread(|| {
        let ui = MessageLineUnit::new().expect("the unit is built");
        ui.set_busy_text(TEXTS[0].into());
        ui.set_error_text(TEXTS[1].into());
        ui.set_status_text(TEXTS[2].into());
        let check = |shown: &str, ink: slint::Color, live: AccessibleLiveness| {
            pump(0);
            assert_eq!(ui.get_shown().as_str(), shown);
            assert_eq!(ui.get_ink(), ink, "{shown}");
            for text in TEXTS {
                assert_eq!(exists(&ui, text), text == shown, "{text} beside {shown}");
            }
            let line = find(&ui, AccessibleRole::Text, shown);
            assert_eq!(line.accessible_live_region(), Some(live), "{shown}");
        };
        ui.set_busy(true);
        check(TEXTS[0], ui.get_secondary(), AccessibleLiveness::Polite);
        ui.set_busy(false);
        check(TEXTS[1], ui.get_danger(), AccessibleLiveness::Assertive);
        ui.set_error_text("".into());
        check(TEXTS[2], ui.get_secondary(), AccessibleLiveness::Polite);
    });
}

/// The palette with the rows "Command 1" to "Command n".
fn palette(count: usize) -> CommandPaletteUnit {
    let ui = CommandPaletteUnit::new().expect("the unit is built");
    let rows: Vec<PaletteRow> = (1..=count)
        .map(|n| PaletteRow {
            title: format!("Command {n}").into(),
            ..PaletteRow::default()
        })
        .collect();
    ui.global::<CommandPaletteModel>()
        .set_rows(ModelRc::new(VecModel::from(rows)));
    pump(0);
    ui
}

fn matching_list(ui: &CommandPaletteUnit) -> ElementHandle {
    find(ui, AccessibleRole::List, "Matching Commands")
}

/// The distances of the row `Command n` to the top and to the bottom edge of the list.
fn gaps(ui: &CommandPaletteUnit, n: usize) -> (f32, f32) {
    let list = matching_list(ui);
    let row = find(ui, AccessibleRole::ListItem, &format!("Command {n}"));
    let above = row.absolute_position().y - list.absolute_position().y;
    (above, list.size().height - above - row.size().height)
}

#[track_caller]
fn near(found: f32, expected: f32) {
    assert!((found - expected).abs() < 0.1, "{found} is not {expected}");
}

#[test]
fn every_row_of_the_palette_is_shown_whole() {
    on_ui_thread(|| {
        let ui = palette(1);
        near(matching_list(&ui).size().height, 46.0);
        let (above, below) = gaps(&ui, 1);
        near(above, 4.0);
        near(below, 4.0);

        let ui = palette(12);
        near(matching_list(&ui).size().height, 464.0);
        near(gaps(&ui, 1).0, 4.0);
        near(gaps(&ui, 12).1, 4.0);

        let ui = palette(20);
        let model = ui.global::<CommandPaletteModel>();
        near(matching_list(&ui).size().height, 464.0);
        model.set_selected(19);
        pump(0);
        near(gaps(&ui, 20).1, 4.0);
        model.set_selected(0);
        pump(0);
        near(gaps(&ui, 1).0, 4.0);
        // A row that is in view does not scroll the list.
        model.set_selected(5);
        pump(0);
        near(gaps(&ui, 1).0, 4.0);
        near(gaps(&ui, 6).0, 5.0f32.mul_add(38.0, 4.0));
        // New rows return to the top.
        model.set_selected(19);
        pump(0);
        model.set_generation(1);
        pump(0);
        near(gaps(&ui, 1).0, 4.0);

        let ui = palette(0);
        near(matching_list(&ui).size().height, 46.0);
        assert!(exists(&ui, "No commands match \"\"."));
    });
}

#[test]
fn a_page_of_the_palette_is_the_rows_it_shows() {
    on_ui_thread(|| {
        let ui = palette(20);
        let model = ui.global::<CommandPaletteModel>();
        for (window, shown, by) in [(900.0, 464.0, 11), (420.0, 271.6, 5)] {
            pleochroma_cut_ui_units::resize!(ui, 1000.0, window);
            pump(0);
            near(matching_list(&ui).size().height, shown);
            model.set_selected(0);
            pump(0);
            keys(&ui, "PageDown");
            assert_eq!(model.get_selected(), by);
            keys(&ui, "PageUp");
            assert_eq!(model.get_selected(), 0);
        }

        // One row shows: a page moves nowhere.
        pleochroma_cut_ui_units::resize!(ui, 1000.0, 150.0);
        pump(0);
        near(matching_list(&ui).size().height, 46.0);
        model.set_selected(3);
        pump(0);
        for key in ["PageDown", "PageUp"] {
            keys(&ui, key);
            assert_eq!(model.get_selected(), 3);
        }
    });
}

#[test]
fn the_palette_footer_reserves_room_for_both_actions_at_wide_and_narrow_sizes() {
    on_ui_thread(|| {
        let ui = palette(3);
        ui.global::<CommandPaletteModel>().invoke_open_palette();
        for (width, height) in [(1000.0, 900.0), (320.0, 150.0)] {
            pleochroma_cut_ui_units::resize!(ui, width, height);
            pump(0);

            let footer = find_id(&ui, "CommandPalette::footer");
            let help = find(
                &ui,
                AccessibleRole::Button,
                "Help: Open the manual page on the command palette and the keyboard",
            );
            let close = find(&ui, AccessibleRole::Button, "Close Command Palette");
            let origin = footer.absolute_position();
            let card_width = f32::min(560.0, width - 32.0);
            near(origin.x, (width - card_width) / 2.0);
            near(footer.size().width, card_width);
            assert!(origin.y >= 0.0 && origin.y + footer.size().height <= height);
            for action in [&help, &close] {
                near(action.size().width, 20.0);
                near(action.size().height, 20.0);
                near(action.absolute_position().y - origin.y, 4.0);
            }
            near(
                origin.x + card_width - close.absolute_position().x - close.size().width,
                12.0,
            );
            near(
                close.absolute_position().x - help.absolute_position().x - help.size().width,
                8.0,
            );

            let hint = find(
                &ui,
                AccessibleRole::Text,
                "Enter runs the highlighted command. Esc closes.",
            );
            let count = find(&ui, AccessibleRole::Text, "3 commands");
            assert!(
                hint.size().width < 470.0,
                "the instructions should give up space"
            );
            assert!(hint.absolute_position().x + hint.size().width <= count.absolute_position().x);
            assert!(count.absolute_position().x + count.size().width <= help.absolute_position().x);
        }
    });
}

#[test]
fn the_palette_names_its_search_and_can_close_without_running_a_command() {
    on_ui_thread(|| {
        let ui = palette(3);
        let model = ui.global::<CommandPaletteModel>();
        let actions = Calls::<i32>::default();
        model.on_activate(actions.sink());
        model.invoke_open_palette();
        pump(0);
        let search = find(&ui, AccessibleRole::TextInput, "Search Commands");
        assert_eq!(
            search.accessible_description().as_deref(),
            Some(
                "Search by command name. Up and Down choose a command, Enter runs it, and Escape closes the palette."
            )
        );

        keys(&ui, "Down");
        assert_eq!(model.get_selected(), 1);
        let close = || find(&ui, AccessibleRole::Button, "Close Command Palette");
        assert_eq!(close().accessible_enabled(), Some(true));
        assert_eq!(
            close().accessible_description().as_deref(),
            Some("Close the palette without running a command (Escape).")
        );
        close().invoke_accessible_default_action();
        assert!(!model.get_open());
        assert_eq!(actions.take(), [] as [i32; 0]);

        model.invoke_open_palette();
        pump(0);
        click(&close());
        assert!(!model.get_open());
        assert_eq!(actions.take(), [] as [i32; 0]);

        model.invoke_open_palette();
        pump(0);
        keys(&ui, "Escape");
        assert!(!model.get_open());
        assert_eq!(actions.take(), [] as [i32; 0]);
    });
}

const KEYS: &str = "SplitHandle::keys";
const LABEL: &str = "Side Panel Width";

fn unit(vertical: bool, size: f32) -> (SplitHandleUnit, Calls<f32>) {
    let ui = SplitHandleUnit::new().expect("the unit is built");
    ui.set_vertical(vertical);
    ui.set_size(size);
    let sizes = Calls::<f32>::default();
    ui.on_resized(sizes.sink());
    pump(0);
    (ui, sizes)
}

/// The middle of the bar, moved by `offset` along the axis it resizes.
fn middle(ui: &SplitHandleUnit, offset: f32) -> LogicalPosition {
    let along = 1600.0 - ui.get_size() - 3.0 + offset;
    if ui.get_vertical() {
        LogicalPosition::new(800.0, along)
    } else {
        LogicalPosition::new(along, 800.0)
    }
}

fn move_to(ui: &SplitHandleUnit, position: LogicalPosition) {
    ui.window()
        .dispatch_event(WindowEvent::PointerMoved { position });
    pump(0);
}

fn press(ui: &SplitHandleUnit, position: LogicalPosition, button: PointerEventButton) {
    move_to(ui, position);
    ui.window()
        .dispatch_event(WindowEvent::PointerPressed { position, button });
    pump(0);
}

fn release(ui: &SplitHandleUnit, position: LogicalPosition, button: PointerEventButton) {
    ui.window()
        .dispatch_event(WindowEvent::PointerReleased { position, button });
    pump(0);
}

/// `from`, moved by `offset` along the axis the bar resizes.
fn along(ui: &SplitHandleUnit, from: LogicalPosition, offset: f32) -> LogicalPosition {
    if ui.get_vertical() {
        LogicalPosition::new(from.x, from.y + offset)
    } else {
        LogicalPosition::new(from.x + offset, from.y)
    }
}

/// Where the bar's middle is now, along the axis it resizes.
fn bar_middle(ui: &SplitHandleUnit) -> f32 {
    if ui.get_vertical() {
        ui.get_bar_y() + 3.0
    } else {
        ui.get_bar_x() + 3.0
    }
}

#[test]
fn a_split_handle_waits_for_the_pointer_to_come_back() {
    on_ui_thread(|| {
        for vertical in [false, true] {
            let (ui, sizes) = unit(vertical, 700.0);
            let button = PointerEventButton::Left;
            let start = middle(&ui, 0.0);
            press(&ui, start, button);
            let steps: [(f32, Option<f32>, bool); 7] = [
                (60.0, Some(640.0), true),
                (300.0, Some(600.0), false),
                (150.0, None, false),
                (60.0, Some(640.0), true),
                (-100.0, Some(800.0), true),
                (-400.0, Some(1000.0), false),
                (-200.0, Some(900.0), true),
            ];
            let mut last = start;
            for (offset, reported, inside) in steps {
                last = along(&ui, start, offset);
                move_to(&ui, last);
                let case = format!("vertical {vertical}, offset {offset}");
                assert_eq!(sizes.take(), Vec::from_iter(reported), "{case}");
                if inside {
                    let pointer = if vertical { last.y } else { last.x };
                    assert!((bar_middle(&ui) - pointer).abs() < 0.5, "{case}");
                }
            }
            release(&ui, last, button);
            move_to(&ui, along(&ui, last, 10.0));
            assert_eq!(
                sizes.take(),
                Vec::<f32>::new(),
                "vertical {vertical}: released"
            );
        }
    });
}

#[test]
fn a_press_against_the_limit_reports_nothing() {
    on_ui_thread(|| {
        let left = PointerEventButton::Left;

        let (ui, sizes) = unit(false, 600.0);
        let start = middle(&ui, 0.0);
        press(&ui, start, left);
        move_to(&ui, along(&ui, start, 50.0));
        assert_eq!(sizes.take(), Vec::<f32>::new(), "against the limit");

        let (ui, sizes) = unit(false, 700.0);
        ui.set_stores(false);
        let start = middle(&ui, 0.0);
        press(&ui, start, left);
        move_to(&ui, along(&ui, start, 20.0));
        move_to(&ui, along(&ui, start, 40.0));
        assert_eq!(sizes.take(), [680.0, 660.0], "counted from the press");
        assert!((ui.get_size() - 700.0).abs() < 0.5);

        let (ui, sizes) = unit(false, 700.0);
        let start = middle(&ui, 0.0);
        press(&ui, start, PointerEventButton::Right);
        move_to(&ui, along(&ui, start, 50.0));
        assert_eq!(sizes.take(), Vec::<f32>::new(), "right button");

        let (ui, sizes) = unit(false, 700.0);
        let start = middle(&ui, 0.0);
        press(&ui, start, left);
        release(&ui, start, left);
        assert_eq!(sizes.take(), Vec::<f32>::new(), "no move");
    });
}

#[test]
fn a_drag_against_a_window_limit_keeps_a_larger_choice() {
    on_ui_thread(|| {
        let left = PointerEventButton::Left;
        for vertical in [false, true] {
            let (ui, sizes) = unit(vertical, 700.0);
            // 700px is the drawn width of a choice that does not fit: the limit is there.
            ui.set_largest(700.0);
            pump(0);
            for (offset, reported, size) in [(-10.0, None, 700.0), (10.0, Some(690.0), 690.0)] {
                let start = middle(&ui, 0.0);
                press(&ui, start, left);
                let end = along(&ui, start, offset);
                move_to(&ui, end);
                release(&ui, end, left);
                let case = format!("vertical {vertical}, offset {offset}");
                assert_eq!(sizes.take(), Vec::from_iter(reported), "{case}");
                assert!((ui.get_size() - size).abs() < 0.5, "{case}");
            }
        }
    });
}

/// Tabs until the bar's scope holds the keyboard.
fn take_keyboard(ui: &SplitHandleUnit) {
    for _ in 0..5 {
        if holds_focus(ui, KEYS) {
            break;
        }
        step_focus(ui, true);
        pump(0);
    }
    assert!(holds_focus(ui, KEYS), "Tab never reached the bar");
}

#[test]
fn a_split_handle_works_from_the_keyboard() {
    on_ui_thread(|| {
        let (ui, sizes) = unit(false, 700.0);
        let fell = Calls::<SharedString>::default();
        ui.on_fell_through(fell.sink());
        take_keyboard(&ui);
        let rows: [(&str, Option<f32>); 8] = [
            ("Left", Some(716.0)),
            ("Right", Some(700.0)),
            ("Right", Some(684.0)),
            ("Home", Some(600.0)),
            ("Right", None),
            ("End", Some(1000.0)),
            ("Left", None),
            ("Right", Some(984.0)),
        ];
        for (chord, wanted) in rows {
            keys(&ui, chord);
            assert_eq!(sizes.take(), Vec::from_iter(wanted), "{chord}");
        }
        fell.clear();
        keys(&ui, "Up");
        assert!(
            fell.take().contains(&SharedString::from(Key::UpArrow)),
            "Up"
        );
        keys(&ui, "Ctrl+S");
        assert!(
            fell.take()
                .iter()
                .any(|text| text.eq_ignore_ascii_case("s")),
            "Ctrl+S"
        );
        assert_eq!(sizes.take(), Vec::<f32>::new(), "the other keys");

        let (ui, sizes) = unit(true, 700.0);
        let fell = Calls::<SharedString>::default();
        ui.on_fell_through(fell.sink());
        take_keyboard(&ui);
        for (chord, wanted) in [("Up", 716.0), ("Down", 700.0)] {
            keys(&ui, chord);
            assert_eq!(sizes.take(), [wanted], "flat: {chord}");
        }
        fell.clear();
        keys(&ui, "Left");
        assert!(
            fell.take().contains(&SharedString::from(Key::LeftArrow)),
            "Left"
        );
        assert_eq!(sizes.take(), Vec::<f32>::new());

        let (ui, sizes) = unit(false, 700.0);
        let bar = find(&ui, AccessibleRole::Slider, LABEL);
        assert_eq!(bar.accessible_description().as_deref(), Some("Drag it."));
        assert_eq!(bar.accessible_value().as_deref(), Some("700 px"));
        assert_eq!(bar.accessible_value_minimum(), Some(600.0));
        assert_eq!(bar.accessible_value_maximum(), Some(1000.0));
        assert_eq!(bar.accessible_value_step(), Some(16.0));
        bar.invoke_accessible_increment_action();
        pump(0);
        assert_eq!(sizes.take(), [716.0], "increment");
        bar.invoke_accessible_decrement_action();
        pump(0);
        assert_eq!(sizes.take(), [700.0], "decrement");
    });
}

const LOADING: &str = "Loading design preview...";

#[test]
fn a_covered_place_keeps_its_text_and_its_scroll_position() {
    on_ui_thread(|| {
        let ui = PreviewCoverUnit::new().expect("the unit is built");
        pump(0);
        click(&find(&ui, AccessibleRole::TextInput, "Note"));
        type_text(&ui, "42.5");
        ui.set_scrolled(-60.0);
        pump(0);

        ui.set_message(LOADING.into());
        ui.set_pending(true);
        pump(0);
        assert!(!exists(&ui, "Note"), "the place is hidden");
        assert!(exists(&ui, LOADING), "the placeholder is shown");

        ui.set_pending(false);
        pump(0);
        let field = find(&ui, AccessibleRole::TextInput, "Note");
        assert_eq!(field.accessible_value().as_deref(), Some("42.5"));
        assert!(
            (ui.get_scrolled() + 60.0).abs() < 0.1,
            "{}",
            ui.get_scrolled()
        );
        assert!(!exists(&ui, LOADING), "the placeholder is gone");
    });
}

#[test]
fn a_cover_asks_for_the_size_of_its_place() {
    on_ui_thread(|| {
        let ui = PreviewCoverUnit::new().expect("the unit is built");
        let long = "x".repeat(200);
        let mut sizes = Vec::new();
        for pending in [false, true] {
            for message in ["", long.as_str()] {
                ui.set_pending(pending);
                ui.set_message(message.into());
                pump(0);
                let size = find_id(&ui, "PreviewCoverUnit::sized").size();
                let case = format!("pending {pending}, {} characters", message.len());
                assert!(size.width >= 300.0, "{case}: width {}", size.width);
                assert!(size.height >= 120.0, "{case}: height {}", size.height);
                sizes.push(size);
            }
        }
        assert!(sizes.windows(2).all(|pair| pair[0] == pair[1]), "{sizes:?}");
    });
}

#[test]
fn a_wrapped_text_is_as_high_as_its_lines() {
    on_ui_thread(|| {
        let ui = WrapTextHeightUnit::new().expect("the unit is built");
        let measured = |room: f32| {
            ui.set_room(room);
            pump(0);
            (ui.get_note_height(), ui.get_below_top())
        };
        // The test font breaks a text only at its line breaks: the text brings them, and the
        // source says that the note wraps at its words.
        ui.set_words("one two three four".into());
        let (one_line, below) = measured(400.0);
        assert!(one_line > 0.0, "{one_line}");
        near(below, one_line);
        ui.set_words("one\ntwo\nthree\nfour".into());
        for room in [400.0, 60.0] {
            let (four_lines, below) = measured(room);
            near(four_lines, 4.0 * one_line);
            near(below, four_lines);
        }
        assert!(wraps_at_words(
            "../../crates/pleochroma-ui-kit/ui/components/kit/wrap_text.slint",
            "note"
        ));

        ui.set_words("".into());
        for room in [400.0, 60.0] {
            let (height, below) = measured(room);
            assert!(below >= height - 0.1, "{room}: {below} is above {height}");
        }
    });
}

#[test]
fn the_bar_is_filled_while_it_holds_the_keyboard() {
    on_ui_thread(|| {
        let (ui, _sizes) = unit(false, 700.0);
        let focus = slint::Brush::from(ui.global::<Theme>().get_accent_cyan_hover());
        pump(200);
        assert!(ui.get_fill() != focus, "without the keyboard");
        take_keyboard(&ui);
        pump(200);
        assert!(ui.get_fill() == focus, "with the keyboard");
    });
}
