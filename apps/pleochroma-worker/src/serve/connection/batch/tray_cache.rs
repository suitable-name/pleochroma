//! A small process-wide cache of resolved trays for batched previews.
//!
//! A batch of previews of one design often repeats the same stone, light and tray in many
//! items (only the camera or the pose of the sample range differs), and a tray (Stone Shadow
//! map and Tray Reflection mirror) costs a solid build of the stone. [`resolve_cached`] keeps
//! the last eight by their inputs, so a repeated item prepares without rebuilding it.
//! A scene with neither effect never touches the cache.

use crate::assets::{self, Tray, TrayStop};
use pleochroma_net::SceneState;
use sha2::{Digest, Sha256};
use std::{
    collections::VecDeque,
    fmt::Write as _,
    sync::{Mutex, MutexGuard, atomic::AtomicBool},
};

/// How many trays the process keeps.
const TRAY_CACHE_CAPACITY: usize = 8;

/// A least-recently-used list of at most `capacity` entries, newest first.
struct Lru<K, V> {
    capacity: usize,
    entries: VecDeque<(K, V)>,
}

impl<K: PartialEq, V: Clone> Lru<K, V> {
    const fn new(capacity: usize) -> Self {
        Self {
            capacity,
            entries: VecDeque::new(),
        }
    }

    /// The value of the entry whose key `is_key` accepts, which becomes the newest entry.
    ///
    /// The lookup takes a predicate so a caller can compare what it has against the stored keys
    /// without building an owned key of its own for every lookup.
    fn get(&mut self, is_key: impl Fn(&K) -> bool) -> Option<V> {
        let index = self.entries.iter().position(|(stored, _)| is_key(stored))?;
        let entry = self.entries.remove(index)?;
        let value = entry.1.clone();
        self.entries.push_front(entry);
        Some(value)
    }

    /// Files `value` under `key` as the newest entry, dropping the oldest past the capacity.
    fn put(&mut self, key: K, value: V) {
        if let Some(index) = self.entries.iter().position(|(stored, _)| *stored == key) {
            self.entries.remove(index);
        }
        self.entries.push_front((key, value));
        self.entries.truncate(self.capacity);
    }
}

/// Everything a scene's tray depends on (its stone, its light and its tray settings) as one
/// SHA-256, so the cache holds no copy of a stone or a material.
///
/// The camera, the sample range and the picture size are not part of it.
#[derive(Clone, Copy, PartialEq, Eq)]
struct TrayKey([u8; 32]);

/// Feeds formatted text into a hasher, so a key is made without building the text.
struct Hashing(Sha256);

impl std::fmt::Write for Hashing {
    fn write_str(&mut self, text: &str) -> std::fmt::Result {
        self.0.update(text.as_bytes());
        Ok(())
    }
}

impl TrayKey {
    /// The digest of the inputs of `scene`'s tray. Their `Debug` text is what is hashed: it
    /// writes every value the inputs are compared by, and each float exactly.
    fn of(scene: &SceneState) -> Self {
        let mut hashing = Hashing(Sha256::new());
        let stone = (
            &scene.planes,
            &scene.tools,
            scene.traced_material(),
            &scene.frosted_planes,
            scene.girdle_frosted,
        );
        let light = (
            scene.max_bounces,
            scene.lighting_preset,
            scene.light_yaw,
            scene.light_pitch,
            scene.exposure,
            scene.head_shadow_deg,
        );
        let tray = (
            scene.stone_shadow,
            scene.tray_reflection,
            scene.backdrop,
            scene.surface_glare,
        );
        // Writing into a hasher cannot fail.
        let _ = write!(hashing, "{stone:?}{light:?}{tray:?}");
        Self(hashing.0.finalize().into())
    }

    /// Whether `scene` has the inputs this key was made from.
    #[cfg(test)]
    fn matches(&self, scene: &SceneState) -> bool {
        *self == Self::of(scene)
    }
}

static TRAYS: Mutex<Lru<TrayKey, Tray>> = Mutex::new(Lru::new(TRAY_CACHE_CAPACITY));

fn lock_trays() -> MutexGuard<'static, Lru<TrayKey, Tray>> {
    crate::blocks::lock::lock(&TRAYS)
}

