//! The History tab as a unit: a row's box holds the words it is given or the picture, the box
//! has the height the picture is drawn for, and the keyboard outline follows the moves.

use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, EditorModel, HistoryModel, HistoryRowData, HistoryTabUnit, HistoryThumb,
    PreferencesModel, exists, find, find_id, keys, on_ui_thread, pump,
};
use slint::{ComponentHandle, Image, ModelRc, Rgba8Pixel, SharedPixelBuffer, VecModel};
use std::{cell::Cell, rc::Rc};

/// A tab in the Simple interface that can be used, listing steps `newest` down to 0 with the
/// design at the newest one.
fn tab(newest: i32) -> HistoryTabUnit {
    let ui = HistoryTabUnit::new().expect("the unit is built");
    ui.global::<PreferencesModel>().set_simple_mode(true);
    ui.global::<EditorModel>().set_enabled(true);
    let rows: Vec<HistoryRowData> = (0..=newest)
        .rev()
        .map(|position| HistoryRowData {
            position,
            title: format!("Change {position}").into(),
            detail: format!("Step {position}").into(),
            current: position == newest,
            start: position == 0,
            ..HistoryRowData::default()
        })
        .collect();
    let history = ui.global::<HistoryModel>();
    history.set_step_count(newest);
    history.set_current_position(newest);
    history.set_rows(ModelRc::new(VecModel::from(rows)));
    ui
}

/// A row's box while there is no picture.
fn words(text: &str, waiting: bool) -> HistoryThumb {
    HistoryThumb {
        picture: Image::default(),
        waiting,
        text: text.into(),
    }
}

#[test]
fn a_row_shows_the_words_or_the_picture() {
    on_ui_thread(|| {
        let ui = tab(2);
        let drawn = Rc::new(Cell::new(false));
        let answered = Rc::clone(&drawn);
        let history = ui.global::<HistoryModel>();
        history.on_thumbnail(move |position, _version| match position {
            2 if !answered.get() => words("Drawing", true),
            1 => words("Not a Closed Solid", false),
            _ => HistoryThumb {
                picture: Image::from_rgba8(SharedPixelBuffer::<Rgba8Pixel>::new(4, 4)),
                waiting: false,
                text: "".into(),
            },
        });
        pump(0);
        assert!(exists(&ui, "Drawing"));
        assert!(exists(&ui, "Not a Closed Solid"));
        assert!(!exists(&ui, "Does Not Solve"));

        drawn.set(true);
        history.set_thumb_version(1);
        pump(0);
        assert!(!exists(&ui, "Drawing"));
    });
}

#[test]
fn a_history_row_describes_waiting_unavailable_and_ready_previews() {
    on_ui_thread(|| {
        let ui = tab(0);
        let stage = Rc::new(Cell::new(0));
        let answer = Rc::clone(&stage);
        let history = ui.global::<HistoryModel>();
        history.on_thumbnail(move |_, _| match answer.get() {
            0 => words("Drawing", true),
            1 => words("Not a Closed Solid", false),
            _ => HistoryThumb {
                picture: Image::from_rgba8(SharedPixelBuffer::<Rgba8Pixel>::new(4, 4)),
                waiting: false,
                text: "".into(),
            },
        });
        let editor = ui.global::<EditorModel>();
        let row = || find(&ui, AccessibleRole::ListItem, "Change 0, Step 0, now");
        let states = [
            " Drawing preview.",
            " Preview unavailable: Not a Closed Solid.",
            "",
        ];
        for (version, preview) in (0..).zip(states) {
            stage.set(version);
            history.set_thumb_version(version);
            for (enabled, action) in [
                (true, "The design stands at this step now."),
                (
                    false,
                    "Going to a step is switched off while the editor is\nbusy or the lesson has switched off Undo and Redo.",
                ),
            ] {
                editor.set_enabled(enabled);
                pump(0);
                assert_eq!(
                    row().accessible_description().as_deref(),
                    Some(format!("{action}{preview}").as_str())
                );
                assert_eq!(row().accessible_enabled(), Some(enabled));
            }
        }
    });
}

#[test]
fn one_history_cursor_reaches_every_row_and_never_activates_a_disabled_row() {
    on_ui_thread(|| {
        let ui = tab(4);
        let history = ui.global::<HistoryModel>();
        let jumps = Calls::default();
        history.on_jump(jumps.sink());
        history.on_thumbnail(|_, _| words("Drawing", true));
        pump(0);
        keys(&ui, "Tab");
        keys(&ui, "Home");
        keys(&ui, "Return");
        for key in ["Space", "Return", "Space"] {
            keys(&ui, "Down");
            keys(&ui, key);
        }
        keys(&ui, "End");
        keys(&ui, "Return");
        assert_eq!(jumps.take(), [4, 3, 2, 1, 0]);

        ui.global::<EditorModel>().set_enabled(false);
        pump(0);
        for (move_to, activate) in [("Home", "Return"), ("End", "Space"), ("Up", "Return")] {
            keys(&ui, move_to);
            keys(&ui, activate);
        }
        assert_eq!(jumps.take(), [] as [i32; 0]);
    });
}

#[test]
fn the_history_picture_box_has_the_height_rust_draws_for() {
    on_ui_thread(|| {
        let ui = tab(0);
        ui.global::<HistoryModel>()
            .on_thumbnail(|_, _| words("Drawing", true));
        pump(0);
        let height = find_id(&ui, "HistoryRowView::picture_box").size().height;
        assert!((height - 48.0).abs() < 0.01, "{height}");
        let stated = ui.global::<HistoryModel>().get_picture_height();
        assert!((height - stated).abs() < 0.01, "{height} and {stated}");
    });
}

#[test]
fn the_outline_returns_to_the_current_step_when_the_history_moves() {
    on_ui_thread(|| {
        let ui = tab(3);
        let history = ui.global::<HistoryModel>();
        history.on_thumbnail(|_, _| words("Drawing", true));
        let jumps = Calls::default();
        history.on_jump(jumps.sink());
        pump(0);

        keys(&ui, "Tab");
        keys(&ui, "Down");
        keys(&ui, "Return");
        assert_eq!(jumps.take(), [2]);

        keys(&ui, "Down");
        history.set_moves(1);
        pump(0);
        keys(&ui, "Return");
        assert_eq!(jumps.take(), [3], "the outline went back");

        keys(&ui, "Down");
        history.set_current_position(1);
        pump(0);
        keys(&ui, "Return");
        assert_eq!(jumps.take(), [2], "the position alone moves no outline");
    });
}
