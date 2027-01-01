//! A Slint `for` over another model object builds every row again.
//!
//! - [`sync_rows`] keeps rows with the same key that stay in order.
//! - [`push_rows`] updates rows whose position is their identity.
//! - [`patch_rows`] updates particular fields in each row.
//! - [`change_row`] changes one row in place.
//! - [`set_options`] replaces a drop-down or segment list when its entries change.
//! - [`tracked_rows`] reads a list as a dependency of a pure callback's binding.
//! - [`kept_id`] clears an open row's id when that row is gone.

use slint::{Model, ModelExt, ModelRc, VecModel};
use std::{collections::HashMap, hash::Hash};

/// What a sync did to the model. For tests; a caller may ignore it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RowSync {
    /// Rows that were written with other data.
    pub written: usize,
    /// Rows that were put in.
    pub inserted: usize,
    /// Rows that were taken out.
    pub removed: usize,
    /// The model was filled anew (`set_vec`), or `set` got a new model.
    pub refilled: bool,
}

/// Brings `current` to `rows` by position. Only rows with different data are written.
/// A changed count adds or removes rows at the end; `set` is reached only for a model
/// that is no `VecModel`.
pub fn push_rows<T: Clone + PartialEq + 'static>(
    current: &ModelRc<T>,
    rows: Vec<T>,
    set: impl FnOnce(ModelRc<T>),
) -> RowSync {
    let Some(list) = current.as_any().downcast_ref::<VecModel<T>>() else {
        return push_into_other_model(current, rows, set);
    };
    let (old, new) = (list.row_count(), rows.len());
    let mut sync = RowSync::default();
    for index in (new..old).rev() {
        list.remove(index);
        sync.removed += 1;
    }
    let mut rows = rows.into_iter();
    for (index, row) in rows.by_ref().take(old).enumerate() {
        if list.row_data(index).is_none_or(|shown| shown != row) {
            list.set_row_data(index, row);
            sync.written += 1;
        }
    }
    if new > old {
        sync.inserted = new - old;
        list.extend(rows);
    }
    sync
}

/// Changes row `row` in place with `set_row_data`; `false` when there is no such row.
pub fn change_row<T: Clone + 'static>(
    model: &ModelRc<T>,
    row: usize,
    change: impl FnOnce(&mut T),
) -> bool {
    let Some(mut data) = model.row_data(row) else {
        return false;
    };
    change(&mut data);
    model.set_row_data(row, data);
    true
}

fn push_into_other_model<T: Clone + PartialEq + 'static>(
    current: &ModelRc<T>,
    rows: Vec<T>,
    set: impl FnOnce(ModelRc<T>),
) -> RowSync {
    if current.row_count() != rows.len() {
        set(ModelRc::new(VecModel::from(rows)));
        return RowSync {
            refilled: true,
            ..RowSync::default()
        };
    }
    let mut sync = RowSync::default();
    for (index, row) in rows.into_iter().enumerate() {
        if current.row_data(index).is_none_or(|shown| shown != row) {
            current.set_row_data(index, row);
            sync.written += 1;
        }
    }
    sync
}

/// Brings the rows up to date by key, keeping a longest subsequence in the same order.
/// If none or fewer than half of the shorter list can stay, refills the model.
pub fn sync_rows<T, K>(
    current: &ModelRc<T>,
    rows: Vec<T>,
    key: impl Fn(&T) -> K,
    set: impl FnOnce(ModelRc<T>),
) -> RowSync
where
    T: Clone + PartialEq + 'static,
    K: Eq + Hash + Clone,
{
    let Some(list) = current.as_any().downcast_ref::<VecModel<T>>() else {
        set(ModelRc::new(VecModel::from(rows)));
        return RowSync {
            refilled: true,
            ..RowSync::default()
        };
    };
    let old_count = list.row_count();
    if old_count == 0 && rows.is_empty() {
        return RowSync::default();
    }
    let positions: HashMap<_, _> = numbered(list.iter().map(|row| key(&row)))
        .into_iter()
        .enumerate()
        .map(|(index, key)| (key, index))
        .collect();
    let old_of_new: Vec<_> = numbered(rows.iter().map(key))
        .into_iter()
        .map(|key| positions.get(&key).copied())
        .collect();
    let kept = kept_in_order(&old_of_new);
    let stay = kept.iter().filter(|&&keep| keep).count();
    if stay == 0 || stay < old_count.min(rows.len()).div_ceil(2) {
        list.set_vec(rows);
        return RowSync {
            refilled: true,
            ..RowSync::default()
        };
    }
    change_in_place(list, rows, &old_of_new, &kept)
}

