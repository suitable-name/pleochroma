//! Tests of Update Job from This View: the owner guard, the running guard, the renderer switches, the video re-capture and the guarded write.

use super::{
    capture::{capture_update, engine_after, path_default_samples},
    load::{apply_exact_light, apply_to_context, look_from_job},
    session::{HdrState, Loaded},
    tests_hdr::ALL,
    update::{
        EDITED_SINCE, REPLACE_MAP_TEXT, Stage, UpdateFacts, availability, check_scene,
        confirm_replacement, needs_curves, owner_check, saved_text,
    },
};
use crate::{
    bridge::{
        export_thread::{ExportParams, RemoteSelection, SceneSnapshot},
        render_thread::{PlanesOwner, RenderContext},
    },
    gui::{
        render_jobs::{
            convert::{self, StillJobInputs},
            edit::video_curves::same_curves,
        },
        view_modes::EditViewMode,
    },
};
use pleochroma::{
    color::ColorSpace,
    optics::raytracer::LightingPreset,
    renderer::{
        accel::RenderAccel,
        engine::{EngineSpec, RayOptions, RenderEngine},
        optical_overlay::OpticalPresentation,
    },
};
use pleochroma_render_jobs::{
    ComputeChoice, JobColorSpace, JobKind, RenderJobFile,
    edit::EditRefusal,
    job::{DesignInfo, HdrSource, MetricCurvesData, OverlaySelection, TiltVideoJob, format_for},
};
use std::{
    path::Path,
    sync::{Arc, Mutex},
};

/// The scene of the default context, as the live view captures it.
fn live() -> SceneSnapshot {
    SceneSnapshot::capture(&Mutex::new(RenderContext::default())).expect("the scene captures")
}

fn ray(taps: u8) -> EngineSpec {
    EngineSpec {
        engine: RenderEngine::RayTraced,
        ray: RayOptions {
            aa_taps: taps,
            fire: true,
        },
    }
}

pub(super) fn still_job(output: &str) -> RenderJobFile {
    let remote = RemoteSelection::local_only();
    convert::build_still_job(
        &StillJobInputs {
            scene: &live(),
            params: ExportParams {
                engine: EngineSpec::default(),
                width: 16,
                height: 16,
                samples_per_pixel: 2,
                max_bounces: 4,
            },
            color_space: ColorSpace::Srgb,
            remote: &remote,
            output: Path::new(output),
            label: "Test".to_string(),
            design: DesignInfo {
                title: "Pentalume".to_string(),
                ..DesignInfo::default()
            },
            preset_label: String::new(),
            adaptive: None,
            path_cache: None,
        },
        0,
    )
    .expect("the still job builds")
}

pub(super) fn curves() -> MetricCurvesData {
    MetricCurvesData {
        brilliance: vec![0.5; 181],
        windowing: vec![0.5; 181],
        extinction: vec![0.5; 181],
    }
}

/// A video of two axes with an overlay and its frozen curves.
pub(super) fn video_job(output: &str) -> RenderJobFile {
    let mut job = still_job(output);
    let axes = [0_usize, 2];
    // The job rules count the frames of the sweep over every axis it rocks through.
    let total_frames = u32::try_from(pleochroma_render_jobs::tilt::pose_count(
        &axes, -2.0, 2.0, 2.0,
    ))
    .expect("a small sweep");
    job.kind = JobKind::TiltVideo(TiltVideoJob {
        axis_index: 0,
        more_axes: vec![2],
        start_deg: -2.0,
        end_deg: 2.0,
        step_deg: 2.0,
        total_frames,
        fps: 30,
        samples_per_pixel: 3,
        color_space: JobColorSpace::Srgb,
        overlay: OverlaySelection::from_flags([true, false, false, false, false]),
        curves: Some(curves()),
        more_curves: vec![curves()],
        curves_model: pleochroma_render_jobs::job::TILT_CURVES_FIGURE_MODEL,
        keep_frames: true,
        video_name: "clip".to_string(),
        accel: RenderAccel::default(),
        keep_path_cache: false,
    });
    job.format = format_for(&job);
    job
}

