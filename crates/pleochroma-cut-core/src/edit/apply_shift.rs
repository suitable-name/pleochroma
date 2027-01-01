//! Renumbering of the position-keyed side maps ([`Design::cheater_offsets_deg`] and
//! [`Design::tier_notes`]) when a tier is inserted, removed or moved.
//!
//! Kept beside `apply.rs` so that file stays focused on the edits themselves. The renumbering
//! itself is written once, over any `BTreeMap<usize, T>`, and each map gets a thin method.

use crate::design::Design;
use std::collections::BTreeMap;

#[cfg(doc)]
use super::Edit;

/// Renumbers `map` for a tier just INSERTED at `index`: every entry at `index` or later moves
/// up one position, exactly matching `Vec::insert(index, ..)`'s own effect on positions.
/// Iterates from the highest key down so no entry overwrites another before it is itself
/// moved.
fn shift_for_insert<T>(map: &mut BTreeMap<usize, T>, index: usize) {
    let to_shift: Vec<usize> = map.range(index..).map(|(&k, _)| k).rev().collect();
    for key in to_shift {
        if let Some(value) = map.remove(&key) {
            map.insert(key + 1, value);
        }
    }
}

/// Renumbers `map` for a tier just REMOVED from `index`: takes that entry out (returning it) and
/// shifts every later entry down one position, exactly matching `Vec::remove(index)`'s own
/// effect on positions.
fn shift_for_remove<T>(map: &mut BTreeMap<usize, T>, index: usize) -> Option<T> {
    let removed = map.remove(&index);
    let to_shift: Vec<usize> = map.range(index + 1..).map(|(&k, _)| k).collect();
    for key in to_shift {
        if let Some(value) = map.remove(&key) {
            map.insert(key - 1, value);
        }
    }
    removed
}

/// Renumbers `map` for a tier moved from `from` to `to`, matching `Vec::remove(from)` then
/// `Vec::insert(to, ..)`'s combined effect on every position -- including relocating `from`'s
/// own entry (if any) to `to`, not just shifting everyone else. Used for both [`Edit::MoveTier`]
/// and its own exact inverse (`from`/`to` swapped), since that reindexing is its own inverse the
/// same way the tier-vector move already is.
fn shift_for_move<T>(map: &mut BTreeMap<usize, T>, from: usize, to: usize) {
    let moved = map.remove(&from);
    let remainder = std::mem::take(map);
    *map = remainder
        .into_iter()
        .map(|(k, v)| (if k > from { k - 1 } else { k }, v))
        .map(|(k, v)| (if k >= to { k + 1 } else { k }, v))
        .collect();
    if let Some(value) = moved {
        map.insert(to, value);
    }
}

impl Design {
    /// Renumbers [`Design::cheater_offsets_deg`] for a tier just INSERTED at `index`.
    pub(super) fn shift_cheater_offsets_for_insert(&mut self, index: usize) {
        shift_for_insert(&mut self.cheater_offsets_deg, index);
    }

    /// Renumbers [`Design::cheater_offsets_deg`] for a tier just REMOVED from `index`, returning
    /// that tier's own entry.
    pub(super) fn shift_cheater_offsets_for_remove(&mut self, index: usize) -> Option<f64> {
        shift_for_remove(&mut self.cheater_offsets_deg, index)
    }

    /// Renumbers [`Design::cheater_offsets_deg`] for a tier moved from `from` to `to`.
    pub(super) fn shift_cheater_offsets_for_move(&mut self, from: usize, to: usize) {
        shift_for_move(&mut self.cheater_offsets_deg, from, to);
    }

    /// Renumbers [`Design::tier_notes`] for a tier just INSERTED at `index`.
    pub(super) fn shift_tier_notes_for_insert(&mut self, index: usize) {
        shift_for_insert(&mut self.tier_notes, index);
    }

    /// Renumbers [`Design::tier_notes`] for a tier just REMOVED from `index`, returning that
    /// tier's own note.
    pub(super) fn shift_tier_notes_for_remove(&mut self, index: usize) -> Option<String> {
        shift_for_remove(&mut self.tier_notes, index)
    }

    /// Renumbers [`Design::tier_notes`] for a tier moved from `from` to `to`.
    pub(super) fn shift_tier_notes_for_move(&mut self, from: usize, to: usize) {
        shift_for_move(&mut self.tier_notes, from, to);
    }
}