/// Pairs repeated keys in the order they appear in each list.
fn numbered<K: Eq + Hash + Clone>(keys: impl Iterator<Item = K>) -> Vec<(K, u32)> {
    let mut occurrences = HashMap::new();
    keys.map(|key| {
        let next = occurrences.entry(key.clone()).or_insert(0);
        let numbered = (key, *next);
        *next += 1;
        numbered
    })
    .collect()
}

fn kept_in_order(old_of_new: &[Option<usize>]) -> Vec<bool> {
    let mut tails = Vec::<usize>::new();
    let mut before = vec![None; old_of_new.len()];
    for (index, &old) in old_of_new.iter().enumerate() {
        let Some(old) = old else { continue };
        let at = tails.partition_point(|&end| old_of_new[end] < Some(old));
        before[index] = at.checked_sub(1).map(|shorter| tails[shorter]);
        if at == tails.len() {
            tails.push(index);
        } else {
            tails[at] = index;
        }
    }

    let mut kept = vec![false; old_of_new.len()];
    let mut tail = tails.last().copied();
    while let Some(index) = tail {
        kept[index] = true;
        tail = before[index];
    }
    kept
}

fn change_in_place<T: Clone + PartialEq + 'static>(
    list: &VecModel<T>,
    rows: Vec<T>,
    old_of_new: &[Option<usize>],
    kept: &[bool],
) -> RowSync {
    let mut keep_old = vec![false; list.row_count()];
    for (&old, &keep) in old_of_new.iter().zip(kept) {
        if let Some(old) = old
            && keep
        {
            keep_old[old] = true;
        }
    }
    let mut sync = RowSync::default();
    for (index, keep) in keep_old.into_iter().enumerate().rev() {
        if !keep {
            list.remove(index);
            sync.removed += 1;
        }
    }
    for (index, (row, &keep)) in rows.into_iter().zip(kept).enumerate() {
        if !keep {
            list.insert(index, row);
            sync.inserted += 1;
        } else if list.row_data(index).is_none_or(|shown| shown != row) {
            list.set_row_data(index, row);
            sync.written += 1;
        }
    }
    sync
}

/// Writes `wanted[i]` into row `i` of `model` through `apply` (which returns whether it changed
/// the row), and only for the rows it changed. Returns how many rows were written.
pub fn patch_rows<T: Clone + 'static, U>(
    model: &ModelRc<T>,
    wanted: &[U],
    apply: impl Fn(&mut T, &U) -> bool,
) -> usize {
    let mut written = 0;
    for (index, want) in wanted.iter().enumerate() {
        if let Some(mut row) = model.row_data(index)
            && apply(&mut row, want)
        {
            model.set_row_data(index, row);
            written += 1;
        }
    }
    written
}

/// Sets the entries of a drop-down or a segment row to `wanted` when they differ.
/// A new model lets the control clamp its index and rebuild an open list.
pub fn set_options<T: Clone + PartialEq + 'static>(
    current: &ModelRc<T>,
    wanted: &[T],
    set: impl FnOnce(ModelRc<T>),
) {
    let same = current.row_count() == wanted.len()
        && wanted
            .iter()
            .enumerate()
            .all(|(index, item)| current.row_data(index).as_ref() == Some(item));
    if !same {
        set(ModelRc::new(VecModel::from(wanted.to_vec())));
    }
}

/// The rows of `model`, registered as a dependency of the binding being evaluated.
#[must_use]
pub fn tracked_rows<T: 'static>(model: &ModelRc<T>) -> Vec<T> {
    model.model_tracker().track_row_count_changes();
    (0..model.row_count())
        .filter_map(|row| model.row_data_tracked(row))
        .collect()
}

/// `held` while a row of `model` has this id, or -1. A negative `held` maps to -1.
pub fn kept_id<T>(held: i32, model: &ModelRc<T>, id_of: impl Fn(&T) -> i32) -> i32 {
    if held >= 0 && model.iter().any(|row| id_of(&row) == held) {
        held
    } else {
        -1
    }
}

#[cfg(test)]
mod tests;
#[doc(hidden)]
pub mod watch;
