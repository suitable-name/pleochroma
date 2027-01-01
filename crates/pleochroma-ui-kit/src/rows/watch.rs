//! Counts the list notifications a repeater would receive.

use slint::{
    Model, ModelRc,
    private_unstable_api::re_exports::{ModelChangeListener, ModelChangeListenerBox},
};
use std::{
    cell::{Cell, RefCell},
    pin::Pin,
};

/// What a list told its listener.
#[derive(Default)]
pub struct Notes {
    /// The rows that were written, in order.
    pub changed: RefCell<Vec<usize>>,
    /// How many rows were put in.
    pub added: Cell<usize>,
    /// How many rows were taken out.
    pub removed: Cell<usize>,
    /// How often the model was filled anew.
    pub resets: Cell<usize>,
    /// Every notification.
    pub calls: Cell<usize>,
}

impl ModelChangeListener for Notes {
    fn row_changed(self: Pin<&Self>, row: usize) {
        self.changed.borrow_mut().push(row);
        self.calls.set(self.calls.get() + 1);
    }

    fn row_added(self: Pin<&Self>, _index: usize, count: usize) {
        self.added.set(self.added.get() + count);
        self.calls.set(self.calls.get() + 1);
    }

    fn row_removed(self: Pin<&Self>, _index: usize, count: usize) {
        self.removed.set(self.removed.get() + count);
        self.calls.set(self.calls.get() + 1);
    }

    fn reset(self: Pin<&Self>) {
        self.resets.set(self.resets.get() + 1);
        self.calls.set(self.calls.get() + 1);
    }
}

/// Records notifications until the returned listener is dropped.
#[must_use]
pub fn watch<T>(model: &ModelRc<T>) -> ModelChangeListenerBox<Notes> {
    let listener = ModelChangeListenerBox::new(Notes::default());
    model.model_tracker().attach_peer(listener.as_ref().model_peer());
    listener
}
