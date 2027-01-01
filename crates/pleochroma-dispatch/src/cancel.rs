//! [`CancelToken`]: one shared cancellation flag for an epoch or a job.

use std::sync::{
    Arc, Mutex, MutexGuard, PoisonError,
    atomic::{AtomicBool, Ordering},
};

/// The linked flags of a token and the id the next one gets.
#[derive(Debug, Default)]
struct Mirrors {
    flags: Vec<(u64, Arc<AtomicBool>)>,
    next_id: u64,
}

#[derive(Debug, Default)]
struct Inner {
    cancelled: AtomicBool,
    mirrors: Mutex<Mirrors>,
}

impl Inner {
    fn lock(&self) -> MutexGuard<'_, Mirrors> {
        self.mirrors.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A cloneable cancellation flag. Every clone observes the same flag, so the owner of
/// a job keeps one clone and hands others to the lanes working on it.
///
/// Cancellation is one-way: once raised it stays raised for the token's lifetime. For a
/// consumer that needs a plain `&AtomicBool` (a tracer), [`Self::mirror`] hands out a flag
/// that the token raises when it is cancelled.
#[derive(Debug, Clone, Default)]
pub struct CancelToken(Arc<Inner>);

impl CancelToken {
    /// A fresh, not-yet-cancelled token.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Raises the flag for every clone of this token and for every live [`CancelMirror`].
    /// Calling it again changes nothing.
    pub fn cancel(&self) {
        self.0.cancelled.store(true, Ordering::Release);
        let mirrors = self.0.lock();
        for (_, flag) in &mirrors.flags {
            flag.store(true, Ordering::Release);
        }
        drop(mirrors);
    }

    /// Whether [`Self::cancel`] has been called on any clone.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.0.cancelled.load(Ordering::Acquire)
    }

    /// A flag that goes up the moment this token is cancelled (and is up from the start
    /// when it already was), for code that takes a plain `&AtomicBool`. No thread polls:
    /// [`Self::cancel`] pushes the value into every mirror.
    ///
    /// Either order of a racing `mirror` and `cancel` ends with the flag up. `cancel`
    /// stores the token's flag before it takes the lock. If this call takes the lock first,
    /// the mirror is in the list when `cancel` walks it, and `cancel` raises it. If
    /// `cancel` takes the lock first, its store happened before this call's lock section,
    /// so the `is_cancelled` read below, made under the lock, sees `true`.
    #[must_use]
    pub fn mirror(&self) -> CancelMirror {
        let flag = Arc::new(AtomicBool::new(false));
        let mut mirrors = self.0.lock();
        let id = mirrors.next_id;
        mirrors.next_id += 1;
        mirrors.flags.push((id, Arc::clone(&flag)));
        flag.store(self.is_cancelled(), Ordering::Release);
        drop(mirrors);
        CancelMirror {
            token: Arc::clone(&self.0),
            id,
            flag,
        }
    }
}

/// A flag linked to a [`CancelToken`] by [`CancelToken::mirror`]; the link ends when the
/// mirror is dropped.
///
/// The token raises the flag and never lowers it. The holder can reach it only through
/// [`Self::flag`], a shared reference, but a plain `AtomicBool` can be stored to through
/// one: should a consumer store `false` into it, that changes this mirror alone, never the
/// token or the mirrors of other lanes.
#[derive(Debug)]
pub struct CancelMirror {
    token: Arc<Inner>,
    id: u64,
    flag: Arc<AtomicBool>,
}

impl CancelMirror {
    /// The linked flag, for consumers that read an `&AtomicBool`.
    #[must_use]
    pub fn flag(&self) -> &AtomicBool {
        &self.flag
    }
}

impl Drop for CancelMirror {
    fn drop(&mut self) {
        self.token.lock().flags.retain(|(id, _)| *id != self.id);
    }
}

#[cfg(test)]
mod tests;
