//! A live pass with the worker's own path cache (`PATH_CACHE_FLAG` in the request id).
//!
//! The stone pixels of the tiles the worker is given shade from cached exit records, everything
//! else is traced as in [`super::live`].
//!
//! # Whose cache
//!
//! Each worker builds the cache for the tiles it renders; nothing travels over the network. The
//! coordinator hands each pass to the next idle worker, so which tiles a worker gets next is not
//! fixed; the tiles a worker has built serve every later pass of the same scene that lands on it.
//!
//! # What stays resident
//!
//! A `PathCacheFrame` borrows the scene of the pass it was made for, so what stays between passes
//! is the built tiles ([`Resident`]), under the cache key of the scene they were built for
//! (the frame's own `fingerprint`). The store ([`Store`]) keeps up to [`RESIDENT_SCENES`] scenes
//! at once, so a pass for another scene does not drop the tiles of a render that goes on:
//!
//! - The tiles are shared (`Arc`): a pass reads the tiles the store holds for its scene (no copy,
//!   nothing is taken out), hands them to its frame, builds only the tiles missing and merges
//!   what the frame holds afterwards back by tile index. A second pass of the same scene that
//!   runs at the same time reads the same tiles, so it builds none the store already has; two
//!   passes that build the same new tile at once keep the first one in the store.
//! - A scene is released when the last connection that kept it ends ([`release_connection`], run
//!   when the connection's `ConnectionFrames` drops), so the memory goes back when a render's
//!   connection closes, not at some later pass.
//! - A scene nobody used for [`RESIDENT_IDLE`] is dropped at the next pass of any scene, and the
//!   least recently used scene goes when a new one would pass [`RESIDENT_SCENES`].
//!
//! Nothing is written to disk on a worker.
//!
//! # When there is no cache
//!
//! A stone the cache cannot serve (a scattering or opal-look material, frosted facets, concave
//! tiers; see `PathCacheOff`) and a scene whose estimated cache would pass
//! [`WORKER_CACHE_CAP_BYTES`] are traced exactly as an uncached pass, which is also what happens
//! when the flag is absent.

use super::{live, live::ConnectionFrames, resolve_facet_finishes};
use crate::assets::TrayRef;
use glam::Vec3;
use pleochroma::{
    optics::raytracer::{
        Estimator, FrameSolveReport, build_plane_soa, surface::SurfaceScene,
        transport::PreparedMaterial,
    },
    renderer::{
        adaptive::LiveTiles,
        frame_scene::{FrameScene, StoneExtras},
        gpu_backend::{CacheTier, GpuAccumulate, GpuBackend, GpuPathCache},
        path_cache::{BuildSettings, CacheKey, CacheOptions, PathCacheFrame, estimate_size},
    },
};
use pleochroma_net::{SceneState, messages::gather_live};
use std::{
    sync::{Mutex, atomic::AtomicBool},
    time::Instant,
};

/// Tiles the passes built themselves, for the tests (a pass counts only what it built, not what
/// it read from the store).
#[cfg(test)]
static TILES_BUILT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// The largest cache, in bytes, a worker builds for one scene (8 GiB); a scene whose estimate is
/// larger is traced without one.
pub const WORKER_CACHE_CAP_BYTES: u64 = 8 * 1024 * 1024 * 1024;

mod store;
#[cfg(test)]
use store::{RESIDENT_IDLE, RESIDENT_SCENES};
use store::{Resident, Store};

/// The resident store of the process.
static RESIDENT: Mutex<Store> = Mutex::new(Store::new());

/// Takes the resident tiles of `key` (see [`Store::take`]).
fn take_resident(
    key: &CacheKey,
    source: Option<&pleochroma::renderer::path_cache::CacheSource>,
) -> Option<Resident> {
    crate::blocks::lock::lock(&RESIDENT).take(key, source, Instant::now())
}

/// Leaves `resident` for the next pass of the connection `user` (see [`Store::keep`]).
fn keep_resident(resident: Resident, user: u64) {
    crate::blocks::lock::lock(&RESIDENT).keep(resident, user, Instant::now());
}

/// Releases the scenes no connection uses once the connection `user` has ended (see
/// [`Store::release_connection`]). Called when its `ConnectionFrames` drops.
pub(super) fn release_connection(user: u64) {
    crate::blocks::lock::lock(&RESIDENT).release_connection(user);
}

