use super::{
    BOARDS, MessageWindow, board::MessageBoard, install, tell, tell_in, work_in_main,
    MessageKind::{self, Error, Info, Success, Warning},
};
use crate::{HelpWindow, MainWindow, MessageModel};
use pleochroma_cut_ui_units::{on_ui_thread, pump};
use slint::{ComponentHandle, Model};

#[test]
fn a_message_stays_in_the_window_it_was_told_in() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the main window is built");
        let help = HelpWindow::new().expect("the help window is built");

        tell_in(&help, "no such page", Error);
        let id = help.messages().get_window_id();
        assert_ne!(id, 0);
        assert!(help.messages().get_visible());
        assert_eq!(help.messages().get_text(), "no such page");
        assert_eq!(help.messages().get_kind(), "error");
        assert_eq!(help.messages().get_rows().row_count(), 1);
        assert!(!ui.get_toast_visible());

        help.show().expect("the help window is shown");
        BOARDS.with_mut(|boards| boards.working = id);
        tell(&ui, "solved", Success);
        assert_eq!(help.messages().get_text(), "solved");
        assert_eq!(ui.get_toast_message(), "");
        assert_eq!(help.messages().get_window_id(), id);

        help.hide().expect("the help window is hidden");
        tell(&ui, "saved", Success);
        assert_eq!(ui.get_toast_message(), "saved");

        help.show().expect("the help window is shown again");
        work_in_main();
        tell(&ui, "here", Info);
        assert_eq!(ui.get_toast_message(), "here");

        BOARDS.with_mut(|boards| boards.working = id);
        help.hide().expect("the old help window is hidden");
        let old_help = help.as_weak();
        drop(help);
        assert!(old_help.upgrade().is_none());
        let other_help = HelpWindow::new().expect("another help window is built");
        install(&other_help);
        tell(&ui, "after", Info);
        assert_eq!(ui.get_toast_message(), "after");
        assert_eq!(BOARDS.peek(|boards| boards.joined.len()), 2);
        assert_ne!(other_help.messages().get_window_id(), id);
        super::post_to(id, "late", Error);
        assert_eq!(ui.get_toast_message(), "after");
        assert!(!other_help.messages().get_visible());
    });
}

fn newest_id(model: &MessageModel<'_>) -> i32 {
    model.get_rows().row_data(0).expect("a card is present").id
}

#[test]
fn a_passing_message_goes_three_and_a_half_seconds_after_it_was_drawn() {
    on_ui_thread(|| {
        let help = HelpWindow::new().expect("the help window is built");
        let model = help.messages();
        tell_in(&help, "a", Info);
        model.invoke_drawn(newest_id(&model));
        pump(3499);
        assert!(model.get_visible());
        pump(1);
        assert!(!model.get_visible());
        assert_eq!(model.get_rows().row_count(), 0);

        tell_in(&help, "a", Info);
        let id = newest_id(&model);
        model.invoke_drawn(id);
        pump(2000);
        model.invoke_drawn(id);
        pump(1500);
        assert!(!model.get_visible());

        tell_in(&help, "a", Error);
        model.invoke_drawn(newest_id(&model));
        pump(10_000);
        assert!(model.get_visible());
        model.invoke_drawn(1_000_000);
        pump(4000);
        assert_eq!(model.get_text(), "a");

        tell_in(&help, "dismiss me", Info);
        let id = newest_id(&model);
        model.invoke_drawn(id);
        pump(1000);
        model.invoke_dismiss(id);
        tell_in(&help, "b", Error);
        pump(3000);
        assert_eq!(model.get_text(), "b");
    });
}

