//! The note of a trial, the actions of the trial card around it, and what Delete answers.

use super::super::{Hub, actions, saved_note, with_hub};
use super::keep;
use crate::{MainWindow, TrialRow, TrialsModel, TypedDrafts, gui::editor::state::EditorState};
use pleochroma_cut_ui_units::{Calls, on_ui_thread};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::{cell::Cell, rc::Rc};

const TOO_LONG: &str = "Use a shorter note: a trial note holds 200 characters, this one has 201.";
const GONE: &str = "The trial is not in the list any more.";
const NO_PICK: &str = "Click a trial first.";

fn open_design() -> EditorState {
    let mut state = EditorState::fresh();
    state.has_design = true;
    state
}

/// Puts `count` trials into the window's hub.
fn keep_trials(count: usize) {
    let state = open_design();
    for _ in 0..count {
        let _ = with_hub(|hub| keep(hub, &state));
    }
}

#[test]
fn a_note_is_kept_for_the_trial_it_names() {
    let mut hub = Hub::default();
    let state = open_design();
    keep(&mut hub, &state);
    keep(&mut hub, &state);
    let gone = || Err(GONE.to_owned());

    assert_eq!(hub.keep_note("1", " steeper crown "), Ok(()));
    assert_eq!(hub.note_of("1"), Some("steeper crown"));
    assert_eq!(
        hub.keep_note("1", &"a".repeat(201)),
        Err(TOO_LONG.to_owned())
    );
    assert_eq!(hub.note_of("1"), Some("steeper crown"));
    assert_eq!(hub.note_of("2"), Some(""));
    for number in ["7", "x", ""] {
        assert_eq!(hub.keep_note(number, "x"), gone(), "{number}");
        assert_eq!(hub.note_of(number), None, "{number}");
    }
    assert_eq!(hub.keep_note("1", ""), Ok(()));
    assert_eq!(hub.note_of("1"), Some(""));
    assert_eq!(hub.note_of("2"), Some(""));
}

#[test]
fn the_note_callback_answers_the_hub() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        actions::wire(&ui);
        keep_trials(1);
        let model = ui.global::<TrialsModel>();
        let commit = |number: &str, text: &str| {
            let answer = model.invoke_commit_trial_note(number.into(), text.into());
            assert!(!ui.get_toast_visible(), "no message");
            answer
        };
        assert_eq!(commit("1", "steeper crown"), "");
        assert_eq!(commit("1", &"a".repeat(201)), TOO_LONG);
        assert_eq!(commit("7", "x"), GONE);
        assert_eq!(
            with_hub(|_| commit("1", "x")).as_deref(),
            Some("The editor is busy. Try again in a moment.")
        );

        assert_eq!(saved_note(&ui, "1").as_deref(), Some("steeper crown"));
        assert_eq!(saved_note(&ui, "7"), None);
        model.set_rows(ModelRc::new(VecModel::from(vec![TrialRow {
            number: 1,
            note: "on screen".into(),
            ..TrialRow::default()
        }])));
        let on_screen = with_hub(|_| {
            (
                saved_note(&ui, "1"),
                saved_note(&ui, "7"),
                saved_note(&ui, "x"),
            )
        });
        assert_eq!(on_screen, Some((Some("on screen".into()), None, None)));
        assert!(!ui.get_toast_visible());
        crate::gui::window_local::release_all();
    });
}

#[test]
fn deleting_a_trial_drops_its_typed_note_in_silence() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        actions::wire(&ui);
        keep_trials(2);
        let _ = with_hub(|hub| hub.pick(Some(1), None));
        let discarded = Calls::<SharedString>::default();
        ui.global::<TypedDrafts>().on_discard(discarded.sink());
        let model = ui.global::<TrialsModel>();

        model.invoke_delete();
        assert_eq!(discarded.take(), ["trial-note:1"]);
        assert_eq!(
            with_hub(|hub| hub.note_of("1").is_none() && hub.note_of("2").is_some()),
            Some(true)
        );
        assert!(!ui.get_toast_visible());

        model.invoke_delete();
        assert_eq!(discarded.take(), [] as [slint::SharedString; 0]);
        assert_eq!(ui.get_toast_message().as_str(), NO_PICK);
        crate::gui::window_local::release_all();
    });
}

#[test]
fn the_trial_that_moves_up_takes_the_place() {
    let cases: [(&[i32], i32, i32); 6] = [
        (&[5, 2, 9], 2, 9),
        (&[5, 2, 9], 5, 2),
        (&[5, 2, 9], 9, 2),
        (&[5], 5, -1),
        (&[], 5, -1),
        (&[5, 2], 7, -1),
    ];
    for (shown, removed, expected) in cases {
        assert_eq!(
            actions::next_in_place(shown, removed),
            expected,
            "{shown:?} {removed}"
        );
    }
}

#[test]
fn delete_answers_the_trial_in_its_place() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        actions::wire(&ui);
        keep_trials(3);
        let model = ui.global::<TrialsModel>();
        let rows: Vec<TrialRow> = [3, 1, 2]
            .into_iter()
            .map(|number| TrialRow {
                number,
                ..TrialRow::default()
            })
            .collect();
        model.set_rows(ModelRc::new(VecModel::from(rows)));
        let _ = with_hub(|hub| hub.pick(Some(1), None));

        assert_eq!(model.invoke_delete(), 2);
        assert_eq!(model.invoke_delete(), -1);
        crate::gui::window_local::release_all();
    });
}

#[test]
fn the_actions_of_the_card_stop_at_a_refused_text() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        actions::wire(&ui);
        // 2 is "refused".
        let answer = Rc::new(Cell::new(2));
        ui.global::<TypedDrafts>().on_settle({
            let answer = Rc::clone(&answer);
            move || answer.get()
        });
        let model = ui.global::<TrialsModel>();
        let actions: [&dyn Fn(); 3] = [
            &|| model.invoke_compare(),
            &|| model.invoke_set_as_baseline(),
            &|| model.invoke_save_as_variant(),
        ];
        for action in actions {
            action();
            assert!(!ui.get_toast_visible());
        }
        answer.set(0);
        for action in actions {
            action();
            assert!(ui.get_toast_visible());
            assert_eq!(ui.get_toast_message().as_str(), NO_PICK);
            ui.set_toast_visible(false);
        }
        crate::gui::window_local::release_all();
    });
}
