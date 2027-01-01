//! What names a thumbnail, and the cache that holds the finished ones.
//!
//! A step's picture is the design at that step, so it only has to be drawn again when that
//! design changes. [`ThumbKey`] says exactly that: the design (its [`HistoryDesignId`], which
//! another document, a merged nudge or a replaced step changes and a dropped older step does
//! not) and the size it is drawn at. Other words for a step are no reason for a new picture,
//! and undoing and redoing keep the ids, so a picture drawn before a jump is still good after
//! it. Everything here is plain data, so the tests cover it directly.

use super::render::NoPicture;
use pleochroma_editor::HistoryDesignId;
use std::collections::HashMap;

/// How much larger than shown a picture is drawn. The raster does not smooth the stone's outline;
/// scaling the larger picture down does.
const OVERSIZE: f32 = 1.5;

/// The smallest and the largest edge a picture is drawn at, in physical pixels: a guard
/// against an odd scale factor, far from any real window.
const MIN_EDGE_PX: u32 = 16;
const MAX_EDGE_PX: u32 = 512;

/// The most finished pictures the cache keeps. At scale 2 one is about 83 KB, so this bounds
/// the cache near 21 MB.
pub(super) const CACHE_CAPACITY: usize = 256;

/// Names one picture: the design it shows and the size it is drawn at.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct ThumbKey {
    /// The design in the picture.
    pub(super) design: HistoryDesignId,
    /// The picture's edge in physical pixels.
    pub(super) edge_px: u32,
}

/// The picture edge in physical pixels of a picture shown `shown` logical pixels high, at
/// window scale factor `scale`.
///
/// An unusable scale reads as 1; an unusable height gives the smallest edge.
#[must_use]
pub(super) fn edge_px(shown: f32, scale: f32) -> u32 {
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    let shown = if shown.is_finite() && shown > 0.0 {
        shown
    } else {
        0.0
    };
    // The bound is applied in floats first, so the saturating conversion of `pleochroma::cast`
    // only ever sees a finite value inside [MIN_EDGE_PX, MAX_EDGE_PX].
    let edge = (shown * OVERSIZE * scale)
        .round()
        .clamp(MIN_EDGE_PX as f32, MAX_EDGE_PX as f32);
    pleochroma::cast::f32_to_u32(edge).clamp(MIN_EDGE_PX, MAX_EDGE_PX)
}

/// One cached picture's state.
#[derive(Debug, Clone)]
enum Slot<V> {
    /// Asked for and not back yet.
    Waiting,
    /// Drawn.
    Ready { value: V, used: u64 },
    /// There is no picture, and why.
    Failed { why: NoPicture, used: u64 },
}

/// What a lookup learns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Lookup<V> {
    /// The picture.
    Ready(V),
    /// There is no picture, and why.
    Failed(NoPicture),
    /// Being drawn already.
    Waiting,
    /// Not known and now marked as waiting: the caller must queue it.
    Requested,
}

/// Finished pictures by key, least recently used out first beyond a capacity.
#[derive(Debug)]
pub(super) struct ThumbCache<V> {
    slots: HashMap<ThumbKey, Slot<V>>,
    /// Counts lookups and stores; unique per use, so eviction never depends on hash order.
    tick: u64,
    capacity: usize,
}

impl<V: Clone> ThumbCache<V> {
    /// An empty cache holding at most `capacity` finished pictures.
    #[must_use]
    pub(super) fn new(capacity: usize) -> Self {
        Self {
            slots: HashMap::new(),
            tick: 0,
            capacity,
        }
    }

    /// Answers a row's lookup. A key not known yet is marked waiting.
    ///
    /// It is reported as [`Lookup::Requested`] once: the caller queues it, and later lookups say
    /// [`Lookup::Waiting`] until the picture is stored.
    pub(super) fn lookup(&mut self, key: &ThumbKey) -> Lookup<V> {
        self.tick += 1;
        let tick = self.tick;
        match self.slots.get_mut(key) {
            Some(Slot::Ready { value, used }) => {
                *used = tick;
                Lookup::Ready(value.clone())
            }
            Some(Slot::Failed { why, used }) => {
                *used = tick;
                Lookup::Failed(*why)
            }
            Some(Slot::Waiting) => Lookup::Waiting,
            None => {
                self.slots.insert(key.clone(), Slot::Waiting);
                Lookup::Requested
            }
        }
    }

    /// Stores a finished picture.
    pub(super) fn store_ready(&mut self, key: ThumbKey, value: V) {
        self.tick += 1;
        let used = self.tick;
        self.slots.insert(key, Slot::Ready { value, used });
        self.evict();
    }

