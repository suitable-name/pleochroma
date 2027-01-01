//! The path cache of an export stops at the memory its placement found, and the progress report
//! that closes the render says so ; what becomes of a kept cache at the end of its writing
//! and when a later render adds to it. CPU only, no adapter needed.

use super::*;
use crate::{
    bridge::{
        export_thread::{
            batch::BatchEnd,
            cache_run::{
                Kept, LIMIT_NOTE, Persist, growth, limit_note, write_cache, write_tiles,
            },
        },
        render_thread::RenderContext,
        solve_note::SOLVE_NOTE,
    },
    harness_support::refuse_next_thread,
};
use pleochroma::{
    optics::raytracer::surface::SurfaceScene,
    renderer::{
        accel::{CacheCompression, PathCacheSettings},
        frame_scene::StoneExtras,
        path_cache::{
            CacheMeta, CacheOptions, KeyFolder, PathCacheFrame, PathCacheOff, Placement,
            persist::{MetaRead, read_meta_checked},
            placement::{MemoryBudget, ONE_SHOT_NOTE, RAM_HEADROOM_BYTES},
        },
    },
};
use std::path::Path;

/// Pixels per side; with the default 16-pixel tile that is 3 x 3 tiles.
const SIZE: u32 = 40;
const GIB: u64 = 1 << 30;

/// A scratch folder for the persisted cache of one test, removed afterwards.
struct Scratch(tempfile::TempDir);

impl Scratch {
    fn new(name: &str) -> Self {
        let dir = tempfile::Builder::new()
            .prefix(&format!("pleochroma-limit-note-{name}-"))
            .tempdir()
            .expect("the scratch folder is made");
        Self(dir)
    }
}

/// What one cached pass over the 3 x 3 tiles left behind.
struct Pass {
    /// `budget_bytes()` of the frame `decide_with` returned.
    decided_limit: Option<u64>,
    placement: Placement,
    built: usize,
    count: usize,
    /// The note of the closing report, if the render has one.
    end_note: Option<ProgressNote>,
    /// A second `note_limit` call queues nothing again.
    requeued: bool,
    accum: Vec<Vec3>,
    /// How the pass ended.
    end: BatchEnd,
}

/// The usable RAM `budget()` offers, as the placement finds it.
const fn usable_ram() -> u64 {
    64 * GIB
}

/// A machine with unknown video memory and plenty of RAM: the cache goes to system RAM.
fn budget() -> MemoryBudget {
    MemoryBudget {
        vram_free: None,
        vram_reserved: 0,
        ram_available: Some(RAM_HEADROOM_BYTES + usable_ram()),
        shared_memory: false,
    }
}

/// Chooses a cache with [`cache_run::decide_with`] for a sapphire frame, optionally cuts its limit
/// to one byte (the first tile is built, no further one), shades every pixel once through
/// [`CacheRun::accumulate`] and reads the closing report. With `cancel_in_the_pass` the cancel
/// flag is raised at the CPU tracer's first question.
fn cached_pass(name: &str, cut_the_limit: bool, cancel_in_the_pass: bool) -> Pass {
    let scratch = Scratch::new(name);
    let mut scene = SceneSnapshot::capture(&Mutex::new(RenderContext::default())).unwrap();
    scene.material = GemMaterial::sapphire();
    let camera =
        camera_of(&scene, (scene.yaw, scene.pitch)).expect("the test scene's camera is valid");
    let environment = scene.environment_at(scene.yaw);
    let traced = scene.traced_material();
    let frame_scene = frame_scene_of(&scene, &camera, (SIZE, SIZE), &traced, environment);
    let soa = build_plane_soa(&scene.active_planes);
    let taps = RenderTaps {
        path_cache: Some(PathCacheSettings {
            persist: true,
            ..PathCacheSettings::default()
        }),
        cache_dir: Some(scratch.0.path().to_path_buf()),
        cache_disk_limit_bytes: Some(u64::MAX / 2),
        ..RenderTaps::default()
    };
    let prepared = PreparedMaterial::try_new(&traced).expect("the sapphire prepares");
    let cache_run::Decision::On(chosen) = cache_run::decide_with(
        &frame_scene,
        &soa,
        &scene,
        SurfaceScene::IDEAL,
        &taps,
        budget(),
        &prepared,
    ) else {
        panic!("the placement chooses a cache");
    };
    let cache_run::Chosen {
        frame, placement, ..
    } = *chosen;
    let decided_limit = frame.budget_bytes();
    let frame = if cut_the_limit {
        frame.with_budget_bytes(Some(1))
    } else {
        frame
    };
    let (gpu, cancel) = (
        GpuBackend::disabled(),
        std::sync::Arc::new(AtomicBool::new(false)),
    );
    with_export_ctx(
        CtxBase {
            scene: &scene,
            pose: (scene.yaw, scene.pitch),
            size: (SIZE, SIZE),
            gpu: &gpu,
            ray_gpu: None,
            cancel: &cancel,
        },
        |ctx| {
            let ctx = ctx.expect("the context is built");
            let run = CacheRun::new(&frame, None, &frame_scene, &soa);
            let mut accum = vec![Vec3::ZERO; (SIZE * SIZE) as usize];
            if cancel_in_the_pass {
                let raised = std::sync::Arc::clone(&cancel);
                let _ = ctx.polls.hook.set(Box::new(move || {
                    raised.store(true, std::sync::atomic::Ordering::Relaxed);
                }));
            }
            let end = run.accumulate(ctx, 0, 2, &mut accum, &cancel);
            let end_note = ctx.take_cache_note();
            run.note_limit(ctx);
            Pass {
                decided_limit,
                placement,
                built: frame.built_tiles(),
                count: frame.tile_count(),
                end_note,
                requeued: ctx.take_cache_note().is_some(),
                accum,
                end,
            }
        },
    )
}

