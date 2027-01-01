//! Process-local LRU for completed shadow maps and bounded single-flight construction.
use super::{
    TrayShadowInput, TrayShadowKey, TrayShadowMap, TrayShadowOff, TrayShadowQuality,
    build_tray_shadow_with_threads, tray_shadow_key,
};
use std::{
    num::NonZeroUsize,
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, ThreadId},
    time::Duration,
};

const RETAINED_MAPS: usize = 3;
// Even an expanded Final map takes about 250 MiB during construction before worker storage.
// Bound that storage independently of how many worker threads callers request.
const MAX_DISTINCT_BUILDS: usize = 2;
const WAIT_POLL: Duration = Duration::from_millis(5);

static CACHE: ShadowCache = ShadowCache::new();

type SharedMap = Arc<TrayShadowMap>;

#[derive(Default)]
enum FlightResult {
    #[default]
    Building,
    Ready(SharedMap),
    Failed,
}

#[derive(Default)]
struct Flight {
    result: Mutex<FlightResult>,
    changed: Condvar,
}

impl Flight {
    fn wait(&self, cancel: &AtomicBool) -> Result<Option<SharedMap>, TrayShadowOff> {
        let mut result = self.result.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            check_cancel(cancel)?;
            match &*result {
                FlightResult::Ready(map) => return Ok(Some(Arc::clone(map))),
                FlightResult::Failed => return Ok(None),
                FlightResult::Building => {
                    result = self
                        .changed
                        .wait_timeout(result, WAIT_POLL)
                        .unwrap_or_else(PoisonError::into_inner)
                        .0;
                }
            }
        }
    }
}

struct InProgress {
    key: TrayShadowKey,
    owner: ThreadId,
    flight: Arc<Flight>,
}

struct CacheState {
    completed: Vec<(TrayShadowKey, SharedMap)>,
    active: Vec<InProgress>,
}

impl CacheState {
    fn insert(&mut self, map: &SharedMap) -> Option<(TrayShadowKey, SharedMap)> {
        self.completed.insert(0, (map.key(), Arc::clone(map)));
        if self.completed.len() > RETAINED_MAPS {
            self.completed.pop()
        } else {
            None
        }
    }
}

struct ShadowCache {
    state: Mutex<CacheState>,
    slot_freed: Condvar,
    #[cfg(test)]
    slot_waiters: std::sync::atomic::AtomicUsize,
}

enum Request<'a> {
    Hit(SharedMap),
    Follow(Arc<Flight>),
    Build(Reservation<'a>),
}

impl ShadowCache {
    const fn new() -> Self {
        Self {
            state: Mutex::new(CacheState {
                completed: Vec::new(),
                active: Vec::new(),
            }),
            slot_freed: Condvar::new(),
            #[cfg(test)]
            slot_waiters: std::sync::atomic::AtomicUsize::new(0),
        }
    }

    fn reserve(
        &self,
        key: TrayShadowKey,
        cancel: &AtomicBool,
    ) -> Result<Request<'_>, TrayShadowOff> {
        let current = thread::current().id();
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            check_cancel(cancel)?;
            if let Some(index) = state
                .completed
                .iter()
                .position(|(candidate, _)| *candidate == key)
            {
                let entry = state.completed.remove(index);
                let map = Arc::clone(&entry.1);
                state.completed.insert(0, entry);
                drop(state);
                return Ok(Request::Hit(map));
            }
            // A progress callback can request a ready map. A nested cold request would either
            // wait for its own build or introduce a cycle with another callback waiting here.
            if state.active.iter().any(|entry| entry.owner == current) {
                drop(state);
                return Err(TrayShadowOff::Cancelled);
            }
            if let Some(entry) = state.active.iter().find(|entry| entry.key == key) {
                let flight = Arc::clone(&entry.flight);
                drop(state);
                return Ok(Request::Follow(flight));
            }
            if state.active.len() < MAX_DISTINCT_BUILDS {
                let flight = Arc::new(Flight::default());
                state.active.push(InProgress {
                    key,
                    owner: current,
                    flight: Arc::clone(&flight),
                });
                drop(state);
                return Ok(Request::Build(Reservation {
                    cache: self,
                    key,
                    flight,
                }));
            }
            state = self.wait_for_slot(state);
        }
    }

    /// Waits one poll interval for a build slot to free up and returns the re-acquired guard.
    fn wait_for_slot<'g>(&self, state: MutexGuard<'g, CacheState>) -> MutexGuard<'g, CacheState> {
        #[cfg(test)]
        self.slot_waiters.fetch_add(1, Ordering::Relaxed);
        let state = self
            .slot_freed
            .wait_timeout(state, WAIT_POLL)
            .unwrap_or_else(PoisonError::into_inner)
            .0;
        #[cfg(test)]
        self.slot_waiters.fetch_sub(1, Ordering::Relaxed);
        state
    }

    fn get_or_build(
        &self,
        key: TrayShadowKey,
        cancel: &AtomicBool,
        progress: &mut dyn FnMut(f32),
        build: impl FnOnce(&mut dyn FnMut(f32)) -> Result<SharedMap, TrayShadowOff>,
    ) -> Result<SharedMap, TrayShadowOff> {
        let map = loop {
            match self.reserve(key, cancel)? {
                Request::Hit(map) => break map,
                Request::Follow(flight) => {
                    if let Some(map) = flight.wait(cancel)? {
                        break map;
                    }
                }
                Request::Build(reservation) => {
                    let map = build(progress)?;
                    reservation.publish(&map);
                    check_cancel(cancel)?;
                    return Ok(map);
                }
            }
        };
        progress(1.0);
        check_cancel(cancel)?;
        Ok(map)
    }
}

