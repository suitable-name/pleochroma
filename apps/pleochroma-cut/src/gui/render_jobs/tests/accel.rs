//! The accelerations a job freezes: adaptive sampling and the path cache, and
//! the detail lines that name them.

use super::*;
use crate::gui::render_jobs::execute;

/// The request the queue builds from the video job `job`, with its frames under `out_dir`.
fn rebuilt_request(job: &RenderJobFile, out_dir: PathBuf) -> VideoExportRequest {
    let pleochroma_render_jobs::JobKind::TiltVideo(video) = &job.kind else {
        unreachable!("a video stays a video")
    };
    convert::video_request_from_job(
        job,
        video,
        capture(RenderContext::default()),
        out_dir,
        RemoteSelection::local_only(),
        LocalComputeTarget::Cpu,
    )
}

/// The dialog's adaptive-sampling choice is frozen into a still job and a video job, comes back
/// from the file, and a job without it is the job it was.
#[test]
fn adaptive_sampling_is_frozen_into_still_and_video_jobs_and_off_adds_nothing() {
    use pleochroma::renderer::adaptive::{AdaptiveSettings, TARGET_NOISE_PRESETS};
    let dir = test_dir("adaptive-freeze");
    let scene = capture(RenderContext::default());
    let remote = RemoteSelection::local_only();
    let output = dir.join("adaptive-job.png");
    let plain = convert::build_still_job(
        &still_inputs(&scene, tiny_params(), &remote, &output),
        1_791_302_580,
    )
    .expect("the job builds");
    let plain_text = codec::to_text(&plain).expect("the job encodes");
    assert!(
        !plain_text.contains("accel"),
        "off writes no acceleration key"
    );

    let draft = AdaptiveSettings {
        target_noise: TARGET_NOISE_PRESETS[2].1,
        ..AdaptiveSettings::provisional(2)
    };
    let mut inputs = still_inputs(&scene, tiny_params(), &remote, &output);
    inputs.adaptive = Some(draft);
    let job = convert::build_still_job(&inputs, 1_791_302_580).expect("the job builds");
    let back = codec::from_text(&codec::to_text(&job).expect("the job encodes")).expect("decodes");
    let pleochroma_render_jobs::JobKind::Still(still) = &back.kind else {
        unreachable!("a still stays a still")
    };
    assert_eq!(still.accel.adaptive, Some(draft));

    // The executor's own reading of the file caps the stored settings at the job's samples.
    assert_eq!(
        execute::job_adaptive_settings(&back).map(|settings| settings.max_spp),
        Some(2)
    );
    assert_eq!(execute::job_adaptive_settings(&plain), None);

    // A video, through its request and back into the request the executor builds.
    let video = video_job(&dir.join("clip-off"), false);
    assert_eq!(execute::job_adaptive_settings(&video), None);
    let mut request = VideoExportRequest {
        scene: capture(RenderContext::default()),
        axes: vec![0],
        start_deg: -2.0,
        end_deg: 2.0,
        step_deg: 2.0,
        total_frames: 3,
        fps: 30,
        width: 16,
        height: 16,
        samples_per_pixel: 2,
        color_space: ColorSpace::Srgb,
        out_dir: dir.join("clip-on"),
        out_name: "clip".to_string(),
        selection: metrics::MetricSelection::default(),
        curves: Vec::new(),
        keep_frames: false,
        remote: RemoteSelection::local_only(),
        local_compute: LocalComputeTarget::Cpu,
        adaptive: Some(draft),
        path_cache: None,
    };
    let video = convert::build_video_job(
        &request,
        "Test video".to_string(),
        DesignInfo::default(),
        "clip".to_string(),
        0,
    )
    .expect("the video job builds");
    let video = codec::from_text(&codec::to_text(&video).expect("encodes")).expect("decodes");
    let pleochroma_render_jobs::JobKind::TiltVideo(frozen) = &video.kind else {
        unreachable!("a video stays a video")
    };
    assert_eq!(frozen.accel.adaptive, Some(draft));
    assert!(!frozen.keep_path_cache);
    let rebuilt = rebuilt_request(&video, dir.join("clip-on"));
    assert_eq!(
        rebuilt.adaptive,
        Some(AdaptiveSettings {
            max_spp: 2,
            ..draft
        })
    );
    assert_eq!(rebuilt.adaptive, execute::job_adaptive_settings(&video));
    request.adaptive = None;
    let off = convert::build_video_job(
        &request,
        "Test video".to_string(),
        DesignInfo::default(),
        "clip".to_string(),
        0,
    )
    .expect("the video job builds");
    assert!(!codec::to_text(&off).expect("encodes").contains("accel"));
    let rebuilt = rebuilt_request(&off, dir.join("clip-on"));
    assert_eq!(rebuilt.adaptive, execute::job_adaptive_settings(&off));
    assert_eq!(rebuilt.adaptive, None);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The job list's detail line says "adaptive" with the Target Noise entry, and says nothing for
/// an ordinary job.
#[cfg(feature = "adaptive-sampling")]
#[test]
fn the_detail_line_names_adaptive_sampling_and_its_target_noise() {
    use pleochroma::renderer::adaptive::{AdaptiveSettings, NoiseMetric, TARGET_NOISE_PRESETS};
    assert_eq!(convert::adaptive_detail(None), "");
    for (label, target) in TARGET_NOISE_PRESETS {
        let settings = AdaptiveSettings {
            target_noise: target,
            ..AdaptiveSettings::provisional(1024)
        };
        assert_eq!(
            convert::adaptive_detail(Some(&settings)),
            format!(" \u{b7} adaptive ({label})")
        );
    }
    let odd = AdaptiveSettings {
        target_noise: 0.0123,
        ..AdaptiveSettings::provisional(1024)
    };
    assert_eq!(
        convert::adaptive_detail(Some(&odd)),
        " \u{b7} adaptive (Custom)"
    );
    let absolute = AdaptiveSettings {
        metric: NoiseMetric::AbsoluteDeltaE,
        target_noise: 1.0,
        ..AdaptiveSettings::provisional(1024)
    };
    assert_eq!(
        convert::adaptive_detail(Some(&absolute)),
        " \u{b7} adaptive (Custom)"
    );
}

/// Without the `adaptive-sampling` feature no adaptive pass renders, so the job list never
/// says "adaptive", even for a job file that asks for it.
#[cfg(not(feature = "adaptive-sampling"))]
#[test]
fn the_detail_line_says_nothing_about_adaptive_sampling_in_a_build_without_it() {
    use pleochroma::renderer::adaptive::AdaptiveSettings;
    assert_eq!(convert::adaptive_detail(None), "");
    let settings = AdaptiveSettings::provisional(1024);
    assert_eq!(convert::adaptive_detail(Some(&settings)), "");
}

/// The dialog's path-cache choice is frozen into a still job and a video job, comes back from
/// the file as the taps the executor builds, and a job without it adds nothing.
#[test]
fn the_path_cache_is_frozen_into_still_and_video_jobs_and_off_adds_nothing() {
    use pleochroma::renderer::accel::PathCacheSettings;
    let dir = test_dir("cache-freeze");
    let scene = capture(RenderContext::default());
    let remote = RemoteSelection::local_only();
    let output = dir.join("cache-job.png");
    let plain = convert::build_still_job(
        &still_inputs(&scene, tiny_params(), &remote, &output),
        1_791_302_580,
    )
    .expect("the job builds");
    assert_eq!(execute::job_path_cache_settings(&plain), None);
    assert!(
        !codec::to_text(&plain)
            .expect("the job encodes")
            .contains("path_cache")
    );

    let kept = PathCacheSettings {
        persist: true,
        ..PathCacheSettings::default()
    };
    let mut inputs = still_inputs(&scene, tiny_params(), &remote, &output);
    inputs.path_cache = Some(kept);
    let job = convert::build_still_job(&inputs, 1_791_302_580).expect("the job builds");
    let back = codec::from_text(&codec::to_text(&job).expect("the job encodes")).expect("decodes");
    assert_eq!(execute::job_path_cache_settings(&back), Some(kept));

    // A video: the frame caches reach the disk only with "Keep Path Cache for This Video".
    let mut request = VideoExportRequest {
        scene: capture(RenderContext::default()),
        axes: vec![0],
        start_deg: -2.0,
        end_deg: 2.0,
        step_deg: 2.0,
        total_frames: 3,
        fps: 30,
        width: 16,
        height: 16,
        samples_per_pixel: 2,
        color_space: ColorSpace::Srgb,
        out_dir: dir.join("clip"),
        out_name: "clip".to_string(),
        selection: metrics::MetricSelection::default(),
        curves: Vec::new(),
        keep_frames: false,
        remote: RemoteSelection::local_only(),
        local_compute: LocalComputeTarget::Cpu,
        adaptive: None,
        path_cache: Some(PathCacheSettings::default()),
    };
    for keep in [false, true] {
        request.path_cache = Some(PathCacheSettings {
            persist: keep,
            ..PathCacheSettings::default()
        });
        let video = convert::build_video_job(
            &request,
            "Test video".to_string(),
            DesignInfo::default(),
            "clip".to_string(),
            0,
        )
        .expect("the video job builds");
        let video = codec::from_text(&codec::to_text(&video).expect("encodes")).expect("decodes");
        let pleochroma_render_jobs::JobKind::TiltVideo(frozen) = &video.kind else {
            unreachable!("a video stays a video")
        };
        assert_eq!(frozen.keep_path_cache, keep);
        assert!(frozen.accel.path_cache.is_some());
        assert_eq!(
            execute::job_path_cache_settings(&video).map(|cache| cache.persist),
            Some(keep)
        );
        let rebuilt = rebuilt_request(&video, dir.join("clip"));
        assert_eq!(rebuilt.path_cache.map(|cache| cache.persist), Some(keep));
        assert_eq!(rebuilt.path_cache, execute::job_path_cache_settings(&video));
    }
    request.path_cache = None;
    let off = convert::build_video_job(
        &request,
        "Test video".to_string(),
        DesignInfo::default(),
        "clip".to_string(),
        0,
    )
    .expect("the video job builds");
    assert!(!codec::to_text(&off).expect("encodes").contains("accel"));
    assert_eq!(execute::job_path_cache_settings(&off), None);
    assert_eq!(rebuilt_request(&off, dir.join("clip")).path_cache, None);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The job list's detail line says "path cache" when it is on and nothing when it is off.
#[test]
fn the_detail_line_names_the_path_cache() {
    use pleochroma::renderer::accel::PathCacheSettings;
    assert_eq!(convert::path_cache_detail(None), "");
    assert_eq!(
        convert::path_cache_detail(Some(&PathCacheSettings::default())),
        " \u{b7} path cache"
    );
}