/// The tray of `scene` at the `Final` map quality of a finished picture, from the cache when
/// the same stone, light and tray settings were resolved recently.
///
/// The build runs outside the cache lock, so two items that miss together may both build it.
///
/// # Errors
///
/// As [`assets::resolve_tray`]: cancelled, or refused with the sentence to fail the item with.
pub fn resolve_cached(scene: &SceneState, cancel: &AtomicBool) -> Result<Tray, TrayStop> {
    if !scene.stone_shadow && scene.tray_reflection <= 0.0 {
        return assets::resolve_tray(scene, None, cancel);
    }
    let key = TrayKey::of(scene);
    let cached = lock_trays().get(|stored| *stored == key);
    if let Some(tray) = cached {
        return Ok(tray);
    }
    let tray = assets::resolve_tray(scene, None, cancel)?;
    lock_trays().put(key, tray.clone());
    Ok(tray)
}

#[cfg(test)]
mod tests {
    use super::{Lru, TrayKey};
    use crate::test_support::tiny_scene;

    #[test]
    fn the_oldest_entry_goes_first_when_the_list_is_full() {
        let mut lru = Lru::new(2);
        lru.put(1, "a");
        lru.put(2, "b");
        lru.put(3, "c");
        assert_eq!(lru.get(|key| *key == 1), None);
        assert_eq!(lru.get(|key| *key == 2), Some("b"));
        assert_eq!(lru.get(|key| *key == 3), Some("c"));
    }

    #[test]
    fn a_hit_makes_the_entry_the_newest() {
        let mut lru = Lru::new(2);
        lru.put(1, "a");
        lru.put(2, "b");
        assert_eq!(lru.get(|key| *key == 1), Some("a"));
        lru.put(3, "c");
        // 2 was the oldest after the hit on 1.
        assert_eq!(lru.get(|key| *key == 2), None);
        assert_eq!(lru.get(|key| *key == 1), Some("a"));
    }

    #[test]
    fn filing_a_key_again_replaces_its_value_without_growing_the_list() {
        let mut lru = Lru::new(2);
        lru.put(1, "a");
        lru.put(2, "b");
        lru.put(1, "z");
        assert_eq!(lru.entries.len(), 2);
        assert_eq!(lru.get(|key| *key == 1), Some("z"));
        assert_eq!(lru.get(|key| *key == 2), Some("b"));
    }

    /// The cache key is a 32-byte digest of the tray's inputs and no copy of them: a key that
    /// holds the planes, tools or material again is larger. Each of those inputs still changes
    /// it.
    #[test]
    fn the_tray_cache_key_is_a_digest_of_the_inputs_and_no_copy() {
        let scene = tiny_scene();
        let key = TrayKey::of(&scene);
        assert_eq!(std::mem::size_of_val(&key), 32, "the key is a digest");
        let mut replaned = scene.clone();
        replaned.planes.truncate(replaned.planes.len() - 1);
        assert!(!key.matches(&replaned), "the planes are an input");
        let mut refrosted = scene.clone();
        refrosted.frosted_planes.push(0);
        assert!(!key.matches(&refrosted), "the frosted planes are an input");
        let mut recolored = scene;
        recolored.material.name.push_str(" recut");
        assert!(!key.matches(&recolored), "the material is an input");
    }

    /// A key matches the scene it was made from and any scene that differs only in the camera
    /// or the picture size; a changed light or stone does not match. Fails if the key takes in
    /// the camera or misses the light (a miss for the same tray, or a hit for a different one).
    #[test]
    fn a_key_matches_the_inputs_of_its_tray_and_nothing_else() {
        let scene = tiny_scene();
        let key = TrayKey::of(&scene);
        assert!(key.matches(&scene));
        let mut moved = scene.clone();
        moved.yaw += 0.5;
        moved.width += 1;
        assert!(
            key.matches(&moved),
            "the camera and the size are not inputs"
        );
        let mut relit = scene.clone();
        relit.light_yaw += 0.5;
        assert!(!key.matches(&relit));
        let mut restoned = scene;
        restoned.max_bounces += 1;
        assert!(!key.matches(&restoned));
    }
}
