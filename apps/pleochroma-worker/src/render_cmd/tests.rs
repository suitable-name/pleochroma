use super::*;
use crate::test_support::log_capture::captured;
use crate::test_support::{TempDir, hdr_scene, scene};
use std::{path::PathBuf, sync::atomic::Ordering};

/// Fails if the command line stays silent about a picture that lost light,
/// or speaks about a clean one.
#[test]
fn a_render_that_lost_light_gets_a_note_line() {
    let mut failures = pleochroma::optics::raytracer::FieldSolveFailures::NONE;
    failures.record(3);
    let mut lost = FrameSolveReport::default();
    assert_eq!(solve_line(&lost), None);
    lost.record(5, failures);
    lost.record(9, failures);
    assert_eq!(
        solve_line(&lost).as_deref(),
        Some("note: 2 pixel(s) are missing light because a crystal boundary solve failed")
    );
}

const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
const GPU_READBACK: &str = "Worker GPU readback complete:";

/// Writes `scene` as `scene.json` in `dir` and returns the path.
fn write_scene_json(dir: &TempDir, scene: &SceneState) -> PathBuf {
    let path = dir.join("scene.json");
    std::fs::write(&path, serde_json::to_string(scene).unwrap()).unwrap();
    path
}

/// An 8x8, 4 samples, CPU-only command for `scene_path` writing to `out`.
fn cpu_args(scene_path: PathBuf, out: PathBuf) -> RenderArgs {
    RenderArgs {
        engine: None,
        scene: scene_path,
        out,
        width: 8,
        height: 8,
        samples: 4,
        threads: 2,
        // Forcing CPU keeps this deterministic regardless of the `gpu` feature; see the
        // `_via_gpu` counterpart below.
        compute_mode: ComputeMode::OnlyCpu,
    }
}

/// A picture of a stone is not one flat color. An all-black or all-background result
/// (a trace that wrote nothing, or a lost buffer) has a single distinct pixel and fails here;
/// the size alone could not tell.
fn assert_shows_a_stone(img: &image::DynamicImage) {
    let rgba = img.to_rgba8();
    let first = rgba.pixels().next().copied();
    assert!(
        rgba.pixels().any(|pixel| Some(*pixel) != first),
        "the picture has a single color: no stone was drawn"
    );
}