/// A cancel that arrives while the cached CPU batch runs ends it with nothing
/// added. Fails if the batch does not ask for the flag (it then ends `Done` with its sums).
#[test]
fn a_cancel_during_the_cached_cpu_batch_adds_nothing() {
    let cancelled = cached_pass("cancelled", false, true);
    assert_eq!(cancelled.end, BatchEnd::Cancelled);
    assert!(cancelled.accum.iter().all(|pixel| *pixel == Vec3::ZERO));

    let whole = cached_pass("not-cancelled", false, false);
    assert_eq!(whole.end, BatchEnd::Done);
    assert!(whole.accum.iter().any(|pixel| *pixel != Vec3::ZERO));
}

/// The export's path cache is limited to the usable bytes of its tier; pixels of tiles past
/// the limit are traced.
#[test]
fn the_export_cache_stops_building_at_the_memory_the_placement_found() {
    let limited = cached_pass("limited", true, false);
    assert_eq!(
        limited.end,
        BatchEnd::Done,
        "the pass is neither cancelled nor failed"
    );
    assert_eq!(limited.placement, Placement::SystemRam);
    assert_eq!(limited.end, BatchEnd::Done);
    assert_eq!(
        limited.decided_limit,
        Some(usable_ram()),
        "the frame decide_with returns holds at most what its tier has"
    );
    assert_eq!(limited.count, 9, "3 x 3 tiles");
    assert!(
        limited.built >= 1 && limited.built < limited.count,
        "the limit stopped the build: {} of {} tiles",
        limited.built,
        limited.count
    );
    assert!(
        limited.accum.iter().all(|pixel| pixel.is_finite()),
        "the pixels of the tiles that were not built are traced, not lost"
    );
    assert!(limited.accum.iter().any(|pixel| *pixel != Vec3::ZERO));
}

/// The closing progress report of a render whose cache stopped at its limit carries the
/// sentence once; a render whose cache is whole carries none.
#[test]
fn the_end_of_pass_report_says_so_when_the_limit_stopped_the_build() {
    let limited = cached_pass("report-limited", true, false);
    assert_eq!(
        limited.end_note.map(ProgressNote::into_text).as_deref(),
        Some("Path cache: larger than estimated, part of the stone was traced without it.")
    );
    assert!(!limited.requeued, "the sentence is queued once");

    let whole = cached_pass("report-whole", false, false);
    assert_eq!(whole.built, whole.count, "no limit bites at 64 GiB");
    assert_eq!(whole.end_note, None);
    assert!(!whole.requeued);
}

