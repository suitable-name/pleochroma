//! The database double's machinery: the rules of `IndexedDB` that the app relies on, run
//! one action at a time.
//!
//! - A transaction's requests run in the order they were made and see its own writes.
//! - A transaction waits for every older unfinished one with a store in common when either
//!   of the two writes, so writes to a store land in the order their transactions began.
//! - A write transaction works on a copy of its stores; the copy replaces them at the
//!   commit and is dropped on an abort.
//! - A failed request aborts its transaction.
//! - A transaction with no request left commits once the page's tasks have run; it cannot
//!   be used afterwards.

use std::{
    cell::RefCell,
    cmp::Ordering,
    collections::{BTreeMap, VecDeque},
    rc::Rc,
};

use futures_channel::oneshot;

use crate::{
    platform::{Key, KeyRange, Mode, Value},
    storage::idb,
};

/// The committed object stores, by name.
pub type Stores = BTreeMap<String, Rows>;

/// One object store's records, in key order.
pub type Rows = BTreeMap<Sorted, Value>;

pub(super) type Answer<T> = oneshot::Sender<Result<T, String>>;

pub(super) type TxRef = Rc<RefCell<TxState>>;

/// A key in `IndexedDB`'s order: numbers before texts, texts by UTF-16 code units.
#[derive(Debug, Clone)]
pub struct Sorted(pub Key);

impl Sorted {
    /// `key` as a stored key; `-0.0` is `0.0`.
    ///
    /// # Errors
    ///
    /// A number that is not a number is no key.
    pub fn new(key: &Key) -> Result<Self, String> {
        match key {
            Key::Number(number) if number.is_nan() => {
                Err("DataError: NaN is not a valid key".to_owned())
            }
            Key::Number(number) if *number == 0.0 => Ok(Self(Key::Number(0.0))),
            _ => Ok(Self(key.clone())),
        }
    }
}

fn compare(a: &Key, b: &Key) -> Ordering {
    match (a, b) {
        (Key::Number(a), Key::Number(b)) => a.total_cmp(b),
        (Key::Number(_), Key::Text(_)) => Ordering::Less,
        (Key::Text(_), Key::Number(_)) => Ordering::Greater,
        (Key::Text(a), Key::Text(b)) => a.encode_utf16().cmp(b.encode_utf16()),
    }
}

impl Ord for Sorted {
    fn cmp(&self, other: &Self) -> Ordering {
        compare(&self.0, &other.0)
    }
}

impl PartialOrd for Sorted {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for Sorted {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Sorted {}

fn within(key: &Key, range: Option<&KeyRange>) -> bool {
    let Some(range) = range else {
        return true;
    };
    let above = range
        .lower
        .as_ref()
        .is_none_or(|lower| match compare(key, lower) {
            Ordering::Less => false,
            Ordering::Equal => !range.lower_open,
            Ordering::Greater => true,
        });
    let below = range
        .upper
        .as_ref()
        .is_none_or(|upper| match compare(key, upper) {
            Ordering::Less => true,
            Ordering::Equal => !range.upper_open,
            Ordering::Greater => false,
        });
    above && below
}

/// The record field the index `name` of `store` is built on.
pub(super) fn index_field(store: &str, name: &str) -> Result<&'static str, String> {
    match (store, name) {
        (idb::STORE_ENTRIES, idb::INDEX_ENTRIES_URL) => Ok("url"),
        (idb::STORE_ENTRIES, idb::INDEX_ENTRIES_UPDATED) => Ok("updated_ms"),
        (idb::STORE_SIDE, idb::INDEX_SIDE_DESIGN) => Ok("design_id"),
        _ => Err(format!("NotFoundError: {store} has no index {name}")),
    }
}

/// Whether `value` is a record whose `field` is the key `wanted`.
fn indexed(value: &Value, field: &str, wanted: &Key) -> bool {
    let Value::Record(fields) = value else {
        return false;
    };
    fields
        .iter()
        .find(|(name, _)| name == field)
        .is_some_and(|(_, value)| match (value, wanted) {
            (Value::Text(value), Key::Text(wanted)) => value == wanted,
            (Value::Number(value), Key::Number(wanted)) => value == wanted,
            _ => false,
        })
}

/// One request of a transaction.
pub(super) enum Request {
    Get {
        key: Sorted,
        to: Answer<Option<Value>>,
    },
    All {
        range: Option<KeyRange>,
        to: Answer<Vec<Value>>,
    },
    Keys {
        range: Option<KeyRange>,
        to: Answer<Vec<Key>>,
    },
    ByIndex {
        field: &'static str,
        key: Key,
        to: Answer<Option<Value>>,
    },
    AllByIndex {
        field: &'static str,
        key: Key,
        to: Answer<Vec<Value>>,
    },
    Put {
        value: Value,
        key: Sorted,
    },
    Delete {
        key: Sorted,
    },
    DeleteRange {
        range: KeyRange,
    },
    Clear,
}

impl Request {
    pub(super) const fn writes(&self) -> bool {
        matches!(
            self,
            Self::Put { .. } | Self::Delete { .. } | Self::DeleteRange { .. } | Self::Clear
        )
    }

