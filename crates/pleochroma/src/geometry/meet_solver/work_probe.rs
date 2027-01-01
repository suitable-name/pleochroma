//! Test-only counters for candidate visits and phase-owned arena storage.

use std::{cell::RefCell, ops::Add};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct ArenaBytes {
    pub occupied: usize,
    pub reserved: usize,
}

impl ArenaBytes {
    pub fn vec<T>(values: &Vec<T>) -> Self {
        Self {
            occupied: values.len() * size_of::<T>(),
            reserved: values.capacity() * size_of::<T>(),
        }
    }

    fn max(self, other: Self) -> Self {
        Self {
            occupied: self.occupied.max(other.occupied),
            reserved: self.reserved.max(other.reserved),
        }
    }
}

impl Add for ArenaBytes {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self {
            occupied: self.occupied + other.occupied,
            reserved: self.reserved + other.reserved,
        }
    }
}

#[derive(Default, Debug)]
pub(super) struct Work {
    pub constructive_triples: usize,
    pub rebuilt_triples: usize,
    pub peak: ArenaBytes,
    pub constructive_peak: ArenaBytes,
    pub rebuild_peak: ArenaBytes,
    pub constructive_during_rebuild: ArenaBytes,
    constructive: ArenaBytes,
    scratch: ArenaBytes,
}

thread_local! {
    static WORK: RefCell<Option<Work>> = const { RefCell::new(None) };
}

fn record(update: impl FnOnce(&mut Work)) {
    WORK.with(|cell| {
        if let Some(work) = cell.borrow_mut().as_mut() {
            update(work);
        }
    });
}

pub(super) fn measure<T>(operation: impl FnOnce() -> T) -> (T, Work) {
    WORK.with(|cell| cell.replace(Some(Work::default())));
    let result = operation();
    let work = WORK.with(|cell| cell.take().expect("work probe active"));
    (result, work)
}

pub(super) fn constructive_triples(count: usize) {
    record(|work| work.constructive_triples += count);
}

pub(super) fn rebuilt_triples(count: usize) {
    record(|work| work.rebuilt_triples += count);
}

pub(super) fn constructive_arena(bytes: ArenaBytes) {
    record(|work| {
        work.constructive = bytes;
        let current = work.constructive + work.scratch;
        work.constructive_peak = work.constructive_peak.max(current);
        work.peak = work.peak.max(current);
    });
}

pub(super) fn constructive_scratch(bytes: ArenaBytes) {
    record(|work| {
        work.scratch = bytes;
        let current = work.constructive + work.scratch;
        work.constructive_peak = work.constructive_peak.max(current);
        work.peak = work.peak.max(current);
    });
}

pub(super) fn rebuild_arena(bytes: ArenaBytes) {
    record(|work| {
        work.rebuild_peak = work.rebuild_peak.max(bytes);
        let constructive = work.constructive + work.scratch;
        work.constructive_during_rebuild = work.constructive_during_rebuild.max(constructive);
        work.peak = work.peak.max(constructive + bytes);
    });
}
