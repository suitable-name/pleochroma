//! Tests of the path cache in the export thread (CPU only, no adapter needed): a render without
//! the cache is as before, an ineligible stone is untouched and says why, a cached render has
//! the uncached mean, a kept cache is loaded by the next render, and a corrupt chunk rebuilds
//! without a word.

use super::{
    ExportProgress, RenderSetup, RenderTaps,
    params::{ComputeTarget, ExportParams},
    path_cache_memory::{
        RAM_ENV, gigabytes, meminfo_available, memory_hints, vm_stat_available, windows_available,
    },
    scene_snapshot::SceneSnapshot,
    worker::{Accumulation, AccumulationCarry, AccumulationOutcome, render_accumulation},
};
use crate::{
    bridge::{progress_note::ProgressNote, render_thread::RenderContext},
    settings::LocalComputeTarget,
};
use glam::Vec3;
use pleochroma::renderer::adaptive::{AdaptiveSettings, NoiseMetric};
use pleochroma::{
    optics::materials::GemMaterial,
    renderer::{
        accel::PathCacheSettings,
        gpu_backend::GpuBackend,
        path_cache::{
            PathCacheOff,
            persist::{MetaRead, read_meta_checked},
            placement::ONE_SHOT_NOTE,
        },
    },
};
use std::{
    path::{Path, PathBuf},
    sync::{Mutex, atomic::AtomicBool},
};

const GIB: u64 = 1 << 30;

fn capture() -> SceneSnapshot {
    SceneSnapshot::capture(&Mutex::new(RenderContext::default())).expect("Diamond resolves")
}

fn sapphire() -> SceneSnapshot {
    let mut scene = capture();
    scene.material = GemMaterial::sapphire();
    scene
}

fn params(scene: &SceneSnapshot, size: u32, spp: u32) -> ExportParams {
    ExportParams {
        engine: scene.engine,
        width: size,
        height: size,
        samples_per_pixel: spp,
        max_bounces: scene.max_bounces,
    }
}

/// A CPU render of `scene` at `(0.3, 0.2)`; the finished accumulation and every progress note.
fn render(
    scene: &SceneSnapshot,
    size: u32,
    spp: u32,
    taps: RenderTaps,
) -> (Accumulation, Vec<String>) {
    let mut notes = Vec::new();
    let cancel = AtomicBool::new(false);
    let outcome = render_accumulation(
        RenderSetup {
            scene,
            pose: (0.3, 0.2),
            params: params(scene, size, spp),
            gpu: &GpuBackend::disabled(),
            local_compute: LocalComputeTarget::Cpu,
        },
        ComputeTarget::LocalOnly,
        None,
        &mut AccumulationCarry::with_taps(taps),
        &cancel,
        |progress: ExportProgress| notes.extend(progress.into_note()),
    );
    match outcome {
        AccumulationOutcome::Completed(done) => (done, notes),
        AccumulationOutcome::Cancelled => panic!("the render was cancelled"),
        AccumulationOutcome::Failed(message) => panic!("the render failed: {message}"),
    }
}

fn cached() -> PathCacheSettings {
    PathCacheSettings::default()
}

/// Mean of the luminance (Y) of the central `edge` x `edge` pixels of a `size`-wide accumulation.
fn central_mean(done: &Accumulation, size: u32, edge: u32) -> f32 {
    let from = (size - edge) / 2;
    let mut total = 0.0;
    for y in from..from + edge {
        for x in from..from + edge {
            total += done.accum[(y * size + x) as usize].y;
        }
    }
    total / (edge * edge) as f32 / done.samples_per_pixel as f32
}

/// A scratch folder of its own, removed afterwards.
struct Scratch(tempfile::TempDir);

impl Scratch {
    fn new(name: &str) -> Self {
        let dir = tempfile::Builder::new()
            .prefix(&format!("pleochroma-cache-run-{name}-"))
            .tempdir()
            .expect("the scratch folder is made");
        Self(dir)
    }

    fn path(&self) -> &Path {
        self.0.path()
    }

    /// The one key folder the cache wrote.
    fn key_folder(&self) -> PathBuf {
        let mut folders: Vec<PathBuf> = std::fs::read_dir(self.path())
            .expect("the folder reads")
            .filter_map(|entry| entry.ok().map(|entry| entry.path()))
            .filter(|path| path.is_dir())
            .collect();
        assert_eq!(folders.len(), 1, "one key folder: {folders:?}");
        folders.remove(0)
    }
}

