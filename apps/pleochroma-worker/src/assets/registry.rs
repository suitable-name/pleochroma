//! The bookkeeping of the process-wide decoded-map registry, as a plain value a test can drive
//! with its own budget and its own clock.
//!
//! - **Live maps.** One `Weak` per hash. A request that resolved its map holds an `Arc` for as
//!   long as it streams; the registry itself keeps nothing alive except the recent list.
//!   The GPU backend recognises a map by `EnvironmentMap::id()`, never by its address, so a
//!   dead entry reserves nothing: every registration drops ALL dead entries, and the table
//!   never holds more than the maps that are alive.
//! - **Recent maps.** The [`RECENT_KEEP`] most recently used maps stay alive between requests (a
//!   live view sends a new request per settle; re-decoding a large panorama each time would
//!   dominate the latency), but only for [`RECENT_MAX_AGE`] without being used again.
//! - **Budget.** The decoded maps alive at once never exceed one byte budget. A new decode first
//!   lets go of recent maps, oldest first; when pinned maps alone leave no room it is refused
//!   with a sentence instead of growing the process without bound.

use pleochroma::renderer::env_map::EnvironmentMap;
use pleochroma_net::messages::ContentHash;
use std::{
    collections::{BTreeMap, VecDeque},
    sync::{Arc, Weak},
    time::{Duration, Instant},
};

/// How many recently used maps stay decoded between requests.
pub(super) const RECENT_KEEP: usize = 2;

/// How long a recent map stays decoded without being used again.
pub(super) const RECENT_MAX_AGE: Duration = Duration::from_mins(10);

/// What one decoded texel costs in memory: the radiance (12 bytes) and the importance
/// distribution, rounded up.
const BYTES_PER_TEXEL: u64 = 24;

/// The decoded bytes the process may hold in maps at once (3 GiB): room for a map of the largest
/// size `HdrLimits::DEFAULT` allows (about 1 GiB in memory) and two more.
pub(super) const DEFAULT_BUDGET_BYTES: u64 = 3 * 1024 * 1024 * 1024;

/// The memory a decoded map of `width` x `height` texels holds.
#[must_use]
pub(super) const fn texel_cost(width: u64, height: u64) -> u64 {
    width.saturating_mul(height).saturating_mul(BYTES_PER_TEXEL)
}

const fn cost_of(map: &EnvironmentMap) -> u64 {
    texel_cost(map.width() as u64, map.height() as u64)
}

struct Recent {
    hash: ContentHash,
    /// Never read: holding the `Arc` keeps the decoded map alive while it is recent.
    _held: Arc<EnvironmentMap>,
    used: Instant,
}

/// The registry's state (see the module docs).
pub(super) struct Registry {
    live: BTreeMap<ContentHash, Weak<EnvironmentMap>>,
    recent: VecDeque<Recent>,
    budget: u64,
}

impl Registry {
    /// An empty registry with a budget of `budget` bytes.
    pub(super) const fn new(budget: u64) -> Self {
        Self {
            live: BTreeMap::new(),
            recent: VecDeque::new(),
            budget,
        }
    }

    /// The decoded map for `hash`, if one is alive; it becomes the most recently used.
    pub(super) fn lookup(
        &mut self,
        hash: &ContentHash,
        now: Instant,
    ) -> Option<Arc<EnvironmentMap>> {
        self.release_idle(now);
        let weak = self.live.get(hash)?;
        let Some(map) = weak.upgrade() else {
            self.live.remove(hash);
            return None;
        };
        self.keep_recent(hash, &map, now);
        Some(map)
    }

    /// Registers the freshly decoded `map` for `hash` and drops every dead entry.
    pub(super) fn register(&mut self, hash: &ContentHash, map: &Arc<EnvironmentMap>, now: Instant) {
        self.live.insert(*hash, Arc::downgrade(map));
        self.keep_recent(hash, map, now);
        self.live.retain(|_, weak| weak.strong_count() > 0);
    }

    /// Makes room for a map that will hold `cost` bytes: lets go of recent maps, oldest first,
    /// until it fits.
    ///
    /// # Errors
    ///
    /// A sentence when the maps that are pinned by requests leave no room.
    pub(super) fn reserve(&mut self, cost: u64) -> Result<(), String> {
        while self.live_bytes().saturating_add(cost) > self.budget {
            if self.recent.pop_front().is_none() {
                return Err(format!(
                    "the server is holding too many decoded HDR maps right now (limit {} MiB, this map needs {} MiB); try again in a moment",
                    self.budget / (1024 * 1024),
                    cost / (1024 * 1024)
                ));
            }
        }
        Ok(())
    }

    /// Lets go of the recent maps that were not used for [`RECENT_MAX_AGE`].
    pub(super) fn release_idle(&mut self, now: Instant) {
        self.recent
            .retain(|entry| now.saturating_duration_since(entry.used) < RECENT_MAX_AGE);
    }

    /// The bytes of the maps that are alive.
    fn live_bytes(&self) -> u64 {
        self.live
            .values()
            .filter_map(Weak::upgrade)
            .map(|map| cost_of(&map))
            .sum()
    }

