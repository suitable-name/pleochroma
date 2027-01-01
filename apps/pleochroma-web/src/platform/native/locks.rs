//! The tab locks (`navigator.locks`): names held by this page, and names another tab holds.
//!
//! The names another tab holds stay in the browser's profile, so they survive a reload.

use std::{cell::RefCell, collections::BTreeSet};

use futures_channel::oneshot;

use super::ready;
use crate::platform::Reply;

#[derive(Default)]
struct Locks {
    mine: BTreeSet<String>,
    elsewhere: BTreeSet<String>,
    waiting: Vec<(String, oneshot::Sender<()>)>,
}

impl Locks {
    fn is_free(&self, name: &str) -> bool {
        !self.mine.contains(name) && !self.elsewhere.contains(name)
    }

    /// Takes the waiters of `name` off the list, when nobody holds it any more.
    fn freed(&mut self, name: &str) -> Vec<oneshot::Sender<()>> {
        if !self.is_free(name) {
            return Vec::new();
        }
        let (woken, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut self.waiting)
            .into_iter()
            .partition(|(wanted, _)| wanted == name);
        self.waiting = kept;
        woken.into_iter().map(|(_, to)| to).collect()
    }
}

thread_local! {
    static LOCKS: RefCell<Locks> = RefCell::default();
}

/// Tells every waiter; a waiter may be gone.
fn wake(waiters: Vec<oneshot::Sender<()>>) {
    for to in waiters {
        let _ = to.send(());
    }
}

/// A lock this page holds, until it is dropped.
#[derive(Debug)]
pub struct Held {
    name: String,
}

impl Drop for Held {
    fn drop(&mut self) {
        // The page's thread may be ending, and its locks with it.
        let waiters = LOCKS.try_with(|locks| {
            let mut locks = locks.borrow_mut();
            locks.mine.remove(&self.name);
            locks.freed(&self.name)
        });
        wake(waiters.unwrap_or_default());
    }
}

/// Takes the lock `name` when nobody holds it (`ifAvailable`).
pub fn try_hold(name: &str) -> Reply<Option<Held>> {
    let held = LOCKS.with_borrow_mut(|locks| {
        locks.is_free(name).then(|| {
            locks.mine.insert(name.to_owned());
            Held {
                name: name.to_owned(),
            }
        })
    });
    ready(Ok(held))
}

/// Resolves once nobody holds the lock `name`.
pub fn released(name: &str) -> Reply<()> {
    let waiting = LOCKS.with_borrow_mut(|locks| {
        (!locks.is_free(name)).then(|| {
            let (to, from) = oneshot::channel();
            locks.waiting.push((name.to_owned(), to));
            from
        })
    });
    match waiting {
        None => ready(Ok(())),
        Some(from) => Box::pin(async move {
            from.await
                .map_err(|_| "the lock request was dropped".to_owned())
        }),
    }
}

/// Another tab takes the lock `name`.
pub fn hold_elsewhere(name: &str) {
    LOCKS.with_borrow_mut(|locks| {
        locks.elsewhere.insert(name.to_owned());
    });
}

/// The other tab gives the lock `name` back.
pub fn release_elsewhere(name: &str) {
    let waiters = LOCKS.with_borrow_mut(|locks| {
        locks.elsewhere.remove(name);
        locks.freed(name)
    });
    wake(waiters);
}

pub(super) fn install(elsewhere: BTreeSet<String>) {
    LOCKS.set(Locks {
        elsewhere,
        ..Locks::default()
    });
}

/// The locks of the other tabs; this page's own end with it.
pub(super) fn take() -> BTreeSet<String> {
    LOCKS.take().elsewhere
}