fn kept_in(scratch: &Scratch) -> RenderTaps {
    RenderTaps {
        path_cache: Some(PathCacheSettings {
            persist: true,
            ..PathCacheSettings::default()
        }),
        cache_dir: Some(scratch.path().to_path_buf()),
        // Not the settings file of whoever runs the test.
        cache_disk_limit_bytes: Some(u64::MAX / 2),
        ..RenderTaps::default()
    }
}

#[test]
fn a_render_without_the_cache_is_the_render_it_was() {
    let scene = capture();
    let (plain, plain_notes) = render(&scene, 16, 16, RenderTaps::default());
    // A cache folder or a limit without the cache switched on changes nothing.
    let taps = RenderTaps {
        path_cache: None,
        cache_dir: Some(std::env::temp_dir().join("never-used")),
        cache_disk_limit_bytes: Some(1),
        ..RenderTaps::default()
    };
    let (again, notes) = render(&scene, 16, 16, taps);
    assert_eq!(plain.accum, again.accum, "byte for byte");
    assert_eq!(plain.samples_per_pixel, again.samples_per_pixel);
    assert!(plain_notes.is_empty() && notes.is_empty(), "{notes:?}");
}

#[test]
fn an_ineligible_stone_renders_as_without_the_cache_and_says_why() {
    let mut scene = capture();
    scene.material.name = "Precious Opal (White)".to_owned();
    let (plain, _) = render(&scene, 16, 16, RenderTaps::default());
    let taps = RenderTaps {
        path_cache: Some(cached()),
        ..RenderTaps::default()
    };
    let (asked, notes) = render(&scene, 16, 16, taps);
    assert_eq!(plain.accum, asked.accum, "an opal is traced as before");
    let reason = ProgressNote::new(PathCacheOff::MaterialLook.message()).into_text();
    let reason = reason.as_str();
    assert!(
        notes.iter().any(|note| note == reason),
        "the reason {reason:?} is one progress note, got {notes:?}"
    );
    assert_eq!(
        notes.iter().filter(|note| note.as_str() == reason).count(),
        1,
        "said once"
    );
}

#[test]
fn a_scattering_stone_is_refused_with_its_own_sentence() {
    let mut scene = capture();
    scene.material.scattering_sigma_s = 0.5;
    let taps = RenderTaps {
        path_cache: Some(cached()),
        ..RenderTaps::default()
    };
    let (_, notes) = render(&scene, 8, 4, taps);
    let reason = ProgressNote::new(PathCacheOff::ScatteringMedium.message()).into_text();
    assert!(notes.contains(&reason), "{notes:?}");
}

#[test]
fn cached_cpu_partitions_are_identical_with_a_refused_helper() {
    use crate::harness_support::refuse_next_thread;

    let scene = sapphire();
    let normal = Scratch::new("parts-normal");
    let fallback = Scratch::new("parts-fallback");
    let (normal, notes) = render(&scene, 16, 64, kept_in(&normal));
    assert!(notes.iter().any(|note| note.starts_with("Path cache: ")));
    let fault = refuse_next_thread("export-cache-parts");
    let (fallback, notes) = render(&scene, 16, 64, kept_in(&fallback));
    assert!(notes.iter().any(|note| note.starts_with("Path cache: ")));
    let _ = fault.withdraw();

    assert_eq!(normal.samples_per_pixel, fallback.samples_per_pixel);
    let bits = |pixel: Vec3| pixel.to_array().map(f32::to_bits);
    assert!(
        normal.accum.iter().copied().map(bits).eq(fallback.accum.iter().copied().map(bits))
    );
}

#[test]
fn a_cached_cpu_render_has_the_uncached_mean() {
    let scene = sapphire();
    let size = 16;
    let (plain, _) = render(&scene, size, 256, RenderTaps::default());
    let scratch = Scratch::new("mean");
    let taps = kept_in(&scratch);
    let (shaded, notes) = render(&scene, size, 64, taps);
    assert!(
        notes.iter().any(|note| note.starts_with("Path cache: ")),
        "the size line is one progress note, got {notes:?}"
    );
    assert!(
        shaded.accum.iter().all(|pixel| pixel.is_finite()),
        "finite sums"
    );
    let (want, got) = (
        central_mean(&plain, size, 8),
        central_mean(&shaded, size, 8),
    );
    assert!(want > 0.0, "the stone has light");
    assert!(
        (got - want).abs() <= 0.08 * want,
        "cached mean {got} against the traced mean {want}"
    );
}

