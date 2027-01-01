//! The backdrop as a lit tray: a matte grey surface of albedo `rho` below the horizon of the
//! sky, lit by the lighting rig.
//!
//! The horizon is the girdle plane under a lighting fixed to the
//! stone and the plane normal to the sky axis under a lighting that stays with the viewer.
//!
//! Its radiance is `rho * E_rig / pi`, where `E_rig` is the rig's irradiance on an upward
//! plane. The value is computed here once per (preset, light pose), on the host, and carried
//! as one `f32` (`EnvironmentSource::Studio::backdrop`) at exposure 1; the lighting arms in
//! `rig.rs` apply the exposure and the illuminant's spectral power, and show it below the
//! horizon to every escape (the camera ray and every exit alike). `0.0` means As Lit, the
//! preset's own ground.

use super::{
    LightingModel, LightingPreset,
    rig::unit_radiance,
    sun::{SUN_SOLID_ANGLE, sun_radiance_factor},
};
use crate::optics::studio_rig::StudioRig;
use glam::{DVec3, Vec3};
use std::{
    f64::consts::PI,
    sync::{Arc, Mutex, OnceLock, PoisonError},
};

/// Bumped when the tray's physics changes; named by the preview fingerprint.
pub const TRAY_MODEL_VERSION: u32 = 1;
/// White paper.
pub const TRAY_ALBEDO_WHITE: f32 = 0.90;
/// The photographic 18 % grey card.
pub const TRAY_ALBEDO_GREY: f32 = 0.18;
/// Black velvet.
pub const TRAY_ALBEDO_BLACK: f32 = 0.02;

/// Directions of the irradiance quadrature: a Fibonacci spiral over the upper hemisphere.
/// 32768 points put at least 60 samples in the smallest smooth lobe (the tent spark,
/// 0.012 sr), so the tray does not wobble while the light is dragged.
pub(super) const IRRADIANCE_SAMPLES: u32 = 32_768;

/// One computed `(preset, yaw bits, pitch bits, value)`.
type CacheEntry = (LightingPreset, u32, u32, f32);

/// How many recent values the cache keeps: a render that alternates between a few presets or
/// poses (a comparison, a preview beside a final) recomputes nothing.
const CACHE_ENTRIES: usize = 4;

/// `(preset, yaw bits, pitch bits)`: what one cached value is a function of.
type Key = (LightingPreset, u32, u32);

/// A computation in flight: every asker of its key waits on the one cell.
type Pending = Arc<OnceLock<f32>>;

/// The most recent values, filled round-robin, and the computations in flight.
struct Cache {
    entries: [Option<CacheEntry>; CACHE_ENTRIES],
    next: usize,
    /// One slot per key being computed right now. The lock is held only to find, add or remove a
    /// slot, never across the quadrature.
    pending: Vec<(Key, Pending)>,
}

impl Cache {
    const fn empty() -> Self {
        Self {
            entries: [None; CACHE_ENTRIES],
            next: 0,
            pending: Vec::new(),
        }
    }

    fn value_of(&self, key: Key) -> Option<f32> {
        self.entries
            .iter()
            .flatten()
            .find(|entry| entry.0 == key.0 && entry.1 == key.1 && entry.2 == key.2)
            .map(|entry| entry.3)
    }
}

static CACHE: Mutex<Cache> = Mutex::new(Cache::empty());

/// Direction `index` of the upper-hemisphere spiral, `y = (index + 0.5) / N`, `phi = index *
/// golden angle` (equal-area: every direction carries `2 pi / N` sr).
pub(super) fn hemisphere_direction(index: u32) -> (Vec3, f64) {
    let y = (f64::from(index) + 0.5) / f64::from(IRRADIANCE_SAMPLES);
    let radius = y.mul_add(-y, 1.0).max(0.0).sqrt();
    let phi = f64::from(index) * (PI * (3.0 - 5.0_f64.sqrt()));
    let (sin_phi, cos_phi) = phi.sin_cos();
    (
        DVec3::new(radius * cos_phi, y, radius * sin_phi).as_vec3(),
        y,
    )
}

