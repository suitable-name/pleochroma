//! The database: `IndexedDB`'s transactions over sorted maps (the rules are in `engine`).
//!
//! Requests are queued when they are made, not when their reply is first polled, and are
//! answered one per [`step`].

mod engine;

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use futures_channel::oneshot;
use pleochroma_web_core::host::native::tasks;

use engine::{Engine, Gate, Request, TxRef, TxState, index_field};
pub use engine::{Fault, Hold, Rows, Sorted, Stores};

use super::ready;
pub use crate::platform::{Key, KeyRange, Mode, Value};
use crate::{platform::Reply, storage::idb};

thread_local! {
    static ENGINE: RefCell<Engine> = RefCell::default();
}

/// The reply that arrives on `from`.
fn reply<T: 'static>(from: oneshot::Receiver<Result<T, String>>) -> Reply<T> {
    Box::pin(async move {
        from.await
            .unwrap_or_else(|_| Err("AbortError: the request was dropped".to_owned()))
    })
}

/// Opens the database; the first open creates its object stores.
pub fn open() -> Reply<Db> {
    let (to, from) = oneshot::channel();
    ENGINE.with_borrow_mut(|engine| engine.opens.push_back(to));
    let opened = reply(from);
    Box::pin(async move {
        opened.await?;
        Ok(Db {
            closed: Rc::new(Cell::new(false)),
        })
    })
}

/// An open connection.
pub struct Db {
    closed: Rc<Cell<bool>>,
}

impl Db {
    /// Starts a transaction over `stores`.
    ///
    /// # Errors
    ///
    /// The connection is closed, or a store does not exist.
    pub fn transaction(&self, stores: &[&str], mode: Mode) -> Result<Tx, String> {
        if self.closed.get() {
            return Err("InvalidStateError: the database connection is closing".to_owned());
        }
        ENGINE.with_borrow_mut(|engine| {
            if let Some(missing) = stores
                .iter()
                .find(|name| !engine.stores.contains_key(**name))
            {
                return Err(format!("NotFoundError: there is no object store {missing}"));
            }
            let scope = stores.iter().map(|name| (*name).to_owned()).collect();
            let state = Rc::new(RefCell::new(TxState::new(scope, mode)));
            engine.live.push(Rc::clone(&state));
            Ok(Tx { state })
        })
    }

    /// Closes the connection: no further transaction can be started on it.
    pub fn close(&self) {
        self.closed.set(true);
    }
}

/// A transaction.
pub struct Tx {
    state: TxRef,
}

impl Tx {
    /// The object store `name` of this transaction.
    ///
    /// # Errors
    ///
    /// The transaction is finished, or `name` is not one of its stores.
    pub fn store(&self, name: &str) -> Result<Store, String> {
        let state = self.state.borrow();
        if state.outcome.is_some() {
            return Err(inactive());
        }
        if !state.scope.iter().any(|store| store == name) {
            return Err(format!("NotFoundError: {name} is not in this transaction"));
        }
        Ok(Store {
            state: Rc::clone(&self.state),
            name: name.to_owned(),
        })
    }

    /// Resolves when the transaction has committed; `Err` when it was aborted.
    pub fn done(self) -> Reply<()> {
        let mut state = self.state.borrow_mut();
        if let Some(outcome) = &state.outcome {
            return ready(outcome.clone());
        }
        let (to, from) = oneshot::channel();
        state.waiting.push(to);
        reply(from)
    }

    /// Aborts the transaction: nothing it wrote is kept.
    pub fn abort(&self) {
        let mut state = self.state.borrow_mut();
        if state.outcome.is_none() {
            state.aborted = Some("IndexedDB transaction aborted".to_owned());
        }
    }
}

fn inactive() -> String {
    "TransactionInactiveError: the transaction has finished".to_owned()
}

/// One object store of a transaction.
pub struct Store {
    state: TxRef,
    name: String,
}