#[test]
fn two_notes_queued_between_reports_are_two_sentences() {
    let scene = SceneSnapshot::capture(&Mutex::new(RenderContext::default())).unwrap();
    let (gpu, cancel) = (GpuBackend::disabled(), AtomicBool::new(false));
    with_export_ctx(
        CtxBase {
            scene: &scene,
            pose: (scene.yaw, scene.pitch),
            size: (8, 8),
            gpu: &gpu,
            ray_gpu: None,
            cancel: &cancel,
        },
        |ctx| {
            let ctx = ctx.expect("the context is built");
            ctx.queue_cache_note(SOLVE_NOTE);
            ctx.queue_cache_note(LIMIT_NOTE);
            assert_eq!(
                ctx.take_cache_note().map(ProgressNote::into_text).as_deref(),
                Some(
                    "Some pixels are missing light because a crystal boundary solve failed. \
                     Path cache: larger than estimated, part of the stone was traced without it."
                )
            );
            assert_eq!(ctx.take_cache_note(), None);
        },
    );
}

#[test]
fn the_reason_does_not_depend_on_the_text_of_the_note() {
    let sapphire = {
        let mut scene = SceneSnapshot::capture(&Mutex::new(RenderContext::default())).unwrap();
        scene.material = GemMaterial::sapphire();
        scene
    };
    let mut opal = SceneSnapshot::capture(&Mutex::new(RenderContext::default())).unwrap();
    opal.material.name = "Precious Opal (White)".to_owned();
    let scratch = Scratch::new("reason");
    let asks = |persist| RenderTaps {
        path_cache: Some(PathCacheSettings {
            persist,
            ..PathCacheSettings::default()
        }),
        cache_dir: Some(scratch.0.path().to_path_buf()),
        cache_disk_limit_bytes: Some(u64::MAX / 2),
        ..RenderTaps::default()
    };
    let (kept, unkept, silent) = (asks(true), asks(false), RenderTaps::default());
    let look = PathCacheOff::MaterialLook.message();
    for (case, scene, taps, not_kept, note) in [
        ("a", &sapphire, None, false, None),
        ("b", &sapphire, Some(&unkept), true, Some(ONE_SHOT_NOTE)),
        ("c", &opal, Some(&kept), false, Some(look)),
        ("d", &opal, Some(&unkept), false, Some(look)),
        ("e", &sapphire, Some(&silent), false, None),
    ] {
        let camera =
            camera_of(scene, (scene.yaw, scene.pitch)).expect("the test scene's camera is valid");
        let environment = scene.environment_at(scene.yaw);
        let traced = scene.traced_material();
        let frame_scene = frame_scene_of(scene, &camera, (SIZE, SIZE), &traced, environment);
        let soa = build_plane_soa(&scene.active_planes);
        let prepared = PreparedMaterial::try_new(&traced).expect("the material prepares");
        let choice = cache_run::choose(
            taps.map(|taps| (taps, &soa)),
            &frame_scene,
            scene,
            SurfaceScene::IDEAL,
            false,
            &prepared,
        );
        assert!(choice.chosen.is_none() && choice.persist.is_none(), "{case}");
        assert_eq!(
            (choice.not_kept, choice.note.as_deref()),
            (not_kept, note),
            "{case}"
        );
    }
    assert_eq!(cache_run::CacheOff::NotAsked.note(), None);
    assert_eq!(
        cache_run::CacheOff::NotKept.note().as_deref(),
        Some(ONE_SHOT_NOTE)
    );
    assert_eq!(
        cache_run::CacheOff::Refused("x".to_owned()).note().as_deref(),
        Some("x")
    );
}