fn entries(dir: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// The log line names the GPU kernel only where a GPU can be used: not with `--only-cpu`,
/// and not in a build without the `gpu` feature.
#[test]
fn the_ray_traced_log_line_names_the_gpu_only_where_one_is_used() {
    let with_gpu = ray_backend_description(true, ComputeMode::Hybrid, 4);
    assert!(with_gpu.contains("GPU kernel"), "{with_gpu}");
    assert!(ray_backend_description(true, ComputeMode::OnlyGpu, 4).contains("GPU kernel"));
    for text in [
        ray_backend_description(true, ComputeMode::OnlyCpu, 4),
        ray_backend_description(false, ComputeMode::Hybrid, 4),
        ray_backend_description(false, ComputeMode::OnlyGpu, 4),
    ] {
        assert!(!text.contains("GPU"), "{text}");
        assert!(text.contains("4 threads"), "{text}");
    }
}

/// Every scene of these tests comes from the one shared helper, so a new scene field
/// is added in one place.
#[test]
fn the_render_tests_write_no_scene_literal_of_their_own() {
    let source = include_str!("tests.rs");
    assert!(source.contains("use crate::test_support::{TempDir, hdr_scene, scene};"));
    assert!(!source.contains(concat!("SceneState ", "{")));
    assert!(!source.contains(concat!("SceneState::", "default")));
}

/// The log line of a real run asks the build whether there is a GPU kernel.
#[test]
fn the_log_line_of_a_ray_traced_run_follows_the_build() {
    let mut traced = scene(8, 8);
    traced.engine.engine = pleochroma::renderer::engine::RenderEngine::RayTraced;
    let mut args = cpu_args(PathBuf::from("s.json"), PathBuf::from("o.png"));
    args.compute_mode = ComputeMode::Hybrid;
    let line = backend_description(&args, &traced, &GpuBackend::disabled(), 4);
    assert_eq!(line.contains("GPU"), cfg!(feature = "gpu"), "{line}");
}

/// `--engine` is a two-variant type, and each variant picks its own engine of the scene.
#[test]
fn each_engine_choice_selects_its_own_engine_of_the_scene() {
    use pleochroma::renderer::engine::RenderEngine;
    let dir = TempDir::new("render-engine");
    let scene_path = write_scene_json(&dir, &scene(8, 8));
    for (choice, expected) in [
        (EngineChoice::Path, RenderEngine::PathTraced),
        (EngineChoice::Ray, RenderEngine::RayTraced),
    ] {
        let mut args = cpu_args(scene_path.clone(), dir.join("never.png"));
        args.engine = Some(choice);
        // The Ray-Traced engine takes 1, 4, 8 or 16 taps; 4 is what `cpu_args` asks for.
        let loaded = load_scene(&args).unwrap();
        assert_eq!(loaded.engine.engine, expected, "{choice:?}");
    }
}

#[test]
fn validate_render_params_rejects_zero_and_negative() {
    // "negative" is rejected one layer up, at CLI parsing (u32 can't hold one).
    assert!(validate_render_params(0, 1080, 64).is_err());
    assert!(validate_render_params(1920, 0, 64).is_err());
    assert!(validate_render_params(1920, 1080, 0).is_err());
}

#[test]
fn validate_render_params_rejects_absurd_dimensions() {
    let err = validate_render_params(100_000, 100_000, 64).unwrap_err();
    assert!(err.contains("exceeds the maximum"), "{err}");
}

#[test]
fn validate_render_params_rejects_absurd_sample_counts() {
    let err = validate_render_params(1920, 1080, 50_000_000).unwrap_err();
    assert!(err.contains("--samples"), "{err}");
}

#[test]
fn validate_render_params_accepts_sensible_values() {
    assert!(validate_render_params(3840, 2160, 4096).is_ok());
    assert!(validate_render_params(8, 8, 4).is_ok());
}

/// A `scene.json` without `surface_glare` loads as the unscaled `1.0`, and a written
/// value survives the round trip.
#[test]
fn a_scene_json_without_surface_glare_loads_as_unscaled() {
    let dir = TempDir::new("render-glare");
    let text = std::fs::read_to_string(write_scene_json(&dir, &scene(999, 999))).unwrap();
    let mut value: serde_json::Value = serde_json::from_str(&text).unwrap();
    let object = value.as_object_mut().unwrap();
    assert!(object.remove("surface_glare").is_some());
    let loaded: SceneState = serde_json::from_value(value.clone()).unwrap();
    assert_eq!(loaded.surface_glare.to_bits(), 1.0f32.to_bits());

    value["surface_glare"] = serde_json::json!(0.25);
    let loaded: SceneState = serde_json::from_value(value).unwrap();
    assert_eq!(loaded.surface_glare.to_bits(), 0.25f32.to_bits());
}

/// A `scene.json` without `head_shadow_deg` loads with the 16 degree default, and a
/// written value survives.
#[test]
fn a_scene_json_without_head_shadow_loads_as_sixteen_degrees() {
    let dir = TempDir::new("render-head-shadow");
    let text = std::fs::read_to_string(write_scene_json(&dir, &scene(999, 999))).unwrap();
    let mut value: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert!(
        value
            .as_object_mut()
            .unwrap()
            .remove("head_shadow_deg")
            .is_some()
    );
    let loaded: SceneState = serde_json::from_value(value.clone()).unwrap();
    assert_eq!(loaded.head_shadow_deg.to_bits(), 16.0f32.to_bits());

    value["head_shadow_deg"] = serde_json::json!(0.0);
    let loaded: SceneState = serde_json::from_value(value).unwrap();
    assert_eq!(loaded.head_shadow_deg.to_bits(), 0.0f32.to_bits());
}

/// End-to-end smoke test: a real tiny scene file through the real `run` path (JSON
/// loading, validation, tracing, tone-mapping, PNG encoding), nothing mocked. The scene file
/// says 999 x 999; `--width`/`--height` win.
#[test]
fn run_produces_a_png_of_the_requested_dimensions() {
    let dir = TempDir::new("render-run");
    let scene_path = write_scene_json(&dir, &scene(999, 999));
    let out_path = dir.join("render.png");

    let (result, log) = captured(|| run(&cpu_args(scene_path, out_path.clone())));
    result.unwrap();
    assert!(!log.contains(GPU_READBACK), "{log}");

    let img = image::open(&out_path).expect("render must produce a valid, readable PNG");
    assert_eq!(img.width(), 8);
    assert_eq!(img.height(), 8);
    assert_shows_a_stone(&img);
    assert!(
        !entries(dir.path())
            .iter()
            .any(|name| name.ends_with(".partial")),
        "no temporary file is left after the render"
    );
}

/// `--out result` (no extension) must not trace for the whole render and then fail
/// because the image library picked the format from the extension; the file is now always a PNG.
#[test]
fn run_writes_a_png_to_an_output_name_without_an_extension() {
    let dir = TempDir::new("render-no-extension");
    let scene_path = write_scene_json(&dir, &scene(8, 8));
    let out_path = dir.join("result");

    run(&cpu_args(scene_path, out_path.clone())).unwrap();

    assert!(std::fs::read(&out_path).unwrap().starts_with(PNG_SIGNATURE));
}

/// An `--out` name with another extension is refused before anything is read or
/// traced (this is the path the window's Tools page takes, which does not parse a command line).
#[test]
fn run_refuses_an_output_name_with_an_extension_other_than_png() {
    let dir = TempDir::new("render-jpg");
    let scene_path = write_scene_json(&dir, &scene(8, 8));
    let out_path = dir.join("picture.jpg");

    let err = run(&cpu_args(scene_path, out_path.clone())).unwrap_err();

    assert!(err.contains(".png"), "{err}");
    assert!(!out_path.exists());
}

/// An output that cannot be written is found before the trace starts. The cancel flag
/// is already set, so a trace that was reached would answer `CANCELLED`; the answer is the
/// output error instead.
#[test]
fn an_unwritable_output_is_found_before_the_trace_starts() {
    let dir = TempDir::new("render-unwritable");
    let scene_path = write_scene_json(&dir, &scene(8, 8));
    let blocker = dir.join("blocker");
    std::fs::write(&blocker, b"a file, not a folder").unwrap();
    let args = cpu_args(scene_path, blocker.join("render.png"));
    let cancel = AtomicBool::new(true);

    let err = run_with_flag(&args, &cancel).unwrap_err();

    assert!(err.contains("could not create output directory"), "{err}");
    assert_ne!(err, CANCELLED);
}

/// A cancelled render leaves neither a picture nor a temporary file, and keeps a
/// picture that was already at the output path.
#[test]
fn a_cancelled_render_leaves_no_file_and_keeps_an_earlier_picture() {
    let dir = TempDir::new("render-cancelled");
    let scene_path = write_scene_json(&dir, &scene(8, 8));
    let out_dir = dir.create_dir("out");
    let out_path = out_dir.join("render.png");
    std::fs::write(&out_path, b"earlier picture").unwrap();
    let cancel = AtomicBool::new(true);

    let (result, log) =
        captured(|| run_cancellable(&cpu_args(scene_path, out_path.clone()), &cancel));
    let err = result.unwrap_err();
    assert!(!log.contains(GPU_READBACK), "{log}");

    assert_eq!(err, CANCELLED);
    assert!(cancel.load(Ordering::Relaxed));
    assert_eq!(std::fs::read(&out_path).unwrap(), b"earlier picture");
    assert_eq!(entries(&out_dir), ["render.png"]);
}

#[test]
fn run_rejects_a_missing_scene_file() {
    let dir = TempDir::new("render-missing");
    let args = cpu_args(
        PathBuf::from("this/path/does/not/exist.json"),
        dir.join("never.png"),
    );
    assert!(run(&args).is_err());
    assert!(!dir.join("never.png").exists());
}

/// `render` refuses an HDR scene with a clear error instead of panicking deep
/// inside the tracer: the CLI has no network path to fetch the map's bytes.
#[test]
fn run_rejects_an_hdr_scene_clearly() {
    let dir = TempDir::new("render-hdr");
    let scene = hdr_scene(b"a map the command line cannot supply", (512, 256), (8, 8));
    let scene_path = write_scene_json(&dir, &scene);

    let err = run(&cpu_args(scene_path, dir.join("never.png"))).unwrap_err();

    assert!(err.contains("HDR"), "{err}");
    assert!(err.contains("no way to supply"), "{err}");
}

#[test]
fn run_rejects_a_scene_with_a_degenerate_normal() {
    // A zero-length normal is finite and round-trips through JSON fine (unlike
    // NaN/Infinity, which serde_json can't represent), so it exercises
    // `validate::validate_scene`'s degenerate-normal check specifically.
    let dir = TempDir::new("render-badscene");
    let mut scene = scene(8, 8);
    scene.planes[0].normal = [0.0, 0.0, 0.0];
    let scene_path = write_scene_json(&dir, &scene);

    let err = run(&cpu_args(scene_path, dir.join("never.png"))).unwrap_err();

    assert!(err.contains("degenerate"), "{err}");
}

/// The Ray-Traced notice reaches this front end: the line standard error gets before the
/// trace is `note:` and the sentence, for a Ray-Traced silky sapphire only.
#[test]
fn every_front_end_reports_what_ray_traced_leaves_out() {
    use pleochroma::{
        optics::{
            inclusions::spec::InclusionSpec, materials::GemMaterial,
            raytracer::surface::SurfaceScene,
        },
        renderer::{
            engine::RenderEngine,
            whitted::{approximation_notice, approximations},
        },
    };
    let mut stone = scene(8, 8);
    stone.material = GemMaterial::sapphire();
    stone.effects.inclusions = Some(InclusionSpec {
        preset: "Fine Silk".to_owned(),
        density: 0.35,
        turn_deg: None,
        sheen: None,
        color: None,
    });
    let sentence = approximation_notice(&approximations(
        &stone.traced_material(),
        &SurfaceScene::IDEAL,
    ))
    .expect("a silky sapphire loses features");
    assert!(sentence.contains("inclusions"), "{sentence}");
    assert!(sentence.contains("double refraction"), "{sentence}");
    stone.engine.engine = RenderEngine::RayTraced;
    assert_eq!(notice_line(&stone), Some(format!("note: {sentence}")));
    stone.engine.engine = RenderEngine::PathTraced;
    assert_eq!(notice_line(&stone), None);
    let mut clear = scene(8, 8);
    clear.engine.engine = RenderEngine::RayTraced;
    assert_eq!(notice_line(&clear), None);
}

#[test]
fn gpu_readback_is_absent_on_a_decline_zero_work_and_refusal() {
    use pleochroma::renderer::engine::RenderEngine;

    let dir = TempDir::new("render-without-gpu-readback");
    let scene_path = write_scene_json(&dir, &scene(8, 8));
    let mut args = cpu_args(scene_path, dir.join("unused.png"));
    args.compute_mode = ComputeMode::OnlyGpu;
    let gpu = GpuBackend::disabled();
    let cancel = AtomicBool::new(false);
    let path = load_scene(&args).unwrap();
    let (trace, fallback) = captured(|| trace_scene(&args, &path, &gpu, &cancel));
    assert_eq!(trace.unwrap().len(), 64);
    assert!(
        fallback.contains("GPU declined, the CPU renders this request"),
        "{fallback}"
    );
    assert!(!fallback.contains(GPU_READBACK), "{fallback}");

    args.samples = 0;
    for engine in [RenderEngine::PathTraced, RenderEngine::RayTraced] {
        let mut stone = path.clone();
        stone.engine.engine = engine;
        stone.engine.ray.aa_taps = 4;
        let (empty, log) = captured(|| trace_scene(&args, &stone, &gpu, &cancel));
        assert!(empty.unwrap().iter().all(|pixel| *pixel == glam::Vec3::ZERO));
        assert!(!log.contains(GPU_READBACK), "{log}");
    }

    args.engine = Some(EngineChoice::Ray);
    args.samples = 3;
    let (refused, log) = captured(|| run(&args));
    assert!(refused.unwrap_err().contains("AA taps"));
    assert!(!log.contains(GPU_READBACK), "{log}");
}

#[cfg(feature = "gpu")]
fn require_completed_gpu_readback(engine: EngineChoice, name: &str) {
    use crate::test_support::adapter::require_gpu;

    let (label, gpu, adapter) = match engine {
        EngineChoice::Path => {
            let backend = GpuBackend::acquire();
            let adapter = backend.adapter_label();
            ("path", backend, adapter)
        }
        EngineChoice::Ray => (
            "ray",
            GpuBackend::disabled(),
            render_core::whitted::test_adapter_label(),
        ),
    };
    if !require_gpu(adapter.is_some(), name) {
        return;
    }
    let adapter = adapter.expect("the hardware test acquired a GPU adapter");
    eprintln!("{name}: {adapter}");
    let dir = TempDir::new(name);
    let scene_path = write_scene_json(&dir, &scene(8, 8));
    let mut args = cpu_args(scene_path, dir.join("unused.png"));
    args.engine = Some(engine);
    args.compute_mode = ComputeMode::OnlyGpu;
    let stone = load_scene(&args).unwrap();
    let cancel = AtomicBool::new(false);
    let (traced, log) = captured(|| trace_scene(&args, &stone, &gpu, &cancel));
    let sums = traced.unwrap();
    assert_eq!(sums.len(), 64);
    assert!(sums.iter().any(|pixel| *pixel != sums[0]));
    let expected = format!("{GPU_READBACK} engine={label} width=8 height=8 first=0 count=4");
    let completed: Vec<_> = log
        .lines()
        .filter(|line| line.contains(GPU_READBACK))
        .collect();
    assert_eq!(completed.len(), 1, "{log}");
    assert!(completed[0].ends_with(&expected), "{log}");
    assert!(!log.contains("the CPU renders"), "{log}");

    cancel.store(true, Ordering::Relaxed);
    let (cancelled, log) = captured(|| trace_scene(&args, &stone, &gpu, &cancel));
    assert_eq!(cancelled.unwrap_err(), CANCELLED);
    assert!(!log.contains(GPU_READBACK), "{log}");
}

#[cfg(feature = "gpu")]
#[test]
fn path_traced_gpu_readback_reports_a_completed_pass() {
    require_completed_gpu_readback(
        EngineChoice::Path,
        "path_traced_gpu_readback_reports_a_completed_pass",
    );
}

#[cfg(feature = "gpu")]
#[test]
fn ray_traced_gpu_readback_reports_a_completed_pass() {
    require_completed_gpu_readback(
        EngineChoice::Ray,
        "ray_traced_gpu_readback_reports_a_completed_pass",
    );
}

/// GPU counterpart to `run_produces_a_png_of_the_requested_dimensions`: with
/// `OnlyGpu`, a usable adapter actually dispatches `GpuFrameRenderer` end to end
/// (diamond is isotropic, so `GemMaterial::gpu_supported()` is true). Falls back to
/// CPU without failing the test on a machine with no usable adapter.
#[cfg(feature = "gpu")]
#[test]
fn run_produces_a_png_of_the_requested_dimensions_via_gpu() {
    let dir = TempDir::new("render-gpu");
    let scene_path = write_scene_json(&dir, &scene(999, 999));
    let out_path = dir.join("render.png");
    let mut args = cpu_args(scene_path, out_path.clone());
    args.compute_mode = ComputeMode::OnlyGpu;

    run(&args).unwrap();

    let img = image::open(&out_path).expect("render must produce a valid, readable PNG");
    assert_eq!(img.width(), 8);
    assert_eq!(img.height(), 8);
    assert_shows_a_stone(&img);
}