impl Store {
    fn request(&self, request: Request) -> Result<(), String> {
        let mut state = self.state.borrow_mut();
        if state.outcome.is_some() || state.aborted.is_some() {
            return Err(inactive());
        }
        if request.writes() && state.mode == Mode::Read {
            return Err("ReadOnlyError: the transaction is read-only".to_owned());
        }
        state.queue.push_back((self.name.clone(), request));
        Ok(())
    }

    fn read<T: 'static>(
        &self,
        request: impl FnOnce(oneshot::Sender<Result<T, String>>) -> Request,
    ) -> Reply<T> {
        let (to, from) = oneshot::channel();
        match self.request(request(to)) {
            Ok(()) => reply(from),
            Err(error) => ready(Err(error)),
        }
    }

    /// The record under `key`.
    pub fn get(&self, key: &Key) -> Reply<Option<Value>> {
        match Sorted::new(key) {
            Ok(key) => self.read(|to| Request::Get { key, to }),
            Err(error) => ready(Err(error)),
        }
    }

    /// The records in `range` (all of them for `None`), in key order.
    pub fn get_all(&self, range: Option<&KeyRange>) -> Reply<Vec<Value>> {
        let range = range.cloned();
        self.read(|to| Request::All { range, to })
    }

    /// The keys in `range` (all of them for `None`), in order.
    pub fn get_all_keys(&self, range: Option<&KeyRange>) -> Reply<Vec<Key>> {
        let range = range.cloned();
        self.read(|to| Request::Keys { range, to })
    }

    /// The first record whose index `name` holds `key`.
    pub fn by_index(&self, name: &str, key: &Key) -> Reply<Option<Value>> {
        match index_field(&self.name, name) {
            Ok(field) => {
                let key = key.clone();
                self.read(|to| Request::ByIndex { field, key, to })
            }
            Err(error) => ready(Err(error)),
        }
    }

    /// Every record whose index `name` holds `key`.
    pub fn all_by_index(&self, name: &str, key: &Key) -> Reply<Vec<Value>> {
        match index_field(&self.name, name) {
            Ok(field) => {
                let key = key.clone();
                self.read(|to| Request::AllByIndex { field, key, to })
            }
            Err(error) => ready(Err(error)),
        }
    }

    /// Stores `value` under `key`.
    ///
    /// # Errors
    ///
    /// The transaction is finished or read-only, or `key` is not a key.
    pub fn put(&self, value: Value, key: &Key) -> Result<(), String> {
        let key = Sorted::new(key)?;
        self.request(Request::Put { value, key })
    }

    /// Deletes the record under `key`.
    ///
    /// # Errors
    ///
    /// As [`Self::put`].
    pub fn delete(&self, key: &Key) -> Result<(), String> {
        let key = Sorted::new(key)?;
        self.request(Request::Delete { key })
    }

    /// Deletes the records in `range`.
    ///
    /// # Errors
    ///
    /// The transaction is finished or read-only.
    pub fn delete_range(&self, range: &KeyRange) -> Result<(), String> {
        let range = range.clone();
        self.request(Request::DeleteRange { range })
    }

    /// Deletes every record.
    ///
    /// # Errors
    ///
    /// The transaction is finished or read-only.
    pub fn clear(&self) -> Result<(), String> {
        self.request(Request::Clear)
    }
}

/// Runs the page's ready tasks, then performs one database action that is not held.
/// `false` when there was none.
#[must_use]
pub fn step() -> bool {
    let _ = tasks::run_until_stalled();
    ENGINE.with_borrow_mut(|engine| engine.step(Gate::Free))
}

/// Holds back what `hold` names until it is released.
pub fn hold(hold: Hold) {
    ENGINE.with_borrow_mut(|engine| engine.hold = Some(hold));
}

