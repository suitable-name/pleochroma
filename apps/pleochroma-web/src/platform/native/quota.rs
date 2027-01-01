//! `navigator.storage`: the persistence grant and the estimate.

use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
};

use futures_channel::oneshot;
use pleochroma_web_core::library_record::StorageEstimate;

use super::{db, ready};
use crate::platform::{Reply, Value};

/// The quota the estimate reports.
const QUOTA_BYTES: f64 = 1_073_741_824.0;

thread_local! {
    static PERSISTED: Cell<bool> = const { Cell::new(false) };
    /// How many of the coming estimates are held back.
    static TO_HOLD: Cell<u32> = const { Cell::new(0) };
    /// The held estimates, oldest first.
    static HELD: RefCell<VecDeque<oneshot::Sender<()>>> = const { RefCell::new(VecDeque::new()) };
}

/// Holds back the answer of one more of the coming estimates.
pub fn hold_next_estimate() {
    TO_HOLD.set(TO_HOLD.get() + 1);
}

/// Lets the oldest held estimate answer; `false` when none is held.
#[must_use]
pub fn release_estimate() -> bool {
    HELD.with_borrow_mut(VecDeque::pop_front)
        .is_some_and(|to| to.send(()).is_ok())
}

/// Asks for persistent storage; it is granted.
pub fn persist() -> Reply<bool> {
    PERSISTED.set(true);
    ready(Ok(true))
}

/// The bytes the database holds, out of the quota.
pub fn estimate() -> Reply<StorageEstimate> {
    let usage_bytes = db::stored_bytes(&value_bytes) as f64;
    let answer = StorageEstimate {
        usage_bytes,
        quota_bytes: QUOTA_BYTES,
    };
    if TO_HOLD.get() == 0 {
        return ready(Ok(answer));
    }
    TO_HOLD.set(TO_HOLD.get() - 1);
    let (to, from) = oneshot::channel();
    HELD.with_borrow_mut(|held| held.push_back(to));
    Box::pin(async move {
        from.await
            .map_err(|_| "the held estimate was dropped".to_owned())?;
        Ok(answer)
    })
}

fn value_bytes(value: &Value) -> usize {
    match value {
        Value::Text(text) => text.len(),
        Value::Number(_) => 8,
        Value::Bool(_) => 1,
        Value::Bytes(bytes) => bytes.len(),
        Value::List(values) => values.iter().map(value_bytes).sum(),
        Value::Record(fields) => fields
            .iter()
            .map(|(name, value)| name.len() + value_bytes(value))
            .sum(),
        Value::Nothing => 0,
    }
}

pub(super) fn install(persisted: bool) {
    TO_HOLD.set(0);
    HELD.with_borrow_mut(VecDeque::clear);
    PERSISTED.set(persisted);
}

pub(super) fn take() -> bool {
    PERSISTED.replace(false)
}