/// The job after an update from the default view set to `engine`.
fn updated(job: &RenderJobFile, engine: EngineSpec, path_default: u32) -> RenderJobFile {
    let ctx = Mutex::new(RenderContext {
        engine,
        ..RenderContext::default()
    });
    let mode = if engine.is_ray() {
        EditViewMode::RayTraced
    } else {
        EditViewMode::PathTraced
    };
    capture_update(&ctx, job, HdrState::Studio, mode, path_default).expect("the view captures")
}

#[test]
fn an_update_refuses_unless_the_live_stone_is_this_jobs() {
    assert_eq!(owner_check(PlanesOwner::Job { job_id: 7 }, 7), Ok(()));
    for owner in [
        PlanesOwner::Builtin,
        PlanesOwner::Editor { generation: 3 },
        PlanesOwner::Catalogue { entry_id: 7 },
        PlanesOwner::Job { job_id: 8 },
    ] {
        assert!(owner_check(owner, 7).is_err(), "{owner:?}");
    }
}

#[test]
fn the_reasons_an_update_is_off_have_one_order() {
    let ready = UpdateFacts {
        shown: true,
        running: false,
        row_changed: false,
        stage: None,
        hdr: HdrState::Studio,
    };
    let pending = UpdateFacts {
        hdr: HdrState::Pending,
        ..ready
    };
    let saving = UpdateFacts {
        stage: Some(Stage::Saving),
        ..ready
    };
    let measuring = UpdateFacts {
        stage: Some(Stage::Measuring),
        ..ready
    };
    let changed = UpdateFacts {
        row_changed: true,
        ..ready
    };
    let running = UpdateFacts {
        running: true,
        ..ready
    };
    let all = UpdateFacts {
        running: true,
        row_changed: true,
        stage: Some(Stage::Saving),
        hdr: HdrState::Pending,
        ..ready
    };
    assert_eq!(
        EDITED_SINCE,
        "This job was edited after its view was loaded. Load the job view again to update it."
    );
    // The one sentence is the crate's: the reason line and the refusal are its display.
    let paused_first = EditRefusal::Running.to_string();
    let measured = "Measuring the tilt curves of this job's stone...";
    for (facts, expected) in [
        (ready, (true, "")),
        (pending, (false, "Checking the HDR map of this job...")),
        (saving, (false, "Saving the job...")),
        (measuring, (false, measured)),
        (changed, (false, EDITED_SINCE)),
        (running, (false, paused_first.as_str())),
        (all, (false, paused_first.as_str())),
        (UpdateFacts { shown: false, ..all }, (false, "")),
        // Neighbours in the order: the later one wins.
        (
            UpdateFacts {
                hdr: HdrState::Pending,
                ..measuring
            },
            (false, measured),
        ),
        (
            UpdateFacts {
                row_changed: true,
                ..measuring
            },
            (false, EDITED_SINCE),
        ),
        (
            UpdateFacts {
                running: true,
                ..changed
            },
            (false, paused_first.as_str()),
        ),
    ] {
        assert_eq!(availability(facts), expected, "{facts:?}");
    }
}

#[test]
fn only_the_stone_and_its_material_ask_for_new_curves() {
    use pleochroma::geometry::tool::ToolPrimitive;
    let old = video_job("out/clip");
    let changed = |change: &dyn Fn(&mut RenderJobFile)| {
        let mut new = old.clone();
        change(&mut new);
        new
    };
    let video = |change: &dyn Fn(&mut TiltVideoJob)| {
        changed(&|job| {
            if let JobKind::TiltVideo(video) = &mut job.kind {
                change(video);
            }
        })
    };
    let same = [
        changed(&|_| {}),
        changed(&|job| job.scene.light_yaw += 0.3),
        changed(&|job| job.scene.exposure += 0.5),
        changed(&|job| job.scene.max_bounces += 1),
        changed(&|job| job.scene.width = 32),
        changed(&|job| {
            job.engine = ray(4);
            job.scene.engine = ray(4);
        }),
    ];
    for (row, new) in same.iter().enumerate() {
        assert!(!needs_curves(&old, new), "row {row}");
    }
    let other = [
        changed(&|job| job.scene.material.edge_rounding_radius = 0.03),
        changed(&|job| job.scene.girdle_frosted = !job.scene.girdle_frosted),
        changed(&|job| job.scene.frosted_planes.push(0)),
        changed(&|job| job.scene.planes[0].d *= 0.9),
        changed(&|job| {
            job.scene
                .tools
                .push(ToolPrimitive::ball(glam::Vec3::new(0.0, 0.3, 0.0), 0.1));
        }),
        changed(&|job| job.zoning = Some(pleochroma::optics::materials::ametrine_zoning())),
        video(&|video| video.more_axes = vec![1]),
        video(&|video| video.curves_model = 1),
    ];
    for (row, new) in other.iter().enumerate() {
        assert!(needs_curves(&old, new), "row {row}");
    }

    let mut moved = video(&|video| {
        video.overlay = OverlaySelection::from_flags([false; 5]);
    });
    moved.scene.planes[0].d *= 0.9;
    assert!(!needs_curves(&old, &moved));
    let still = still_job("out/a.png");
    let mut moved_still = still.clone();
    moved_still.scene.planes[0].d *= 0.9;
    assert!(!needs_curves(&still, &moved_still));
    assert!(!same_curves(&old, &still));
}