/// Performs the oldest held action, and only that one; `false` when nothing is held.
#[must_use]
pub fn release_one() -> bool {
    let _ = tasks::run_until_stalled();
    let released = ENGINE.with_borrow_mut(|engine| engine.step(Gate::Held));
    let _ = tasks::run_until_stalled();
    released
}

/// Performs one action of the newest held transaction over `store`.
///
/// Older held ones are left waiting, so that a test can have two reads finish in the other
/// order (`IndexedDB` does not promise the order of read transactions). Pending opens are let
/// through first, oldest first. `false` when no held transaction over `store` can act.
#[must_use]
pub fn release_newest_of(store: &str) -> bool {
    let _ = tasks::run_until_stalled();
    while ENGINE.with_borrow_mut(Engine::open_held) {
        let _ = tasks::run_until_stalled();
    }
    let released = ENGINE.with_borrow_mut(|engine| engine.step_newest(store));
    let _ = tasks::run_until_stalled();
    released
}

/// Holds nothing back any more; the next steps perform what waited.
pub fn release_all() {
    ENGINE.with_borrow_mut(|engine| engine.hold = None);
}

/// Makes `fault` happen once, with the error `text`.
pub fn fail_next(fault: Fault, text: &str) {
    ENGINE.with_borrow_mut(|engine| engine.fault = Some((fault, text.to_owned())));
}

/// Puts a committed record straight into `store`.
///
/// # Errors
///
/// `key` is not a key.
pub fn seed(store: &str, key: &Key, value: Value) -> Result<(), String> {
    let key = Sorted::new(key)?;
    ENGINE.with_borrow_mut(|engine| {
        engine
            .stores
            .entry(store.to_owned())
            .or_default()
            .insert(key, value);
    });
    Ok(())
}

/// Makes the database one that was last opened at schema `version`: it holds that version's
/// stores, all empty.
pub fn create_at(version: u32) {
    let later = idb::stores_for_upgrade(version);
    ENGINE.with_borrow_mut(|engine| {
        engine.stores = idb::stores_for_upgrade(0)
            .into_iter()
            .filter(|store| !later.contains(store))
            .map(|store| (store.to_owned(), Rows::new()))
            .collect();
        engine.version = version;
    });
}

/// The schema version the database was last opened at.
#[must_use]
pub fn version() -> u32 {
    ENGINE.with_borrow(|engine| engine.version)
}

/// The names of the database's object stores.
#[must_use]
pub fn store_names() -> Vec<String> {
    ENGINE.with_borrow(|engine| engine.stores.keys().cloned().collect())
}

/// Takes a committed record straight out of `store`.
///
/// # Errors
///
/// `key` is not a key.
pub fn remove(store: &str, key: &Key) -> Result<(), String> {
    let key = Sorted::new(key)?;
    ENGINE.with_borrow_mut(|engine| {
        if let Some(rows) = engine.stores.get_mut(store) {
            rows.remove(&key);
        }
    });
    Ok(())
}

/// The committed records of `store`, in key order.
#[must_use]
pub fn records(store: &str) -> Vec<(Key, Value)> {
    ENGINE.with_borrow(|engine| {
        engine.stores.get(store).map_or_else(Vec::new, |rows| {
            rows.iter()
                .map(|(key, value)| (key.0.clone(), value.clone()))
                .collect()
        })
    })
}

/// The committed records' total size by `size_of`.
pub(super) fn stored_bytes(size_of: &dyn Fn(&Value) -> usize) -> usize {
    ENGINE.with_borrow(|engine| {
        engine
            .stores
            .values()
            .flat_map(Rows::values)
            .map(size_of)
            .sum()
    })
}

pub(super) fn install(stores: Stores, version: u32) {
    ENGINE.set(Engine {
        stores,
        version,
        ..Engine::default()
    });
}

/// The committed stores and the schema version. Unfinished transactions die with the page,
/// as in the browser.
pub(super) fn take() -> (Stores, u32) {
    let engine = ENGINE.take();
    (engine.stores, engine.version)
}
