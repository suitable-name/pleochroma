//! The per-device cache of HDR environment uploads.
//!
//! The megakernel passes (`gpu::frame::FrameSceneBuffers`) and the event wavefront
//! (`gpu::event_wavefront`) light the scene from the same environment map, so one upload per map
//! and device serves all of them: an
//! [`HdrEnvGpuData`] is made once, keyed by the map's process-unique id and its size
//! ([`HdrEnvKey`]), and handed out as an [`Arc`]. A hit costs no pass over the texels and no second
//! copy of the map on the GPU.
//!
//! Every upload still alive is found again (one copy per map and device); the `SLOT_CAPACITY`
//! most recently used maps stay uploaded while no renderer binds them, and at most
//! `HDR_SPARE_BYTES` of them beyond the most recently used one. The cache keeps a weak
//! registry of every upload it made and the most recently used ones strongly, plus the one-texel
//! placeholder bound while the environment is not an HDR map. It is owned by the
//! [`GpuContext`](super::GpuContext) it was uploaded for and dropped with the last clone of it:
//! a process-wide static would keep every device alive. A renderer that
//! holds an older map keeps it through its own [`Arc`].

use std::sync::{Arc, Mutex, PoisonError, Weak};

use super::{
    frame::{HdrEnvKey, hdr_env_key},
    lru_slots::SlotCache,
};
use crate::{
    optics::raytracer::EnvironmentSource,
    renderer::{
        env_map::EnvironmentMap,
        env_map_gpu::{HdrEnvGpuData, hdr_env_storage_bytes},
    },
};

/// How many bytes of uploads the cache keeps beyond the most recently used one: two maps of
/// 4096 x 2048, the size an A/B comparison of the usual studio panoramas needs. The most recently
/// used upload is always kept; a renderer keeps what it binds through its own `Arc`.
pub(crate) const HDR_SPARE_BYTES: u64 = {
    let [texels, func, cdf] = hdr_env_storage_bytes(4096, 2048);
    2 * (texels + func + cdf)
};

/// What one device keeps of its HDR environment uploads.
pub(crate) struct HdrEnvCache {
    /// The map uploads, under one lock.
    maps: Mutex<HdrMaps>,
    /// The bytes of uploads kept beyond the most recently used one.
    spare_bytes: u64,
    /// The placeholder bound while the environment is not an HDR map.
    placeholder: Mutex<Option<Arc<HdrEnvGpuData>>>,
    /// The map uploads made so far (tests count them).
    #[cfg(test)]
    uploads: std::sync::atomic::AtomicUsize,
}

/// The uploads of [`HdrEnvCache`].
#[derive(Default)]
struct HdrMaps {
    /// Every upload made and still held by someone, whether the cache or a renderer.
    live: Vec<(HdrEnvKey, Weak<HdrEnvGpuData>)>,
    /// The `SLOT_CAPACITY` most recently used uploads, held strongly.
    recent: SlotCache<HdrEnvKey, Arc<HdrEnvGpuData>>,
}

impl Default for HdrEnvCache {
    fn default() -> Self {
        Self {
            maps: Mutex::default(),
            spare_bytes: HDR_SPARE_BYTES,
            placeholder: Mutex::default(),
            #[cfg(test)]
            uploads: std::sync::atomic::AtomicUsize::default(),
        }
    }
}

/// How many of the uploads, newest first, the cache drops to keep the spares within `budget`
/// bytes. The first entry (the most recently used) is exempt; the first of the others whose
/// running sum exceeds `budget` and every entry after it go.
fn spares_to_drop(bytes_newest_first: &[u64], budget: u64) -> usize {
    let spares = bytes_newest_first.get(1..).unwrap_or_default();
    let mut sum = 0_u64;
    for (index, bytes) in spares.iter().enumerate() {
        sum = sum.saturating_add(*bytes);
        if sum > budget {
            return spares.len() - index;
        }
    }
    0
}

/// Drops the least recently used uploads until the spares fit `budget` bytes. The weak registry
/// is untouched, so a dropped upload a renderer still binds is found again.
fn trim(maps: &mut HdrMaps, budget: u64) {
    let bytes: Vec<u64> = maps
        .recent
        .values()
        .map(|data| data.storage_bytes())
        .collect();
    for _ in 0..spares_to_drop(&bytes, budget) {
        maps.recent.drop_least_recent();
    }
}

/// Distinguishes an oversized map from an upload rejected by the device.
#[derive(Debug)]
pub(crate) enum HdrError {
    Unsupported,
    Upload(super::compute::UploadError),
}

