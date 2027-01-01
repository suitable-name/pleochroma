//! `localStorage` and `sessionStorage`: two maps.

use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
};

pub use crate::platform::Area;

/// Both storages' entries.
#[derive(Debug, Default)]
pub struct Stored {
    /// `localStorage`: shared by every page of the browser.
    pub local: BTreeMap<String, String>,
    /// `sessionStorage`: this tab's, kept across a reload.
    pub session: BTreeMap<String, String>,
}

impl Stored {
    const fn area(&self, area: Area) -> &BTreeMap<String, String> {
        match area {
            Area::Local => &self.local,
            Area::Session => &self.session,
        }
    }

    const fn area_mut(&mut self, area: Area) -> &mut BTreeMap<String, String> {
        match area {
            Area::Local => &mut self.local,
            Area::Session => &mut self.session,
        }
    }
}

thread_local! {
    static STORED: RefCell<Stored> = RefCell::default();
    static LOCAL_REFUSED: Cell<bool> = const { Cell::new(false) };
}

/// Makes `localStorage` refuse every write, as a full or blocked one does (`false` ends it).
pub fn refuse_local_writes(refuse: bool) {
    LOCAL_REFUSED.set(refuse);
}

/// The value stored under `key`.
#[must_use]
pub fn get(area: Area, key: &str) -> Option<String> {
    STORED.with_borrow(|stored| stored.area(area).get(key).cloned())
}

/// Stores `value` under `key`; `true` when it was stored.
pub fn set(area: Area, key: &str, value: &str) -> bool {
    if area == Area::Local && LOCAL_REFUSED.get() {
        return false;
    }
    STORED.with_borrow_mut(|stored| {
        stored
            .area_mut(area)
            .insert(key.to_owned(), value.to_owned());
    });
    true
}

/// Removes `key`.
pub fn remove(area: Area, key: &str) {
    STORED.with_borrow_mut(|stored| {
        stored.area_mut(area).remove(key);
    });
}

/// Every key of the storage.
#[must_use]
pub fn keys(area: Area) -> Vec<String> {
    STORED.with_borrow(|stored| stored.area(area).keys().cloned().collect())
}

pub(super) fn install(stored: Stored) {
    LOCAL_REFUSED.set(false);
    STORED.set(stored);
}

pub(super) fn take() -> Stored {
    STORED.take()
}
