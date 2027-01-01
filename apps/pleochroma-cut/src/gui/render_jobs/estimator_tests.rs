//! Tests of the estimator rules of the job executor: the token rule, the scene's estimator, the
//! path cache policy, and the frame-folder guard.
//!
//! They run through the pure functions of [`super::execute`] with the estimator as an argument.
//! None of them sets the process default estimator (`set_default_estimator`): the library
//! default is branching in this crate's tests, and changing it would race with the other tests
//! of the binary.

use super::{
    convert::{self, StillJobInputs},
    execute::{accel_for_estimator, job_for_estimator},
    headless::changed_token,
};
use crate::{
    bridge::{
        export_thread::{ExportParams, RemoteSelection, SceneSnapshot},
        render_thread::RenderContext,
    },
    gui::tilt::video_export::{metrics, run::VideoExportRequest},
    settings::LocalComputeTarget,
};
use pleochroma::{
    color::ColorSpace,
    optics::raytracer::Estimator,
    renderer::{
        accel::{PathCacheSettings, RenderAccel},
        path_cache::EXIT_COLLECTION_NOTE,
    },
};
use pleochroma_render_jobs::{JobKind, RenderJobFile, job::DesignInfo};
use std::{path::Path, sync::Mutex};

const BRANCHING: Estimator = Estimator::Branching;
const COLLECT: Estimator = Estimator::ExitCollection;

/// An accel with the path cache on or off.
fn accel(path_cache: bool) -> RenderAccel {
    RenderAccel {
        adaptive: None,
        path_cache: path_cache.then(PathCacheSettings::default),
    }
}

/// A 16 x 16 still job that records the branching estimator.
fn still_job(accel: &RenderAccel) -> RenderJobFile {
    let scene = SceneSnapshot::capture(&Mutex::new(RenderContext::default()))
        .expect("the material resolves");
    let remote = RemoteSelection::local_only();
    let inputs = StillJobInputs {
        scene: &scene,
        params: ExportParams {
            engine: pleochroma::renderer::engine::EngineSpec::default(),
            width: 16,
            height: 16,
            samples_per_pixel: 2,
            max_bounces: 4,
        },
        color_space: ColorSpace::Srgb,
        remote: &remote,
        output: Path::new("estimator-job.png"),
        label: "Test job".to_string(),
        design: DesignInfo::default(),
        preset_label: String::new(),
        adaptive: None,
        path_cache: accel.path_cache,
    };
    let mut job = convert::build_still_job(&inputs, 1_791_302_580).expect("the job builds");
    job.scene.estimator = BRANCHING;
    job
}

/// A three-frame tilt video job that records branching, with the path cache kept on disk when it
/// has one.
fn video_job(accel: &RenderAccel) -> RenderJobFile {
    let request = VideoExportRequest {
        scene: SceneSnapshot::capture(&Mutex::new(RenderContext::default()))
            .expect("the material resolves"),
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
        out_dir: Path::new("estimator-clip").to_path_buf(),
        out_name: "clip".to_string(),
        selection: metrics::MetricSelection::default(),
        curves: Vec::new(),
        keep_frames: false,
        remote: RemoteSelection::local_only(),
        local_compute: LocalComputeTarget::Cpu,
        adaptive: None,
        path_cache: accel.path_cache.map(|cache| PathCacheSettings {
            persist: true,
            ..cache
        }),
    };
    let mut job = convert::build_video_job(
        &request,
        "Test video".to_string(),
        DesignInfo::default(),
        "clip".to_string(),
        0,
    )
    .expect("the video job builds");
    job.scene.estimator = BRANCHING;
    job
}

#[test]
fn accel_for_estimator_leaves_branching_alone() {
    let asked = accel(true);
    let (back, notes) = accel_for_estimator(&asked, BRANCHING);
    assert_eq!(back, asked);
    assert!(notes.is_empty(), "{notes:?}");
    let (back, notes) = accel_for_estimator(&accel(false), COLLECT);
    assert_eq!(back, accel(false));
    assert!(
        notes.is_empty(),
        "nothing to drop, nothing to say: {notes:?}"
    );
}

