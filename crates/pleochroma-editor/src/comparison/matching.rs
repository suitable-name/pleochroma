//! Reserve stronger matches across the whole schedule before trying a fallback.

use std::collections::{BTreeMap, VecDeque};

#[derive(Clone, Copy)]
pub(super) struct Positions {
    pub(super) before: Option<usize>,
    pub(super) after: Option<usize>,
}

pub(super) struct Pairing {
    used: Vec<bool>,
    before_for_after: Vec<Option<usize>>,
}

impl Pairing {
    pub(super) fn new(before_len: usize, after_len: usize) -> Self {
        Self {
            used: vec![false; before_len],
            before_for_after: vec![None; after_len],
        }
    }

    /// Keep a queue per key so duplicate names (or even duplicate IDs) pair in row order.
    pub(super) fn reserve_by<K: Ord>(
        &mut self,
        before_key: impl Fn(usize) -> Option<K>,
        after_key: impl Fn(usize) -> Option<K>,
    ) {
        let mut available = BTreeMap::<K, VecDeque<usize>>::new();
        for (index, &used) in self.used.iter().enumerate() {
            if !used && let Some(key) = before_key(index) {
                available.entry(key).or_default().push_back(index);
            }
        }
        for (index, slot) in self.before_for_after.iter_mut().enumerate() {
            if slot.is_none()
                && let Some(key) = after_key(index)
                && let Some(queue) = available.get_mut(&key)
                && let Some(previous) = queue.pop_front()
            {
                *slot = Some(previous);
                self.used[previous] = true;
            }
        }
    }

    /// Pair unused equal positions last, then walk in new order. A deleted run belongs
    /// to the survivor immediately preceding it in the old order, wherever it moved.
    pub(super) fn ordered(mut self) -> Vec<Positions> {
        for (index, (used, slot)) in self
            .used
            .iter_mut()
            .zip(&mut self.before_for_after)
            .enumerate()
        {
            if !*used && slot.is_none() {
                *slot = Some(index);
                *used = true;
            }
        }
        let mut result = Vec::with_capacity(self.before_for_after.len());
        let append_run = |start: usize, result: &mut Vec<Positions>| {
            for before in (start..self.used.len()).take_while(|&i| !self.used[i]) {
                result.push(Positions {
                    before: Some(before),
                    after: None,
                });
            }
        };
        append_run(0, &mut result);
        for (index, before) in self.before_for_after.into_iter().enumerate() {
            result.push(Positions {
                before,
                after: Some(index),
            });
            if let Some(previous) = before {
                append_run(previous + 1, &mut result);
            }
        }
        result
    }
}