/// `E_geom / pi` without the cache; see [`rig_irradiance_over_pi`].
///
/// The f64 accumulation is rounded to the f32 the scene carries, once.
fn irradiance_over_pi_uncached(preset: LightingPreset, light_yaw: f32, light_pitch: f32) -> f32 {
    // ASET is scored as the ISO dome with a neutral D65 tray: `E / pi := 1`.
    if preset.model() == LightingModel::Aset {
        return 1.0;
    }
    let rig = StudioRig::new(light_yaw, light_pitch);
    // The sun disc (7e-5 sr) cannot be sampled: the quadrature runs over the sky alone (the
    // sun preset's non-disc arithmetic is the dome's, bit for bit) and the disc is added
    // analytically below.
    let geometry = if preset.model() == LightingModel::DaylightSun {
        LightingPreset::DaylightDome
    } else {
        preset
    };
    let mut sum = 0.0_f64;
    for index in 0..IRRADIANCE_SAMPLES {
        let (dir, cos_theta) = hemisphere_direction(index);
        sum = f64::from(unit_radiance(dir, geometry, &rig)).mul_add(cos_theta, sum);
    }
    // E / pi = (2 pi / N) * sum / pi
    let mut over_pi = (2.0 / f64::from(IRRADIANCE_SAMPLES)) * sum;
    if preset.model() == LightingModel::DaylightSun {
        let key = rig.key_dir;
        over_pi += f64::from(sun_radiance_factor(key))
            * f64::from(SUN_SOLID_ANGLE)
            * f64::from(key.y.max(0.0))
            / PI;
    }
    crate::cast::f64_to_f32(over_pi)
}

/// `E_geom / pi` of `preset` at the light pose (yaw and pitch in radians).
///
/// The rig's irradiance on an upward plane at exposure 1, observer off, divided by pi.
///
/// Cached (the last few values, keyed by the preset and the pose's bits); a pure function of its
/// inputs. A key is computed once however many threads ask for it together, and the computation
/// runs outside the cache lock, so a miss never delays a lookup of another key.
#[must_use]
pub fn rig_irradiance_over_pi(preset: LightingPreset, light_yaw: f32, light_pitch: f32) -> f32 {
    cached_value(
        &CACHE,
        (preset, light_yaw.to_bits(), light_pitch.to_bits()),
        || irradiance_over_pi_uncached(preset, light_yaw, light_pitch),
    )
}

/// The value of `key` in `cache`, computing it with `compute` on a miss.
///
/// A miss reserves an in-flight slot for its key under a short lock and computes outside it
/// (about 3 ms). Threads that ask for the same key meanwhile find the slot and wait on it, so the
/// key is computed once; a lookup of any other key does not wait at all. A computation that
/// panics leaves its slot unfinished, and the next asker computes the key again. The finished
/// value is stored when no other asker has stored it, so an eviction during the work costs
/// nothing but the slot of the oldest value.
fn cached_value(cache: &Mutex<Cache>, key: Key, compute: impl FnOnce() -> f32) -> f32 {
    let slot = {
        let mut guard = cache.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(value) = guard.value_of(key) {
            return value;
        }
        if let Some((_, slot)) = guard.pending.iter().find(|(pending, _)| *pending == key) {
            Arc::clone(slot)
        } else {
            let slot = Arc::new(OnceLock::new());
            guard.pending.push((key, Arc::clone(&slot)));
            slot
        }
    };
    let value = *slot.get_or_init(compute);
    let mut guard = cache.lock().unwrap_or_else(PoisonError::into_inner);
    guard
        .pending
        .retain(|(pending, other)| !(*pending == key && Arc::ptr_eq(other, &slot)));
    if guard.value_of(key).is_none() {
        let at = guard.next;
        guard.entries[at] = Some((key.0, key.1, key.2, value));
        guard.next = (at + 1) % CACHE_ENTRIES;
    }
    value
}

/// `albedo * rig_irradiance_over_pi(..)`: the value `EnvironmentSource::Studio::backdrop`
/// carries. An albedo of `0.0` (or less) is As Lit and returns `0.0` without any integration.
#[must_use]
pub fn tray_radiance(albedo: f32, preset: LightingPreset, light_yaw: f32, light_pitch: f32) -> f32 {
    if albedo > 0.0 {
        albedo * rig_irradiance_over_pi(preset, light_yaw, light_pitch)
    } else {
        0.0
    }
}

/// The radiance [`metered_exposure`] exposes white paper to.
///
/// It is what the grading dome gives it (irradiance over pi of 1), just under the shoulder of
/// the ACES curve: a white tray reads as an off-white sheet (about 0.89 in sRGB) and the stone
/// keeps its tonal range.
pub const METERED_PAPER_RADIANCE: f32 = TRAY_ALBEDO_WHITE;