#[test]
fn an_update_of_the_light_keeps_the_stored_curves() {
    let old = video_job("out/clip");
    let look = look_from_job(&old, 7);
    let mut ctx = RenderContext::default();
    assert!(apply_to_context(&mut ctx, 7, &old, &look));
    apply_exact_light(&mut ctx, &look);
    ctx.exposure = 2.0;
    ctx.light_yaw += 0.4;
    let new = capture_update(
        &Mutex::new(ctx),
        &old,
        HdrState::Studio,
        EditViewMode::PathTraced,
        1024,
    )
    .expect("the view captures");
    assert_ne!(new, old);
    assert!(!needs_curves(&old, &new));
    let (Some(before), Some(after)) = (old.video(), new.video()) else {
        panic!("both are videos");
    };
    assert_eq!(after.curves, before.curves);
    assert_eq!(after.more_curves, before.more_curves);
    assert_eq!(after.curves_model, before.curves_model);
    assert_eq!(new.validate(), Ok(()));
}

#[test]
fn a_still_keeps_its_token_output_design_and_size() {
    let job = still_job("out/a.png");
    let new = updated(&job, EngineSpec::default(), 1024);
    assert_eq!(new.token, job.token);
    assert_eq!(new.output, job.output);
    assert_eq!(new.design.title, job.design.title);
    assert_eq!((new.scene.width, new.scene.height), (16, 16));
    assert_eq!(
        new.samples_per_pixel(),
        2,
        "Path-Traced to Path-Traced keeps the samples"
    );
    assert_eq!(new.format, format_for(&new));
    assert_eq!(new.validate(), Ok(()));
}

/// Only a view that traces chooses the renderer; the Ray options are always the view's.
#[test]
fn an_untraced_view_keeps_the_renderer_of_the_job() {
    let path_traced = EngineSpec {
        engine: RenderEngine::PathTraced,
        ray: ray(8).ray,
    };
    for job in [EngineSpec::default(), ray(4)] {
        for (raw, traced) in [
            (0, None),
            (1, Some(RenderEngine::PathTraced)),
            (2, Some(RenderEngine::PathTraced)),
            (3, None),
            (4, Some(RenderEngine::RayTraced)),
            (5, Some(RenderEngine::RayTraced)),
        ] {
            let after = engine_after(job, path_traced, EditViewMode::from_raw(raw));
            assert_eq!(after.engine, traced.unwrap_or(job.engine), "view {raw}");
            assert_eq!(after.ray.aa_taps, 8, "view {raw}");
        }
    }
}

#[test]
fn an_update_from_the_solid_view_keeps_a_ray_traced_job() {
    let job = updated(&still_job("out/a.png"), ray(4), 1024);
    // The context as the Solid view leaves it: Path-Traced, with the job's Ray options.
    let ctx = Mutex::new(RenderContext {
        engine: EngineSpec {
            engine: RenderEngine::PathTraced,
            ray: ray(4).ray,
        },
        ..RenderContext::default()
    });
    let solid = capture_update(&ctx, &job, HdrState::Studio, EditViewMode::Solid, 1024)
        .expect("the view captures");
    assert_eq!(solid.engine, job.engine);
    assert_eq!(solid.scene.engine, job.engine);
    assert_eq!(solid.samples_per_pixel(), 4);
    let traced = capture_update(&ctx, &job, HdrState::Studio, EditViewMode::PathTraced, 1024)
        .expect("the view captures");
    assert!(!traced.engine.is_ray());
    assert_eq!(traced.samples_per_pixel(), 1024);
}

