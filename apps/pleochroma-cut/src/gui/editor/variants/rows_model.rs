//! The model behind `VariantsModel.rows`, one for the window: rows built when the list asks
//! for them, and told apart by their variant's id when the list changes.
//!
//! The list in `variants_section.slint` is a `ListView`, which asks only for the rows on screen.
//! A row asks [`Pictures`] for its picture at that moment, so only the pictures of the cards on
//! screen are read. The rows themselves are plain data (`VariantRow` of the editor crate).

use super::pictures::{Lookup, PictureKey, Pictures};
use crate::{VariantRowData, gui::model_sync::RowSync};
use pleochroma_editor::variants::rows::VariantRow;
use slint::{Image, Model, ModelNotify, ModelTracker};
use std::{cell::RefCell, collections::HashSet, rc::Rc};

/// One listed row and the key of its picture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ListedRow {
    /// What the card shows.
    pub(super) row: VariantRow,
    /// Which picture belongs to it.
    pub(super) picture: PictureKey,
}

/// The Slint row for `row`, with what is known of its picture.
fn to_data(row: &VariantRow, picture: Lookup) -> VariantRowData {
    let (pixels, loading) = match picture {
        Lookup::Miss => (None, true),
        Lookup::Hit(pixels) => (pixels, false),
    };
    VariantRowData {
        key: row.id.to_string().into(),
        name: row.name.as_str().into(),
        note: row.note.as_str().into(),
        age: row.age.as_str().into(),
        exact: row.exact.as_str().into(),
        parent: row.parent.as_str().into(),
        opened_from: row.opened_from,
        has_picture: pixels.is_some(),
        picture: pixels.map_or_else(Image::default, crate::bridge::pixel_buffer::rgba_image),
        picture_loading: loading,
    }
}

/// The rows of the list, newest first, and where their pictures come from.
pub(super) struct RowsModel {
    rows: RefCell<Vec<ListedRow>>,
    pictures: Rc<Pictures>,
    notify: ModelNotify,
}

impl RowsModel {
    /// An empty list whose rows take their pictures from `pictures`.
    pub(super) fn new(pictures: Rc<Pictures>) -> Self {
        Self {
            rows: RefCell::new(Vec::new()),
            pictures,
            notify: ModelNotify::default(),
        }
    }

    /// Brings the list up to date: rows are told apart by their variant's id. Rows that stay
    /// and are in another order than before refill the list.
    pub(super) fn update(&self, wanted: Vec<ListedRow>) -> RowSync {
        let mut sync = RowSync::default();
        // No borrow of `rows` is held while the list is told: it reads rows at once.
        if self.order_differs(&wanted) {
            *self.rows.borrow_mut() = wanted;
            self.notify.reset();
            sync.refilled = true;
            return sync;
        }
        sync.removed = self.remove_gone(&wanted);
        for (index, listed) in wanted.into_iter().enumerate() {
            self.place(index, listed, &mut sync);
        }
        sync
    }

    /// The pictures of `keys` are known now: tells the list about the rows that show them.
    pub(super) fn pictures_arrived(&self, keys: &[PictureKey]) {
        let shown: Vec<usize> = self
            .rows
            .borrow()
            .iter()
            .enumerate()
            .filter(|(_, listed)| keys.contains(&listed.picture))
            .map(|(index, _)| index)
            .collect();
        for index in shown {
            self.notify.row_changed(index);
        }
    }

    /// The pictures known so far are gone: tells the list to ask every row again.
    pub(super) fn pictures_forgotten(&self) {
        // The count is read first: the list reads rows as soon as it is told.
        let count = self.row_count();
        for index in 0..count {
            self.notify.row_changed(index);
        }
    }

    /// Whether the rows that stay are in another order in `wanted`.
    fn order_differs(&self, wanted: &[ListedRow]) -> bool {
        let rows = self.rows.borrow();
        let old: HashSet<i64> = rows.iter().map(|listed| listed.row.id).collect();
        let new: HashSet<i64> = wanted.iter().map(|listed| listed.row.id).collect();
        let stay_old = rows
            .iter()
            .map(|listed| listed.row.id)
            .filter(|id| new.contains(id));
        let stay_new = wanted
            .iter()
            .map(|listed| listed.row.id)
            .filter(|id| old.contains(id));
        !stay_old.eq(stay_new)
    }

    /// Removes, from the end, the rows that are not in `wanted`; returns how many.
    fn remove_gone(&self, wanted: &[ListedRow]) -> usize {
        let ids: HashSet<i64> = wanted.iter().map(|listed| listed.row.id).collect();
        let mut removed = 0;
        for index in (0..self.row_count()).rev() {
            let gone = self
                .rows
                .borrow()
                .get(index)
                .is_some_and(|listed| !ids.contains(&listed.row.id));
            if gone {
                self.rows.borrow_mut().remove(index);
                self.notify.row_removed(index, 1);
                removed += 1;
            }
        }
        removed
    }

    /// Makes the row at `index` be `listed`: left alone, written, or put in.
    fn place(&self, index: usize, listed: ListedRow, sync: &mut RowSync) {
        let at = self
            .rows
            .borrow()
            .get(index)
            .map(|shown| (shown.row.id == listed.row.id, *shown == listed));
        match at {
            Some((true, true)) => {}
            Some((true, false)) => {
                if let Some(slot) = self.rows.borrow_mut().get_mut(index) {
                    *slot = listed;
                }
                self.notify.row_changed(index);
                sync.written += 1;
            }
            _ => {
                self.rows.borrow_mut().insert(index, listed);
                self.notify.row_added(index, 1);
                sync.inserted += 1;
            }
        }
    }
}

impl Model for RowsModel {
    type Data = VariantRowData;

    fn row_count(&self) -> usize {
        self.rows.borrow().len()
    }

    fn row_data(&self, row: usize) -> Option<VariantRowData> {
        let listed = self.rows.borrow().get(row).cloned()?;
        Some(to_data(&listed.row, self.pictures.look(listed.picture)))
    }

    fn model_tracker(&self) -> &dyn ModelTracker {
        &self.notify
    }
}