/// A new scratch folder with the writer of a kept sapphire cache in it: `body` gets a maker of
/// frames of that cache's scene, the writer and the cache root.
fn with_kept_cache<R>(
    name: &str,
    body: impl for<'a> FnOnce(&dyn Fn() -> PathCacheFrame<'a, 'a>, Persist, &Path) -> R,
) -> R {
    let scratch = Scratch::new(name);
    let mut scene = SceneSnapshot::capture(&Mutex::new(RenderContext::default())).unwrap();
    scene.material = GemMaterial::sapphire();
    let camera =
        camera_of(&scene, (scene.yaw, scene.pitch)).expect("the test scene's camera is valid");
    let environment = scene.environment_at(scene.yaw);
    let traced = scene.traced_material();
    let frame_scene = frame_scene_of(&scene, &camera, (SIZE, SIZE), &traced, environment);
    let soa = build_plane_soa(&scene.active_planes);
    let taps = RenderTaps {
        path_cache: Some(PathCacheSettings {
            persist: true,
            ..PathCacheSettings::default()
        }),
        cache_dir: Some(scratch.0.path().to_path_buf()),
        cache_disk_limit_bytes: Some(u64::MAX / 2),
        ..RenderTaps::default()
    };
    let prepared = PreparedMaterial::try_new(&traced).expect("the sapphire prepares");
    let cache_run::Decision::On(mut chosen) = cache_run::decide_with(
        &frame_scene,
        &soa,
        &scene,
        SurfaceScene::IDEAL,
        &taps,
        budget(),
        &prepared,
    ) else {
        panic!("the placement chooses a cache");
    };
    let persist = chosen.persist.take().expect("a new folder is filled");
    let fresh = || {
        PathCacheFrame::new(
            &frame_scene,
            &soa,
            StoneExtras {
                tools: &scene.tools,
                fluorescence: &scene.fluorescence,
                surface: SurfaceScene::IDEAL,
            },
            CacheOptions::default(),
        )
        .expect("the sapphire is cacheable")
    };
    body(&fresh, persist, scratch.0.path())
}

/// The metadata of the key folder `dir`.
fn meta_of(dir: &Path) -> CacheMeta {
    let MetaRead::Ok(meta) = read_meta_checked(dir) else {
        panic!("the meta is readable");
    };
    meta
}

#[test]
fn the_writer_says_what_became_of_the_cache() {
    for row in ['a', 'b', 'c', 'd', 'e'] {
        with_kept_cache(&format!("ends-{row}"), |fresh, persist, root| {
            let frame = fresh();
            let dir = KeyFolder::folder_path(root, &frame.fingerprint());
            let frame = if row == 'b' {
                frame.with_budget_bytes(Some(1))
            } else {
                frame
            };
            if row == 'd' {
                std::fs::remove_dir_all(dir.join("tiles")).expect("removes the tiles");
                std::fs::write(dir.join("tiles"), b"x").expect("writes the file");
            }
            if row == 'e' {
                std::fs::remove_file(dir.join("meta.json")).expect("removes the meta");
                std::fs::create_dir(dir.join("meta.json")).expect("makes the folder");
            }
            let cancel = AtomicBool::new(row == 'c');
            let kept = write_cache(&frame, persist, &cancel);
            let sentence = kept.sentence();
            match row {
                'a' => {
                    assert_eq!(kept, Kept::Whole);
                    assert_eq!(meta_of(&dir).stored_tiles, 9);
                    assert_eq!(sentence, None);
                }
                'b' => {
                    assert_eq!(kept, Kept::Part);
                    let stored = meta_of(&dir).stored_tiles;
                    assert!(stored > 0 && stored < 9, "{stored}");
                    assert_eq!(
                        sentence.as_deref(),
                        Some(
                            "Path cache: the part that fits into the free memory was kept for \
                             re-renders."
                        )
                    );
                }
                'c' => {
                    assert_eq!(kept, Kept::Cancelled);
                    assert!(!dir.exists(), "a new folder goes with the cancel");
                    assert_eq!(sentence, None);
                }
                _ => {
                    assert!(matches!(kept, Kept::No(_)), "{row}: {kept:?}");
                    assert!(!dir.exists(), "{row}");
                    let sentence = sentence.expect("a sentence");
                    assert!(
                        sentence.starts_with("Path cache: not kept for re-renders (")
                            && sentence.ends_with(")."),
                        "{sentence}"
                    );
                }
            }
        });
    }
}

#[test]
fn a_render_hears_how_the_writing_ended() {
    let never = AtomicBool::new(false);
    let mut end = None;
    assert_eq!(while_writing_cache(None, &never, &mut end, || 7), 7);
    assert_eq!(end, None);

    with_kept_cache("heard-part", |fresh, persist, _| {
        let frame = fresh().with_budget_bytes(Some(1));
        let mut end = None;
        let work = Some((persist, &frame));
        assert_eq!(while_writing_cache(work, &never, &mut end, || 7), 7);
        assert_eq!(end, Kept::Part.sentence());
    });

    with_kept_cache("heard-refused", |fresh, persist, _| {
        let frame = fresh();
        let mut end = None;
        let fault = refuse_next_thread("path-cache-write");
        let work = Some((persist, &frame));
        assert_eq!(while_writing_cache(work, &never, &mut end, || 7), 7);
        assert!(fault.reached());
        assert_eq!(
            end.as_deref(),
            Some(
                "The path cache is not kept: the worker thread could not be created (refused by \
                 the UI harness)."
            )
        );
    });

    let stopped = Kept::No("the writer stopped unexpectedly".to_owned());
    assert_eq!(writer_end(Ok(Ok(Kept::Whole))), Kept::Whole);
    assert_eq!(writer_end(Ok(Err("boom".to_owned()))), stopped);
    assert_eq!(writer_end(Err(Box::new("boom"))), stopped);
}

