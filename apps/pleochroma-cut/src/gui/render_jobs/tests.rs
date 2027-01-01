//! Tests of the job core: the snapshot round trip, the frozen render settings, the compute
//! choices and the HDR fixtures. The accelerations are in `tests/accel`, the executor in
//! `tests/executor`. Every render is CPU-only and tiny.

use super::{
    convert::{self, StillJobInputs},
    execute::ExecContext,
};
use crate::{
    bridge::{
        export_thread::{
            ExportOutcome, ExportParams, RemoteSelection, SceneSnapshot, StillExport, run_export,
        },
        render_thread::RenderContext,
    },
    gui::tilt::video_export::{metrics, run::VideoExportRequest},
    settings::LocalComputeTarget,
};
use pleochroma::{
    color::ColorSpace,
    optics::{LightingPreset, dispersion::DispersionModel, materials::GemMaterial},
};
use pleochroma_net::{
    messages::hash_hex,
    scene::{HdrEnvironment, SceneEnvironment},
};
use pleochroma_render_jobs::{
    RenderJobFile, codec,
    job::{DesignInfo, HdrSource},
};
use std::{
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

mod accel;
mod executor;
mod scene;
mod video_ownership;

/// A fresh, empty folder for one test.
pub(super) fn test_dir(name: &str) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "pleochroma_render_jobs_{name}_{}_{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn capture(ctx: RenderContext) -> SceneSnapshot {
    let mut snapshot = SceneSnapshot::capture(&Mutex::new(ctx)).expect("the material resolves");
    snapshot.max_bounces = 4;
    snapshot
}

/// A custom Sellmeier material with a frosted girdle and dimmed surface glare: the parts of
/// a scene that a naive conversion would lose.
fn custom_context() -> RenderContext {
    let material = GemMaterial::new_custom_with_dispersion(
        "Custom",
        DispersionModel::Sellmeier1 { b1: 1.4, c1: 0.012 },
        0.0,
        [0.0; 3],
    );
    RenderContext {
        material_override: Some(material),
        switches: crate::bridge::render_thread::PictureSwitches {
            girdle_frosted: true,
            ..Default::default()
        },
        surface_glare: 0.25,
        ..RenderContext::default()
    }
}

fn still_inputs<'a>(
    scene: &'a SceneSnapshot,
    params: ExportParams,
    remote: &'a RemoteSelection,
    output: &'a Path,
) -> StillJobInputs<'a> {
    StillJobInputs {
        scene,
        params,
        color_space: ColorSpace::Srgb,
        remote,
        output,
        label: "Test job".to_string(),
        design: DesignInfo::default(),
        preset_label: String::new(),
        adaptive: None,
        path_cache: None,
    }
}

fn tiny_params() -> ExportParams {
    ExportParams {
        engine: pleochroma::renderer::engine::EngineSpec::default(),
        width: 16,
        height: 16,
        samples_per_pixel: 2,
        max_bounces: 4,
    }
}

fn assert_snapshots_equal(a: &SceneSnapshot, b: &SceneSnapshot) {
    let bits = |label: &str, x: f32, y: f32| {
        assert_eq!(x.to_bits(), y.to_bits(), "{label} differs: {x} vs {y}");
    };
    bits("yaw", a.yaw, b.yaw);
    bits("pitch", a.pitch, b.pitch);
    bits("pan x", a.camera_pan[0], b.camera_pan[0]);
    bits("pan y", a.camera_pan[1], b.camera_pan[1]);
    assert_eq!(a.stone_pose, b.stone_pose);
    bits("distance", a.distance, b.distance);
    bits("light_yaw", a.light_yaw, b.light_yaw);
    bits("light_pitch", a.light_pitch, b.light_pitch);
    bits("exposure", a.exposure, b.exposure);
    bits("backdrop", a.backdrop, b.backdrop);
    bits("surface_glare", a.surface_glare, b.surface_glare);
    assert_eq!(a.max_bounces, b.max_bounces);
    assert_eq!(a.lighting_preset, b.lighting_preset);
    assert_eq!(a.material, b.material);
    // `Debug` prints the shortest text of each float, so equal text means equal bits.
    assert_eq!(format!("{:?}", a.material), format!("{:?}", b.material));
    assert_eq!(a.active_planes, b.active_planes);
    assert_eq!(a.tools, b.tools);
    assert_eq!(a.facet_finishes, b.facet_finishes);
    assert_eq!(*a.fluorescence, *b.fluorescence);
    assert_eq!(a.env_map.is_some(), b.env_map.is_some());
}

