//! A small keyed cache that keeps the most recently used entries.
//!
//! The renderer's per-scene GPU uploads (the optics table buffer, the tray buffer, the device's
//! HDR panoramas) would re-upload on every turn of three scenes taking turns if they held one
//! buffer plus one spare. [`SlotCache`] holds [`SLOT_CAPACITY`] entries, newest first: a hit moves its
//! entry to the front, an insert beyond the capacity drops the least recently used entry (the
//! last).

use std::borrow::Borrow;

/// How many entries a [`SlotCache`] keeps.
pub const SLOT_CAPACITY: usize = 3;

/// At most [`SLOT_CAPACITY`] keyed entries, most recently used first.
pub struct SlotCache<K, V> {
    slots: Vec<(K, V)>,
}

impl<K, V> Default for SlotCache<K, V> {
    fn default() -> Self {
        Self { slots: Vec::new() }
    }
}

impl<K: Eq, V> SlotCache<K, V> {
    /// Makes the entry for `key` the most recently used one; false when there is none.
    pub fn touch<Q>(&mut self, key: &Q) -> bool
    where
        K: Borrow<Q>,
        Q: Eq + ?Sized,
    {
        let Some(index) = self.slots.iter().position(|(k, _)| k.borrow() == key) else {
            return false;
        };
        self.slots[..=index].rotate_right(1);
        true
    }

    /// Stores `value` for `key` as the most recently used entry. An entry already held for `key`
    /// is replaced; otherwise a full cache drops its least recently used entry.
    pub fn insert(&mut self, key: K, value: V) {
        if let Some(index) = self.slots.iter().position(|(k, _)| *k == key) {
            self.slots.remove(index);
        } else if self.slots.len() >= SLOT_CAPACITY {
            self.slots.pop();
        }
        self.slots.insert(0, (key, value));
    }

    /// The most recently used entry's value.
    pub fn current(&self) -> Option<&V> {
        self.slots.first().map(|(_, value)| value)
    }

    /// The value held for `key`, after making its entry the most recently used one; `None` when
    /// there is no entry for `key`.
    pub fn get<Q>(&mut self, key: &Q) -> Option<&V>
    where
        K: Borrow<Q>,
        Q: Eq + ?Sized,
    {
        if self.touch(key) {
            self.current()
        } else {
            None
        }
    }

    /// The values, most recently used first.
    pub fn values(&self) -> impl Iterator<Item = &V> {
        self.slots.iter().map(|(_, value)| value)
    }

    /// Removes the least recently used entry and returns its value; `None` when empty.
    pub fn drop_least_recent(&mut self) -> Option<V> {
        self.slots.pop().map(|(_, value)| value)
    }

    /// The most recently used entry's key.
    #[cfg(test)]
    pub fn current_key(&self) -> Option<&K> {
        self.slots.first().map(|(key, _)| key)
    }

    /// The keys, most recently used first.
    #[cfg(test)]
    pub fn keys(&self) -> Vec<&K> {
        self.slots.iter().map(|(key, _)| key).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::{SLOT_CAPACITY, SlotCache};

    fn cache_of(keys: &[u32]) -> SlotCache<u32, u32> {
        let mut cache = SlotCache::default();
        for &key in keys {
            cache.insert(key, key * 10);
        }
        cache
    }

    /// A hit keeps every entry and only moves the hit to the front.
    #[test]
    fn a_hit_keeps_every_entry_and_moves_it_to_the_front() {
        let mut cache = cache_of(&[1, 2, 3]);
        assert_eq!(cache.keys(), [&3, &2, &1]);
        assert!(cache.touch(&1));
        assert_eq!(cache.keys(), [&1, &3, &2]);
        assert_eq!(cache.current(), Some(&10));
        assert!(!cache.touch(&9), "an unknown key changes nothing");
        assert_eq!(cache.keys(), [&1, &3, &2]);
    }

    /// The entry beyond the capacity evicts the least recently used one, not the oldest
    /// insert.
    #[test]
    fn the_fourth_key_evicts_the_least_recently_used_entry() {
        assert_eq!(SLOT_CAPACITY, 3);
        let mut cache = cache_of(&[1, 2, 3]);
        // 1 is the oldest insert; touching it makes 2 the least recently used.
        assert!(cache.touch(&1));
        cache.insert(4, 40);
        assert_eq!(cache.keys(), [&4, &1, &3]);
        assert!(!cache.touch(&2), "2 was the least recently used");
    }

    /// Inserting a key that is held replaces its value and does not evict another entry.
    #[test]
    fn inserting_a_held_key_replaces_it_without_evicting() {
        let mut cache = cache_of(&[1, 2, 3]);
        cache.insert(2, 99);
        assert_eq!(cache.keys(), [&2, &3, &1]);
        assert_eq!(cache.current(), Some(&99));
        assert_eq!(cache.current_key(), Some(&2));
    }

    /// `get` returns the value of a hit and makes it the most
    /// recently used entry; a miss returns `None` and leaves the order unchanged.
    #[test]
    fn get_moves_a_hit_to_the_front_and_leaves_a_miss_alone() {
        let mut cache = cache_of(&[1, 2, 3]);
        assert_eq!(cache.get(&1), Some(&10));
        assert_eq!(cache.current(), Some(&10));
        assert_eq!(cache.keys(), [&1, &3, &2]);
        assert_eq!(cache.get(&9), None);
        assert_eq!(cache.keys(), [&1, &3, &2]);
    }

    /// Dropping the least recent entry takes the last one in order of use.
    #[test]
    fn dropping_the_least_recent_takes_the_last_entry() {
        let mut cache = cache_of(&[1, 2, 3]);
        assert!(cache.touch(&1));
        assert_eq!(cache.drop_least_recent(), Some(20));
        assert_eq!(cache.keys(), [&1, &3]);
        assert_eq!(cache.values().copied().collect::<Vec<_>>(), [10, 30]);
        let mut empty: SlotCache<u32, u32> = SlotCache::default();
        assert_eq!(empty.drop_least_recent(), None);
    }

    /// Lookups borrow, so a byte-vector key is found by a slice.
    #[test]
    fn a_byte_vector_key_is_found_by_a_slice() {
        let mut cache: SlotCache<Vec<u8>, u8> = SlotCache::default();
        cache.insert(b"A".to_vec(), 1);
        cache.insert(b"B".to_vec(), 2);
        assert!(cache.touch(b"A".as_slice()));
        assert_eq!(cache.current(), Some(&1));
    }
}