/// The exposure an incident-light meter sets for `preset` at the light pose.
///
/// The yaw and pitch are in radians. `exposure` is the compensation on top of the reading
/// (`1.0` = as metered): the result shows white paper (albedo [`TRAY_ALBEDO_WHITE`]) lit by the
/// rig at [`METERED_PAPER_RADIANCE`].
///
/// The rigs differ in total light by more than five stops: the daylight sky lights a tray at
/// about a fifth of the grading dome, a studio key with its ring sparks at four to eight times
/// it, so one fixed exposure cannot serve them all. The meter reads the light, not the picture,
/// so black velvet stays black and a grey card grey. No score reads it: the metrics classify
/// light relative to the rig's own ambient, whatever the exposure.
///
/// The two narrow-line lamp presets (the ones whose line-lamp predicate on [`LightingPreset`] is
/// true) have no visible irradiance to meter: their factor is exactly `1.0` at every light pose
/// and the irradiance is never integrated for them. Every other preset is metered, the contrast
/// view at its fixed neutral reading.
#[must_use]
pub fn metered_exposure(
    exposure: f32,
    preset: LightingPreset,
    light_yaw: f32,
    light_pitch: f32,
) -> f32 {
    exposure * metered_exposure_factor(preset, light_yaw, light_pitch)
}

