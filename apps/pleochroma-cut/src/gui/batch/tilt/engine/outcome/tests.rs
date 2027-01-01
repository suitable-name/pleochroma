//! The tries of a refused save, which never trace again, and how a saved sweep ends.

use super::*;
use std::cell::{Cell, RefCell};

fn storage_error() -> SaveOutcome {
    SaveOutcome::StorageFailed("disk I/O error".to_string())
}

/// A refused write is tried again after each pause and then told; a write that recovers on the
/// second try is stored.
#[test]
fn a_refused_save_is_tried_four_times_and_then_told() {
    let saves = Cell::new(0_usize);
    let waits = RefCell::new(Vec::new());
    let outcome = store_with_retry(
        || {
            saves.set(saves.get() + 1);
            storage_error()
        },
        |delay| {
            waits.borrow_mut().push(delay);
            false
        },
    );
    assert_eq!(saves.get(), 4);
    assert_eq!(
        *waits.borrow(),
        [
            Duration::from_millis(250),
            Duration::from_secs(1),
            Duration::from_secs(4),
        ]
    );
    assert_eq!(outcome, storage_error());

    saves.set(0);
    waits.borrow_mut().clear();
    let outcome = store_with_retry(
        || {
            saves.set(saves.get() + 1);
            if saves.get() == 1 {
                storage_error()
            } else {
                SaveOutcome::Stored
            }
        },
        |delay| {
            waits.borrow_mut().push(delay);
            false
        },
    );
    assert_eq!(outcome, SaveOutcome::Stored);
    assert_eq!((saves.get(), waits.borrow().len()), (2, 1));
}

/// A stale refusal is final for the save (a retry would be refused again), and a cancel during the
/// pauses ends the retries.
#[test]
fn a_stale_save_is_not_retried_and_a_cancel_ends_the_retries() {
    let saves = Cell::new(0_u32);
    let outcome = store_with_retry(
        || {
            saves.set(saves.get() + 1);
            SaveOutcome::Stale
        },
        |_| panic!("a stale save is not waited for"),
    );
    assert_eq!(saves.get(), 1);
    assert_eq!(outcome, SaveOutcome::Stale);

    saves.set(0);
    let outcome = store_with_retry(
        || {
            saves.set(saves.get() + 1);
            storage_error()
        },
        |_| true,
    );
    assert_eq!(saves.get(), 1, "the cancel stopped the retries at once");
    assert_eq!(outcome, storage_error());
}

#[test]
fn a_saved_sweep_ends_as_the_save_says() {
    assert_eq!(SaveOutcome::Stored.outcome(), Outcome::Computed);
    assert_eq!(SaveOutcome::Stale.outcome(), Outcome::Stale);
    assert_eq!(storage_error().outcome(), Outcome::Failed);
}

