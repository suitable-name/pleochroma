//! A Path-Traced kernel is built, persisted and loaded again through the pipeline cache folder.
//!
//! This is its own test binary because the cache folder is process-wide and the first call
//! wins (`pipeline_cache::set_pipeline_cache_dir`). Run it by hand on a machine with a GPU:
//! `cargo test -p pleochroma --features gpu --test pipeline_cache_ew -- --ignored`.
#![cfg(all(feature = "gpu", not(target_arch = "wasm32")))]

use glam::Vec3;
use pleochroma::{
    geometry::cuts::StandardGemCuts,
    optics::{
        materials::GemMaterial,
        raytracer::{Camera, LightingPreset},
    },
    renderer::{
        frame_scene::FrameScene,
        gpu::{
            GpuContext,
            event_wavefront::{EventWavefrontRenderer, EwKernel},
            pipeline_cache,
        },
    },
};

fn render_frame(renderer: &mut EventWavefrontRenderer) -> [Vec3; 16] {
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("fixed camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::by_name("Spinel").expect("Spinel is built in");
    let scene = FrameScene {
        camera: &camera,
        width: 4,
        height: 4,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 2,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
    };
    let mut accum = [Vec3::ZERO; 16];
    let actual = pollster::block_on(renderer.accumulate_observed(&scene, &[], 0, 1, &mut accum))
        .expect("validated event wavefront frame");
    assert_eq!(actual.tuples, 16, "every sample reached event wavefront");
    assert!(
        renderer
            .compiled_pipelines()
            .any(|(kernel, _)| kernel == EwKernel::Generate)
    );
    assert!(accum.iter().all(|xyz| xyz.is_finite()));
    assert!(accum.iter().any(|xyz| xyz.max_element() > 0.0));
    accum
}

/// The shard files stored for one adapter, `*.bin` under its folder.
fn shard_files(adapter_dir: &std::path::Path) -> usize {
    std::fs::read_dir(adapter_dir).map_or(0, |entries| {
        entries
            .filter_map(Result::ok)
            .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "bin"))
            .count()
    })
}

/// The folder that holds the cache folder, removed when the test ends, passed or not.
struct TempCacheDir(std::path::PathBuf);

impl Drop for TempCacheDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The layout folder the cache keeps under its root: the one directory in it, so the test does
/// not repeat the library's layout name.
fn layout_dir(root: &std::path::Path) -> Option<std::path::PathBuf> {
    let mut folders = std::fs::read_dir(root)
        .ok()?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.is_dir());
    let first = folders.next()?;
    folders.next().is_none().then_some(first)
}

/// A skip that `PLEOCHROMA_REQUIRE_GPU=1` turns into a failure, so a machine that must have a
/// GPU never reports a green run for a test that did nothing. The same rule for every skip here.
fn skip_or_fail(reason: &str) {
    assert!(
        !std::env::var("PLEOCHROMA_REQUIRE_GPU").is_ok_and(|value| value == "1"),
        "PLEOCHROMA_REQUIRE_GPU=1 but the test would skip: {reason}"
    );
    pleochroma_vault::test_designs::report_skip(&format!("pipeline_cache_ew: {reason}"));
}

/// The drop guard removes the folder, and the layout folder is found by being the one
/// directory under the root (no copy of the library's layout name).
#[test]
fn temp_cache_dir_guard_removes_the_folder_and_layout_dir_finds_the_single_layout_folder() {
    let root = std::env::temp_dir().join(format!(
        "pleochroma-pipeline-cache-ew-guard-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    let guard = TempCacheDir(root.clone());
    std::fs::create_dir_all(root.join("layout-x")).expect("the folder is creatable");
    assert_eq!(layout_dir(&root), Some(root.join("layout-x")));
    std::fs::create_dir_all(root.join("layout-y")).expect("the folder is creatable");
    assert_eq!(
        layout_dir(&root),
        None,
        "two folders are ambiguous, not a layout"
    );
    drop(guard);
    assert!(!root.exists(), "the guard removes the folder on drop");
}

#[test]
#[ignore = "needs a GPU"]
fn a_path_traced_kernel_is_persisted_and_loaded_again() {
    let dir = std::env::temp_dir().join(format!(
        "pleochroma-pipeline-cache-ew-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let _cleanup = TempCacheDir(dir.clone());
    assert!(
        pipeline_cache::set_pipeline_cache_dir(dir.clone()),
        "this binary must be the first to set a cache folder"
    );

    let ctx = match GpuContext::acquire() {
        Ok(ctx) => ctx,
        Err(error) => {
            skip_or_fail(&format!("no GPU device ({error:?})"));
            return;
        }
    };
    if !ctx
        .device
        .features()
        .contains(wgpu::Features::PIPELINE_CACHE)
    {
        skip_or_fail("the device does not offer PIPELINE_CACHE");
        return;
    }
    let info = ctx.adapter.get_info();
    let Some(key) = wgpu::util::pipeline_cache_key(&info) else {
        skip_or_fail("the adapter has no pipeline cache key");
        return;
    };

    // First start: the frame's transport and reduction kernels compile and are saved.
    let fresh_before = pipeline_cache::fresh_compiles_on_this_thread();
    let mut renderer = EventWavefrontRenderer::new(ctx);
    let cold_frame = render_frame(&mut renderer);
    assert!(
        pipeline_cache::fresh_compiles_on_this_thread() > fresh_before,
        "the first start compiles from source"
    );
    let layout = layout_dir(&dir).expect("the cache keeps one layout folder under its root");
    let adapter_dir = layout.join(key);
    assert!(
        shard_files(&adapter_dir) >= 2,
        "the reduce kernel and the generate kernel each stored a shard in {adapter_dir:?}"
    );
    drop(renderer);

    // Second start, on a fresh device: the blobs load ("blob loaded: n bytes") and the same
    // kernels build without a fresh compile.
    let ctx = match GpuContext::acquire() {
        Ok(ctx) => ctx,
        Err(error) => {
            skip_or_fail(&format!("no second GPU device ({error:?})"));
            return;
        }
    };
    let fresh_before = pipeline_cache::fresh_compiles_on_this_thread();
    let mut renderer = EventWavefrontRenderer::new(ctx);
    let warm_frame = render_frame(&mut renderer);
    assert_eq!(warm_frame, cold_frame);
    assert_eq!(
        pipeline_cache::fresh_compiles_on_this_thread(),
        fresh_before,
        "the second start loads every shard instead of compiling"
    );
    drop(renderer);
}