/// A failed or panicking builder drops its reservation and wakes every follower.
struct Reservation<'a> {
    cache: &'a ShadowCache,
    key: TrayShadowKey,
    flight: Arc<Flight>,
}

impl Reservation<'_> {
    fn publish(&self, map: &SharedMap) {
        debug_assert_eq!(map.key(), self.key);
        let mut state = self
            .cache
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        {
            let mut result = self
                .flight
                .result
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            *result = FlightResult::Ready(Arc::clone(map));
        }
        let evicted = state.insert(map);
        drop(state);
        drop(evicted);
    }
}

impl Drop for Reservation<'_> {
    fn drop(&mut self) {
        let mut state = self
            .cache
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        {
            let mut result = self
                .flight
                .result
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if matches!(*result, FlightResult::Building) {
                *result = FlightResult::Failed;
            }
        }
        state.active.retain(|entry| entry.key != self.key);
        drop(state);
        self.flight.changed.notify_all();
        self.cache.slot_freed.notify_all();
    }
}

fn check_cancel(cancel: &AtomicBool) -> Result<(), TrayShadowOff> {
    if cancel.load(Ordering::Relaxed) {
        return Err(TrayShadowOff::Cancelled);
    }
    Ok(())
}

/// Test-only: places a prebuilt map in the cache under its own key.
#[cfg(test)]
pub(super) fn seed_for_test(map: &SharedMap) {
    CACHE
        .state
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(map);
}

/// Reuses a completed map or computes it outside the cache lock, on every available core.
///
/// # Errors
/// Returns the builder's declines. A cold request made synchronously in an active build's
/// progress callback also returns `Cancelled` so it cannot block the outer build.
pub fn shared_tray_shadow(
    input: &TrayShadowInput<'_>,
    quality: TrayShadowQuality,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f32),
) -> Result<Arc<TrayShadowMap>, TrayShadowOff> {
    let threads = thread::available_parallelism().unwrap_or(NonZeroUsize::MIN);
    shared_tray_shadow_with_threads(input, quality, cancel, progress, threads)
}

/// [`shared_tray_shadow`] with a cap on the build's worker threads. The cap never changes the
/// map's bits, so it is not part of the cache key.
///
/// # Errors
/// Returns the same declines as [`shared_tray_shadow`].
pub fn shared_tray_shadow_with_threads(
    input: &TrayShadowInput<'_>,
    quality: TrayShadowQuality,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f32),
    threads: NonZeroUsize,
) -> Result<Arc<TrayShadowMap>, TrayShadowOff> {
    check_cancel(cancel)?;
    let key = tray_shadow_key(input, quality);
    CACHE.get_or_build(key, cancel, progress, |progress| {
        let available = thread::available_parallelism().unwrap_or(NonZeroUsize::MIN);
        build_tray_shadow_with_threads(input, quality, cancel, progress, threads.min(available))
            .map(Arc::new)
    })
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;