#[test]
fn dismissing_a_card_updates_the_window_and_keeps_its_model() {
    on_ui_thread(|| {
        let help = HelpWindow::new().expect("the help window is built");
        install(&help);
        let m = help.messages();
        let rows = m.get_rows();
        let listener = crate::gui::model_sync::watch::watch(&rows);
        for text in ["a", "b", "c", "d"] {
            tell_in(&help, text, Error);
        }
        let current_texts = || {
            assert_eq!(m.get_rows(), rows);
            rows.iter().map(|row| row.text.to_string()).collect::<Vec<_>>()
        };
        assert_eq!(current_texts(), ["d", "c", "b"]);
        assert_eq!(m.get_more(), 1);

        let c = rows.row_data(1).expect("the second row is present");
        m.invoke_dismiss(c.id);
        assert_eq!(current_texts(), ["d", "b", "a"]);
        assert_eq!(m.get_more(), 0);
        assert_eq!(m.get_text(), "d");

        m.invoke_dismiss_newest();
        assert_eq!(current_texts(), ["b", "a"]);
        assert_eq!(m.get_text(), "b");
        m.invoke_dismiss(1_000_000);
        assert_eq!(current_texts(), ["b", "a"]);

        for _ in 0..3 {
            m.invoke_dismiss_newest();
        }
        assert!(!m.get_visible());
        assert_eq!(m.get_text(), "");
        assert_eq!(current_texts(), [] as [String; 0]);

        tell_in(&help, "a", Error);
        m.set_visible(false);
        tell_in(&help, "e", Info);
        assert_eq!(current_texts(), ["e"]);
        assert_eq!(listener.as_ref().resets.get(), 0);
        assert!(listener.as_ref().changed.borrow().is_empty());
    });
}

#[test]
fn a_message_posted_during_publication_reaches_the_same_model() {
    use slint::private_unstable_api::re_exports::{ModelChangeListener, ModelChangeListenerBox};
    use std::{cell::Cell, pin::Pin};

    struct Reenter {
        window: slint::Weak<HelpWindow>,
        posted: Cell<bool>,
    }

    impl ModelChangeListener for Reenter {
        fn row_changed(self: Pin<&Self>, _: usize) {}
        fn row_removed(self: Pin<&Self>, _: usize, _: usize) {}
        fn reset(self: Pin<&Self>) {}

        fn row_added(self: Pin<&Self>, _: usize, _: usize) {
            if !self.posted.replace(true)
                && let Some(help) = self.window.upgrade()
            {
                tell_in(&help, "second", Warning);
            }
        }
    }

    on_ui_thread(|| {
        let help = HelpWindow::new().expect("the help window is built");
        install(&help);
        let model = help.messages();
        let rows = model.get_rows();
        let listener = ModelChangeListenerBox::new(Reenter {
            window: help.as_weak(),
            posted: Cell::new(false),
        });
        rows.model_tracker().attach_peer(listener.as_ref().model_peer());
        tell_in(&help, "first", Error);

        assert_eq!(model.get_text(), "second");
        assert_eq!(model.get_kind(), "warning");
        assert_eq!(model.get_rows(), rows);
        assert_eq!(rows.iter().map(|row| row.text.to_string()).collect::<Vec<_>>(), ["second", "first"]);
    });
}


#[test]
fn the_newest_problem_is_taken_over_all_windows() {
    use super::board::newest_problem;

    let mut a = MessageBoard::default();
    a.post(1, true, Error, "a");
    a.post(5, true, Info, "newest");
    let mut b = MessageBoard::default();
    b.post(3, true, Warning, "b");
    let found = newest_problem(a.cards().iter().chain(b.cards()));
    assert_eq!(found.map(|card| (card.id, card.kind, card.text.as_str())), Some((3, Warning, "b")));
    assert!(newest_problem(a.cards().iter().take(1)).is_none());
    assert!(newest_problem(std::iter::empty()).is_none());
}