    /// Answers the request with an error. A write has nobody waiting for it: its
    /// transaction tells.
    fn fail(self, text: &str) {
        // A receiver may be gone: the caller dropped the future.
        match self {
            Self::Get { to, .. } | Self::ByIndex { to, .. } => {
                let _ = to.send(Err(text.to_owned()));
            }
            Self::All { to, .. } | Self::AllByIndex { to, .. } => {
                let _ = to.send(Err(text.to_owned()));
            }
            Self::Keys { to, .. } => {
                let _ = to.send(Err(text.to_owned()));
            }
            Self::Put { .. } | Self::Delete { .. } | Self::DeleteRange { .. } | Self::Clear => {}
        }
    }

    fn run(self, rows: &mut Rows) {
        // A receiver may be gone: the caller dropped the future.
        match self {
            Self::Get { key, to } => {
                let _ = to.send(Ok(rows.get(&key).cloned()));
            }
            Self::All { range, to } => {
                let found = rows
                    .iter()
                    .filter(|(key, _)| within(&key.0, range.as_ref()))
                    .map(|(_, value)| value.clone())
                    .collect();
                let _ = to.send(Ok(found));
            }
            Self::Keys { range, to } => {
                let found = rows
                    .keys()
                    .filter(|key| within(&key.0, range.as_ref()))
                    .map(|key| key.0.clone())
                    .collect();
                let _ = to.send(Ok(found));
            }
            Self::ByIndex { field, key, to } => {
                let found = rows.values().find(|value| indexed(value, field, &key));
                let _ = to.send(Ok(found.cloned()));
            }
            Self::AllByIndex { field, key, to } => {
                let found = rows
                    .values()
                    .filter(|value| indexed(value, field, &key))
                    .cloned()
                    .collect();
                let _ = to.send(Ok(found));
            }
            Self::Put { value, key } => {
                rows.insert(key, value);
            }
            Self::Delete { key } => {
                rows.remove(&key);
            }
            Self::DeleteRange { range } => {
                rows.retain(|key, _| !within(&key.0, Some(&range)));
            }
            Self::Clear => rows.clear(),
        }
    }
}

/// One unfinished (or finished) transaction.
pub(super) struct TxState {
    pub(super) scope: Vec<String>,
    pub(super) mode: Mode,
    /// A write transaction's copy of its stores, taken at its first request.
    work: Option<Stores>,
    pub(super) queue: VecDeque<(String, Request)>,
    /// How it ended; `None` while it can be used.
    pub(super) outcome: Option<Result<(), String>>,
    /// Why it is to be aborted.
    pub(super) aborted: Option<String>,
    pub(super) waiting: Vec<Answer<()>>,
}

impl TxState {
    pub(super) const fn new(scope: Vec<String>, mode: Mode) -> Self {
        Self {
            scope,
            mode,
            work: None,
            queue: VecDeque::new(),
            outcome: None,
            aborted: None,
            waiting: Vec::new(),
        }
    }

    fn overlaps(&self, other: &Self) -> bool {
        (self.mode == Mode::Write || other.mode == Mode::Write)
            && self.scope.iter().any(|store| other.scope.contains(store))
    }

    /// Ends the transaction: its copy is dropped, its open requests fail and whoever waits
    /// for it is told.
    fn finish(&mut self, outcome: Result<(), String>) {
        self.work = None;
        for (_, request) in self.queue.drain(..) {
            request.fail("AbortError: the transaction was aborted");
        }
        for to in self.waiting.drain(..) {
            let _ = to.send(outcome.clone());
        }
        self.outcome = Some(outcome);
    }
}

/// What a test holds back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Hold {
    /// Every open, request and commit.
    Everything,
    /// The commit of every write transaction over this store.
    Commits(String),
    /// Every read of the record under this text key, in any store.
    Read(String),
}

/// What a test makes fail, once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fault {
    /// The next open of the database.
    Open,
    /// The next read from this store.
    Read(String),
    /// The next write to this store.
    Write(String),
    /// The next delete from this store; the writes before it succeed.
    Delete(String),
    /// The commit of the next write transaction over this store.
    Commit(String),
}

/// Which actions a step may perform.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Gate {
    /// Those not held.
    Free,
    /// Those held: the release of one of them.
    Held,
}

#[derive(Default)]
pub(super) struct Engine {
    pub(super) stores: Stores,
    /// The schema version the database was last opened at; 0 for one never opened.
    pub(super) version: u32,
    /// The unfinished transactions, oldest first.
    pub(super) live: Vec<TxRef>,
    pub(super) opens: VecDeque<Answer<()>>,
    pub(super) hold: Option<Hold>,
    pub(super) fault: Option<(Fault, String)>,
}