/// The factor [`metered_exposure`] multiplies the compensation by: `1.0` for the presets without visible light and
/// for a rig whose reading cannot be used.
///
/// A frozen scene holds the metered exposure, so dividing it by this factor gives the
/// compensation the live exposure control showed (the exact inverse of [`metered_exposure`] for
/// the same rig and light pose). A loaded HDR map is unmetered and has no factor: its exposure is
/// the control's value as it is.
#[must_use]
pub fn metered_exposure_factor(preset: LightingPreset, light_yaw: f32, light_pitch: f32) -> f32 {
    if preset.is_uv_lamp() {
        return 1.0;
    }
    let paper = TRAY_ALBEDO_WHITE * rig_irradiance_over_pi(preset, light_yaw, light_pitch);
    if paper.is_finite() && paper > 1e-4 {
        METERED_PAPER_RADIANCE / paper
    } else {
        1.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tray's meter does not see the sky axis. Fails if the grading
    /// tray's irradiance or metered exposure changes by one bit, and as long as the two pinned
    /// values are not entered.
    ///
    /// The values come from the sources of before any lookup reads the axis. To enter them,
    /// run this test on those sources (it names nothing that the field or the turn added, so
    /// it can be pasted into a copy that lacks them), read the two printed bit patterns and
    /// write each as `Some(0x....)` below. Never enter values printed by a tree whose lookups
    /// read the axis.
    #[test]
    fn the_tray_does_not_see_the_axis() {
        use std::io::Write as _;

        const IRRADIANCE_BITS: Option<u32> = Some(0x3f7f_ef9e);
        const EXPOSURE_BITS: Option<u32> = Some(0x3f80_0832);

        let (preset, yaw, pitch) = (LightingPreset::IsoHemisphere, 0.4_f32, 0.35_f32);
        let irradiance = rig_irradiance_over_pi(preset, yaw, pitch).to_bits();
        let exposure = metered_exposure(1.0, preset, yaw, pitch).to_bits();
        writeln!(
            std::io::stdout().lock(),
            "rig_irradiance_over_pi {irradiance:#010x}, metered_exposure {exposure:#010x}"
        )
        .expect("print the two values");
        assert_eq!(
            (Some(irradiance), Some(exposure)),
            (IRRADIANCE_BITS, EXPOSURE_BITS),
            "irradiance {irradiance:#010x}, exposure {exposure:#010x}"
        );
    }

    /// The cache never changes a value. Alternating between presets and poses (more keys
    /// than the cache holds, so entries are evicted and recomputed) and asking from several
    /// threads at once returns the bits of the uncached quadrature every time.
    #[test]
    fn the_cached_irradiance_is_the_uncached_value_for_alternating_and_concurrent_keys() {
        let keys = [
            (LightingPreset::IsoHemisphere, 0.4_f32, 0.35_f32),
            (LightingPreset::DaylightDome, 0.4, 0.35),
            (LightingPreset::IsoHemisphere, 0.9, 0.35),
            (LightingPreset::WhiteTray, 0.4, 0.8),
            (LightingPreset::DaylightSun, 0.1, 0.5),
            (LightingPreset::DaylightSun, 0.2, 0.5),
        ];
        let expected: Vec<u32> = keys
            .iter()
            .map(|&(preset, yaw, pitch)| irradiance_over_pi_uncached(preset, yaw, pitch).to_bits())
            .collect();
        std::thread::scope(|scope| {
            for _ in 0..3 {
                scope.spawn(|| {
                    for _ in 0..2 {
                        for (&(preset, yaw, pitch), &bits) in keys.iter().zip(&expected) {
                            let got = rig_irradiance_over_pi(preset, yaw, pitch);
                            assert_eq!(got.to_bits(), bits, "{preset:?} yaw {yaw} pitch {pitch}");
                        }
                    }
                });
            }
        });
    }

    /// The metering behaviour the docs state,
    /// measured. The two narrow-line lamp presets keep the exposure exactly, at every pose, with
    /// no irradiance integration (the factor is `1.0` bit for bit); every other preset except the
    /// contrast view (whose fixed neutral reading gives exactly the paper radiance) is metered:
    /// its factor is the paper radiance over the white paper's lit radiance. Fails if the bypass
    /// covers another preset or misses a lamp.
    #[test]
    fn the_metering_bypass_is_exactly_the_line_lamp_presets() {
        for &preset in &LightingPreset::ALL {
            for (yaw, pitch) in [(0.4_f32, 0.35_f32), (1.3, 0.9)] {
                let factor = metered_exposure_factor(preset, yaw, pitch);
                if preset.is_uv_lamp() {
                    assert_eq!(factor.to_bits(), 1.0_f32.to_bits(), "{preset:?}");
                    assert_eq!(
                        metered_exposure(0.7, preset, yaw, pitch).to_bits(),
                        0.7_f32.to_bits()
                    );
                    continue;
                }
                let paper = TRAY_ALBEDO_WHITE * rig_irradiance_over_pi(preset, yaw, pitch);
                assert!(
                    paper.is_finite() && paper > 1e-4,
                    "{preset:?} has a usable reading"
                );
                assert_eq!(
                    factor.to_bits(),
                    (METERED_PAPER_RADIANCE / paper).to_bits(),
                    "{preset:?} is metered"
                );
            }
        }
    }

    fn empty_cache() -> Mutex<Cache> {
        Mutex::new(Cache::empty())
    }

    /// A key is computed once however many threads ask for it together, counted with an
    /// injected compute function. Fails if concurrent first askers each run the computation.
    #[test]
    fn concurrent_askers_of_one_key_compute_it_once() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let cache = empty_cache();
        let computed = AtomicUsize::new(0);
        let key = (LightingPreset::DaylightDome, 1_u32, 2_u32);
        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    let value = cached_value(&cache, key, || {
                        computed.fetch_add(1, Ordering::SeqCst);
                        // Hold the miss open long enough in work, not time, for others to queue.
                        (0..20_000_u16).map(f32::from).sum::<f32>()
                    });
                    assert!(value > 0.0);
                });
            }
        });
        assert_eq!(computed.load(Ordering::SeqCst), 1);
    }

    /// The cache keeps the last [`CACHE_ENTRIES`] keys, so alternating between that many
    /// presets or poses recomputes nothing, and one key more evicts the oldest (round-robin).
    /// Fails with a one-entry cache, which recomputes on every alternation.
    #[test]
    fn alternating_keys_up_to_the_cache_size_are_computed_once_each() {
        let cache = empty_cache();
        let mut computed = 0_usize;
        let keys: Vec<(LightingPreset, u32, u32)> = (0..4_u32)
            .map(|i| (LightingPreset::IsoHemisphere, i, 7))
            .collect();
        assert_eq!(keys.len(), CACHE_ENTRIES);
        for _round in 0..3 {
            for &key in &keys {
                let got = cached_value(&cache, key, || {
                    computed += 1;
                    1.5
                });
                assert_eq!(got, 1.5);
            }
        }
        assert_eq!(computed, CACHE_ENTRIES);

        let extra = (LightingPreset::IsoHemisphere, 99, 7);
        assert_eq!(cached_value(&cache, extra, || 5.0), 5.0);
        // The oldest key (index 0) was evicted and is computed again; the others stay.
        let mut recomputed = 0_usize;
        for &key in keys.iter().skip(1) {
            cached_value(&cache, key, || {
                recomputed += 1;
                0.0
            });
        }
        assert_eq!(recomputed, 0);
        cached_value(&cache, keys[0], || {
            recomputed += 1;
            0.0
        });
        assert_eq!(recomputed, 1);
    }

    /// Runs `cached_value(cache, key, ..)` on a worker that pauses inside its computation until
    /// `body` has released it, and calls `body` meanwhile. Returns the worker's value.
    fn with_paused_computation(
        cache: &Mutex<Cache>,
        key: Key,
        value: f32,
        body: impl FnOnce(),
    ) -> f32 {
        use std::sync::mpsc;
        let (started_tx, started_rx) = mpsc::channel::<()>();
        let (release_tx, release_rx) = mpsc::channel::<()>();
        std::thread::scope(|scope| {
            let worker = scope.spawn(move || {
                cached_value(cache, key, || {
                    started_tx.send(()).expect("the test waits for the start");
                    release_rx
                        .recv()
                        .expect("the test releases the computation");
                    value
                })
            });
            started_rx.recv().expect("the computation started");
            body();
            release_tx
                .send(())
                .expect("the worker waits for the release");
            worker.join().expect("the worker finished")
        })
    }

    /// A miss computes outside the cache lock. While key A's computation is paused, the
    /// lock is free (`try_lock` succeeds) and a read of the cached key B returns at once. Fails
    /// on the layout that held the one mutex across the quadrature, where B waited for A.
    #[test]
    fn a_miss_computes_outside_the_lock_so_a_cached_key_reads_at_once() {
        let cache = empty_cache();
        let a = (LightingPreset::DaylightDome, 1_u32, 1_u32);
        let b = (LightingPreset::IsoHemisphere, 2_u32, 2_u32);
        assert_eq!(cached_value(&cache, b, || 2.5), 2.5);
        let got = with_paused_computation(&cache, a, 7.0, || {
            assert!(
                cache.try_lock().is_ok(),
                "the cache lock is held across the computation of another key"
            );
            assert_eq!(cached_value(&cache, b, || unreachable!("B is cached")), 2.5);
        });
        assert_eq!(got, 7.0);
        assert_eq!(
            cached_value(&cache, a, || unreachable!("A was stored")),
            7.0
        );
        assert_eq!(cache.lock().unwrap().pending.len(), 0);
    }

    /// An eviction during the work loses nothing and duplicates nothing. Four other keys
    /// are stored while A is paused (every cache slot turns over); A's value still comes back,
    /// is stored once, and no in-flight slot is left behind.
    #[test]
    fn an_eviction_during_the_computation_neither_loses_nor_duplicates_the_value() {
        let cache = empty_cache();
        let a = (LightingPreset::DaylightDome, 1_u32, 1_u32);
        let got = with_paused_computation(&cache, a, 7.0, || {
            for i in 0..4_u32 {
                let key = (LightingPreset::IsoHemisphere, i, 9);
                assert_eq!(cached_value(&cache, key, || 1.0), 1.0);
            }
        });
        assert_eq!(got, 7.0);
        assert_eq!(
            cached_value(&cache, a, || unreachable!("A was stored")),
            7.0
        );
        let guard = cache.lock().unwrap();
        assert_eq!(guard.pending.len(), 0);
        assert_eq!(
            guard
                .entries
                .iter()
                .flatten()
                .filter(|e| e.0 == a.0 && e.1 == a.1)
                .count(),
            1
        );
    }

    /// A computation that panics leaves no value and no stuck slot behind: the next asker of
    /// the key computes it again and gets its value (once), and a panicking key never poisons
    /// another key's lookup.
    #[test]
    fn a_panicking_computation_is_retried_by_the_next_asker() {
        let cache = empty_cache();
        let key = (LightingPreset::DaylightDome, 5_u32, 5_u32);
        let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            cached_value(&cache, key, || panic!("the quadrature failed"))
        }));
        assert!(failed.is_err());
        let mut computed = 0_usize;
        let value = cached_value(&cache, key, || {
            computed += 1;
            3.0
        });
        assert_eq!((value, computed), (3.0, 1));
        assert_eq!(
            cached_value(&cache, key, || unreachable!("stored after the retry")),
            3.0
        );
        assert_eq!(cache.lock().unwrap().pending.len(), 0);
        let other = (LightingPreset::IsoHemisphere, 6_u32, 6_u32);
        assert_eq!(cached_value(&cache, other, || 4.0), 4.0);
    }
}