#[test]
fn a_word_that_is_no_kind_is_raised_as_an_error() {
    use super::seams::{dismiss_text, raise, visible_cards, visible_problem, work_in};

    const UNKNOWN: &str = "Unknown message kind \"warn\".";

    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the main window is built");
        let help = HelpWindow::new().expect("the help window is built");
        install(&ui);
        install(&help);
        help.show().expect("the help window is shown");

        raise(&ui, "info", "a");
        assert_eq!(ui.get_toast_type(), "info");
        assert!(visible_problem().is_none());

        raise(&ui, "warn", "b");
        assert_eq!(ui.get_toast_type(), "error");
        assert_eq!(ui.get_toast_message(), UNKNOWN);
        tell_in(&help, "c", Warning);
        let problem = visible_problem().expect("a warning is visible");
        assert_eq!((problem.window, problem.kind, problem.text.as_str()), ("HelpWindow", Warning, "c"));
        let public_texts = || visible_cards().into_iter().map(|card| card.text).collect::<Vec<_>>();
        assert_eq!(public_texts(), [UNKNOWN, "c"]);

        help.messages().set_visible(false);
        let problem = visible_problem().expect("the main window error is visible");
        assert_eq!((problem.window, problem.kind, problem.text.as_str()), ("MainWindow", Error, UNKNOWN));
        assert_eq!(public_texts(), [UNKNOWN]);
        ui.set_toast_visible(false);
        assert!(visible_problem().is_none());
        assert_eq!(public_texts(), [] as [String; 0]);

        assert!(work_in("HelpWindow"));
        tell(&ui, "d", Info);
        assert_eq!(help.messages().get_text(), "d");
        assert_eq!(help.messages().get_rows().row_count(), 1);
        assert!(!work_in("NoWindow"));
        assert!(dismiss_text("d"));
        assert!(!dismiss_text("d"));
        help.hide().expect("the help window is hidden");
    });
}

/// An equal message joins the card that is already there and changes nothing on screen, so a
/// scenario that waits for it needs the earlier card gone, not only its text.
#[test]
fn a_cleared_stack_shows_an_equal_message_again() {
    use super::seams::{SeenCard, dismiss_visible, visible_cards};

    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the main window is built");
        tell_in(&ui, "first", Error);
        tell_in(&ui, "second", Warning);
        dismiss_visible();
        assert_eq!(visible_cards(), [] as [SeenCard; 0]);
        assert_eq!(ui.get_toast_message(), "");
        assert!(!ui.get_toast_visible());
        tell_in(&ui, "second", Warning);
        assert_eq!(ui.get_toast_message(), "second");
        dismiss_visible();
        dismiss_visible();
        assert!(!ui.get_toast_visible());
    });
}

#[test]
fn dismissing_a_logged_message_leaves_equal_text_in_other_cards() {
    use super::seams::{dismiss_card, dismiss_logged, dismiss_text};

    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the main window is built");
        let help = HelpWindow::new().expect("the help window is built");
        help.show().expect("the help window is shown");
        tell_in(&ui, "same", Error);
        tell_in(&help, "same", Error);
        tell_in(&help, "same", Warning);

        assert!(!dismiss_logged("HelpWindow", "info", "same"));
        assert!(dismiss_logged("HelpWindow", "warning", "same"));
        assert_eq!(help.messages().get_kind(), "error");
        assert_eq!(help.messages().get_rows().row_count(), 1);
        assert!(ui.get_toast_visible());

        tell_in(&help, "other card", Warning);
        help.messages().set_visible(false);
        assert!(dismiss_text("same"));
        assert!(!dismiss_text("same"));
        assert!(!help.messages().get_visible());
        assert_eq!(help.messages().get_rows().row_count(), 2);

        tell_in(&help, "new problem", Error);
        let id = newest_id(&help.messages());
        assert!(dismiss_card(id));
        assert!(!dismiss_card(id));
        assert!(!help.messages().get_visible());
        help.hide().expect("the help window is hidden");
    });
}

#[test]
fn the_working_window_is_used_only_while_it_is_open() {
    use super::working_window;

    assert_eq!(working_window(1, 3, |_| true), 3);
    assert_eq!(working_window(1, 3, |_| false), 1);
    assert_eq!(working_window(1, 0, |_| true), 1);
    assert_eq!(working_window(1, 0, |_| panic!("no other window")), 1);
    assert_eq!(working_window(1, 1, |_| true), 1);
}

fn texts(board: &MessageBoard) -> Vec<&str> {
    board.shown().iter().map(|card| card.text.as_str()).collect()
}