/// The bounces come from the view, the size from the job.
#[test]
fn an_update_takes_the_bounces_of_the_view_and_the_size_of_the_job() {
    let ctx = Mutex::new(RenderContext {
        max_bounces: 33,
        width: 640,
        height: 480,
        ..RenderContext::default()
    });
    for job in [still_job("out/a.png"), video_job("out/clip_frames")] {
        let new = capture_update(&ctx, &job, HdrState::Studio, EditViewMode::PathTraced, 1024)
            .expect("the view captures");
        assert_eq!(new.scene.max_bounces, 33);
        assert_eq!((new.scene.width, new.scene.height), (16, 16));
        assert_eq!(new.token, job.token);
        assert_eq!(new.output, job.output);
        assert_eq!(new.compute.transfer, job.compute.transfer);
        assert_eq!(new.validate_stored(), Ok(()));
    }
}

/// A view with diagnostics on refuses what the job cannot draw; Ray-Traced drops them.
#[test]
fn a_diagnostic_view_is_refused_for_a_job() {
    let mut job = still_job("out/a.png");
    job.optical_diagnostics = Some(convert::job_diagnostics(OpticalPresentation::default()));
    let under = |rig| {
        Mutex::new(RenderContext {
            lighting_preset: rig,
            ..RenderContext::default()
        })
    };
    let update = |rig, mode| capture_update(&under(rig), &job, HdrState::Studio, mode, 1024);

    let refused = update(LightingPreset::Aset, EditViewMode::PathTraced)
        .expect_err("the Contrast rig has no diagnostics");
    assert!(refused.contains("ASET"), "{refused}");
    let ray_traced = update(LightingPreset::Aset, EditViewMode::RayTraced).expect("ray");
    assert_eq!(ray_traced.optical_diagnostics, None);
    let plain = update(LightingPreset::default(), EditViewMode::PathTraced).expect("path");
    assert_eq!(plain.optical_diagnostics, job.optical_diagnostics);
}

#[test]
fn path_to_ray_sets_the_taps_both_engine_copies_and_keeps_the_compute_target() {
    let mut job = still_job("out/a.png");
    job.compute.target = ComputeChoice::Both;
    job.format = format_for(&job);
    let new = updated(&job, ray(4), 1024);
    assert_eq!(new.engine, ray(4));
    assert_eq!(new.scene.engine, ray(4));
    assert_eq!(new.samples_per_pixel(), 4);
    assert_eq!(new.compute.target, ComputeChoice::Both);
    assert!(new.optical_diagnostics.is_none());
    assert!(new.zoning.is_none());
    assert_eq!(new.validate(), Ok(()));
}

/// Updating a job from a zoned view keeps the zones for the Ray-Traced engine too, in format 10.
#[test]
fn a_zoned_view_rebuilt_as_ray_traced_keeps_its_zones() {
    let job = still_job("out/a.png");
    let zoning = pleochroma::optics::materials::ametrine_zoning();
    let ctx = Mutex::new(RenderContext {
        engine: ray(4),
        material_override: Some(live().material.with_zoning(zoning.clone())),
        ..RenderContext::default()
    });
    let new = capture_update(&ctx, &job, HdrState::Studio, EditViewMode::RayTraced, 1024)
        .expect("the view captures");
    assert_eq!(new.zoning.as_ref(), Some(&zoning));
    assert!(new.scene.material.zoning.is_none());
    assert_eq!(new.format, 10);
    assert_eq!(new.validate(), Ok(()));
}

#[test]
fn ray_to_path_takes_the_path_default_and_names_it() {
    let job = still_job("out/a.png");
    let as_ray = updated(&job, ray(8), 1024);
    assert_eq!(as_ray.samples_per_pixel(), 8);
    let back = updated(&as_ray, EngineSpec::default(), 512);
    assert!(!back.engine.is_ray());
    assert!(!back.scene.engine.is_ray());
    assert_eq!(back.samples_per_pixel(), 512);
    assert_eq!(back.validate(), Ok(()));
    let text = saved_text(3, &as_ray, &back, false);
    assert!(text.contains("512 samples per pixel"), "{text}");
    assert!(saved_text(3, &job, &as_ray, false).contains("Ray-Traced"));
    assert!(!saved_text(3, &job, &job, false).contains("Traced"));
    assert!(saved_text(3, &job, &job, true).ends_with("It is back in the queue."));
}

