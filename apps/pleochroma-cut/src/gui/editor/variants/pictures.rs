//! The pictures of the variants list: the decoded ones kept for the window, and the ones the
//! cards asked for that are still to be read.
//!
//! A variant's picture never changes once it is saved (a rename or a note leaves it alone), so
//! a decoded picture is good for as long as its variant exists. [`PictureKey`] names it by the
//! variant's id and its revision (the time it was saved, which no later change moves, so an id
//! the library hands out again after a delete cannot show the old picture). [`Pictures`] is
//! owned by the window's [`super::Deps`] and lives on the window thread. Its cache is the only
//! place that holds pixels, at most [`CAPACITY`] pictures, least recently used out first. A
//! picture is read when a card asks for its row. A variant with no picture, or a damaged one,
//! is remembered too, so it is not read again. When the stored pictures are drawn again,
//! [`Pictures::forget`] empties the cache.

use super::capture::Pixels;
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, BTreeSet},
};

/// The most pictures kept. A stored picture is 160 pixels square (about 100 KB decoded), so this
/// bounds the cache near 26 MB.
pub(super) const CAPACITY: usize = 256;

/// Names one decoded picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct PictureKey {
    /// The variant's id in the library.
    pub(super) id: i64,
    /// The variant's revision: the time it was saved, in Unix seconds.
    pub(super) revision: i64,
}

/// Decoded pictures by key, with a use stamp per entry for the eviction.
pub(super) struct PictureCache {
    /// `Some(pixels)` for a picture, `None` for a variant known to have none.
    entries: BTreeMap<PictureKey, (u64, Option<Pixels>)>,
    /// Counts reads and stores; unique per use, so the eviction never depends on a tie.
    clock: u64,
    capacity: usize,
}

/// What the cache knows about one variant's picture.
pub(super) enum Lookup {
    /// Nothing is known: the library has to be asked.
    Miss,
    /// The picture is known; `None` when the variant has no picture.
    Hit(Option<Pixels>),
}

impl PictureCache {
    /// An empty cache that holds at most `capacity` entries.
    pub(super) const fn new(capacity: usize) -> Self {
        Self {
            entries: BTreeMap::new(),
            clock: 0,
            capacity,
        }
    }

    /// What is known about `key`: [`Lookup::Miss`] when nothing is, `Hit(None)` when the variant
    /// has no picture. A hit counts as a use.
    pub(super) fn get(&mut self, key: PictureKey) -> Lookup {
        self.clock = self.clock.wrapping_add(1);
        let now = self.clock;
        self.entries
            .get_mut(&key)
            .map_or(Lookup::Miss, |(used, picture)| {
                *used = now;
                Lookup::Hit(picture.clone())
            })
    }

    /// Keeps `picture` for `key`, then drops the least recently used entries beyond the
    /// capacity.
    pub(super) fn insert(&mut self, key: PictureKey, picture: Option<Pixels>) {
        self.clock = self.clock.wrapping_add(1);
        self.entries.insert(key, (self.clock, picture));
        while self.entries.len() > self.capacity {
            let oldest = self
                .entries
                .iter()
                .min_by_key(|(_, (used, _))| *used)
                .map(|(key, _)| *key);
            match oldest {
                Some(key) => {
                    self.entries.remove(&key);
                }
                None => break,
            }
        }
    }

    /// How many entries are kept.
    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.entries.len()
    }
}

/// The pictures of the window's list: what is known, what a card asked for, what is being read.
pub(super) struct Pictures {
    cache: RefCell<PictureCache>,
    wanted: RefCell<BTreeSet<PictureKey>>,
    reading: RefCell<Vec<PictureKey>>,
    /// The read that is out started before [`Self::forget`]: what it brings is not kept.
    outdated: Cell<bool>,
    ask: RefCell<Option<Box<dyn Fn()>>>,
}

impl Pictures {
    /// Nothing known and nothing wanted; the cache holds at most `capacity` entries.
    pub(super) const fn new(capacity: usize) -> Self {
        Self {
            cache: RefCell::new(PictureCache::new(capacity)),
            wanted: RefCell::new(BTreeSet::new()),
            reading: RefCell::new(Vec::new()),
            outdated: Cell::new(false),
            ask: RefCell::new(None),
        }
    }

    /// Sets what runs when a card asks for a picture that is not known.
    pub(super) fn set_ask(&self, ask: impl Fn() + 'static) {
        *self.ask.borrow_mut() = Some(Box::new(ask));
    }

    /// What a card is told. A miss is noted, and `ask` runs, unless the key waits or is being
    /// read.
    pub(super) fn look(&self, key: PictureKey) -> Lookup {
        let known = self.cache.borrow_mut().get(key);
        // Every borrow ends with this statement: `ask` runs with none held.
        let noted = matches!(known, Lookup::Miss)
            && !self.reading.borrow().contains(&key)
            && self.wanted.borrow_mut().insert(key);
        if noted && let Some(ask) = self.ask.borrow().as_ref() {
            ask();
        }
        known
    }

    /// The keys to read now; `None` while a read is out or when nothing is wanted.
    pub(super) fn take_wanted(&self) -> Option<Vec<PictureKey>> {
        if !self.reading.borrow().is_empty() {
            return None;
        }
        let wanted = std::mem::take(&mut *self.wanted.borrow_mut());
        if wanted.is_empty() {
            return None;
        }
        let keys: Vec<PictureKey> = wanted.into_iter().collect();
        self.reading.borrow_mut().clone_from(&keys);
        Some(keys)
    }

    /// Drops every known picture, so that each card asks again. A read that is out brings
    /// pictures of before; they are not kept.
    pub(super) fn forget(&self) {
        self.cache.borrow_mut().entries.clear();
        self.outdated.set(!self.reading.borrow().is_empty());
    }

    /// A read ended. Stores what came and gives its keys; a lost read gives none, and its keys
    /// may be asked for again.
    pub(super) fn landed(
        &self,
        answer: Result<Vec<(PictureKey, Option<Pixels>)>, String>,
    ) -> Vec<PictureKey> {
        self.reading.borrow_mut().clear();
        let outdated = self.outdated.replace(false);
        match answer {
            // The keys are given, so that their rows ask again.
            Ok(pictures) if outdated => pictures.into_iter().map(|(key, _)| key).collect(),
            Ok(pictures) => {
                let mut cache = self.cache.borrow_mut();
                pictures
                    .into_iter()
                    .map(|(key, picture)| {
                        cache.insert(key, picture);
                        key
                    })
                    .collect()
            }
            Err(reason) => {
                tracing::warn!("{reason}");
                Vec::new()
            }
        }
    }

    /// How many pictures the cache keeps.
    #[cfg(test)]
    pub(super) fn kept(&self) -> usize {
        self.cache.borrow().len()
    }
}