impl Engine {
    /// Performs one action that `gate` lets through: an open, an abort, a request or a
    /// commit. `false` when there is none.
    pub(super) fn step(&mut self, gate: Gate) -> bool {
        let everything = self.hold == Some(Hold::Everything);
        if (gate == Gate::Held) == everything
            && let Some(to) = self.opens.pop_front()
        {
            self.open(to);
            return true;
        }
        let Some(at) = self.next_runnable(gate) else {
            return false;
        };
        let tx = Rc::clone(&self.live[at]);
        let finished = self.act(&mut tx.borrow_mut());
        if finished {
            self.live.remove(at);
        }
        true
    }

    /// Lets the oldest pending open through when everything is held: it carries no data,
    /// and a read has no transaction until its open answered. `false` when none waits.
    pub(super) fn open_held(&mut self) -> bool {
        if self.hold != Some(Hold::Everything) {
            return false;
        }
        let Some(to) = self.opens.pop_front() else {
            return false;
        };
        self.open(to);
        true
    }

    /// Performs one action of the newest held transaction over `store` that nothing older
    /// blocks. `false` when there is none.
    pub(super) fn step_newest(&mut self, store: &str) -> bool {
        let found = (0..self.live.len()).rev().find(|&at| {
            let tx = self.live[at].borrow();
            let blocked = self.live[..at]
                .iter()
                .any(|older| older.borrow().overlaps(&tx));
            !blocked && self.held(&tx) && tx.scope.iter().any(|name| *name == store)
        });
        let Some(at) = found else {
            return false;
        };
        let tx = Rc::clone(&self.live[at]);
        let finished = self.act(&mut tx.borrow_mut());
        if finished {
            self.live.remove(at);
        }
        true
    }

    fn next_runnable(&self, gate: Gate) -> Option<usize> {
        (0..self.live.len()).find(|&at| {
            let tx = self.live[at].borrow();
            if tx.aborted.is_some() {
                // An abort waits for nothing.
                return gate == Gate::Free;
            }
            let blocked = self.live[..at]
                .iter()
                .any(|older| older.borrow().overlaps(&tx));
            !blocked && (gate == Gate::Held) == self.held(&tx)
        })
    }

    fn held(&self, tx: &TxState) -> bool {
        match &self.hold {
            None => false,
            Some(Hold::Everything) => true,
            Some(Hold::Commits(store)) => {
                tx.mode == Mode::Write && tx.queue.is_empty() && tx.scope.contains(store)
            }
            Some(Hold::Read(wanted)) => matches!(
                tx.queue.front(),
                Some((_, Request::Get { key, .. }))
                    if matches!(&key.0, Key::Text(text) if text == wanted)
            ),
        }
    }

    fn open(&mut self, to: Answer<()>) {
        let fault = self.fault.take_if(|(fault, _)| *fault == Fault::Open);
        let outcome = if let Some((_, text)) = fault {
            Err(text)
        } else {
            // The browser's upgrade: the stores added after the version the database has.
            for store in idb::stores_for_upgrade(self.version) {
                self.stores.entry(store.to_owned()).or_default();
            }
            self.version = idb::DB_VERSION;
            Ok(())
        };
        // The receiver may be gone: the caller dropped the future.
        let _ = to.send(outcome);
    }

    /// Performs `tx`'s next action; `true` when the transaction is finished.
    fn act(&mut self, tx: &mut TxState) -> bool {
        if let Some(reason) = tx.aborted.take() {
            tx.finish(Err(reason));
            return true;
        }
        let Some((store, request)) = tx.queue.pop_front() else {
            self.commit(tx);
            return true;
        };
        self.perform(tx, store, request);
        false
    }

    fn perform(&mut self, tx: &mut TxState, store: String, request: Request) {
        let wanted = if request.writes() {
            Fault::Write(store.clone())
        } else {
            Fault::Read(store.clone())
        };
        let deletes = matches!(
            request,
            Request::Delete { .. } | Request::DeleteRange { .. } | Request::Clear
        );
        let fault = self.fault.take_if(|(fault, _)| {
            *fault == wanted || (deletes && matches!(fault, Fault::Delete(name) if *name == store))
        });
        if let Some((_, text)) = fault {
            request.fail(&text);
            tx.aborted = Some(text);
            return;
        }
        let rows = if tx.mode == Mode::Write {
            let work = tx.work.get_or_insert_with(|| {
                tx.scope
                    .iter()
                    .map(|name| {
                        let rows = self.stores.get(name).cloned().unwrap_or_default();
                        (name.clone(), rows)
                    })
                    .collect()
            });
            work.entry(store).or_default()
        } else {
            self.stores.entry(store).or_default()
        };
        request.run(rows);
    }

    fn commit(&mut self, tx: &mut TxState) {
        let fault = self.fault.take_if(|(fault, _)| {
            tx.mode == Mode::Write
                && matches!(fault, Fault::Commit(store) if tx.scope.contains(store))
        });
        if let Some((_, text)) = fault {
            tx.finish(Err(text));
            return;
        }
        if let Some(work) = tx.work.take() {
            self.stores.extend(work);
        }
        tx.finish(Ok(()));
    }
}
