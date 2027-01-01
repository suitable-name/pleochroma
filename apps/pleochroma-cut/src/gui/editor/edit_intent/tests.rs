//! The order of the queued edits, and when the drain timer starts and stops.

use super::{EditIntent, EditIntentQueue};
use pleochroma_cut_ui_units::{on_ui_thread, pump};
use pleochroma_editor::manipulate::DragValue;
use std::{
    cell::{Cell, OnceCell, RefCell},
    rc::{Rc, Weak},
};

/// The intents a queue has applied, oldest first.
type Note = Rc<RefCell<Vec<EditIntent>>>;

/// A queue that only notes what it applies.
fn noting() -> (Rc<EditIntentQueue>, Note) {
    let note = Note::default();
    let sink = Rc::clone(&note);
    let queue = EditIntentQueue::new(move |intent| sink.borrow_mut().push(intent));
    (queue, note)
}

/// A queue that notes what it applies and posts a cut step to itself while it applies its
/// first tier drag.
fn posting_again() -> (Rc<EditIntentQueue>, Note) {
    let note = Note::default();
    let sink = Rc::clone(&note);
    let own: Rc<OnceCell<Weak<EditIntentQueue>>> = Rc::default();
    let back = Rc::clone(&own);
    let posted = Cell::new(false);
    let queue = EditIntentQueue::new(move |intent| {
        let dragged = matches!(intent, EditIntent::DragTier { .. });
        sink.borrow_mut().push(intent);
        if dragged
            && !posted.replace(true)
            && let Some(queue) = back.get().and_then(Weak::upgrade)
        {
            queue.post(cut(9));
        }
    });
    assert!(own.set(Rc::downgrade(&queue)).is_ok());
    (queue, note)
}

const fn cut(count: i32) -> EditIntent {
    EditIntent::CutOff { count }
}

const fn drag() -> EditIntent {
    EditIntent::DragTier {
        tier: 2,
        value: DragValue::Mast(1.0),
    }
}

#[test]
fn an_intent_that_does_not_merge_is_applied_at_once_and_in_order() {
    on_ui_thread(|| {
        let (queue, note) = noting();
        queue.post(cut(1));
        queue.post(drag());
        assert_eq!(*note.borrow(), [cut(1)]);
        queue.tick();
        assert_eq!(*note.borrow(), [cut(1), drag()]);
        queue.tick();
        assert_eq!(*note.borrow(), [cut(1), drag()]);
        assert!(!queue.has_pending());
    });
}

#[test]
fn the_newest_value_of_one_control_is_drained_once() {
    on_ui_thread(|| {
        let (queue, note) = noting();
        for count in 1..=3 {
            queue.post(cut(count));
        }
        assert!(note.borrow().is_empty());
        queue.tick();
        assert_eq!(*note.borrow(), [cut(3)]);
    });
}

#[test]
fn a_drain_may_post_again() {
    on_ui_thread(|| {
        let (queue, note) = posting_again();
        queue.post(drag());
        queue.tick();
        assert_eq!(*note.borrow(), [drag()]);
        assert!(queue.has_pending());
        queue.tick();
        assert_eq!(*note.borrow(), [drag(), cut(9)]);

        let (queue, note) = posting_again();
        queue.post(drag());
        queue.post(cut(1));
        assert_eq!(*note.borrow(), [drag()]);
        queue.tick();
        assert_eq!(*note.borrow(), [drag(), cut(9)]);
        assert!(!queue.has_pending());
    });
}

#[test]
fn a_drag_starts_the_timer_once() {
    on_ui_thread(|| {
        let (queue, note) = noting();
        for count in 1..=3 {
            queue.post(cut(count));
            pump(16);
            assert_eq!(note.borrow().len(), usize::try_from(count).unwrap_or(0));
            assert_eq!(note.borrow().last(), Some(&cut(count)));
        }
        assert_eq!(queue.starts.get(), 1);

        pump(16);
        assert_eq!(note.borrow().len(), 3);
        assert!(!queue.timer.running());

        queue.post(cut(4));
        pump(16);
        assert_eq!(*note.borrow(), [cut(1), cut(2), cut(3), cut(4)]);
        assert_eq!(queue.starts.get(), 2);
    });
}

#[test]
fn a_value_posted_late_in_the_interval_is_drained_at_its_end() {
    on_ui_thread(|| {
        let (queue, note) = noting();
        queue.post(cut(1));
        pump(16);
        pump(10);
        queue.post(cut(2));
        pump(6);
        assert_eq!(*note.borrow(), [cut(1), cut(2)]);
    });
}

#[test]
fn discarding_stops_the_timer_and_the_next_gesture_starts_it() {
    on_ui_thread(|| {
        let (queue, note) = noting();
        queue.post(cut(1));
        queue.discard_pending();
        pump(16);
        assert!(!queue.timer.running());
        assert!(note.borrow().is_empty());

        queue.post(cut(2));
        pump(16);
        assert_eq!(*note.borrow(), [cut(2)]);
        assert_eq!(queue.starts.get(), 2);

        queue.post(cut(3));
        drop(queue);
        pump(16);
        assert_eq!(*note.borrow(), [cut(2)]);
    });
}