/// A memory limit below the real cache stops the build; the export finishes, says so once,
/// traces the pixels of the tiles it did not build, and shows the uncached picture.
#[test]
fn an_export_cache_cut_short_by_its_memory_limit_shows_the_uncached_picture() {
    let scene = sapphire();
    let size = 32;
    let (plain, _) = render(&scene, size, 256, RenderTaps::default());
    let scratch = Scratch::new("limited");
    let taps = RenderTaps {
        cache_memory_cap_bytes: Some(1),
        ..kept_in(&scratch)
    };
    let (shaded, notes) = render(&scene, size, 64, taps);
    assert_eq!(
        notes
            .iter()
            .filter(|note| {
                note.as_str() == ProgressNote::new(super::cache_run::LIMIT_NOTE).as_str()
            })
            .count(),
        1,
        "the limit is said once: {notes:?}"
    );
    assert!(shaded.accum.iter().all(|pixel| pixel.is_finite()));
    let (want, got) = (
        central_mean(&plain, size, 16),
        central_mean(&shaded, size, 16),
    );
    assert!(want > 0.0, "the stone has light");
    assert!(
        (got - want).abs() <= 0.08 * want,
        "limited-cache mean {got} against the traced mean {want}"
    );
}

#[test]
fn a_cached_adaptive_render_is_deterministic_and_says_the_size() {
    let scene = sapphire();
    let settings = AdaptiveSettings {
        target_noise: 0.5,
        metric: NoiseMetric::RelativeLstar,
        min_spp: 16,
        max_spp: 64,
        pass_spp: 8,
        tile: 8,
    };
    let (scratch_a, scratch_b) = (Scratch::new("adaptive-a"), Scratch::new("adaptive-b"));
    let taps = |scratch: &Scratch| RenderTaps {
        adaptive: Some(settings),
        ..kept_in(scratch)
    };
    let (first, notes) = render(&scene, 24, 64, taps(&scratch_a));
    let (second, _) = render(&scene, 24, 64, taps(&scratch_b));
    assert_eq!(first.accum, second.accum, "same inputs, same bytes");
    let stats = first.adaptive.as_ref().expect("adaptive statistics");
    assert!(stats.counts.iter().all(|count| (16..=64).contains(count)));
    assert!(
        notes.iter().any(|note| note.starts_with("Path cache: ")),
        "{notes:?}"
    );
}

#[test]
fn a_refused_cache_writer_is_told_and_the_render_goes_on() {
    use crate::harness_support::refuse_next_thread;

    let scratch = Scratch::new("refused-writer");
    let scene = sapphire();
    let fault = refuse_next_thread("path-cache-write");
    let (rendered, notes) = render(&scene, 16, 16, kept_in(&scratch));
    assert!(fault.reached());
    assert_eq!(rendered.samples_per_pixel, 16);
    let refused = "The path cache is not kept: the worker thread could not be created (refused by the UI harness).";
    assert_eq!(notes.iter().filter(|note| note.as_str() == refused).count(), 1, "{notes:?}");

    let (rebuilt, notes) = render(&scene, 16, 16, kept_in(&scratch));
    assert!(!notes.iter().any(|note| note.ends_with("loaded from disk.")), "{notes:?}");
    assert_eq!(rendered.accum, rebuilt.accum);
    let MetaRead::Ok(meta) = read_meta_checked(&scratch.key_folder()) else {
        panic!("the next writer must leave readable metadata");
    };
    assert!(meta.complete);
}

#[test]
fn a_kept_cache_is_loaded_by_the_next_render_and_gives_the_same_image() {
    let scratch = Scratch::new("kept");
    let scene = sapphire();
    let (first, first_notes) = render(&scene, 16, 32, kept_in(&scratch));
    assert!(
        first_notes
            .iter()
            .any(|note| note.starts_with("Path cache: ")
                && note.ends_with("It is being kept for re-renders.")),
        "{first_notes:?}"
    );
    let folder = scratch.key_folder();
    let MetaRead::Ok(meta) = read_meta_checked(&folder) else {
        panic!("the meta is readable");
    };
    assert!(meta.complete, "the writer finished the folder");
    assert!(meta.tile_count > 0 && meta.size_bytes > 0, "{meta:?}");

    let (second, second_notes) = render(&scene, 16, 32, kept_in(&scratch));
    assert!(
        second_notes
            .iter()
            .any(|note| note.ends_with("loaded from disk.")),
        "no tile is built the second time: {second_notes:?}"
    );
    assert_eq!(
        first.accum, second.accum,
        "the loaded cache shades the same"
    );
}

