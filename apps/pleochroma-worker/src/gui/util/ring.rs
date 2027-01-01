//! A Slint row model that drops its oldest row in constant time.
//!
//! A `VecModel` removes row 0 by moving every other row, and tells the view once per removal.
//! A log that is full and gets a line every few milliseconds pays that for each line.
//! [`RingModel`] keeps its rows in a `VecDeque`: removing the front or adding at the back moves
//! nothing, and each change is one notification.

use slint::{Model, ModelNotify, ModelTracker};
use std::{
    any::Any,
    cell::{Cell, RefCell},
    collections::VecDeque,
};

/// A model of rows kept in a ring: add at the back, remove at the front.
pub struct RingModel<T> {
    rows: RefCell<VecDeque<T>>,
    notify: ModelNotify,
    /// How many changes were announced to the views.
    announced: Cell<u64>,
}

impl<T> Default for RingModel<T> {
    fn default() -> Self {
        Self {
            rows: RefCell::new(VecDeque::new()),
            notify: ModelNotify::default(),
            announced: Cell::new(0),
        }
    }
}

impl<T> RingModel<T> {
    /// Adds a row after the last one.
    pub fn push(&self, row: T) {
        let at = {
            let mut rows = self.rows.borrow_mut();
            rows.push_back(row);
            rows.len() - 1
        };
        self.announced.set(self.announced.get() + 1);
        self.notify.row_added(at, 1);
    }

    /// Removes the first row (nothing when there is none).
    pub fn pop_front(&self) {
        let removed = self.rows.borrow_mut().pop_front().is_some();
        if removed {
            self.announced.set(self.announced.get() + 1);
            self.notify.row_removed(0, 1);
        }
    }

    /// Replaces every row.
    pub fn set_vec(&self, rows: Vec<T>) {
        *self.rows.borrow_mut() = rows.into();
        self.announced.set(self.announced.get() + 1);
        self.notify.reset();
    }

    /// How many changes (a row added, a row removed, all rows replaced) the views were told of
    /// since the model was made: each change is one announcement.
    #[must_use]
    pub const fn announcements(&self) -> u64 {
        self.announced.get()
    }
}

impl<T: Clone + 'static> Model for RingModel<T> {
    type Data = T;

    fn row_count(&self) -> usize {
        self.rows.borrow().len()
    }

    fn row_data(&self, row: usize) -> Option<T> {
        self.rows.borrow().get(row).cloned()
    }

    fn model_tracker(&self) -> &dyn ModelTracker {
        &self.notify
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(model: &RingModel<u32>) -> Vec<u32> {
        (0..model.row_count())
            .filter_map(|i| model.row_data(i))
            .collect()
    }

    #[test]
    fn rows_come_in_at_the_back_and_leave_at_the_front() {
        let model = RingModel::default();
        for n in 1..=4 {
            model.push(n);
        }
        model.pop_front();
        model.pop_front();
        assert_eq!(rows(&model), [3, 4]);
        model.push(5);
        assert_eq!(rows(&model), [3, 4, 5]);
        assert_eq!(model.row_data(3), None);
    }

    #[test]
    fn removing_from_an_empty_model_changes_nothing() {
        let model = RingModel::<u32>::default();
        model.pop_front();
        assert_eq!(model.row_count(), 0);
    }

    #[test]
    fn every_change_is_one_announcement() {
        let model = RingModel::default();
        model.push(1);
        model.push(2);
        model.pop_front();
        assert_eq!(model.announcements(), 3);
        model.set_vec(vec![5]);
        assert_eq!(model.announcements(), 4);
        let empty = RingModel::<u32>::default();
        empty.pop_front();
        assert_eq!(
            empty.announcements(),
            0,
            "nothing was removed, nothing is announced"
        );
    }

    #[test]
    fn set_vec_replaces_every_row() {
        let model = RingModel::default();
        model.push(1);
        model.set_vec(vec![7, 8, 9]);
        assert_eq!(rows(&model), [7, 8, 9]);
    }
}