/// The number of tiles resident for `key`, for the tests; `None` when the scene is not resident.
#[cfg(test)]
pub fn resident_tiles(key: &CacheKey) -> Option<usize> {
    crate::blocks::lock::lock(&RESIDENT)
        .entries
        .iter()
        .find(|entry| entry.key() == key)
        .map(store::Entry::tile_count)
}

/// Drops whatever is resident (the tests start from nothing).
#[cfg(test)]
pub fn clear_resident() {
    crate::blocks::lock::lock(&RESIDENT).entries.clear();
}

/// The lighting of a cached pass over `scene`, seen by `camera`: the key, the path cache's
/// frame and its GPU scene all read it, so the key is built from the lighting the pass draws.
/// A scene with a tray option never reaches the cache, so none is attached.
fn cache_lighting<'a>(
    scene: &SceneState,
    hdr_map: Option<&'a pleochroma::renderer::env_map::EnvironmentMap>,
    camera: &pleochroma::optics::raytracer::Camera,
) -> pleochroma::optics::raytracer::EnvironmentSource<'a> {
    crate::assets::environment_for(scene, hdr_map, TrayRef::default(), camera)
}

/// The cache key of `scene` as a pass builds it, for the tests.
#[cfg(test)]
pub fn key_of(scene: &SceneState) -> CacheKey {
    let camera = super::scene_camera(scene).expect("the test scene's camera is valid");
    let hdr_map = crate::assets::resolved_hdr_map(scene);
    // A scene with a tray option never reaches the cache; its key is asked for all the same, to
    // show that nothing is resident for it.
    let bare = SceneState {
        stone_shadow: false,
        tray_reflection: 0.0,
        ..scene.clone()
    };
    let environment = cache_lighting(&bare, hdr_map.as_deref(), &camera);
    let finishes = resolve_facet_finishes(scene);
    let material = scene.traced_material();
    let frame = FrameScene {
        camera: &camera,
        width: scene.width,
        height: scene.height,
        planes: &scene.planes,
        facet_finishes: &finishes,
        material: &material,
        max_bounces: scene.max_bounces,
        environment,
    };
    CacheKey::from_scene(&frame, &BuildSettings::default())
}