    /// Records why there is no picture of the key's design.
    pub(super) fn store_failed(&mut self, key: ThumbKey, why: NoPicture) {
        self.tick += 1;
        let used = self.tick;
        self.slots.insert(key, Slot::Failed { why, used });
        self.evict();
    }

    /// Drops the pictures that were never started, so the next lookup asks again.
    pub(super) fn forget_unstarted(&mut self) {
        self.slots.retain(|_, slot| {
            !matches!(
                slot,
                Slot::Failed {
                    why: NoPicture::NotStarted,
                    ..
                }
            )
        });
    }

    /// Forgets a request that came to nothing (dropped from a full queue, or answered for a
    /// design that moved on), so the next lookup asks again. A finished picture stays.
    pub(super) fn forget_waiting(&mut self, key: &ThumbKey) {
        if matches!(self.slots.get(key), Some(Slot::Waiting)) {
            self.slots.remove(key);
        }
    }

    /// Drops everything that belongs to another document than `design`.
    pub(super) fn retain_document(&mut self, design: &HistoryDesignId) {
        self.slots
            .retain(|key, _| key.design.same_document(design));
    }

    /// How many slots there are, waiting ones included.
    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.slots.len()
    }

    /// Removes the least recently used finished slot while more than the capacity are held.
    /// Waiting slots do not count: the work queue bounds those.
    fn evict(&mut self) {
        let finished = |slot: &Slot<V>| !matches!(slot, Slot::Waiting);
        while self.slots.values().filter(|slot| finished(slot)).count() > self.capacity {
            let oldest = self
                .slots
                .iter()
                .filter_map(|(key, slot)| match slot {
                    Slot::Ready { used, .. } | Slot::Failed { used, .. } => Some((*used, key)),
                    Slot::Waiting => None,
                })
                .min_by_key(|(used, _)| *used)
                // Only the winner is cloned, not every key.
                .map(|(_, key)| key.clone());
            match oldest {
                Some(key) => {
                    self.slots.remove(&key);
                }
                None => break,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_cut_core::Edit;
    use pleochroma_editor::EditorSession;

    /// The ids of a new document with `steps` changes, the start first.
    fn ids(steps: usize) -> Vec<HistoryDesignId> {
        let mut session = EditorSession::fresh();
        for step in 0..steps {
            session
                .apply(Edit::SetPreformYOffset {
                    y_offset: 0.05f64.mul_add(step as f64, 0.1),
                })
                .expect("edit must apply");
        }
        session.history_identities()
    }

    /// The key of the picture of `ids[at]` at 72 pixels.
    fn key(ids: &[HistoryDesignId], at: usize) -> ThumbKey {
        ThumbKey {
            design: ids[at].clone(),
            edge_px: 72,
        }
    }

    #[test]
    fn a_picture_is_drawn_one_and_a_half_times_as_large_as_it_is_shown() {
        for (shown, scale, edge) in [
            (48.0, 1.0, 72),
            (48.0, 2.0, 144),
            (48.0, 1.5, 108),
            (60.0, 1.0, 90),
            (48.0, 0.5, 36),
            (47.0, 1.0, 71),
        ] {
            assert_eq!(edge_px(shown, scale), edge, "{shown} at {scale}");
        }
    }

    #[test]
    fn the_edge_stays_in_bounds_for_odd_heights_and_scales() {
        for height in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            assert_eq!(edge_px(height, 1.0), 16, "height {height}");
        }
    }

    #[test]
    fn the_edge_follows_the_window_scale_and_stays_in_bounds() {
        assert_eq!(edge_px(48.0, 0.0), 72, "a zero scale reads as 1");
        assert_eq!(edge_px(48.0, f32::NAN), 72);
        assert_eq!(edge_px(48.0, 100.0), 512);
        assert_eq!(edge_px(48.0, 0.01), 16);
    }

    /// The edge conversion is checked, not an `as` cast: the extreme scales land on the bounds,
    /// and the bounds themselves are exact.
    #[test]
    fn the_edge_conversion_holds_at_the_extreme_scales() {
        assert_eq!(
            edge_px(48.0, f32::INFINITY),
            72,
            "a non-finite scale reads as 1"
        );
        assert_eq!(edge_px(48.0, -3.0), 72, "a negative scale reads as 1");
        assert_eq!(
            edge_px(48.0, f32::MAX),
            512,
            "an overflowing product stays at the top bound"
        );
        assert_eq!(
            edge_px(48.0, f32::MIN_POSITIVE),
            16,
            "a tiny scale stays at the bottom bound"
        );
        assert_eq!(edge_px(48.0, 16.0 / 72.0), 16);
        assert_eq!(edge_px(48.0, 512.0 / 72.0), 512);
    }

    #[test]
    fn a_miss_is_requested_once_then_waits_then_hits() {
        let mut cache = ThumbCache::<u32>::new(8);
        let k = key(&ids(1), 1);
        assert_eq!(cache.lookup(&k), Lookup::Requested);
        assert_eq!(cache.lookup(&k), Lookup::Waiting);
        cache.store_ready(k.clone(), 42);
        assert_eq!(cache.lookup(&k), Lookup::Ready(42));
    }

    #[test]
    fn a_design_that_does_not_solve_is_remembered_with_its_cause() {
        let mut cache = ThumbCache::<u32>::new(8);
        let steps = ids(3);
        let open_solid = key(&steps, 0);
        let unstarted = key(&steps, 1);
        let drawn = key(&steps, 2);
        let asked = key(&steps, 3);
        cache.store_failed(open_solid.clone(), NoPicture::NotClosed);
        cache.store_failed(unstarted.clone(), NoPicture::NotStarted);
        cache.store_ready(drawn.clone(), 7);
        assert_eq!(cache.lookup(&asked), Lookup::Requested);
        let not_closed = Lookup::Failed(NoPicture::NotClosed);
        assert_eq!(cache.lookup(&open_solid), not_closed);
        assert_eq!(
            cache.lookup(&unstarted),
            Lookup::Failed(NoPicture::NotStarted)
        );

        cache.forget_unstarted();
        assert_eq!(cache.lookup(&open_solid), not_closed);
        assert_eq!(cache.lookup(&unstarted), Lookup::Requested);
        assert_eq!(cache.lookup(&drawn), Lookup::Ready(7));
        assert_eq!(cache.lookup(&asked), Lookup::Waiting);

        cache.forget_unstarted();
        assert_eq!(cache.lookup(&open_solid), not_closed);
        assert_eq!(cache.lookup(&unstarted), Lookup::Waiting);
    }

    #[test]
    fn a_forgotten_request_is_asked_for_again_but_a_finished_picture_stays() {
        let mut cache = ThumbCache::<u32>::new(8);
        let steps = ids(2);
        let waiting = key(&steps, 1);
        let done = key(&steps, 2);
        cache.lookup(&waiting);
        cache.store_ready(done.clone(), 7);
        cache.forget_waiting(&waiting);
        cache.forget_waiting(&done);
        assert_eq!(cache.lookup(&waiting), Lookup::Requested);
        assert_eq!(cache.lookup(&done), Lookup::Ready(7));
    }

    #[test]
    fn the_least_recently_used_picture_goes_first() {
        let mut cache = ThumbCache::<u32>::new(3);
        let steps = ids(3);
        for n in 0..3 {
            cache.store_ready(
                key(&steps, n),
                u32::try_from(n).expect("loop index fits u32"),
            );
        }
        // Using picture 0 makes picture 1 the oldest.
        assert_eq!(cache.lookup(&key(&steps, 0)), Lookup::Ready(0));
        cache.store_ready(key(&steps, 3), 3);
        assert_eq!(cache.lookup(&key(&steps, 0)), Lookup::Ready(0));
        assert_eq!(
            cache.lookup(&key(&steps, 1)),
            Lookup::Requested,
            "picture 1 was evicted"
        );
        assert_eq!(cache.lookup(&key(&steps, 3)), Lookup::Ready(3));
    }

    #[test]
    fn waiting_slots_do_not_count_against_the_capacity() {
        let mut cache = ThumbCache::<u32>::new(1);
        let steps = ids(4);
        for n in 0..5 {
            assert_eq!(cache.lookup(&key(&steps, n)), Lookup::Requested);
        }
        cache.store_ready(key(&steps, 0), 1);
        assert_eq!(cache.len(), 5);
        assert_eq!(cache.lookup(&key(&steps, 0)), Lookup::Ready(1));
    }

    #[test]
    fn a_new_design_drops_the_old_ones_pictures() {
        let mut cache = ThumbCache::<u32>::new(8);
        let (a, b) = (ids(1), ids(0));
        let old = [key(&a, 0), key(&a, 1)];
        let new = key(&b, 0);
        cache.store_ready(old[0].clone(), 1);
        cache.store_ready(old[1].clone(), 2);
        cache.store_ready(new.clone(), 3);
        cache.retain_document(&b[0]);
        assert_eq!(cache.lookup(&old[0]), Lookup::Requested);
        assert_eq!(cache.lookup(&old[1]), Lookup::Requested);
        assert_eq!(cache.lookup(&new), Lookup::Ready(3));
    }
}