#[test]
fn a_corrupt_chunk_is_rebuilt_without_an_error() {
    let scratch = Scratch::new("corrupt");
    let scene = sapphire();
    let (first, _) = render(&scene, 16, 16, kept_in(&scratch));
    let folder = scratch.key_folder();
    let tiles = folder.join("tiles");
    let chunk = std::fs::read_dir(&tiles)
        .expect("the tiles folder reads")
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .min()
        .expect("a chunk was written");
    let mut bytes = std::fs::read(&chunk).expect("the chunk reads");
    let last = bytes.len() - 1;
    bytes[last] ^= 0x5A;
    std::fs::write(&chunk, bytes).expect("the chunk is damaged");

    let (second, notes) = render(&scene, 16, 16, kept_in(&scratch));
    assert!(
        notes.iter().all(|note| !note.contains("loaded from disk")),
        "a damaged cache is not loaded: {notes:?}"
    );
    assert!(
        notes
            .iter()
            .any(|note| note.ends_with("It is being kept for re-renders.")),
        "it is built again and kept: {notes:?}"
    );
    assert_eq!(
        first.accum, second.accum,
        "the rebuilt tiles shade the same"
    );
    // And the rebuilt folder is whole again.
    let (_, third_notes) = render(&scene, 16, 16, kept_in(&scratch));
    assert!(
        third_notes
            .iter()
            .any(|note| note.ends_with("loaded from disk.")),
        "{third_notes:?}"
    );
}

#[test]
fn the_memory_numbers_read_from_text() {
    assert_eq!(gigabytes("12"), Some(12 * GIB));
    assert_eq!(gigabytes(" 0.5 "), Some(GIB / 2));
    assert_eq!(gigabytes("-1"), None);
    assert_eq!(gigabytes("many"), None);
    assert_eq!(gigabytes("inf"), None);

    let text = "MemTotal:       65843812 kB\nMemFree:         1234 kB\n\
                MemAvailable:   40000000 kB\nBuffers: 1 kB\n";
    assert_eq!(meminfo_available(text), Some(40_000_000 * 1024));
    assert_eq!(meminfo_available("MemTotal: 1 kB\n"), None);
    assert_eq!(meminfo_available("MemAvailable: lots kB\n"), None);
}

/// R6 open point: no assumed RAM. A Windows status with a zero or an impossible figure is not
/// believed, and the file holds no assumed figure.
#[test]
fn available_ram_comes_from_the_system_and_is_unknown_where_it_cannot_be_read() {
    assert_eq!(windows_available(8 * GIB, 16 * GIB), Some(8 * GIB));
    assert_eq!(windows_available(0, 16 * GIB), None);
    assert_eq!(windows_available(32 * GIB, 16 * GIB), None);
    assert_eq!(windows_available(u64::MAX, u64::MAX), Some(u64::MAX));

    if std::env::var(RAM_ENV).is_err() {
        let hints = memory_hints();
        #[cfg(any(target_os = "linux", target_os = "android"))]
        {
            let read = std::fs::read_to_string("/proc/meminfo")
                .ok()
                .and_then(|text| meminfo_available(&text))
                .expect("this system reports MemAvailable");
            let figure = hints.ram_available.expect("the figure is read");
            let (low, high) = (figure.min(read), figure.max(read));
            assert!(
                u128::from(high) * 4 <= u128::from(low) * 5,
                "{figure} against {read}"
            );
        }
        #[cfg(windows)]
        assert!(
            hints.ram_available.is_some_and(|x| x > 0),
            "Windows reports free physical memory"
        );
        #[cfg(target_os = "macos")]
        assert!(
            hints.ram_available.is_some_and(|x| x > 0),
            "macOS reports its free pages"
        );
        #[cfg(not(any(
            target_os = "linux",
            target_os = "android",
            target_os = "macos",
            windows
        )))]
        assert_eq!(hints.ram_available, None);
    }

    let source = include_str!("path_cache_memory.rs");
    let production = source.split("#[cfg(test)]").next().unwrap_or(source);
    assert!(!production.contains("ASSUMED_RAM"));
}