/// [`live::trace_live_pass`] with the worker's path cache: the GPU's cached live entry when the
/// scene goes there and the backend takes it, else the CPU's cached tile tracer.
///
/// The result is the pair of every live pixel, as `trace_live_pass` returns; `None` means `cancel`
/// was raised first or the scene's camera is not valid. A stone the cache cannot serve is traced
/// without it.
///
/// A scene with the Stone Shadow is declined (`PathCacheOff::StoneShadow`), since the cache
/// records exits the shadow map would have to be applied to; a scene with the Tray Reflection is
/// declined likewise (`PathCacheOff::TrayReflection`). A declined scene is traced as the plain
/// [`live::trace_live_pass`] with the request's resolved `tray`, so the shadow or mirror is kept.
/// The decline is only logged.
///
/// `lane` is the GPU and the connection's frame buffers (see [`ConnectionFrames`]).
#[must_use]
pub fn trace_live_pass_cached_on(
    lane: (&GpuBackend, &ConnectionFrames),
    scene: &SceneState,
    live: &LiveTiles,
    range: (u32, u32),
    threads: usize,
    cancel: &AtomicBool,
    (tray, lost): (TrayRef<'_>, &mut FrameSolveReport),
) -> Option<Vec<(Vec3, Vec3)>> {
    if scene.estimator == Estimator::ExitCollection {
        // The cache holds branching exit records, so an exit-collection frame is traced without
        // it: every engine then runs the same estimator.
        tracing::info!(
            reason = "exit collection does not use the path cache",
            "worker: path cache declined"
        );
        return live::trace_live_pass_on(lane, scene, live, range, threads, cancel, (tray, lost));
    }
    let off = if scene.stone_shadow {
        Some(pleochroma::renderer::path_cache::PathCacheOff::StoneShadow)
    } else if scene.tray_reflection > 0.0 {
        Some(pleochroma::renderer::path_cache::PathCacheOff::TrayReflection)
    } else {
        None
    };
    if let Some(off) = off {
        tracing::info!(reason = off.message(), "worker: path cache declined");
        return live::trace_live_pass_on(lane, scene, live, range, threads, cancel, (tray, lost));
    }
    let camera = super::scene_camera(scene).ok()?;
    let hdr_map = crate::assets::resolved_hdr_map(scene);
    let environment = cache_lighting(scene, hdr_map.as_deref(), &camera);
    let facet_finishes = resolve_facet_finishes(scene);
    let traced_material = scene.traced_material();
    let frame = FrameScene {
        camera: &camera,
        width: scene.width,
        height: scene.height,
        planes: &scene.planes,
        facet_finishes: &facet_finishes,
        material: &traced_material,
        max_bounces: scene.max_bounces,
        environment,
    };
    let surfaces = scene.effects.surfaces();
    let surface = scene.effects.surface_scene(&surfaces);
    let soa = build_plane_soa(&scene.planes);
    let settings = BuildSettings::default();
    let options = CacheOptions {
        settings,
        budget_bytes: Some(WORKER_CACHE_CAP_BYTES),
    };
    let Ok(cache) = PathCacheFrame::new(
        &frame,
        &soa,
        StoneExtras {
            tools: &scene.tools,
            fluorescence: &scene.fluorescence,
            surface,
        },
        options,
    ) else {
        return live::trace_live_pass_on(lane, scene, live, range, threads, cancel, (tray, lost));
    };

    // The key the frame was built for, read from the frame (not worked out a second time).
    let key = cache.fingerprint();
    let resident = take_resident(&key, Some(cache.source()));
    let refused = resident.as_ref().map_or_else(
        || {
            // A scene whose estimated cache passes the worker's cap is traced without one, and so
            // is one whose material the cache does not trace or the preparation refuses (the
            // plain pass then refuses the frame with the typed reason).
            PreparedMaterial::try_new(frame.material).map_or(true, |prepared| {
                let prepared = prepared.with_estimator(scene.estimator);
                !estimate_size(&frame, &prepared, &soa, &settings)
                    .is_ok_and(|estimate| estimate.raw_bytes <= WORKER_CACHE_CAP_BYTES)
            })
        },
        |resident| resident.refused,
    );
    if refused {
        keep_resident(
            Resident {
                key,
                tiles: cache.shared_tiles(),
                refused: true,
            },
            lane.1.id(),
        );
        return live::trace_live_pass_on(lane, scene, live, range, threads, cancel, (tray, lost));
    }
    if let Some(resident) = resident {
        // A pass shares the source-matched tiles and builds only the missing ones.
        let _ = cache.preload(&resident.tiles);
    }

    let result = trace(
        lane,
        scene,
        live,
        range,
        threads,
        cancel,
        (&cache, surface, lost),
    );
    #[cfg(test)]
    TILES_BUILT.fetch_add(cache.builds(), std::sync::atomic::Ordering::SeqCst);
    keep_resident(
        Resident {
            key,
            tiles: cache.shared_tiles(),
            refused: false,
        },
        lane.1.id(),
    );
    result
}

/// The frame buffers of the tests that look at no connection: one for the process, so the
/// tiles a test pass keeps stay resident (a connection of their own would release them when the
/// call returns).
#[cfg(test)]
static TEST_FRAMES: std::sync::LazyLock<ConnectionFrames> =
    std::sync::LazyLock::new(ConnectionFrames::default);

/// [`trace_live_pass_cached_on`] with the shared frame buffers of the tests that look at no
/// connection.
#[cfg(test)]
#[must_use]
pub fn trace_live_pass_cached(
    gpu: &GpuBackend,
    scene: &SceneState,
    live: &LiveTiles,
    range: (u32, u32),
    threads: usize,
    cancel: &AtomicBool,
    tray: TrayRef<'_>,
) -> Option<Vec<(Vec3, Vec3)>> {
    trace_live_pass_cached_on(
        (gpu, &TEST_FRAMES),
        scene,
        live,
        range,
        threads,
        cancel,
        (tray, &mut FrameSolveReport::default()),
    )
}

/// The pass itself. `built` is the cache built for `scene` and the surface it was built with.
fn trace(
    lane: (&GpuBackend, &ConnectionFrames),
    scene: &SceneState,
    live: &LiveTiles,
    range: (u32, u32),
    threads: usize,
    cancel: &AtomicBool,
    built: (
        &PathCacheFrame<'_, '_>,
        SurfaceScene<'_>,
        &mut FrameSolveReport,
    ),
) -> Option<Vec<(Vec3, Vec3)>> {
    let (gpu, connection_frames) = lane;
    let (cache, surface, lost) = built;
    if super::scene_uses_gpu(scene, gpu) && live.tile() == cache.settings().tile {
        let camera = super::scene_camera(scene).ok()?;
        let hdr_map = crate::assets::resolved_hdr_map(scene);
        let environment = cache_lighting(scene, hdr_map.as_deref(), &camera);
        let facet_finishes = resolve_facet_finishes(scene);
        let traced_material = scene.traced_material();
        let gpu_scene = super::prepared::gpu_scene_ref(
            scene,
            &camera,
            environment,
            (&facet_finishes, &traced_material),
            connection_frames.interior_extent(&scene.planes, &traced_material),
        );
        let mut frames = connection_frames.lease(scene.width as usize * scene.height as usize);
        let mut slabs = GpuPathCache::new(cache, CacheTier::SystemRam);
        if let Some(limit) = gpu.path_cache_slab_limit() {
            slabs =
                slabs.with_slab_budget_bytes(CacheTier::SystemRam.slab_budget_bytes().min(limit));
        }
        let outcome = gpu.try_accumulate_cached_live_cancellable(
            pleochroma::renderer::gpu_backend::GpuPass {
                scene: &gpu_scene,
                tools: &scene.tools,
                surface: &surface,
                sample_offset: range.0,
                spp: range.1,
            },
            live,
            &slabs,
            &mut frames.sum,
            &mut frames.half_b,
            cancel,
        );
        let report = cache.take_solve_report();
        super::warn_solve_failures(&report);
        if matches!(outcome, GpuAccumulate::Done) {
            lost.merge(report);
        }
        let gathered = matches!(outcome, GpuAccumulate::Done)
            .then(|| gather_live(live, &frames.sum, &frames.half_b));
        connection_frames.give_back(frames, live, scene.width);
        match outcome {
            GpuAccumulate::Done => return gathered,
            GpuAccumulate::Cancelled => return None,
            GpuAccumulate::Declined(reason) => {
                tracing::debug!(reason, "GPU declined, the CPU renders this request");
            }
            GpuAccumulate::Refused(error) => {
                tracing::warn!(%error, "GPU refused the request, the CPU renders it");
            }
        }
    }
    // A scene with the Stone Shadow or the Tray Reflection never reaches the cache (see
    // `trace_live_pass_cached`), so it carries neither.
    live::trace_live_pass_cpu_with(
        scene,
        live,
        range,
        threads,
        cancel,
        Some(cache),
        (TrayRef::default(), lost),
    )
}

#[cfg(test)]
mod light_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::scene;
    use std::{sync::Mutex as StdMutex, time::Duration};

    /// The resident cache is one per process: tests that look at it take turns.
    pub(super) static SERIAL: StdMutex<()> = StdMutex::new(());

    fn never() -> AtomicBool {
        AtomicBool::new(false)
    }

    /// A request with neither the Stone Shadow nor the Tray Reflection.
    const NONE: TrayRef<'static> = TrayRef {
        shadow: None,
        mirror: None,
    };

    /// Mean luminance (Y) of the pass total over every live pixel, per sample.
    fn mean_y(pixels: &[(Vec3, Vec3)], samples: u32) -> f32 {
        let total: f32 = pixels.iter().map(|(sum, _)| sum.y).sum();
        total / pixels.len() as f32 / samples as f32
    }

    #[test]
    fn a_cached_pass_has_the_plain_passs_mean() {
        let _turn = crate::blocks::lock::lock(&SERIAL);
        clear_resident();
        let scene = scene(24, 24);
        let live = LiveTiles::all(24, 24, 8);
        let gpu = GpuBackend::disabled();
        let plain = live::trace_live_pass(&gpu, &scene, &live, (0, 256), 2, &never(), NONE)
            .expect("not cancelled");
        let cached = trace_live_pass_cached(&gpu, &scene, &live, (0, 96), 2, &never(), NONE)
            .expect("not cancelled");
        assert_eq!(plain.len(), cached.len());
        assert!(
            cached
                .iter()
                .all(|(sum, odd)| sum.is_finite() && odd.is_finite())
        );
        let (want, got) = (mean_y(&plain, 256), mean_y(&cached, 96));
        assert!(want > 0.0, "the scene has light");
        assert!(
            (got - want).abs() <= 0.10 * want,
            "cached mean {got} against the traced mean {want}"
        );
        clear_resident();
    }

    #[test]
    fn the_built_tiles_stay_resident_between_passes_and_go_with_the_scene() {
        let _turn = crate::blocks::lock::lock(&SERIAL);
        clear_resident();
        let gpu = GpuBackend::disabled();
        let first = scene(24, 24);
        let live = LiveTiles::all(24, 24, 8);
        let key = key_of(&first);
        assert_eq!(resident_tiles(&key), None, "nothing before the first pass");

        let one = trace_live_pass_cached(&gpu, &first, &live, (0, 8), 2, &never(), NONE).unwrap();
        let tiles = resident_tiles(&key).expect("the pass left its tiles");
        assert!(tiles > 0);

        // The next pass of the same render finds them and gives the same answer as a fresh
        // cache would (the tiles are deterministic).
        let two = trace_live_pass_cached(&gpu, &first, &live, (8, 8), 2, &never(), NONE).unwrap();
        assert_eq!(resident_tiles(&key), Some(tiles));
        clear_resident();
        let fresh = trace_live_pass_cached(&gpu, &first, &live, (8, 8), 2, &never(), NONE).unwrap();
        assert_eq!(two, fresh, "a resident cache shades as a built one");
        assert_ne!(one, two, "other samples, other sums");

        // Another pose is another scene with its own tiles; the first render's stay, as it
        // may go on.
        let moved = SceneState {
            yaw: first.yaw + 0.3,
            ..first
        };
        let _ = trace_live_pass_cached(&gpu, &moved, &live, (0, 4), 2, &never(), NONE).unwrap();
        assert_eq!(resident_tiles(&key), Some(tiles));
        assert!(resident_tiles(&key_of(&moved)).is_some());
        clear_resident();
    }

    /// The tiles of a real pass of `scene`, taken out of the store (as a pass takes them).
    fn built_tiles(gpu: &GpuBackend, scene: &SceneState) -> Resident {
        let live = LiveTiles::all(scene.width, scene.height, 8);
        let _ = trace_live_pass_cached(gpu, scene, &live, (0, 4), 2, &never(), NONE).unwrap();
        take_resident(&key_of(scene), None).expect("the pass left its tiles")
    }

    /// A second pass of the same scene that runs while the first still holds the store's
    /// tiles reads those same tiles (shared, nothing lent out) and builds none of them again;
    /// the store keeps one copy of each tile.
    #[test]
    fn a_second_concurrent_pass_of_one_scene_builds_none_of_the_stored_tiles() {
        use std::sync::atomic::Ordering;
        let _turn = crate::blocks::lock::lock(&SERIAL);
        clear_resident();
        let gpu = GpuBackend::disabled();
        let scene = scene(24, 24);
        let key = key_of(&scene);
        let live = LiveTiles::all(24, 24, 8);
        let before = TILES_BUILT.load(Ordering::SeqCst);
        let _ = trace_live_pass_cached(&gpu, &scene, &live, (0, 4), 2, &never(), NONE).unwrap();
        let built_by_first = TILES_BUILT.load(Ordering::SeqCst) - before;
        let total = resident_tiles(&key).expect("the first pass left its tiles");
        assert!(total > 1);
        assert_eq!(
            built_by_first, total,
            "the first pass built every stored tile"
        );
        // The first pass is still going on (it holds the tiles) when the second starts.
        let held = take_resident(&key, None).expect("the tiles are shared, not lent out");
        assert_eq!(held.tiles.len(), total);
        let before = TILES_BUILT.load(Ordering::SeqCst);
        let _ = trace_live_pass_cached(&gpu, &scene, &live, (4, 4), 2, &never(), NONE).unwrap();
        assert_eq!(
            TILES_BUILT.load(Ordering::SeqCst) - before,
            0,
            "the second pass built a tile the store already had"
        );
        keep_resident(held, 0);
        assert_eq!(resident_tiles(&key), Some(total), "one copy of each tile");
        clear_resident();
    }

    /// The store keeps a few scenes, the least recently used goes first.
    #[test]
    fn the_store_keeps_a_few_scenes_and_drops_the_least_recently_used() {
        let _turn = crate::blocks::lock::lock(&SERIAL);
        clear_resident();
        let gpu = GpuBackend::disabled();
        let base = scene(16, 16);
        let poses: Vec<SceneState> = (0..=RESIDENT_SCENES)
            .map(|step| SceneState {
                yaw: 0.1f32.mul_add(f32::from(u8::try_from(step).unwrap_or(0)) + 1.0, base.yaw),
                ..scene(16, 16)
            })
            .collect();
        for pose in &poses {
            keep_resident(built_tiles(&gpu, pose), 0);
        }
        assert_eq!(resident_tiles(&key_of(&poses[0])), None, "the oldest went");
        for pose in &poses[1..] {
            assert!(resident_tiles(&key_of(pose)).is_some());
        }
        clear_resident();
    }

    /// A scene nobody used for the idle time is released (the memory goes back after a
    /// render), a younger one stays.
    #[test]
    fn a_scene_idle_for_ten_minutes_is_released() {
        let _turn = crate::blocks::lock::lock(&SERIAL);
        clear_resident();
        let gpu = GpuBackend::disabled();
        let scene = scene(16, 16);
        let key = key_of(&scene);
        let resident = built_tiles(&gpu, &scene);
        let start = Instant::now();
        let mut store = Store {
            entries: Vec::new(),
        };
        store.keep(resident, 0, start);
        assert!(
            store
                .take(
                    &key,
                    None,
                    (start + RESIDENT_IDLE)
                        .checked_sub(Duration::from_secs(1))
                        .expect("ten minutes after now is more than a second after the epoch"),
                )
                .is_some(),
            "still resident just before the idle time"
        );
        let mut idle = Store {
            entries: Vec::new(),
        };
        clear_resident();
        idle.keep(built_tiles(&gpu, &scene), 0, start);
        assert!(idle.take(&key, None, start + RESIDENT_IDLE).is_none());
        assert!(idle.entries.is_empty(), "the idle scene's memory is freed");
        clear_resident();
    }

    /// A scene's tiles go when the connection whose passes built them ends, not at some later
    /// pass: the real `ConnectionFrames` drop releases them, and a scene a second connection also
    /// used stays until that one ends too.
    #[test]
    fn a_scenes_tiles_are_released_when_the_last_connection_using_them_ends() {
        let _turn = crate::blocks::lock::lock(&SERIAL);
        clear_resident();
        let gpu = GpuBackend::disabled();
        let scene = scene(24, 24);
        let key = key_of(&scene);
        let live = LiveTiles::all(24, 24, 8);
        let first = ConnectionFrames::default();
        let second = ConnectionFrames::default();
        for frames in [&first, &second] {
            let lost = &mut FrameSolveReport::default();
            let _ = trace_live_pass_cached_on(
                (&gpu, frames),
                &scene,
                &live,
                (0, 4),
                2,
                &never(),
                (NONE, lost),
            )
            .unwrap();
        }
        assert!(resident_tiles(&key).is_some_and(|tiles| tiles > 0));
        drop(first);
        assert!(
            resident_tiles(&key).is_some(),
            "the second connection still uses the scene"
        );
        drop(second);
        assert_eq!(
            resident_tiles(&key),
            None,
            "the last connection ended: the memory is released"
        );
        clear_resident();
    }

    #[test]
    fn a_stone_the_cache_cannot_serve_is_traced_as_a_plain_pass() {
        let _turn = crate::blocks::lock::lock(&SERIAL);
        clear_resident();
        let mut opal = scene(16, 16);
        opal.material.name = "Precious Opal (White)".to_owned();
        let live = LiveTiles::all(16, 16, 8);
        let gpu = GpuBackend::disabled();
        let plain = live::trace_live_pass(&gpu, &opal, &live, (0, 8), 2, &never(), NONE).unwrap();
        let asked = trace_live_pass_cached(&gpu, &opal, &live, (0, 8), 2, &never(), NONE).unwrap();
        assert_eq!(plain, asked, "bit for bit");
        assert_eq!(resident_tiles(&key_of(&opal)), None, "nothing was cached");
        clear_resident();
    }

    /// A scene with the Stone Shadow declines the cache (`PathCacheOff::StoneShadow`): nothing
    /// is left resident, and the pass is still rendered WITH the shadow, as the plain pass is.
    #[test]
    fn a_shadowed_scene_declines_the_cache_but_keeps_its_shadow() {
        let _turn = crate::blocks::lock::lock(&SERIAL);
        clear_resident();
        let shadowed = SceneState {
            stone_shadow: true,
            backdrop: 1.0,
            ..scene(16, 16)
        };
        let live = LiveTiles::all(16, 16, 8);
        let gpu = GpuBackend::disabled();
        let tray = crate::assets::resolve_tray(
            &shadowed,
            Some(pleochroma_net::messages::RequestIntent::Interactive),
            &never(),
        )
        .unwrap();
        assert!(tray.shadow.is_some(), "the scene asked for a shadow");
        let plain = live::trace_live_pass(&gpu, &shadowed, &live, (0, 4), 2, &never(), tray.view())
            .unwrap();
        let asked =
            trace_live_pass_cached(&gpu, &shadowed, &live, (0, 4), 2, &never(), tray.view())
                .unwrap();
        assert_eq!(
            plain, asked,
            "bit for bit: the declined pass is the plain one"
        );
        assert_eq!(
            resident_tiles(&key_of(&shadowed)),
            None,
            "nothing was cached"
        );
        let unshadowed = SceneState {
            stone_shadow: false,
            ..shadowed
        };
        let lit =
            live::trace_live_pass(&gpu, &unshadowed, &live, (0, 4), 2, &never(), NONE).unwrap();
        assert_ne!(asked, lit, "the declined pass still carries the shadow");
        clear_resident();
    }

    /// A scene with the Tray Reflection declines the cache (`PathCacheOff::TrayReflection`) the
    /// same way: nothing is left resident, and the pass is still rendered WITH the mirror, as the
    /// plain pass is.
    #[test]
    fn a_reflective_scene_declines_the_cache_but_keeps_its_mirror() {
        let _turn = crate::blocks::lock::lock(&SERIAL);
        clear_resident();
        let reflective = SceneState {
            tray_reflection: 0.5,
            backdrop: 1.0,
            ..scene(16, 16)
        };
        let live = LiveTiles::all(16, 16, 8);
        let gpu = GpuBackend::disabled();
        let tray = crate::assets::resolve_tray(&reflective, None, &never()).unwrap();
        assert!(tray.mirror.is_some(), "the scene asked for a mirror");
        let plain =
            live::trace_live_pass(&gpu, &reflective, &live, (0, 4), 2, &never(), tray.view())
                .unwrap();
        let asked =
            trace_live_pass_cached(&gpu, &reflective, &live, (0, 4), 2, &never(), tray.view())
                .unwrap();
        assert_eq!(
            plain, asked,
            "bit for bit: the declined pass is the plain one"
        );
        assert_eq!(
            resident_tiles(&key_of(&reflective)),
            None,
            "nothing was cached"
        );
        let matte = SceneState {
            tray_reflection: 0.0,
            ..reflective
        };
        let lit = live::trace_live_pass(&gpu, &matte, &live, (0, 4), 2, &never(), NONE).unwrap();
        assert_ne!(asked, lit, "the declined pass still carries the mirror");
        clear_resident();
    }

    #[test]
    fn a_cancelled_cached_pass_returns_nothing() {
        let _turn = crate::blocks::lock::lock(&SERIAL);
        clear_resident();
        let scene = scene(16, 16);
        let live = LiveTiles::all(16, 16, 8);
        let cancelled = AtomicBool::new(true);
        assert_eq!(
            trace_live_pass_cached(
                &GpuBackend::disabled(),
                &scene,
                &live,
                (0, 4),
                2,
                &cancelled,
                NONE
            ),
            None
        );
        clear_resident();
    }

    #[test]
    fn the_cap_is_eight_gigabytes() {
        assert_eq!(WORKER_CACHE_CAP_BYTES, 8 * 1024 * 1024 * 1024);
    }
}
