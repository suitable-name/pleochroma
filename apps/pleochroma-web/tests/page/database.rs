//! The database double follows `IndexedDB`'s rules; the page tests rest on them.

use pleochroma_web::harness::database::{
    Db, Fault, Hold, Key, Mode, Running, Store, Tx, Value, fail_next, hold, open, records,
    release_one, run, seed, settle,
};

fn connection() -> Db {
    run(open()).expect("the database opens")
}

fn transaction(db: &Db, mode: Mode) -> (Tx, Store) {
    let tx = db.transaction(&["meta"], mode).expect("a transaction");
    let store = tx.store("meta").expect("its store");
    (tx, store)
}

fn key(name: &str) -> Key {
    Key::Text(name.to_owned())
}

const fn number(value: f64) -> Value {
    Value::Number(value)
}

fn committed() -> Vec<(Key, Value)> {
    records("meta")
}

#[test]
fn own_writes_are_visible_and_nothing_is_before_the_commit() {
    let db = connection();
    let (tx, store) = transaction(&db, Mode::Write);
    store.put(number(1.0), &key("a")).expect("put");
    assert_eq!(run(store.get(&key("a"))), Ok(Some(number(1.0))));
    assert_eq!(committed(), Vec::new());

    assert_eq!(run(tx.done()), Ok(()));
    assert_eq!(committed(), vec![(key("a"), number(1.0))]);
}

#[test]
fn an_abort_undoes_everything() {
    let db = connection();
    seed("meta", &key("a"), number(1.0)).expect("seed");
    let (tx, store) = transaction(&db, Mode::Write);
    store.put(number(2.0), &key("a")).expect("put");
    store.put(number(3.0), &key("b")).expect("put");
    assert_eq!(run(store.get(&key("a"))), Ok(Some(number(2.0))));

    tx.abort();
    assert_eq!(
        run(tx.done()),
        Err("IndexedDB transaction aborted".to_owned())
    );
    assert_eq!(committed(), vec![(key("a"), number(1.0))]);
}

#[test]
fn write_transactions_run_in_the_order_they_began() {
    let db = connection();
    let (first, first_store) = transaction(&db, Mode::Write);
    let (second, second_store) = transaction(&db, Mode::Write);
    // The younger transaction's request is made first and still lands last.
    second_store.put(number(2.0), &key("a")).expect("put");
    first_store.put(number(1.0), &key("a")).expect("put");
    let second_done = Running::new(second.done());
    let first_done = Running::new(first.done());
    settle();
    assert_eq!(first_done.take(), Some(Ok(())));
    assert_eq!(second_done.take(), Some(Ok(())));
    assert_eq!(committed(), vec![(key("a"), number(2.0))]);
}

#[test]
fn a_held_commit_completes_when_it_is_released() {
    let db = connection();
    hold(Hold::Commits("meta".to_owned()));
    let (tx, store) = transaction(&db, Mode::Write);
    store.put(number(1.0), &key("a")).expect("put");
    let done = Running::new(tx.done());
    settle();
    assert_eq!(done.take(), None);
    assert_eq!(committed(), Vec::new());

    assert!(release_one());
    assert_eq!(done.take(), Some(Ok(())));
    assert_eq!(committed(), vec![(key("a"), number(1.0))]);
}

#[test]
fn held_requests_are_released_one_by_one() {
    let db = connection();
    seed("meta", &key("a"), number(1.0)).expect("seed");
    seed("meta", &key("b"), number(2.0)).expect("seed");
    hold(Hold::Everything);
    let (_tx, store) = transaction(&db, Mode::Read);
    let a = Running::new(store.get(&key("a")));
    let b = Running::new(store.get(&key("b")));
    settle();
    assert_eq!(a.take(), None);

    assert!(release_one());
    assert_eq!(a.take(), Some(Ok(Some(number(1.0)))));
    assert_eq!(b.take(), None);
    assert!(release_one());
    assert_eq!(b.take(), Some(Ok(Some(number(2.0)))));
}

#[test]
fn a_failed_write_aborts_its_transaction() {
    let db = connection();
    fail_next(Fault::Write("meta".to_owned()), "UnknownError: the disk");
    let (tx, store) = transaction(&db, Mode::Write);
    store.put(number(1.0), &key("a")).expect("put");
    assert_eq!(run(tx.done()), Err("UnknownError: the disk".to_owned()));
    assert_eq!(committed(), Vec::new());
}

#[test]
fn a_finished_transaction_refuses_use() {
    let db = connection();
    let (tx, store) = transaction(&db, Mode::Write);
    assert_eq!(run(tx.done()), Ok(()));
    let refused = "TransactionInactiveError: the transaction has finished".to_owned();
    assert_eq!(store.put(number(1.0), &key("a")), Err(refused.clone()));
    assert_eq!(run(store.get(&key("a"))), Err(refused));
}