/// The sums of a render are sums of finite, non-negative XYZ.
#[test]
fn a_cached_render_never_yields_a_negative_or_nan_pixel() {
    let scene = sapphire();
    let scratch = Scratch::new("finite");
    let taps = kept_in(&scratch);
    let (shaded, _) = render(&scene, 12, 16, taps);
    for pixel in &shaded.accum {
        assert!(pixel.is_finite() && pixel.min_element() >= 0.0, "{pixel:?}");
    }
    assert!(shaded.accum.iter().any(|pixel| *pixel != Vec3::ZERO));
}

/// A render that asks for the cache without keeping it is traced as without the cache, and says
/// why once: a cache only pays for a view that is kept and rendered again.
#[test]
fn a_render_that_does_not_keep_its_cache_is_traced_and_says_why() {
    let scene = sapphire();
    let taps = RenderTaps {
        path_cache: Some(cached()),
        ..RenderTaps::default()
    };
    let (shaded, notes) = render(&scene, 16, 4, taps);
    assert_eq!(
        notes
            .iter()
            .filter(|note| note.as_str() == ProgressNote::new(ONE_SHOT_NOTE).as_str())
            .count(),
        1,
        "{notes:?}"
    );
    let (plain, _) = render(&scene, 16, 4, RenderTaps::default());
    assert_eq!(
        shaded.accum, plain.accum,
        "a refused cache leaves the render as it was"
    );
}

#[test]
fn a_sweep_is_told_once_that_its_cache_is_not_kept() {
    let scene = sapphire();
    let mut carry = AccumulationCarry::with_taps(RenderTaps {
        path_cache: Some(cached()),
        ..RenderTaps::default()
    });
    let cancel = AtomicBool::new(false);
    let calls = [(0.3, 0.2), (0.4, 0.2)].map(|pose| {
        let mut notes: Vec<String> = Vec::new();
        let outcome = render_accumulation(
            RenderSetup {
                scene: &scene,
                pose,
                params: params(&scene, 16, 4),
                gpu: &GpuBackend::disabled(),
                local_compute: LocalComputeTarget::Cpu,
            },
            ComputeTarget::LocalOnly,
            None,
            &mut carry,
            &cancel,
            |progress: ExportProgress| notes.extend(progress.into_note()),
        );
        assert!(matches!(outcome, AccumulationOutcome::Completed(_)));
        notes
    });
    assert_eq!(
        calls,
        [
            vec![ProgressNote::new(ONE_SHOT_NOTE).into_text()],
            Vec::new()
        ]
    );
}

#[test]
fn an_unusable_material_fails_with_that_sentence_also_with_the_path_cache() {
    let mut scene = sapphire();
    // No stone-shadow stage, which is reported before the material is prepared.
    scene.set_tray_options(false, 0.0);
    scene.material = scene.material.with_scattering(0.5, f32::NAN);
    let scratch = Scratch::new("unusable");
    let mut reports = 0;
    let outcome = render_accumulation(
        RenderSetup {
            scene: &scene,
            pose: (0.3, 0.2),
            params: params(&scene, 16, 4),
            gpu: &GpuBackend::disabled(),
            local_compute: LocalComputeTarget::Cpu,
        },
        ComputeTarget::LocalOnly,
        None,
        &mut AccumulationCarry::with_taps(kept_in(&scratch)),
        &AtomicBool::new(false),
        |_| reports += 1,
    );
    let AccumulationOutcome::Failed(message) = outcome else {
        panic!("the material is refused");
    };
    assert!(message.starts_with("The material \""), "{message}");
    assert!(message.contains("\" cannot be rendered: "), "{message}");
    assert!(message.ends_with("|g| < 1."), "{message}");
    assert_eq!(reports, 0);
    let entries = std::fs::read_dir(scratch.path()).expect("the folder reads");
    assert_eq!(entries.count(), 0);
}