#[test]
fn a_growth_that_ends_early_leaves_the_part() {
    const LIMIT: u64 = u64::MAX / 2;
    for row in ['a', 'b', 'c', 'd', 'e'] {
        with_kept_cache(&format!("grows-{row}"), |fresh, persist, root| {
            let never = AtomicBool::new(false);
            // A byte limit of exactly the first tile keeps two tiles.
            let first_tile = fresh().tile(0).expect("builds").byte_len() as u64;
            let part = fresh().with_budget_bytes(Some(first_tile));
            let key = part.fingerprint();
            let dir = KeyFolder::folder_path(root, &key);
            assert_eq!(write_cache(&part, persist, &never), Kept::Part);
            let n = meta_of(&dir).stored_tiles;
            assert_eq!(n, 2);

            let loaded = fresh();
            loaded.preload_from_disk(root).expect("loads");
            let persist = growth(&loaded, root, &key, LIMIT).expect("room for more");
            assert_eq!(persist.first, n);

            let short = fresh().with_budget_bytes(Some(0));
            short.preload_from_disk(root).expect("loads");
            assert_eq!(short.built_tiles(), 1);
            assert!(growth(&short, root, &key, LIMIT).is_none());

            let source = fresh();
            for index in 0..9 {
                assert!(source.tile(index).is_some());
            }
            assert!(growth(&source, root, &key, LIMIT).is_none(), "a whole frame");

            if row == 'e' {
                std::fs::remove_dir_all(dir.join("tiles")).expect("removes the tiles");
                std::fs::write(dir.join("tiles"), b"x").expect("writes the file");
            }
            let end = match row {
                'b' => n + 1,
                'c' => n,
                _ => 9,
            };
            let cancel = AtomicBool::new(row == 'd');
            let kept = write_tiles(
                9,
                |index| (index < end).then(|| source.tile(index)).flatten(),
                persist,
                &cancel,
            );
            let (expected, stored) = match row {
                'a' => (Kept::Whole, 9),
                'b' => (Kept::Part, n + 1),
                'd' => (Kept::Cancelled, n),
                _ => (Kept::Unchanged, n),
            };
            assert_eq!(kept, expected, "{row}");
            let meta = meta_of(&dir);
            assert_eq!((meta.stored_tiles, meta.complete), (stored, true), "{row}");
            assert_eq!(Kept::Unchanged.sentence(), None);
        });
    }
}

/// A cancelled render leaves nothing that keeps the next one from keeping its cache.
#[test]
fn a_cancelled_render_leaves_the_next_one_its_cache() {
    with_kept_cache("cancelled-then-again", |fresh, persist, root| {
        let frame = fresh();
        let key = frame.fingerprint();
        let cancel = AtomicBool::new(true);
        assert_eq!(write_cache(&frame, persist, &cancel), Kept::Cancelled);

        // The next render finds a miss and claims the folder anew.
        let meta = frame.disk_metadata(CacheCompression::None, 0);
        let folder = KeyFolder::create(root, &key, meta)
            .expect("the folder can be claimed again");
        let persist = Persist::for_test(root.to_path_buf(), key, folder);
        assert_eq!(
            write_cache(&frame, persist, &AtomicBool::new(false)),
            Kept::Whole
        );
    });
}

/// The sentence is chosen by the tiles the frame holds against the tiles it has.
#[test]
fn the_limit_sentence_follows_the_built_tiles() {
    assert_eq!(limit_note(8, 9), Some(LIMIT_NOTE));
    assert_eq!(limit_note(0, 9), Some(LIMIT_NOTE));
    assert_eq!(limit_note(9, 9), None);
}