#[test]
fn the_path_default_follows_the_slider_exponent_and_stays_in_range() {
    assert_eq!(path_default_samples(10), 1024);
    assert_eq!(path_default_samples(15), 32_768);
    assert_eq!(path_default_samples(40), 32_768);
}

#[test]
fn an_update_from_the_view_names_the_captured_material() {
    let mut job = still_job("out/a.png");
    job.design.material = "Quartz".into();
    let new = updated(&job, EngineSpec::default(), 1024);
    assert_eq!(new.scene.material.name, "Diamond");
    assert_eq!(new.design.material, new.scene.material.name);
    assert_eq!(new.design.title, "Pentalume");
}

#[test]
fn an_automatic_label_follows_the_view_and_a_typed_one_stays() {
    let mut job = still_job("out/a.png");
    job.label = "Pentalume \u{b7} Daylight \u{b7} 16\u{d7}16".to_string();
    if let JobKind::Still(still) = &mut job.kind {
        still.preset_label = "Daylight".to_string();
    }
    job.scene.light_yaw += 0.4;
    let new = updated(&job, EngineSpec::default(), 1024);
    assert_eq!(new.label, "Pentalume \u{b7} Current View \u{b7} 16\u{d7}16");

    let mut typed = job;
    typed.label = "My favorite".to_string();
    assert_eq!(
        updated(&typed, EngineSpec::default(), 1024).label,
        "My favorite"
    );
}

#[test]
fn a_video_keeps_its_sweep_axes_fps_overlay_and_frame_folder() {
    let job = video_job("out/clip_frames");
    let new = updated(&job, EngineSpec::default(), 1024);
    let (JobKind::TiltVideo(before), JobKind::TiltVideo(after)) = (&job.kind, &new.kind) else {
        panic!("both are videos");
    };
    assert!(after.axes_iter().eq(before.axes_iter()));
    assert_eq!(
        (
            after.start_deg,
            after.end_deg,
            after.step_deg,
            after.total_frames
        ),
        (
            before.start_deg,
            before.end_deg,
            before.step_deg,
            before.total_frames
        )
    );
    assert_eq!(
        (after.fps, after.keep_frames),
        (before.fps, before.keep_frames)
    );
    assert_eq!(after.overlay, before.overlay);
    assert_eq!(after.video_name, before.video_name);
    assert_eq!(after.samples_per_pixel, 3);
    assert_eq!(new.output, job.output);
    assert_eq!(new.token, job.token);
    assert_eq!(
        new.scene.stone_pose, [0.0; 3],
        "a video shows the stone as designed"
    );
}

#[test]
fn a_video_may_switch_to_ray_traced_as_far_as_the_job_rules_allow() {
    let job = video_job("out/clip_frames");
    let new = updated(&job, ray(16), 1024);
    assert_eq!(new.engine, ray(16));
    assert_eq!(new.scene.engine, ray(16));
    assert_eq!(new.samples_per_pixel(), 16);
    assert_eq!(new.validate(), Ok(()));
    let back = updated(&new, EngineSpec::default(), 2048);
    assert_eq!(back.samples_per_pixel(), 2048);
    assert_eq!(back.validate(), Ok(()));
}

#[test]
fn the_question_about_the_map_is_true_for_every_unresolved_view() {
    let mut job = still_job("out/a.png");
    let base = Path::new("out");
    assert!(
        convert::load_hdr(&job, base).unwrap().is_none(),
        "a studio job has none"
    );
    job.hdr = Some(HdrSource {
        path: "no_such_folder/no_such_map.hdr".to_string(),
        sha256_hex: "00".repeat(32),
    });
    let Err((_, sentence)) = convert::load_hdr(&job, base) else {
        panic!("an unreadable HDR is refused");
    };
    assert!(sentence.contains("missing"));
    for state in ALL {
        let facts = UpdateFacts {
            shown: true,
            running: false,
            row_changed: false,
            stage: None,
            hdr: state,
        };
        assert_eq!(
            availability(facts).0,
            state != HdrState::Pending,
            "only a pending map refuses: {state:?}"
        );
        assert_eq!(
            confirm_replacement(state),
            state == HdrState::Unresolved,
            "only an unresolved map asks: {state:?}"
        );
    }
    assert_eq!(
        REPLACE_MAP_TEXT,
        "The HDR map of this job is not in this view. Update Job uses the lighting in this \
         view, including the studio rig if no HDR map is loaded."
    );
}

