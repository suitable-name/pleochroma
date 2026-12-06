//! A small process-wide cache of resolved trays for batched previews.
//!
//! A batch of previews of one design often repeats the same stone, light and tray in many
//! items (only the camera or the pose of the sample range differs), and a tray (Stone Shadow
//! map and Tray Reflection mirror) costs a solid build of the stone. [`resolve_cached`] keeps
//! the last eight by their inputs, so a repeated item prepares without rebuilding it.
//! A scene with neither effect never touches the cache.

use crate::assets::{self, Tray, TrayStop};
use pleochroma::{
    geometry::{GpuFacetPlane, ToolPrimitive},
    optics::{materials::GemMaterial, raytracer::LightingPreset},
};
use pleochroma_net::SceneState;
use std::{
    collections::VecDeque,
    sync::{Mutex, MutexGuard, PoisonError, atomic::AtomicBool},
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

    /// The value filed under `key`, which becomes the newest entry.
    fn get(&mut self, key: &K) -> Option<V> {
        let index = self.entries.iter().position(|(stored, _)| stored == key)?;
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

/// Everything a scene's tray depends on: its stone, its light and its tray settings.
///
/// The camera, the sample range and the picture size are not part of it.
#[derive(Clone, PartialEq)]
struct TrayKey {
    planes: Vec<GpuFacetPlane>,
    tools: Vec<ToolPrimitive>,
    material: GemMaterial,
    girdle_frosted: bool,
    frosted_planes: Vec<u32>,
    max_bounces: u32,
    lighting_preset: LightingPreset,
    stone_shadow: bool,
    tray_reflection: f32,
    light_yaw: f32,
    light_pitch: f32,
    exposure: f32,
    backdrop: f32,
    surface_glare: f32,
    head_shadow_deg: f32,
}

impl TrayKey {
    fn of(scene: &SceneState) -> Self {
        Self {
            planes: scene.planes.clone(),
            tools: scene.tools.clone(),
            material: scene.traced_material().into_owned(),
            girdle_frosted: scene.girdle_frosted,
            frosted_planes: scene.frosted_planes.clone(),
            max_bounces: scene.max_bounces,
            lighting_preset: scene.lighting_preset,
            stone_shadow: scene.stone_shadow,
            tray_reflection: scene.tray_reflection,
            light_yaw: scene.light_yaw,
            light_pitch: scene.light_pitch,
            exposure: scene.exposure,
            backdrop: scene.backdrop,
            surface_glare: scene.surface_glare,
            head_shadow_deg: scene.head_shadow_deg,
        }
    }
}

static TRAYS: Mutex<Lru<TrayKey, Tray>> = Mutex::new(Lru::new(TRAY_CACHE_CAPACITY));

fn lock_trays() -> MutexGuard<'static, Lru<TrayKey, Tray>> {
    TRAYS.lock().unwrap_or_else(PoisonError::into_inner)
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
    let cached = lock_trays().get(&key);
    if let Some(tray) = cached {
        return Ok(tray);
    }
    let tray = assets::resolve_tray(scene, None, cancel)?;
    lock_trays().put(key, tray.clone());
    Ok(tray)
}

#[cfg(test)]
mod tests {
    use super::Lru;

    #[test]
    fn the_oldest_entry_goes_first_when_the_list_is_full() {
        let mut lru = Lru::new(2);
        lru.put(1, "a");
        lru.put(2, "b");
        lru.put(3, "c");
        assert_eq!(lru.get(&1), None);
        assert_eq!(lru.get(&2), Some("b"));
        assert_eq!(lru.get(&3), Some("c"));
    }

    #[test]
    fn a_hit_makes_the_entry_the_newest() {
        let mut lru = Lru::new(2);
        lru.put(1, "a");
        lru.put(2, "b");
        assert_eq!(lru.get(&1), Some("a"));
        lru.put(3, "c");
        // 2 was the oldest after the hit on 1.
        assert_eq!(lru.get(&2), None);
        assert_eq!(lru.get(&1), Some("a"));
    }

    #[test]
    fn filing_a_key_again_replaces_its_value_without_growing_the_list() {
        let mut lru = Lru::new(2);
        lru.put(1, "a");
        lru.put(2, "b");
        lru.put(1, "z");
        assert_eq!(lru.entries.len(), 2);
        assert_eq!(lru.get(&1), Some("z"));
        assert_eq!(lru.get(&2), Some("b"));
    }
}