/// A frame that cannot hand out a tile (the byte budget is spent) leaves no folder
/// behind: the writer drops the unfinished one instead of leaving it for the next load.
#[test]
fn a_missing_tile_drops_the_cache_folder() {
    use super::cache_run::{Kept, Persist, write_tiles};
    use pleochroma::renderer::{
        accel::CacheCompression,
        path_cache::{BuildSettings, CacheKey, CacheKeyInputs, CacheMeta, KeyFolder},
    };
    let scratch = Scratch::new("missing-tile");
    let key = CacheKey::from_bytes([7; 16]);
    let material = pleochroma::optics::materials::GemMaterial::diamond();
    let camera = pleochroma::optics::raytracer::Camera::new(0.35, 0.28, 5.0, 18.0)
        .expect("a fixed pose is valid");
    let settings = BuildSettings {
        tile: 4,
        k0: 1,
        k_max: 1,
        ..BuildSettings::default()
    };
    let inputs = CacheKeyInputs {
        planes: &[],
        facet_finishes: &[],
        material: &material,
        camera: &camera,
        width: 8,
        height: 8,
        max_bounces: 4,
        settings: &settings,
        optics_tables: pleochroma::optics::tables::OpticsTables::Off,
    };
    let mut meta = CacheMeta::describe(&inputs, &key, CacheCompression::None, 0);
    meta.plane_count = 1;
    meta.material = "Test".to_owned();
    let folder = KeyFolder::create(scratch.path(), &key, meta)
        .unwrap_or_else(|error| panic!("the folder is created: {error}"));
    let dir = KeyFolder::folder_path(scratch.path(), &key);
    assert!(dir.is_dir(), "the writer's folder exists before it writes");
    let persist = Persist::for_test(scratch.path().to_path_buf(), key, folder);
    let kept = write_tiles(4, |_| None, persist, &AtomicBool::new(false));
    assert_eq!(
        kept,
        Kept::No("no part of it fits into the free memory".to_owned())
    );
    assert!(!dir.exists(), "a missing tile drops the folder");
}

/// The parser of the macOS page counts, on every system.
#[test]
fn the_available_memory_of_a_vm_stat_text() {
    let text = "Mach Virtual Memory Statistics: (page size of 16384 bytes)\n\
                Pages free:                               1000.\n\
                Pages active:                            90000.\n\
                Pages inactive:                           2000.\n\
                Pages speculative:                         500.\n\
                Pages wired down:                         7000.\n";
    let without = |name: &str| -> String {
        text.lines()
            .filter(|line| !line.starts_with(name))
            .collect::<Vec<_>>()
            .join("\n")
    };
    assert_eq!(vm_stat_available(text), Some(57_344_000));
    assert_eq!(
        vm_stat_available(&without("Pages speculative:")),
        Some(49_152_000)
    );
    for broken in [
        without("Pages free:"),
        without("Pages inactive:"),
        text.replace(" (page size of 16384 bytes)", ""),
        text.replace("1000.", "lots"),
        text.replace("500.", "lots"),
        String::new(),
    ] {
        assert_eq!(vm_stat_available(&broken), None, "{broken:?}");
    }
    assert_eq!(
        vm_stat_available(&text.replace("1000.", "18446744073709551615.")),
        Some(u64::MAX)
    );
}

mod partial;

/// An export whose memory cap is below its kept cache loads only the part the
/// cap admits, says so, and shows the uncached picture; without the cap the same folder loads
/// whole.
#[test]
fn a_capped_export_loads_a_primed_cache_only_up_to_the_cap() {
    let scene = sapphire();
    let size = 32;
    let (plain, _) = render(&scene, size, 256, RenderTaps::default());
    let scratch = Scratch::new("primed-capped");
    let _ = render(&scene, size, 16, kept_in(&scratch));
    let taps = RenderTaps {
        cache_memory_cap_bytes: Some(1),
        ..kept_in(&scratch)
    };
    let (shaded, notes) = render(&scene, size, 64, taps);
    assert!(
        notes
            .iter()
            .any(|note| note.contains("loaded from disk in part")),
        "{notes:?}"
    );
    assert_eq!(
        notes
            .iter()
            .filter(|note| note.contains(super::cache_run::LIMIT_NOTE))
            .count(),
        1,
        "{notes:?}"
    );
    let (want, got) = (
        central_mean(&plain, size, 16),
        central_mean(&shaded, size, 16),
    );
    assert!(
        (got - want).abs() <= 0.08 * want,
        "capped mean {got} against the traced mean {want}"
    );
    let (_, whole_notes) = render(&scene, size, 16, kept_in(&scratch));
    assert!(
        whole_notes
            .iter()
            .any(|note| note.ends_with("loaded from disk.")),
        "{whole_notes:?}"
    );
}
