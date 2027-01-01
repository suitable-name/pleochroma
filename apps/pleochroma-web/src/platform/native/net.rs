//! `fetch`: it answers with what the test serves, at once or when the test releases it.

use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, VecDeque},
};

use futures_channel::oneshot;

use super::ready;
use crate::platform::Reply;

/// The answer a held request is waiting for.
type Answer = oneshot::Sender<Result<String, String>>;

thread_local! {
    static SERVED: RefCell<BTreeMap<String, String>> = const { RefCell::new(BTreeMap::new()) };
    static REQUESTED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static HOLD: Cell<bool> = const { Cell::new(false) };
    static HELD: RefCell<VecDeque<Answer>> = const { RefCell::new(VecDeque::new()) };
}

/// The text at `url`; an address nobody serves is not found.
pub fn fetch_text(url: &str) -> Reply<String> {
    REQUESTED.with_borrow_mut(|requested| requested.push(url.to_owned()));
    if HOLD.get() {
        let (to, from) = oneshot::channel();
        HELD.with_borrow_mut(|held| held.push_back(to));
        return Box::pin(async move {
            from.await
                .unwrap_or_else(|_| Err("the request was dropped".to_owned()))
        });
    }
    let found = SERVED.with_borrow(|served| served.get(url).cloned());
    ready(found.ok_or_else(|| "HTTP 404".to_owned()))
}

/// Holds every later request until [`release`] answers it.
pub fn hold() {
    HOLD.set(true);
}

/// Answers the oldest held request; `false` when none is held.
pub fn release(answer: Result<String, String>) -> bool {
    let Some(to) = HELD.with_borrow_mut(VecDeque::pop_front) else {
        return false;
    };
    // The receiver may be gone: the caller dropped the future.
    let _ = to.send(answer);
    true
}

/// The addresses requested on this page, oldest first.
#[must_use]
pub fn requested() -> Vec<String> {
    REQUESTED.with_borrow(Clone::clone)
}

/// Serves `text` at `url` on this page.
pub fn serve(url: &str, text: &str) {
    SERVED.with_borrow_mut(|served| {
        served.insert(url.to_owned(), text.to_owned());
    });
}
