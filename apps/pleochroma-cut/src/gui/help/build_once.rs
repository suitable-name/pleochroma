//! A value built on first use, with a count of how often it was built.
//!
//! The manual and the glossary are derived from text compiled into the program. They are
//! built the first time Help is opened, never at startup ([`super::warmup`] does it on a
//! worker). The count is the seam the tests use: a value nobody asked for has `0` builds,
//! and any number of asks give exactly `1`.

use std::sync::{
    OnceLock,
    atomic::{AtomicUsize, Ordering},
};

/// A value that is built once, on the first [`BuildOnce::get_or_build`].
pub(super) struct BuildOnce<T> {
    cell: OnceLock<T>,
    builds: AtomicUsize,
}

impl<T> BuildOnce<T> {
    /// A cell that holds nothing yet.
    pub(super) const fn new() -> Self {
        Self {
            cell: OnceLock::new(),
            builds: AtomicUsize::new(0),
        }
    }

    /// The value, built by `build` when this is the first ask (later asks wait for it).
    pub(super) fn get_or_build(&self, build: impl FnOnce() -> T) -> &T {
        self.cell.get_or_init(|| {
            self.builds.fetch_add(1, Ordering::Relaxed);
            build()
        })
    }

    /// The value when it was built already; never builds.
    pub(super) fn get(&self) -> Option<&T> {
        self.cell.get()
    }

    /// How many times the value was built.
    #[cfg(test)]
    pub(super) fn builds(&self) -> usize {
        self.builds.load(Ordering::Relaxed)
    }
}

#[cfg(test)]
mod tests;