impl HdrError {
    pub(crate) fn classify<E>(
        &self,
        ctx: &super::GpuContext,
        unsupported: E,
        declined: fn(String) -> E,
        lost: fn(String) -> E,
    ) -> E {
        match self {
            Self::Unsupported => unsupported,
            Self::Upload(error) => error.classify(ctx, declined, lost),
        }
    }
}

impl HdrEnvCache {
    /// An empty cache that keeps `spare_bytes` of uploads beyond the most recently used one.
    #[cfg(test)]
    pub(crate) fn with_spare_bytes(spare_bytes: u64) -> Self {
        Self {
            spare_bytes,
            ..Self::default()
        }
    }

    /// The bytes of the uploads held strongly beyond the most recently used one.
    #[cfg(test)]
    pub(crate) fn spare_bytes_held(&self) -> u64 {
        let maps = self.maps.lock().unwrap_or_else(PoisonError::into_inner);
        maps.recent
            .values()
            .skip(1)
            .map(|data| data.storage_bytes())
            .sum()
    }

    /// How many maps this cache has uploaded.
    #[cfg(test)]
    pub(crate) fn uploads(&self) -> usize {
        self.uploads.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// The upload of `map` on `device`, made once per distinct map while any holder keeps it: the
    /// cache key is the map's id and size. The `SLOT_CAPACITY` most recently used maps stay
    /// uploaded; an older one is found again as long as a renderer still binds it.
    ///
    /// `HdrError::Unsupported` when the map's texels, importance-sampling function or CDF do not fit one storage
    /// binding of `device` ([`HdrEnvGpuData::fits_storage_binding`]); nothing is uploaded then.
    pub(crate) fn map(
        &self,
        device: &wgpu::Device,
        map: &EnvironmentMap,
    ) -> Result<Arc<HdrEnvGpuData>, HdrError> {
        let key = hdr_env_key(map);
        let mut maps = self.maps.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(data) = maps.recent.get(&key).map(Arc::clone) {
            // The hit moved the map to the front, so the map that was in front is a spare now.
            trim(&mut maps, self.spare_bytes);
            return Ok(data);
        }
        maps.live.retain(|(_, weak)| weak.strong_count() > 0);
        let alive = maps
            .live
            .iter()
            .find(|(live_key, _)| *live_key == key)
            .and_then(|(_, weak)| weak.upgrade());
        if let Some(data) = alive {
            maps.recent.insert(key, Arc::clone(&data));
            trim(&mut maps, self.spare_bytes);
            return Ok(data);
        }
        if !HdrEnvGpuData::fits_storage_binding(device, map) {
            return Err(HdrError::Unsupported);
        }
        let data = Arc::new(HdrEnvGpuData::try_upload(device, map).map_err(HdrError::Upload)?);
        #[cfg(test)]
        self.uploads
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        maps.live.push((key, Arc::downgrade(&data)));
        maps.recent.insert(key, Arc::clone(&data));
        trim(&mut maps, self.spare_bytes);
        drop(maps);
        Ok(data)
    }

    /// The one-texel black environment bound while the scene's environment is not an HDR map,
    /// built once per device.
    fn placeholder(&self, device: &wgpu::Device) -> Result<Arc<HdrEnvGpuData>, HdrError> {
        let mut slot = self
            .placeholder
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(found) = slot.as_ref() {
            return Ok(Arc::clone(found));
        }
        let data = Arc::new(HdrEnvGpuData::try_dummy(device).map_err(HdrError::Upload)?);
        *slot = Some(Arc::clone(&data));
        drop(slot);
        Ok(data)
    }

    /// The upload `environment` is lit by, with the key of its map (`None` for the placeholder
    /// of a studio environment); `HdrError::Unsupported` when an HDR map does not fit one storage binding.
    pub(crate) fn environment(
        &self,
        device: &wgpu::Device,
        environment: EnvironmentSource<'_>,
    ) -> Result<(Arc<HdrEnvGpuData>, Option<HdrEnvKey>), HdrError> {
        match environment {
            EnvironmentSource::HdrMap { map, .. } => self
                .map(device, map)
                .map(|data| (data, Some(hdr_env_key(map)))),
            EnvironmentSource::Studio { .. } => Ok((self.placeholder(device)?, None)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{HDR_SPARE_BYTES, HdrEnvCache, hdr_env_key, hdr_env_storage_bytes, spares_to_drop};
    use crate::renderer::{
        env_map::EnvironmentMap,
        gpu::{lru_slots::SLOT_CAPACITY, test_support::context_or_skip},
    };

    /// The device's shared cache keeps the `SLOT_CAPACITY` most recently used maps, not only
    /// the last one, and drops the least recently used one first.
    ///
    /// Uploads are counted: a map found again costs none. Map 0 is found again after map 1 came
    /// after it; once the cache is full, one more map evicts map 1 (the least recently used),
    /// which then uploads again, while the newest map still costs nothing.
    #[test]
    fn the_shared_hdr_cache_keeps_the_most_recent_maps_not_only_the_last() {
        const { assert!(SLOT_CAPACITY >= 3, "the order below needs three slots") };
        let Some(ctx) = context_or_skip("the_shared_hdr_cache_keeps_the_most_recent_maps") else {
            return;
        };
        let top = u8::try_from(SLOT_CAPACITY).expect("a small capacity");
        let maps: Vec<EnvironmentMap> = (0..=top)
            .map(|i| EnvironmentMap::uniform(8, 5, [0.25 + f32::from(i); 3]))
            .collect();
        for (i, a) in maps.iter().enumerate() {
            for b in &maps[i + 1..] {
                assert!(hdr_env_key(a) != hdr_env_key(b), "the maps share a key");
            }
        }
        let cache = HdrEnvCache::default();
        let upload = |index: usize| {
            assert!(
                cache.map(&ctx.device, &maps[index]).is_ok(),
                "map {index} fits the device"
            );
            cache.uploads()
        };
        assert_eq!(upload(0), 1);
        assert_eq!(upload(1), 2);
        assert_eq!(upload(0), 2, "map 0 was kept although map 1 came after it");
        for index in 2..SLOT_CAPACITY {
            assert_eq!(upload(index), index + 1);
        }
        // The cache is full; the least recently used map is map 1.
        assert_eq!(upload(SLOT_CAPACITY), SLOT_CAPACITY + 1);
        assert_eq!(
            upload(SLOT_CAPACITY),
            SLOT_CAPACITY + 1,
            "the newest is kept"
        );
        assert_eq!(
            upload(1),
            SLOT_CAPACITY + 2,
            "the least recently used was evicted"
        );
        assert_eq!(
            upload(SLOT_CAPACITY),
            SLOT_CAPACITY + 2,
            "the newest map outlived the eviction"
        );
    }

    /// A hit on a small map promotes it over a huge one, which
    /// becomes a spare; the spares are trimmed on the hit path too, so the huge map goes and
    /// uploads again on its next use.
    #[test]
    fn a_cache_hit_trims_the_spares_it_creates() {
        let Some(ctx) = context_or_skip("a_cache_hit_trims_the_spares_it_creates") else {
            return;
        };
        let small = EnvironmentMap::uniform(8, 5, [0.25; 3]);
        let large = EnvironmentMap::uniform(64, 32, [0.5; 3]);
        let budget: u64 = hdr_env_storage_bytes(8, 5).iter().sum();
        assert!(
            budget < hdr_env_storage_bytes(64, 32).iter().sum::<u64>(),
            "the large map is over the spare budget"
        );
        let cache = HdrEnvCache::with_spare_bytes(budget);
        assert!(cache.map(&ctx.device, &small).is_ok());
        assert!(cache.map(&ctx.device, &large).is_ok());
        assert_eq!(cache.uploads(), 2);
        assert!(cache.map(&ctx.device, &small).is_ok());
        assert!(
            cache.spare_bytes_held() <= budget,
            "the large map stayed as an untrimmed spare"
        );
        assert!(cache.map(&ctx.device, &large).is_ok());
        assert_eq!(cache.uploads(), 3, "the large map uploads again");
    }

    /// The newest upload is exempt, and an upload that does not fit ends the kept run, so
    /// the order of use is the order of eviction (the rule keeps the newest and what fits).
    #[test]
    fn the_spare_rule_keeps_the_newest_and_what_fits() {
        assert_eq!(spares_to_drop(&[], 10), 0);
        assert_eq!(spares_to_drop(&[900], 0), 0, "the newest is exempt");
        assert_eq!(spares_to_drop(&[5, 4, 4], 8), 0);
        assert_eq!(spares_to_drop(&[5, 4, 5], 8), 1);
        assert_eq!(spares_to_drop(&[5, 9, 1], 8), 2);
        assert_eq!(spares_to_drop(&[5, 4, 4], 0), 2);
    }

    /// The spare budget is two maps of 4096 x 2048.
    #[test]
    fn the_spare_budget_is_two_maps_of_4096_by_2048() {
        let one_map: u64 = hdr_env_storage_bytes(4096, 2048).iter().sum();
        println!("one 4096 x 2048 map: {one_map} bytes, budget {HDR_SPARE_BYTES} bytes");
        assert_eq!(HDR_SPARE_BYTES, 2 * one_map);
    }
}
