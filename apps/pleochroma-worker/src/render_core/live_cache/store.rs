//! The resident tiles of the scenes in use ([`Store`]), the part of the live cache that decides
//! what stays and what goes.

use pleochroma::renderer::path_cache::{CacheKey, CacheSource, SharedTiles};
use std::time::{Duration, Instant};

/// How many scenes' tiles stay resident at once; the least recently used one goes first.
pub(super) const RESIDENT_SCENES: usize = 3;

/// How long a scene's tiles stay resident without a pass, for a connection that stays open: they
/// are dropped at the next pass of any scene.
pub(super) const RESIDENT_IDLE: Duration = Duration::from_mins(10);

/// The built tiles of one scene, shared with a pass.
pub(super) struct Resident {
    /// The scene the tiles were built for.
    pub(super) key: CacheKey,
    /// The tiles built so far (empty when `refused`), shared with the store: a pass reads them
    /// and the store keeps them.
    pub(super) tiles: SharedTiles,
    /// The scene's estimated cache is over the worker's cap: its passes are not cached.
    pub(super) refused: bool,
}

/// One scene's entry of the [`Store`].
pub(super) struct Entry {
    key: CacheKey,
    tiles: SharedTiles,
    refused: bool,
    last_used: Instant,
    /// The connections (`ConnectionFrames::id`) whose passes kept this scene; it is released
    /// when the last of them ends.
    users: Vec<u64>,
}

impl Entry {
    /// The number of tiles built for the scene's key, for the tests.
    #[cfg(test)]
    pub(super) fn tile_count(&self) -> usize {
        self.tiles.len()
    }

    /// The scene's cache key, for the tests.
    #[cfg(test)]
    pub(super) const fn key(&self) -> &CacheKey {
        &self.key
    }
}

/// The resident tiles of the scenes in use, least recently used first. Every method takes the
/// time as an argument, so the idle rule is tested without waiting.
pub(super) struct Store {
    pub(super) entries: Vec<Entry>,
}

impl Store {
    /// A store with nothing resident.
    pub(super) const fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    /// Drops the scenes nobody used for [`RESIDENT_IDLE`].
    fn drop_idle(&mut self, now: Instant) {
        self.entries
            .retain(|entry| now.saturating_duration_since(entry.last_used) < RESIDENT_IDLE);
    }

    /// The tiles of the scene `key`, shared: every pass of the scene, also one that runs while
    /// another does, reads the tiles the store holds (no copy) and builds only the rest.
    /// `None` for a scene not resident. A refused scene answers every pass.
    pub(super) fn take(
        &mut self,
        key: &CacheKey,
        source: Option<&CacheSource>,
        now: Instant,
    ) -> Option<Resident> {
        self.drop_idle(now);
        let entry = self.entries.iter_mut().find(|entry| {
            entry.key == *key && source.is_none_or(|source| entry.tiles.source() == source)
        })?;
        entry.last_used = now;
        Some(Resident {
            key: *key,
            tiles: entry.tiles.clone(),
            refused: entry.refused,
        })
    }

    /// Merges what a pass of the connection `user` holds into its scene's entry (a tile already
    /// there stays) and drops the least recently used scenes past [`RESIDENT_SCENES`].
    pub(super) fn keep(&mut self, resident: Resident, user: u64, now: Instant) {
        self.drop_idle(now);
        let entry = self.entries.iter().position(|entry| {
            entry.key == resident.key && entry.tiles.source() == resident.tiles.source()
        });
        if let Some(at) = entry {
            let mut entry = self.entries.remove(at);
            entry.last_used = now;
            if !entry.users.contains(&user) {
                entry.users.push(user);
            }
            entry.refused = resident.refused;
            let merged = entry.tiles.merge(resident.tiles);
            assert!(
                merged,
                "the resident tile sources were matched before merging"
            );
            self.entries.push(entry);
        } else {
            self.entries.push(Entry {
                key: resident.key,
                tiles: resident.tiles,
                refused: resident.refused,
                last_used: now,
                users: vec![user],
            });
        }
        while self.entries.len() > RESIDENT_SCENES {
            self.entries.remove(0);
        }
    }

    /// The connection `user` ended: it stops using every scene, and a scene nobody uses any more
    /// is dropped with its tiles.
    pub(super) fn release_connection(&mut self, user: u64) {
        for entry in &mut self.entries {
            entry.users.retain(|kept| *kept != user);
        }
        self.entries.retain(|entry| !entry.users.is_empty());
    }
}