#[test]
fn the_same_request_is_the_same_job_content() {
    let loaded = Loaded {
        id: 7,
        generation: 1,
        revision: 3,
        job: Arc::new(still_job("out/a.png")),
        row_changed: false,
        hdr: HdrState::Unresolved,
        hdr_request: 1,
    };
    let changed = |change: &dyn Fn(&mut Loaded)| {
        let mut other = loaded.clone();
        change(&mut other);
        loaded.same_request(&other)
    };
    assert!(!changed(&|other| other.id += 1));
    assert!(!changed(&|other| other.generation += 1));
    assert!(!changed(&|other| other.hdr_request += 1));
    assert!(!changed(&|other| other.job = Arc::new((*other.job).clone())));
    assert!(changed(&|other| other.revision += 1));
    assert!(changed(&|other| {
        other.row_changed = true;
        other.hdr = HdrState::Studio;
    }));
    assert!(changed(&|_| {}));
}

#[test]
fn a_waiting_update_is_refused_after_a_camera_move_or_for_another_owner() {
    let job = still_job("out/a.png");
    let mut ctx = RenderContext::default();
    let look = look_from_job(&job, 3);
    assert!(apply_to_context(&mut ctx, 3, &job, &look));
    let loaded = ctx.scene_generation();
    let ctx = Mutex::new(ctx);
    assert!(check_scene(&ctx, 3, loaded).is_ok());
    RenderContext::lock(&ctx).camera_pan[0] += 0.2;
    assert!(check_scene(&ctx, 3, loaded).is_err());
    let latest = RenderContext::lock(&ctx).scene_generation();
    assert!(check_scene(&ctx, 3, latest).is_ok());
    assert!(check_scene(&ctx, 4, latest).is_err());
}

#[test]
fn a_deleted_video_material_is_shown_from_the_exports_zero_angle_camera() {
    use crate::gui::tilt::{
        tilt_hover_preview::camera_pose_for_axis_tilt,
        video_export::frames::{axis_roll, video_distance},
    };
    use pleochroma::{optics::materials::GemMaterial, render_setup::StonePose};
    let mut job = video_job("out/clip_frames");
    let JobKind::TiltVideo(video) = &mut job.kind else {
        panic!("a video")
    };
    video.axis_index = 2;
    video.more_axes = vec![0];
    job.scene.camera_pan = [0.25, -0.5];
    job.scene.camera_roll = 0.41;
    job.scene.yaw = 0.8;
    job.scene.pitch = 0.32;
    job.scene.distance = 6.0;
    job.scene.stone_pose = [12.0, 5.0, 0.0];
    job.scene.material = GemMaterial::new_custom("Deleted recipe", 1.57, 0.0, 0.0, [0.0; 3]);
    job.design.material = job.scene.material.name.clone();
    let mut ctx = RenderContext::default();
    let old_name = ctx.material_name.clone();
    let restore = super::session::CtxLook::capture(&mut ctx);
    let look = look_from_job(&job, 3);
    assert!(apply_to_context(&mut ctx, 3, &job, &look));
    let (yaw, pitch) = camera_pose_for_axis_tilt(2, 0.0);
    assert_eq!((ctx.yaw, ctx.pitch), (yaw, pitch));
    assert_eq!(
        ctx.camera_roll,
        job.scene.camera_roll + axis_roll(&[2, 0], 2)
    );
    assert_eq!(ctx.camera_pan, [0.0; 2]);
    assert_eq!(
        ctx.distance,
        video_distance(&job.scene.planes, job.scene.width, job.scene.height)
    );
    assert_eq!(ctx.stone_pose, StonePose::default());
    assert_eq!(ctx.material_name, "Deleted recipe");
    assert!(look.subtitle.contains("Deleted recipe"));
    restore.restore(&mut ctx);
    assert_eq!(ctx.material_name, old_name);
}