    /// Moves `hash` to the most-recent end of the recent list, dropping the oldest past
    /// [`RECENT_KEEP`].
    fn keep_recent(&mut self, hash: &ContentHash, map: &Arc<EnvironmentMap>, now: Instant) {
        self.recent.retain(|entry| entry.hash != *hash);
        self.recent.push_back(Recent {
            hash: *hash,
            _held: Arc::clone(map),
            used: now,
        });
        while self.recent.len() > RECENT_KEEP {
            self.recent.pop_front();
        }
    }

    /// How many entries the table holds (alive or not).
    #[cfg(test)]
    pub(super) fn entries(&self) -> usize {
        self.live.len()
    }

    /// How many maps the recent list keeps alive.
    #[cfg(test)]
    pub(super) fn recent_maps(&self) -> usize {
        self.recent.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(side: usize) -> Arc<EnvironmentMap> {
        Arc::new(EnvironmentMap::uniform(side, side, [1.0, 1.0, 1.0]))
    }

    fn hash(tag: u8) -> ContentHash {
        [tag; 32]
    }

    /// The table holds the live maps and nothing else, however many distinct maps
    /// pass through it.
    #[test]
    fn registering_drops_every_dead_entry() {
        let mut registry = Registry::new(u64::MAX);
        let now = Instant::now();
        for tag in 0..50 {
            // Nobody keeps the map: only the recent list does.
            registry.register(&hash(tag), &map(4), now);
            assert!(registry.entries() <= RECENT_KEEP, "tag {tag}");
        }
        assert_eq!(registry.entries(), RECENT_KEEP);
        assert!(
            registry.lookup(&hash(0), now).is_none(),
            "an old map is gone"
        );
        assert!(registry.lookup(&hash(49), now).is_some());
    }

    #[test]
    fn a_pinned_map_stays_registered() {
        let mut registry = Registry::new(u64::MAX);
        let now = Instant::now();
        let pinned = map(4);
        registry.register(&hash(1), &pinned, now);
        for tag in 2..10 {
            registry.register(&hash(tag), &map(4), now);
        }
        let found = registry.lookup(&hash(1), now).expect("it is pinned");
        assert!(Arc::ptr_eq(&found, &pinned));
    }

    /// A recent map is released by age, not kept for the life of the process.
    #[test]
    fn a_recent_map_is_released_after_it_was_idle_too_long() {
        let mut registry = Registry::new(u64::MAX);
        let start = Instant::now();
        registry.register(&hash(1), &map(4), start);
        assert_eq!(registry.recent_maps(), 1);
        registry.release_idle(start + RECENT_MAX_AGE.saturating_sub(Duration::from_secs(1)));
        assert_eq!(registry.recent_maps(), 1, "not yet");
        registry.release_idle(start + RECENT_MAX_AGE);
        assert_eq!(registry.recent_maps(), 0);
        assert!(registry.lookup(&hash(1), start + RECENT_MAX_AGE).is_none());
    }

    #[test]
    fn using_a_recent_map_again_renews_its_time() {
        let mut registry = Registry::new(u64::MAX);
        let start = Instant::now();
        registry.register(&hash(1), &map(4), start);
        let just_under_age = RECENT_MAX_AGE.saturating_sub(Duration::from_secs(1));
        let later = start + just_under_age;
        assert!(registry.lookup(&hash(1), later).is_some());
        registry.release_idle(later + just_under_age);
        assert_eq!(registry.recent_maps(), 1);
    }

    /// A new decode lets recent maps go before it is refused, and is refused when
    /// pinned maps leave no room.
    #[test]
    fn the_budget_frees_recent_maps_and_then_refuses() {
        let one = texel_cost(8, 8);
        let mut registry = Registry::new(2 * one);
        let now = Instant::now();
        registry.register(&hash(1), &map(8), now);
        registry.register(&hash(2), &map(8), now);
        assert_eq!(registry.recent_maps(), 2);
        // Room for one more only by letting the oldest recent map go.
        registry.reserve(one).expect("a recent map makes room");
        assert_eq!(registry.recent_maps(), 1);

        let pinned_a = registry.lookup(&hash(2), now).expect("still alive");
        let pinned_b = map(8);
        registry.register(&hash(3), &pinned_b, now);
        let Err(message) = registry.reserve(one) else {
            panic!("two pinned maps fill the budget");
        };
        assert!(message.contains("too many decoded HDR maps"), "{message}");
        drop((pinned_a, pinned_b));
    }

    #[test]
    fn a_map_over_the_whole_budget_is_refused_at_once() {
        let mut registry = Registry::new(texel_cost(4, 4));
        assert!(registry.reserve(texel_cost(8, 8)).is_err());
    }

    #[test]
    fn the_default_budget_holds_the_largest_map_the_decoder_allows() {
        let limits = pleochroma::renderer::env_map::HdrLimits::DEFAULT;
        let texels = limits.max_decoded_bytes / 12;
        assert!(texel_cost(texels, 1) < DEFAULT_BUDGET_BYTES);
    }
}