/// The live view names the same constant, so a job and the view give one reason.
#[test]
fn the_live_view_and_a_job_give_the_same_reason() {
    assert_eq!(
        EXIT_COLLECTION_NOTE,
        "Path cache off: exit collection, the default estimator, does not use it."
    );
    let (back, notes) = accel_for_estimator(&accel(true), COLLECT);
    assert_eq!(back.path_cache, None);
    assert_eq!(notes, [EXIT_COLLECTION_NOTE]);
    let (back, notes) = accel_for_estimator(&accel(false), COLLECT);
    assert_eq!(back.path_cache, None);
    assert_eq!(notes, [] as [&str; 0]);
    let (back, notes) = accel_for_estimator(&accel(true), BRANCHING);
    assert_eq!(back.path_cache, accel(true).path_cache);
    assert_eq!(notes, [] as [&str; 0]);
}

/// The Ray-Traced engine has no estimator and no light-path cache: its job keeps its token, its
/// estimator and its accelerations, and gets no note.
#[test]
fn a_ray_traced_job_is_left_alone_by_the_estimator_rule() {
    use pleochroma::renderer::engine::{EngineSpec, RenderEngine};
    let ray = EngineSpec {
        engine: RenderEngine::RayTraced,
        ..EngineSpec::default()
    };
    for mut job in [still_job(&accel(true)), video_job(&accel(true))] {
        job.engine = ray;
        let ruled = job_for_estimator(&job, COLLECT);
        assert_eq!(
            ruled.job, job,
            "token, estimator and caches are as recorded"
        );
        assert!(ruled.change.is_none());
        assert!(ruled.notes.is_empty(), "{:?}", ruled.notes);
    }
}

#[test]
fn an_old_branching_job_run_with_exit_collection_gets_the_estimator_token() {
    let job = still_job(&accel(false));
    let ruled = job_for_estimator(&job, COLLECT);
    assert_eq!(
        ruled.job.token,
        changed_token(&job.token, "estimator=collect")
    );
    assert_ne!(ruled.job.token, job.token);
    assert_eq!(ruled.job.token.len(), 32);
    let change = ruled
        .change
        .expect("the estimator differs from the recorded one");
    assert_eq!(change.recorded, BRANCHING);
    assert_eq!(change.old_token, job.token);
    // Everything else of the job is as it was.
    let mut expected = job;
    expected.token = ruled.job.token.clone();
    expected.scene.estimator = COLLECT;
    assert_eq!(ruled.job, expected);
}

#[test]
fn a_job_recorded_with_exit_collection_keeps_its_token_under_exit_collection() {
    let mut job = still_job(&accel(false));
    job.scene.estimator = COLLECT;
    let ruled = job_for_estimator(&job, COLLECT);
    assert_eq!(ruled.job, job);
    assert!(ruled.change.is_none());
    assert_eq!(ruled.notes, [] as [&str; 0]);
}

#[test]
fn a_job_recorded_with_exit_collection_run_with_branching_gets_the_branching_token() {
    let mut job = still_job(&accel(false));
    job.scene.estimator = COLLECT;
    let ruled = job_for_estimator(&job, BRANCHING);
    assert_eq!(
        ruled.job.token,
        changed_token(&job.token, "estimator=branching")
    );
    assert_eq!(ruled.job.scene.estimator, BRANCHING);
    assert_eq!(ruled.change.map(|change| change.recorded), Some(COLLECT));
    // The two estimators never share a token.
    assert_ne!(
        changed_token(&job.token, "estimator=branching"),
        changed_token(&job.token, "estimator=collect")
    );
}

#[test]
fn a_branching_job_run_with_branching_is_exactly_the_job() {
    for job in [still_job(&accel(true)), video_job(&accel(true))] {
        let ruled = job_for_estimator(&job, BRANCHING);
        assert_eq!(ruled.job, job, "off means identical");
        assert!(ruled.change.is_none());
        assert!(ruled.notes.is_empty(), "{:?}", ruled.notes);
    }
}

#[test]
fn the_scene_of_the_job_carries_the_estimator_it_is_rendered_with() {
    for job in [still_job(&accel(false)), video_job(&accel(false))] {
        for estimator in [BRANCHING, COLLECT] {
            let ruled = job_for_estimator(&job, estimator);
            assert_eq!(ruled.job.scene.estimator, estimator);
        }
        // A job recorded with the other estimator is rewritten, so remote parts carry it too.
        let mut other = job;
        other.scene.estimator = COLLECT;
        assert_eq!(
            job_for_estimator(&other, BRANCHING).job.scene.estimator,
            BRANCHING
        );
    }
}

