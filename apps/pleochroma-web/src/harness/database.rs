//! The database double on its own, for tests of its rules and for seeding and holding it
//! around a page.
//!
//! Without a page, [`run`] drives a future to its end and [`Running`] holds one that waits.

use std::{cell::RefCell, future::Future, rc::Rc};

use pleochroma_web_core::host::native::tasks;

use crate::platform::native::db::create_at;
pub use crate::platform::{
    Key, KeyRange, Mode, Value,
    native::db::{
        Db, Fault, Hold, Store, Tx, fail_next, hold, open, records, release_all, release_newest_of,
        release_one, remove, seed, step, store_names, version,
    },
};

/// Makes the database one an older app left: last opened at schema `version`, with that
/// version's stores and `records` as `(store, key, value)`.
///
/// # Errors
///
/// A record names a store that version did not have, or its key is no key.
pub fn make_old(version: u32, records: &[(&str, Key, Value)]) -> Result<(), String> {
    create_at(version);
    for (store, key, value) in records {
        if !store_names().iter().any(|name| name == store) {
            return Err(format!("version {version} has no store {store}"));
        }
        seed(store, key, value.clone())?;
    }
    Ok(())
}

/// A future spawned on the thread's tasks.
pub struct Running<T> {
    outcome: Rc<RefCell<Option<T>>>,
}

impl<T: 'static> Running<T> {
    /// Spawns `future`. It runs when the database is stepped.
    #[must_use]
    pub fn new(future: impl Future<Output = T> + 'static) -> Self {
        let outcome = Rc::new(RefCell::new(None));
        let slot = Rc::clone(&outcome);
        tasks::spawn_local(async move {
            let value = future.await;
            *slot.borrow_mut() = Some(value);
        });
        Self { outcome }
    }

    /// What the future came to, once; `None` while it waits.
    #[must_use]
    pub fn take(&self) -> Option<T> {
        self.outcome.borrow_mut().take()
    }
}

/// Performs every database action that is not held.
pub fn settle() {
    while step() {}
}

/// Runs `future` to its end.
///
/// # Panics
///
/// When it waits for something no database step brings.
pub fn run<T: 'static>(future: impl Future<Output = T> + 'static) -> T {
    let running = Running::new(future);
    loop {
        let _ = tasks::run_until_stalled();
        if let Some(value) = running.take() {
            return value;
        }
        assert!(
            step(),
            "the future waits and the database has nothing to do"
        );
    }
}