#[test]
fn an_error_keeps_its_card_when_an_info_follows() {
    let mut board = MessageBoard::default();
    board.post(1, true, Error, "a");
    board.post(2, true, Info, "b");
    assert_eq!(texts(&board), ["b", "a"]);
    assert!(board.expire(2));
    assert_eq!(texts(&board), ["a"]);
    assert!(!board.start_time(1));
    assert!(!board.expire(1));
    assert_eq!(texts(&board), ["a"]);
    assert!(!board.expire(99));

    board.post(3, true, Info, "c");
    board.post(4, true, Success, "d");
    assert_eq!(texts(&board), ["d", "a"]);
    board.post(5, true, Warning, "e");
    assert_eq!(texts(&board), ["e", "a"]);
    assert!(!board.expire(5));
}

/// A posting: whether the window shows it, its kind and its text.
type Post = (bool, MessageKind, &'static str);

/// The postings, the texts shown, the card of each posting and the number of further cards.
type Case = (&'static [Post], &'static [&'static str], &'static [i32], usize);

#[test]
fn the_board_counts_repeats_and_hides() {
    let mut board = MessageBoard::default();
    assert_eq!(texts(&board), [] as [&str; 0]);
    assert_eq!(board.more(), 0);

    let cases: &[Case] = &[
        (&[(true, Error, "a"), (true, Error, "a")], &["a"], &[1, 1], 0),
        (&[(true, Info, "a"), (true, Info, "a")], &["a"], &[1, 2], 0),
        (&[(true, Error, "a"), (true, Warning, "a")], &["a", "a"], &[1, 2], 0),
        (&[(true, Error, "a"), (true, Error, "b"), (true, Error, "a")], &["a", "b"], &[1, 2, 3], 0),
        (&[(true, Error, "a"), (true, Error, "b"), (true, Error, "c")], &["c", "b", "a"], &[1, 2, 3], 0),
        (&[(true, Error, "a"), (true, Error, "b"), (true, Error, "c"), (true, Error, "d")],
            &["d", "c", "b"], &[1, 2, 3, 4], 1),
        (&[(true, Error, "a"), (false, Info, "b")], &["b"], &[1, 2], 0),
        (&[(false, Info, "b")], &["b"], &[1], 0),
    ];
    for &(posts, shown, expected_ids, more) in cases {
        let mut board = MessageBoard::default();
        for ((id, &(visible, kind, text)), &expected) in (1..).zip(posts).zip(expected_ids) {
            assert_eq!(board.post(id, visible, kind, text), expected);
        }
        assert_eq!(texts(&board), shown);
        assert_eq!(board.more(), more);
    }

    for id in 1..=20 {
        board.post(id, true, Error, &format!("e{id}"));
    }
    assert_eq!(texts(&board), ["e20", "e19", "e18"]);
    assert_eq!(board.more(), 17);
    assert_eq!(board.id_of("e1"), Some(1));
    board.post(21, true, Error, "e21");
    assert_eq!(texts(&board), ["e21", "e20", "e19"]);
    assert_eq!(board.more(), 17);
    assert_eq!(board.id_of("e1"), None);
    assert_eq!(board.id_of("e2"), Some(2));

    let mut board = MessageBoard::default();
    assert_eq!(board.post(1, true, Error, "a"), 1);
    assert_eq!(board.post(2, true, Error, "b"), 2);
    assert!(board.dismiss(1));
    assert_eq!(texts(&board), ["b"]);
    assert!(!board.dismiss(1));
    assert!(board.dismiss_newest());
    assert!(!board.dismiss_newest());

    assert_eq!(board.post(3, true, Info, "a"), 3);
    assert!(board.start_time(3));
    assert_eq!(board.post(4, true, Info, "a"), 4);
    assert!(!board.start_time(3));
    assert!(board.start_time(4));
    assert!(!board.start_time(4));
}

#[test]
fn each_kind_knows_whether_it_stays_and_its_slint_name() {
    for (kind, stays, name) in [
        (Info, false, "info"),
        (Success, false, "success"),
        (Warning, true, "warning"),
        (Error, true, "error"),
    ] {
        assert_eq!((kind.stays(), kind.as_slint()), (stays, name));
        assert_eq!(MessageKind::from_slint(name), Some(kind));
    }
    for name in ["warn", "", "Error"] {
        assert_eq!(MessageKind::from_slint(name), None);
    }
}