#[test]
fn exit_collection_applies_the_cache_policy_to_stills_and_tilt_videos_alike() {
    let asked = accel(true);
    for job in [still_job(&asked), video_job(&asked)] {
        assert!(
            job.accel().path_cache.is_some(),
            "the fixture asks for the cache"
        );
        let ruled = job_for_estimator(&job, COLLECT);
        assert_eq!(ruled.job.accel().path_cache, None);
        assert_eq!(ruled.notes, [EXIT_COLLECTION_NOTE]);
        if let JobKind::TiltVideo(video) = &ruled.job.kind {
            assert!(!video.keep_path_cache, "a video keeps no cache that is off");
        }
        // Branching keeps the cache (and a video keeps asking to persist it).
        let kept = job_for_estimator(&job, BRANCHING);
        assert_eq!(kept.job.accel().path_cache, job.accel().path_cache);
        if let (JobKind::TiltVideo(before), JobKind::TiltVideo(after)) = (&job.kind, &kept.job.kind)
        {
            assert!(before.keep_path_cache, "the fixture keeps the cache");
            assert_eq!(after.keep_path_cache, before.keep_path_cache);
        }
    }
}

#[test]
fn a_frame_folder_of_the_recorded_estimator_is_refused_with_the_way_out() {
    use super::{execute::restart_video_output, tests::test_dir, video_revision::frame_revision};
    use crate::{
        bridge::export_thread::RenderTaps,
        gui::tilt::video_export::{ownership::VideoFolder, params::FramePlan},
    };

    let original = video_job(&accel(false));
    let revised = job_for_estimator(&original, COLLECT).job;
    assert_eq!(original.token, revised.token, "the owner is stable");
    let revision = |job: &RenderJobFile| {
        let JobKind::TiltVideo(video) = &job.kind else {
            panic!("expected a video")
        };
        frame_revision(job, video, &RenderTaps::default()).unwrap()
    };
    let original_revision = revision(&original);
    let revised_revision = revision(&revised);
    assert_ne!(original_revision, revised_revision);
    let dir = test_dir("estimator_generations");
    let three = FramePlan::of(&[0], 0.0, 2.0, 1.0);
    let folder = VideoFolder::acquire(&dir, &original.token).unwrap();
    let (old, first) = folder.frames(&original_revision, &three).unwrap();
    assert_eq!(first, vec![false; 3]);
    assert_eq!(
        folder.frames(&original_revision, &three).unwrap().0.dir(),
        old.dir()
    );
    let hint = folder
        .frames(&revised_revision, &three)
        .err()
        .expect("estimator change is refused")
        .to_string();
    assert!(hint.contains("--restart"), "{hint}");
    assert!(hint.contains("Restart"), "{hint}");
    assert!(!hint.contains("--estimator"), "{hint}");
    assert!(!hint.contains("--path-cache"), "{hint}");
    drop(folder);

    let mut unrelated = original;
    unrelated.token = "ffffffffffffffffffffffffffffffff".into();
    assert!(VideoFolder::acquire(&dir, &unrelated.token).is_err());
    assert!(restart_video_output(&unrelated.token, &dir).is_err());

    let restarted = VideoFolder::acquire(&dir, &revised.token).unwrap();
    restarted.restart().unwrap();
    let (new, eligible) = restarted.frames(&revised_revision, &three).unwrap();
    assert_ne!(new.dir(), dir);
    assert_eq!(eligible, vec![false; 3]);
    let flags = restarted
        .frames(&original_revision, &three)
        .err()
        .expect("the predecessor no longer owns this generation")
        .to_string();
    assert!(flags.contains("--path-cache"), "{flags}");
    assert!(flags.contains("--restart"), "{flags}");
    assert!(flags.contains("Restart"), "{flags}");
    assert!(!flags.contains("--estimator"), "{flags}");
    drop(restarted);
    let _ = std::fs::remove_dir_all(&dir);
}