pub(super) fn render_png(scene: &SceneSnapshot, path: &Path) -> Vec<u8> {
    render_png_with(scene, path, tiny_params())
}

/// [`render_png`] with the given export parameters (the engine included).
fn render_png_with(scene: &SceneSnapshot, path: &Path, params: ExportParams) -> Vec<u8> {
    let outcome = run_export(
        StillExport {
            scene,
            params,
            color_space: ColorSpace::Srgb,
            output_path: path,
            remote: &RemoteSelection::local_only(),
            local_compute: LocalComputeTarget::Cpu,
        },
        &AtomicBool::new(false),
        |_| {},
    );
    assert!(
        matches!(outcome, ExportOutcome::Completed(_)),
        "the export must finish"
    );
    std::fs::read(path).unwrap()
}

/// A scene frozen into a job file and rebuilt renders the same picture, byte for byte, for
/// the default material and for a custom one with a frosted girdle.
#[test]
fn the_snapshot_round_trip_renders_identically() {
    let dir = test_dir("t1");
    for (name, ctx) in [
        ("default", RenderContext::default()),
        ("custom", custom_context()),
    ] {
        let original = capture(ctx);
        if name == "custom" {
            assert!(
                !original.facet_finishes.is_empty(),
                "the custom scene must carry a frosted girdle"
            );
        }
        let remote = RemoteSelection::local_only();
        let output = dir.join(format!("{name}-job.png"));
        let job = convert::build_still_job(
            &still_inputs(&original, tiny_params(), &remote, &output),
            1_791_302_580,
        )
        .expect("the job builds");
        let back = codec::from_text(&codec::to_text(&job).expect("the job encodes"))
            .expect("the job decodes");
        assert_eq!(back, job, "{name}: the job file must survive its own text");

        let rebuilt = convert::snapshot_from_scene(&back.scene, None);
        assert_snapshots_equal(&original, &rebuilt);

        let a = render_png(&original, &dir.join(format!("{name}-a.png")));
        let b = render_png(&rebuilt, &dir.join(format!("{name}-b.png")));
        assert_eq!(
            a, b,
            "{name}: the rebuilt scene must render the same picture"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The stone's orientation travels with a job: a biaxial stone with a Crystal Axis and a Second
/// Axis is frozen into the job file and rebuilt with both directions, and a stone without either
/// keeps the material's own (so a job saved without an axis is unchanged).
#[test]
fn the_crystal_axis_and_the_second_axis_survive_the_job_round_trip() {
    let dir = test_dir("axis");
    let gamma = glam::Vec3::X;
    let alpha = glam::Vec3::Z;
    let oriented = capture(RenderContext {
        material_name: "Tanzanite".to_string(),
        c_axis_override: Some(gamma),
        alpha_axis_override: Some(alpha),
        ..RenderContext::default()
    });
    assert_eq!(oriented.material.c_axis, gamma);
    assert_eq!(oriented.material.alpha_axis, Some(alpha));
    let plain = capture(RenderContext {
        material_name: "Tanzanite".to_string(),
        ..RenderContext::default()
    });
    assert_eq!(plain.material.alpha_axis, None);

    for (name, original) in [("oriented", &oriented), ("plain", &plain)] {
        let remote = RemoteSelection::local_only();
        let output = dir.join(format!("{name}-job.png"));
        let job = convert::build_still_job(
            &still_inputs(original, tiny_params(), &remote, &output),
            1_791_302_580,
        )
        .expect("the job builds");
        let back = codec::from_text(&codec::to_text(&job).expect("the job encodes"))
            .expect("the job decodes");
        let rebuilt = convert::snapshot_from_scene(&back.scene, None);
        assert_eq!(rebuilt.material.c_axis, original.material.c_axis, "{name}");
        assert_eq!(
            rebuilt.material.alpha_axis, original.material.alpha_axis,
            "{name}"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The viewport's pan is frozen into the job file and rebuilt with it, so a queued render frames
/// the stone where the view did.
#[test]
fn the_pan_survives_the_job_round_trip() {
    let dir = test_dir("pan");
    let original = capture(RenderContext {
        camera_pan: [0.3, -0.45],
        ..RenderContext::default()
    });
    let remote = RemoteSelection::local_only();
    let output = dir.join("pan-job.png");
    let job = convert::build_still_job(
        &still_inputs(&original, tiny_params(), &remote, &output),
        1_791_302_580,
    )
    .expect("the job builds");
    assert_eq!(job.scene.camera_pan, [0.3, -0.45]);
    assert_eq!(job.format, 7, "a pan makes the job format 7");
    let back =
        codec::from_text(&codec::to_text(&job).expect("the job encodes")).expect("the job decodes");
    let rebuilt = convert::snapshot_from_scene(&back.scene, None);
    assert_snapshots_equal(&original, &rebuilt);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The Stone Pose is frozen into the job file (format 8) and rebuilt with it, so a queued or
/// command-line render stands the stone as the view did; a job without one rebuilds unposed.
#[test]
fn the_stone_pose_survives_the_job_round_trip() {
    use pleochroma::render_setup::StonePose;
    let dir = test_dir("stone_pose");
    let mut original = capture(RenderContext::default());
    original.stone_pose = StonePose::from_array([90.0, 30.0, 10.0]);
    let remote = RemoteSelection::local_only();
    let output = dir.join("pose-job.png");
    let job = convert::build_still_job(
        &still_inputs(&original, tiny_params(), &remote, &output),
        1_791_302_580,
    )
    .expect("the job builds");
    assert_eq!(job.scene.stone_pose, [90.0, 30.0, 10.0]);
    assert_eq!(job.format, 8, "a Stone Pose makes the job format 8");
    let back =
        codec::from_text(&codec::to_text(&job).expect("the job encodes")).expect("the job decodes");
    let rebuilt = convert::snapshot_from_scene(&back.scene, None);
    assert_snapshots_equal(&original, &rebuilt);

    let unposed = capture(RenderContext::default());
    let plain = convert::build_still_job(
        &still_inputs(&unposed, tiny_params(), &remote, &output),
        1_791_302_580,
    )
    .expect("the job builds");
    assert_eq!(plain.scene.stone_pose, [0.0, 0.0, 0.0]);
    assert_eq!(
        convert::snapshot_from_scene(&plain.scene, None).stone_pose,
        StonePose::IDENTITY
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// The queue row names the pose only when the stone is posed.
#[test]
fn the_job_detail_names_a_stone_pose_only_when_posed() {
    use pleochroma::render_setup::StonePose;
    assert_eq!(convert::stone_pose_detail(StonePose::IDENTITY), "");
    assert_eq!(
        convert::stone_pose_detail(StonePose::from_array([90.0, 30.0, 10.0])),
        " \u{b7} Stone Pose: tilt 90\u{b0}, turn 30\u{b0}, spin 10\u{b0}"
    );
}

/// The stone's render physics (surface finish, abraded edge and the faceting machine) is frozen
/// into the job file and rebuilt with it.
#[test]
fn the_render_physics_survive_the_job_round_trip() {
    use pleochroma_net::scene::effects::{EdgeSpec, SceneEffects};
    let dir = test_dir("effects");
    let mut original = capture(RenderContext::default());
    original.effects = SceneEffects {
        edge: EdgeSpec {
            width: 0.02,
            alpha: 0.3,
            halo_rq_nm: 0.0,
        },
        ..SceneEffects::default()
    };
    let remote = RemoteSelection::local_only();
    let output = dir.join("effects-job.png");
    let job = convert::build_still_job(
        &still_inputs(&original, tiny_params(), &remote, &output),
        1_791_302_580,
    )
    .expect("the job builds");
    let back =
        codec::from_text(&codec::to_text(&job).expect("the job encodes")).expect("the job decodes");
    let rebuilt = convert::snapshot_from_scene(&back.scene, None);
    assert_eq!(rebuilt.effects, original.effects);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Every lighting comes back from the job file as it was stored, also one that this build does
/// not offer for a new picture.
#[test]
fn a_job_is_rendered_under_the_lighting_it_stores() {
    let remote = RemoteSelection::local_only();
    let output = std::env::temp_dir().join("lighting-job.png");
    for preset in LightingPreset::ALL {
        let mut original = capture(RenderContext::default());
        original.lighting_preset = preset;
        let job = convert::build_still_job(
            &still_inputs(&original, tiny_params(), &remote, &output),
            1_791_302_580,
        )
        .expect("the job builds");
        let back = codec::from_text(&codec::to_text(&job).expect("the job encodes"))
            .expect("the job decodes");
        let rebuilt = convert::snapshot_from_job(&back, None);
        assert_eq!(rebuilt.lighting_preset, preset);
    }
}

/// The stone's color zones are frozen into the job file (format 5), come back from its text, and
/// the runner's snapshot carries them again, so it renders the picture the zoned capture does.
#[test]
fn the_color_zones_survive_the_capture_job_file_and_runner_path() {
    let dir = test_dir("zoning");
    let zoning = pleochroma::optics::materials::ametrine_zoning();
    let mut original = capture(RenderContext::default());
    original.material = original.material.with_zoning(zoning.clone());
    let remote = RemoteSelection::local_only();
    let output = dir.join("zoned-job.png");
    let job = convert::build_still_job(
        &still_inputs(&original, tiny_params(), &remote, &output),
        1_791_302_580,
    )
    .expect("the job builds");
    assert_eq!(job.format, 5, "zones make the job format 5");
    assert_eq!(job.zoning.as_ref(), Some(&zoning));
    assert!(job.scene.material.zoning.is_none(), "the scene holds none");
    let back =
        codec::from_text(&codec::to_text(&job).expect("the job encodes")).expect("the job decodes");
    assert_eq!(back, job, "the zones survive the file text");

    let rebuilt = convert::snapshot_from_job(&back, None);
    assert_eq!(rebuilt.material.zoning.as_ref(), Some(&zoning));
    assert_snapshots_equal(&original, &rebuilt);
    assert!(
        convert::snapshot_from_scene(&back.scene, None)
            .material
            .zoning
            .is_none(),
        "the bare scene is the base color alone"
    );
    let a = render_png(&original, &dir.join("zoned-a.png"));
    let b = render_png(&rebuilt, &dir.join("zoned-b.png"));
    assert_eq!(a, b, "the runner renders the zoned picture");

    // A stone without zones stays the job it was.
    let plain = convert::build_still_job(
        &still_inputs(
            &capture(RenderContext::default()),
            tiny_params(),
            &remote,
            &output,
        ),
        1_791_302_580,
    )
    .expect("the job builds");
    assert_eq!(plain.format, 1);
    assert!(plain.zoning.is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

/// A Ray-Traced still keeps the stone's color zones in the job file (format 10),
/// and the runner's snapshot renders the zoned picture, not the base color alone.
#[test]
fn the_color_zones_survive_a_ray_traced_job() {
    use pleochroma::renderer::engine::{EngineSpec, RayOptions, RenderEngine};
    let dir = test_dir("ray-zoning");
    let ray = EngineSpec {
        engine: RenderEngine::RayTraced,
        ray: RayOptions {
            aa_taps: 4,
            fire: false,
        },
    };
    let params = ExportParams {
        engine: ray,
        samples_per_pixel: 4,
        ..tiny_params()
    };
    let zoning = pleochroma::optics::materials::ametrine_zoning();
    let mut zoned = capture(RenderContext::default());
    zoned.engine = ray;
    zoned.material = zoned.material.with_zoning(zoning.clone());
    let remote = RemoteSelection::local_only();
    let output = dir.join("ray-zoned-job.png");
    let job = convert::build_still_job(
        &still_inputs(&zoned, params, &remote, &output),
        1_791_302_580,
    )
    .expect("the job builds");
    assert!(job.engine.is_ray());
    assert_eq!(job.zoning.as_ref(), Some(&zoning));
    assert!(job.scene.material.zoning.is_none(), "the scene holds none");
    assert_eq!(job.format, 10, "Ray-Traced zones make the job format 10");
    let back =
        codec::from_text(&codec::to_text(&job).expect("the job encodes")).expect("the job decodes");
    assert_eq!(back, job, "the zones survive the file text");

    let rebuilt = convert::snapshot_from_job(&back, None);
    assert_eq!(rebuilt.material.zoning.as_ref(), Some(&zoning));
    let a = render_png_with(&zoned, &dir.join("ray-zoned-a.png"), params);
    let b = render_png_with(&rebuilt, &dir.join("ray-zoned-b.png"), params);
    assert_eq!(a, b, "the runner renders the zoned Ray-Traced picture");

    let mut unzoned = zoned;
    unzoned.material.zoning = None;
    let c = render_png_with(&unzoned, &dir.join("ray-unzoned.png"), params);
    assert_ne!(a, c, "the zones change the Ray-Traced picture");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A queue row written before format 5 holds its zones only in the side table: the job queue
/// (when it starts the row) and the script export complete the job from it with
/// `complete_job_zoning`, and a job that already holds zones is left alone.
#[test]
fn a_row_queued_before_format_five_gets_its_zones_from_the_side_table() {
    use crate::gui::rough_colour::{
        store::complete_job_zoning, test_store::save_legacy_job_zoning,
    };
    let db = pleochroma_vault::db::sqlite::Database::new(Some(":memory:")).expect("vault");
    let zoning = pleochroma::optics::materials::ametrine_zoning();
    let mut zoned = capture(RenderContext::default());
    zoned.material = zoned.material.with_zoning(zoning.clone());
    let remote = RemoteSelection::local_only();
    let dir = test_dir("legacy-zoning");
    let output = dir.join("legacy-job.png");
    let current = convert::build_still_job(
        &still_inputs(&zoned, tiny_params(), &remote, &output),
        1_791_302_580,
    )
    .expect("the job builds");

    // The row as an older version wrote it: no zones in the file, format 1, zones beside it.
    let mut legacy = current.clone();
    legacy.zoning = None;
    legacy.format = pleochroma_render_jobs::format_for(&legacy);
    assert_eq!(legacy.format, 1);
    save_legacy_job_zoning(&db, 5, &zoned.material);

    let mut completed = legacy.clone();
    assert!(complete_job_zoning(&db, 5, &mut completed).expect("completes"));
    assert_eq!(completed.zoning.as_ref(), Some(&zoning));
    assert_eq!(completed.format, 5);
    assert_eq!(completed.validate(), Ok(()));
    let snapshot = convert::snapshot_from_job(&completed, None);
    assert_eq!(snapshot.material.zoning.as_ref(), Some(&zoning));
    assert_eq!(
        codec::from_text(&codec::to_text(&completed).expect("encodes")).expect("decodes"),
        completed,
        "an exported script's job file carries the zones"
    );

    // A row with no side-table entry renders as it is, and a current job is not touched.
    let mut bare = legacy.clone();
    assert!(!complete_job_zoning(&db, 6, &mut bare).expect("completes"));
    assert_eq!(bare, legacy);
    let mut whole = current.clone();
    assert!(!complete_job_zoning(&db, 5, &mut whole).expect("completes"));
    assert_eq!(whole, current);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn compute_choices_and_engines_map_both_ways() {
    for target in [
        crate::bridge::export_thread::ComputeTarget::LocalOnly,
        crate::bridge::export_thread::ComputeTarget::RemoteOnly,
        crate::bridge::export_thread::ComputeTarget::Both,
    ] {
        for transfer in [
            crate::settings::ExportTransfer::FullData,
            crate::settings::ExportTransfer::FinalPicture,
        ] {
            let selection = RemoteSelection {
                compute_target: target,
                worker: None,
                transfer,
                contribute_local: true,
            };
            let compute = convert::job_compute(&selection);
            assert_eq!(convert::remote_selection(compute, None), selection);
        }
    }
    for target in [
        LocalComputeTarget::Cpu,
        LocalComputeTarget::CpuGpu,
        LocalComputeTarget::Gpu,
    ] {
        assert_eq!(
            convert::local_target_of(convert::engines_of(target)),
            target
        );
    }
    for space in [ColorSpace::Srgb, ColorSpace::DisplayP3, ColorSpace::Rec2020] {
        let job_space = convert::job_color_space(space).unwrap();
        assert_eq!(convert::color_space_of(job_space), space);
    }
    assert_eq!(
        convert::job_color_space(ColorSpace::AcesCg).unwrap_err(),
        "ACEScg cannot be saved in an 8-bit picture."
    );
}

fn context(dir: &Path) -> ExecContext {
    ExecContext {
        base_dir: dir.to_path_buf(),
        local_compute: LocalComputeTarget::Cpu,
        worker: None,
        compute_override: None,
        transfer_override: None,
        contribute_local_override: None,
        output_override: None,
        restart_frames: false,
    }
}

/// A three-frame, 16 x 16, one-sample video job writing into `dir`.
pub(in crate::gui::render_jobs) fn video_job(dir: &Path, keep_frames: bool) -> RenderJobFile {
    video_job_with(dir, keep_frames, RemoteSelection::local_only())
}

/// [`video_job`] with the compute choices of `remote`.
fn video_job_with(dir: &Path, keep_frames: bool, remote: RemoteSelection) -> RenderJobFile {
    let request = VideoExportRequest {
        scene: capture(RenderContext::default()),
        axes: vec![0],
        start_deg: -2.0,
        end_deg: 2.0,
        step_deg: 2.0,
        total_frames: 3,
        fps: 30,
        width: 16,
        height: 16,
        samples_per_pixel: 1,
        color_space: ColorSpace::Srgb,
        out_dir: dir.to_path_buf(),
        out_name: "clip".to_string(),
        selection: metrics::MetricSelection::default(),
        curves: Vec::new(),
        keep_frames,
        remote,
        local_compute: LocalComputeTarget::Cpu,
        adaptive: None,
        path_cache: None,
    };
    convert::build_video_job(
        &request,
        "Test video".to_string(),
        DesignInfo::default(),
        "clip".to_string(),
        0,
    )
    .expect("the video job builds")
}

/// A video request for the tray effect tests: the default live render scene with `shadow` and
/// `reflection` set the way the section's switches would leave them.
fn effects_video_request(shadow: bool, reflection: f32) -> VideoExportRequest {
    let mut scene = capture(RenderContext::default());
    scene.set_tray_options(shadow, reflection);
    VideoExportRequest {
        scene,
        axes: vec![0],
        start_deg: -2.0,
        end_deg: 2.0,
        step_deg: 2.0,
        total_frames: 3,
        fps: 30,
        width: 16,
        height: 16,
        samples_per_pixel: 1,
        color_space: ColorSpace::Srgb,
        out_dir: std::env::temp_dir(),
        out_name: "clip".to_string(),
        selection: metrics::MetricSelection::default(),
        curves: Vec::new(),
        keep_frames: false,
        remote: RemoteSelection::local_only(),
        local_compute: LocalComputeTarget::Cpu,
        adaptive: None,
        path_cache: None,
    }
}

/// A tilt video job freezes the Stone Shadow its request draws, as the job format that carries it,
/// and the job rebuilds the same scene for the frame loop. A request without it is the format 1
/// file it always was.
#[test]
fn a_tilt_video_job_keeps_the_stone_shadow_its_request_draws() {
    let request = effects_video_request(true, 0.0);
    let job = convert::build_video_job(
        &request,
        "Shadow video".to_string(),
        DesignInfo::default(),
        "clip".to_string(),
        0,
    )
    .expect("the tilt video job builds");
    assert!(job.scene.stone_shadow);
    assert_eq!(job.format, 3, "the stone shadow is job format 3");
    let text = codec::to_text(&job).expect("encodes");
    let back = codec::from_text(&text).expect("decodes");
    assert!(
        convert::snapshot_from_job(&back, None)
            .tray
            .stone_shadow()
    );

    let plain = convert::build_video_job(
        &effects_video_request(false, 0.0),
        "Plain video".to_string(),
        DesignInfo::default(),
        "clip".to_string(),
        0,
    )
    .expect("the tilt video job builds");
    assert!(!plain.scene.stone_shadow);
    assert!(plain.format <= 2, "no stone-shadow job format");
}

/// A tilt video job freezes the Tray Reflection its request draws, in the format that carries it,
/// and reads it back; a request without it freezes none.
#[test]
fn a_tilt_video_job_keeps_the_tray_reflection_its_request_draws() {
    let request = effects_video_request(false, 0.04);
    let job = convert::build_video_job(
        &request,
        "Reflection video".to_string(),
        DesignInfo::default(),
        "clip".to_string(),
        0,
    )
    .expect("the tilt video job builds");
    assert_eq!(job.scene.tray_reflection.to_bits(), 0.04f32.to_bits());
    assert_eq!(job.format, 4, "the tray reflection is job format 4");
    let text = codec::to_text(&job).expect("encodes");
    let back = codec::from_text(&text).expect("decodes");
    assert_eq!(
        convert::snapshot_from_job(&back, None)
            .tray
            .reflection()
            .to_bits(),
        0.04f32.to_bits()
    );

    let plain = convert::build_video_job(
        &effects_video_request(false, 0.0),
        "Plain video".to_string(),
        DesignInfo::default(),
        "clip".to_string(),
        0,
    )
    .expect("the tilt video job builds");
    assert_eq!(plain.scene.tray_reflection.to_bits(), 0);
    assert!(plain.format <= 3, "no tray-reflection job format");
}

/// A still job keeps the Tray Reflection through the frozen scene and back into a snapshot.
#[test]
fn a_still_jobs_scene_carries_the_tray_reflection_both_ways() {
    let snapshot = capture(RenderContext {
        tray_reflection: 0.04,
        ..RenderContext::default()
    });
    let scene = convert::scene_from_snapshot(&snapshot, 16, 16);
    assert_eq!(scene.tray_reflection.to_bits(), 0.04f32.to_bits());
    let restored = convert::snapshot_from_scene(&scene, None);
    assert_eq!(restored.tray.reflection().to_bits(), 0.04f32.to_bits());

    // The built job file is the format that carries the reflection, and it keeps the value.
    let remote = RemoteSelection::local_only();
    let output = std::env::temp_dir().join("tray-reflection-job.png");
    let job = convert::build_still_job(
        &still_inputs(&snapshot, tiny_params(), &remote, &output),
        1_791_302_580,
    )
    .expect("the job builds");
    assert_eq!(job.format, 4, "the tray reflection is job format 4");
    assert_eq!(job.scene.tray_reflection.to_bits(), 0.04f32.to_bits());
}

pub(super) fn write_test_hdr(dir: &Path) -> PathBuf {
    let pixels: Vec<image::Rgb<f32>> = (0..64)
        .map(|i| image::Rgb([(i as f32).mul_add(0.01, 0.2), 0.5, 0.25]))
        .collect();
    let mut bytes = Vec::new();
    image::codecs::hdr::HdrEncoder::new(&mut bytes)
        .encode(&pixels, 16, 4)
        .unwrap();
    let path = dir.join("studio.hdr");
    std::fs::write(&path, &bytes).unwrap();
    path
}

/// A still job whose scene names the HDR map `hash`, stored at `path`.
pub(super) fn hdr_job(path: &Path, hash: &[u8; 32]) -> RenderJobFile {
    let remote = RemoteSelection::local_only();
    let output = path.with_extension("png");
    let mut job = convert::build_still_job(
        &still_inputs(
            &capture(RenderContext::default()),
            tiny_params(),
            &remote,
            &output,
        ),
        0,
    )
    .unwrap();
    job.scene.environment = SceneEnvironment::Hdr(HdrEnvironment {
        content_hash: *hash,
        width: 16,
        height: 4,
    });
    job.hdr = Some(HdrSource {
        path: path.to_string_lossy().into_owned(),
        sha256_hex: hash_hex(hash),
    });
    job.validate().expect("the HDR job is consistent");
    job
}
