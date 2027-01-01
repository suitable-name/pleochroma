use super::*;
use crate::bridge::{export_thread::RemoteSelection, render_thread::RenderContext};
use pleochroma::{
    color::ColorSpace,
    optics::raytracer::{DEFAULT_POSE, LightingPreset},
};
use std::sync::Mutex;

/// A scene captured from the live render with the Stone Shadow, a Tray Reflection of `0.06` and a
/// posed stone.
fn effects_scene() -> SceneSnapshot {
    SceneSnapshot::capture(&Mutex::new(RenderContext {
        stone_pose: pleochroma::render_setup::StonePose {
            tilt_deg: 60.0,
            turn_deg: 20.0,
            spin_deg: 0.0,
        },
        switches: crate::bridge::render_thread::PictureSwitches {
            stone_shadow: true,
            ..Default::default()
        },
        tray_reflection: 0.06,
        ..RenderContext::default()
    }))
    .expect("Diamond resolves")
}

/// The frames of a tilt video start from the stone as designed: the Stone Pose of the
/// captured scene is left out, whatever the tray effects are. The effects are the request
/// scene's own, so the frame scene keeps what it holds.
#[test]
fn the_tilt_frames_clear_the_stone_pose_and_keep_the_scenes_tray_effects() {
    let scene = effects_scene();
    assert!(!scene.stone_pose.is_identity(), "the capture carries it");
    let frame = tilt_frame_scene(&scene, 64, 64);
    assert!(frame.stone_pose.is_identity());
    assert!(frame.tray.stone_shadow());
    assert_eq!(frame.tray.reflection().to_bits(), 0.06f32.to_bits());

    let mut bare = scene;
    apply_tray_effects(&mut bare, TiltTrayEffects::default());
    let frame = tilt_frame_scene(&bare, 64, 64);
    assert!(!frame.tray.stone_shadow());
    assert_eq!(frame.tray.reflection().to_bits(), 0);
}

/// The video's switches decide the effects: both off clears them (the video as it always was),
/// each switch keeps its own effect only, the shadow comes on whatever the live render held,
/// and a Tray Reflection that is Off in the live render takes the video's own 4 %.
#[test]
fn the_videos_switches_decide_the_shadow_and_the_reflection() {
    let live = effects_scene();

    let mut off = live.clone();
    apply_tray_effects(&mut off, TiltTrayEffects::default());
    assert!(!off.tray.stone_shadow());
    assert_eq!(off.tray.reflection().to_bits(), 0);

    let mut shadow = live.clone();
    apply_tray_effects(
        &mut shadow,
        TiltTrayEffects {
            stone_shadow: true,
            tray_reflection: false,
        },
    );
    assert!(shadow.tray.stone_shadow());
    assert_eq!(shadow.tray.reflection().to_bits(), 0);

    let mut mirror = live;
    apply_tray_effects(
        &mut mirror,
        TiltTrayEffects {
            stone_shadow: false,
            tray_reflection: true,
        },
    );
    assert!(!mirror.tray.stone_shadow());
    assert_eq!(
        mirror.tray.reflection().to_bits(),
        0.06f32.to_bits(),
        "the live render's strength is kept"
    );

    // A live render with both off: the switches turn them on, the reflection at 4 %.
    let mut plain = SceneSnapshot::capture(&Mutex::new(RenderContext {
        tray_reflection: 0.0,
        ..RenderContext::default()
    }))
    .expect("Diamond resolves");
    apply_tray_effects(
        &mut plain,
        TiltTrayEffects {
            stone_shadow: true,
            tray_reflection: true,
        },
    );
    assert!(plain.tray.stone_shadow());
    assert_eq!(
        plain.tray.reflection().to_bits(),
        DEFAULT_VIDEO_TRAY_REFLECTION.to_bits()
    );
    assert!(plain.tray.stone_closed(), "the Diamond is a closed stone");
}

/// Under the Grading tray a tilt video's captured scene keeps both switches, and no
/// frame scene applies or sends either option. Fails if the snapshot's scope still names only
/// the contrast view. The light tent is the control.
#[test]
fn a_tilt_video_under_the_grading_tray_gives_valid_frames() {
    let mut scene = effects_scene();
    let effects = TiltTrayEffects {
        stone_shadow: true,
        tray_reflection: true,
    };
    for (preset, applies) in [
        (LightingPreset::IsoHemisphere, false),
        (LightingPreset::Aset, false),
        (LightingPreset::LightTent, true),
    ] {
        scene.lighting_preset = preset;
        apply_tray_effects(&mut scene, effects);
        let frame = tilt_frame_scene(&scene, 64, 64);
        assert!(frame.tray.stone_shadow(), "{preset:?}: the choice is kept");
        assert_eq!(frame.tray.reflection().to_bits(), 0.06f32.to_bits());
        assert_eq!(frame.stone_shadow_enabled(), applies, "{preset:?}");
        assert_eq!(frame.tray_reflection_applies(), applies, "{preset:?}");
        assert_eq!(frame.remote_stone_shadow(), applies, "{preset:?}");
        assert_eq!(frame.remote_tray_reflection() > 0.0, applies, "{preset:?}");
    }
}

/// A stone that closes no solid is looked at again for the new values, so a remote scene never
/// carries an effect the worker would refuse.
#[test]
fn the_videos_effects_leave_a_stone_that_is_not_closed_out_of_the_remote_scene() {
    let mut open = SceneSnapshot::capture(&Mutex::new(RenderContext {
        tray_reflection: 0.0,
        active_planes: std::sync::Arc::new(Vec::new()),
        ..RenderContext::default()
    }))
    .expect("Diamond resolves");
    assert!(
        open.tray.stone_closed(),
        "nothing was asked for, so nothing looked"
    );
    apply_tray_effects(
        &mut open,
        TiltTrayEffects {
            stone_shadow: true,
            tray_reflection: true,
        },
    );
    assert!(!open.tray.stone_closed());
    assert!(!open.remote_stone_shadow());
    assert_eq!(open.remote_tray_reflection().to_bits(), 0);
}

/// A fresh, empty folder for one test.
pub(in crate::gui::tilt::video_export) fn test_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("tilt_frames_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A three-frame, 8 x 8, one-sample CPU sweep into `dir`.
pub(in crate::gui::tilt::video_export) fn request(dir: &Path) -> VideoExportRequest {
    VideoExportRequest {
        scene: SceneSnapshot::capture(&Mutex::new(RenderContext::default()))
            .expect("Diamond resolves"),
        axes: vec![0],
        start_deg: -2.0,
        end_deg: 2.0,
        step_deg: 2.0,
        total_frames: 3,
        fps: 30,
        width: 8,
        height: 8,
        samples_per_pixel: 1,
        color_space: ColorSpace::Srgb,
        out_dir: dir.to_path_buf(),
        out_name: "test".to_string(),
        selection: metrics::MetricSelection::default(),
        curves: Vec::new(),
        keep_frames: true,
        remote: RemoteSelection::local_only(),
        local_compute: LocalComputeTarget::Cpu,
        adaptive: None,
        path_cache: None,
    }
}

fn render_frames(
    request: &VideoExportRequest,
    resume: bool,
    cancel: &AtomicBool,
    reporter: &mut dyn FrameReporter,
) -> FramesOutcome {
    let folder =
        super::super::ownership::VideoFolder::acquire(&request.out_dir, "fixture").unwrap();
    let (owned, existing) = folder.frames("fixture-revision", &request.plan()).unwrap();
    if !resume {
        assert!(
            existing.iter().all(|&present| !present),
            "the fixture starts fresh"
        );
    }
    render_frames_tapped(
        request,
        &owned,
        existing,
        &RenderTaps::default(),
        cancel,
        reporter,
    )
}

/// The plan of one axis with `frames` frames.
fn plan_of(frames: usize) -> params::FramePlan {
    let end = u32::try_from(frames - 1).expect("a small video");
    params::FramePlan::of(&[0], 0.0, f64::from(end), 1.0)
}

fn seed_owned_frame(dir: &Path, index: usize, total: usize) {
    let folder = super::super::ownership::VideoFolder::acquire(dir, "fixture").unwrap();
    let (owned, _) = folder
        .frames("fixture-revision", &plan_of(total))
        .unwrap();
    let picture = super::super::ownership::FramePicture {
        width: 8,
        height: 8,
        rgba: &[7; 8 * 8 * 4],
        color_space: pleochroma::color::ColorSpace::Srgb,
    };
    owned
        .publish_png(&frame_path(owned.dir(), index, total), &picture)
        .unwrap();
}

#[derive(Default)]
struct Recorder {
    saved: Vec<(usize, usize)>,
    progress_ticks: usize,
    /// Every `work_done` share, in order: it grows only on a rendered frame.
    work: Vec<f64>,
    /// `(index, total, fraction, stage)` of every progress message.
    seen: Vec<(usize, usize, f32, Option<JobStage>)>,
}

impl FrameReporter for Recorder {
    fn frame_progress(&mut self, progress: FrameProgress) {
        self.progress_ticks += 1;
        self.seen.push((
            progress.index,
            progress.total,
            progress.fraction,
            progress.stage,
        ));
    }

    fn frame_saved(&mut self, index: usize, frames_done: usize, _: usize, _: f32) {
        self.saved.push((index, frames_done));
    }

    fn work_done(&mut self, fraction: f64) {
        self.work.push(fraction);
    }
}

#[test]
fn without_skip_existing_every_frame_is_rendered_and_written() {
    let dir = test_dir("all");
    let mut recorder = Recorder::default();
    let outcome = render_frames(
        &request(&dir),
        false,
        &AtomicBool::new(false),
        &mut recorder,
    );
    let FramesOutcome::Done(paths) = outcome else {
        panic!("expected every frame to render");
    };
    assert_eq!(paths.len(), 3);
    assert!(paths.iter().all(|path| path.is_file()));
    assert_eq!(recorder.saved, vec![(0, 1), (1, 2), (2, 3)]);
    assert!(recorder.progress_ticks > 0);
    assert!(!holds_partials(&dir), "no partial file may be left behind");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Every message names its frame, a bar inside 0 to 1 and the stage; the diagnostics pass is
/// a stage in the second half of the bar.
#[test]
fn a_frames_progress_carries_its_frame_its_bar_and_its_stage() {
    use pleochroma::renderer::optical_overlay::OpticalPresentation;
    let run = |name: &str, diagnostics: bool| {
        let dir = test_dir(name);
        let mut request = request(&dir);
        if diagnostics {
            request.scene.optical_diagnostics = Some(OpticalPresentation::default());
        }
        let mut recorder = Recorder::default();
        let outcome = render_frames(&request, false, &AtomicBool::new(false), &mut recorder);
        assert!(matches!(outcome, FramesOutcome::Done(ref paths) if paths.len() == 3));
        assert_ne!(
            recorder.seen,
            [] as [(usize, usize, f32, Option<JobStage>); 0]
        );
        let _ = std::fs::remove_dir_all(&dir);
        recorder.seen
    };

    let plain = run("progress", false);
    for &(index, total, fraction, stage) in &plain {
        assert_eq!(total, 3);
        assert!(index < 3);
        assert_eq!(stage, None);
        assert!((0.0..=1.0).contains(&fraction), "{fraction}");
    }
    for frame in 0..3 {
        let bars: Vec<f32> = plain
            .iter()
            .filter(|entry| entry.0 == frame)
            .map(|entry| entry.2)
            .collect();
        assert!(bars.windows(2).all(|pair| pair[0] <= pair[1]), "{bars:?}");
        assert_eq!(bars.last().copied(), Some(1.0));
    }

    let staged = run("progress_diag", true);
    for &(_, _, fraction, stage) in &staged {
        match stage {
            None => assert!(fraction <= 0.5, "{fraction}"),
            Some(stage) => {
                assert_eq!(stage, JobStage::Diagnostics);
                assert!(fraction >= 0.5, "{fraction}");
            }
        }
    }
    for frame in 0..3 {
        assert_eq!(
            staged.iter().rfind(|entry| entry.0 == frame),
            Some(&(frame, 3, 1.0, Some(JobStage::Diagnostics)))
        );
    }
}

#[test]
fn skip_existing_renders_only_the_missing_frames_and_leaves_the_others_alone() {
    let dir = test_dir("skip");
    let request = request(&dir);
    let first = frame_path(&dir, 0, 3);
    seed_owned_frame(&dir, 0, 3);
    let mut recorder = Recorder::default();
    let outcome = render_frames(&request, true, &AtomicBool::new(false), &mut recorder);
    assert!(matches!(outcome, FramesOutcome::Done(ref paths) if paths.len() == 3));
    assert_eq!(recorder.saved, vec![(1, 2), (2, 3)]);
    assert_eq!(
        image::open(&first).unwrap().to_rgba8().as_raw()[0],
        7,
        "the frame that was already there must not be rendered again"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_cancel_between_frames_reports_the_frames_on_disk() {
    struct CancelAfterFirst<'a>(&'a AtomicBool);
    impl FrameReporter for CancelAfterFirst<'_> {
        fn frame_progress(&mut self, _: FrameProgress) {}
        fn frame_saved(&mut self, _: usize, _: usize, _: usize, _: f32) {
            self.0.store(true, Ordering::Relaxed);
        }
    }
    let dir = test_dir("cancel");
    let cancel = AtomicBool::new(false);
    let outcome = render_frames(
        &request(&dir),
        false,
        &cancel,
        &mut CancelAfterFirst(&cancel),
    );
    assert!(matches!(
        outcome,
        FramesOutcome::Cancelled { frames_done: 1 }
    ));
    assert_eq!(existing_frames(&dir, 3), vec![true, false, false]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_diagnostic_legend_is_reused_and_never_replaced_in_place() {
    use pleochroma::renderer::optical_overlay::OpticalPresentation;
    let dir = test_dir("legend");
    let owner = super::super::ownership::VideoFolder::acquire(&dir, "fixture").unwrap();
    let (original, _) = owner.frames("original", &plan_of(3)).unwrap();
    let mut request = request(original.dir());
    request.scene.optical_diagnostics = Some(OpticalPresentation::default());
    prepare_legend(&request).expect("a fresh run writes the legend");
    let legend = dir.join(LEGEND_FILE);
    let bytes = std::fs::read(&legend).unwrap();
    assert!(!dir.join("frame_001.optical.txt").exists());
    prepare_legend(&request).expect("the same settings may resume");

    request.scene.optical_diagnostics = Some(OpticalPresentation {
        opacity: 0.9,
        ..OpticalPresentation::default()
    });
    assert!(prepare_legend(&request).is_err());
    let (changed, existing) = owner.frames("changed", &plan_of(3)).unwrap();
    assert!(existing.iter().all(|&value| !value));
    request.out_dir = changed.dir().to_path_buf();
    prepare_legend(&request).expect("the new generation has its own legend");
    assert_ne!(
        std::fs::read(changed.dir().join(LEGEND_FILE)).unwrap(),
        bytes
    );
    request.scene.optical_diagnostics = None;
    request.out_dir = dir.clone();
    prepare_legend(&request).expect("a clean render does not need a legend");
    assert_eq!(std::fs::read(legend).unwrap(), bytes);
    drop(owner);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn remote_only_builds_no_local_compute_and_the_other_choices_keep_the_apps() {
    for local in [
        LocalComputeTarget::Cpu,
        LocalComputeTarget::CpuGpu,
        LocalComputeTarget::Gpu,
    ] {
        assert_eq!(
            frame_local_compute(ComputeTarget::RemoteOnly, local),
            LocalComputeTarget::Cpu,
            "Remote only must not set up a GPU or a hybrid probe"
        );
        assert_eq!(frame_local_compute(ComputeTarget::LocalOnly, local), local);
        assert_eq!(frame_local_compute(ComputeTarget::Both, local), local);
    }
}

/// Remote only with no reachable remote fails the first frame with a message and traces
/// nothing locally: no frame file appears.
#[test]
fn remote_only_without_a_remote_fails_instead_of_tracing_locally() {
    let dir = test_dir("remote_only");
    let mut request = request(&dir);
    request.remote = RemoteSelection {
        compute_target: ComputeTarget::RemoteOnly,
        ..RemoteSelection::local_only()
    };
    let mut recorder = Recorder::default();
    let outcome = render_frames(&request, false, &AtomicBool::new(false), &mut recorder);
    let FramesOutcome::Failed {
        message,
        frames_done,
    } = outcome
    else {
        panic!("expected the video to fail without a remote");
    };
    assert!(message.starts_with("Frame 1 of 3: "), "{message}");
    assert_eq!(frames_done, 0);
    assert_eq!(recorder.saved.len(), 0);
    assert!(!holds_frames(&dir), "nothing may be traced locally");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Table-up, every axis of a multi-axis video shows the stone the way the first axis
/// does: the rolled image basis equals the first axis's, so the joints do not jump.
#[test]
fn axis_roll_makes_face_up_look_the_same_on_every_axis() {
    use pleochroma::optics::raytracer::Camera;
    let axes = [1, 3, 0, 2];
    let face_up = |axis: usize| {
        let (yaw, pitch) = tilt_hover_preview::camera_pose_for_axis_tilt(axis, 0.0);
        Camera::new(yaw, pitch, 2.4, 40.0)
            .expect("a fixed pose is a valid camera")
            .with_roll(axis_roll(&axes, axis))
    };
    let first = face_up(axes[0]);
    for axis in axes {
        let camera = face_up(axis);
        assert!(
            camera.right.distance(first.right) < 1e-5,
            "axis {axis}: right {:?} vs {:?}",
            camera.right,
            first.right
        );
        assert!(camera.up.distance(first.up) < 1e-5, "axis {axis}");
    }
    assert_eq!(axis_roll(&[2], 2), 0.0, "one axis is never rolled");
}

/// The video's eye (height and distance) is the stone's own framing: two captures that
/// differ only in the viewport's zoom, pan and orbit give the very same camera at every
/// pose, centred and at the fitted distance. (The old frames carried the viewport's pan and
/// zoom, which put the stone high and large with its top cut off.)
#[test]
fn the_videos_camera_ignores_the_viewports_zoom_pan_and_orbit() {
    use pleochroma::optics::raytracer::Camera;
    let capture = |distance: f32, camera_pan: [f32; 2], yaw: f32, pitch: f32| {
        SceneSnapshot::capture(&Mutex::new(RenderContext {
            yaw,
            pitch,
            camera_pan,
            distance,
            ..RenderContext::default()
        }))
        .expect("Diamond resolves")
    };
    let near_and_high = tilt_frame_scene(&capture(1.1, [0.2, 0.9], 2.0, 1.2), 512, 512);
    let far_and_low = tilt_frame_scene(&capture(6.0, [-0.5, -0.7], -1.0, 0.1), 512, 512);
    assert_eq!(near_and_high.camera_pan, [0.0, 0.0]);
    assert_eq!(far_and_low.camera_pan, [0.0, 0.0]);
    assert_eq!(
        near_and_high.distance.to_bits(),
        far_and_low.distance.to_bits()
    );
    let fitted = video_distance(&near_and_high.active_planes, 512, 512);
    assert_eq!(near_and_high.distance.to_bits(), fitted.to_bits());
    let eye = |scene: &SceneSnapshot, axis: usize, tilt_deg: f64| {
        let (yaw, pitch) = tilt_hover_preview::camera_pose_for_axis_tilt(axis, tilt_deg);
        Camera::new(yaw, pitch, scene.distance, 40.0)
            .expect("the video's pose is a valid camera")
            .with_roll(scene.camera_roll)
            .with_pan(scene.camera_pan)
            .origin
    };
    for (axis, tilt_deg) in [(0, 0.0), (0, 35.0), (2, -20.0)] {
        assert_eq!(
            eye(&near_and_high, axis, tilt_deg),
            eye(&far_and_low, axis, tilt_deg),
            "axis {axis} at {tilt_deg} degrees"
        );
    }
}

/// The distance in two halves, the stone and the picture, is the distance.
#[test]
fn the_split_distance_is_the_old_distance() {
    let planes = pleochroma::geometry::cuts::StandardGemCuts::standard_round_brilliant();
    for (width, height) in [(512, 512), (1920, 1080), (720, 1280)] {
        assert_eq!(
            distance_for(stone_radius(&planes), width, height).to_bits(),
            video_distance(&planes, width, height).to_bits(),
            "{width}x{height}"
        );
    }
    assert_eq!(stone_radius(&[]), None);
    assert_eq!(
        distance_for(None, 512, 512).to_bits(),
        DEFAULT_POSE.distance.to_bits()
    );
}

/// A wider-than-tall picture fits the stone by its height, a taller-than-wide one pulls the
/// eye back to fit its width, and planes that close no solid use the default distance.
#[test]
fn the_video_distance_follows_the_picture_and_the_stone() {
    let scene =
        SceneSnapshot::capture(&Mutex::new(RenderContext::default())).expect("Diamond resolves");
    let planes = &scene.active_planes;
    let square = video_distance(planes, 512, 512);
    assert!(square > 0.0);
    assert_eq!(
        video_distance(planes, 1920, 1080).to_bits(),
        square.to_bits()
    );
    assert!(video_distance(planes, 720, 1280) > square);
    assert_eq!(
        video_distance(&[], 512, 512).to_bits(),
        DEFAULT_POSE.distance.to_bits()
    );
}

#[test]
fn a_frame_count_that_does_not_match_the_sweep_fails_before_rendering() {
    let dir = test_dir("mismatch");
    let mut request = request(&dir);
    request.axes = vec![0, 2];
    let outcome = render_frames(
        &request,
        false,
        &AtomicBool::new(false),
        &mut Recorder::default(),
    );
    assert!(matches!(
        outcome,
        FramesOutcome::Failed { frames_done: 0, .. }
    ));
    assert!(!holds_frames(&dir));

    request.axes = vec![0];
    let poses = request.plan().total();
    request.total_frames = poses + 1;
    for (existing, on_disk) in [(vec![true, true, false], 2), (Vec::new(), 0)] {
        let Err(FramesOutcome::Failed {
            message,
            frames_done,
        }) = Sweep::plan(&request, existing)
        else {
            panic!("a sweep that does not fit fails");
        };
        assert_eq!(frames_done, on_disk);
        assert_eq!(
            message,
            format!(
                "The sweep gives {poses} frames, but the video expects {}.",
                poses + 1
            )
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

fn holds_partials(dir: &Path) -> bool {
    std::fs::read_dir(dir)
        .unwrap()
        .filter_map(Result::ok)
        .any(|entry| entry.file_name().to_string_lossy().starts_with(".pleochroma-stage-"))
}

#[test]
fn foreign_frame_names_and_partials_do_not_authorize_cleanup() {
    let dir = test_dir("no-cleanup");
    let folder = super::super::ownership::VideoFolder::acquire(&dir, "fixture").unwrap();
    let (owned, _) = folder.frames("fixture-revision", &plan_of(3)).unwrap();
    let same_name = frame_path(&dir, 1, 3);
    for path in [
        &same_name,
        &dir.join("frame_notes.png"),
        &dir.join("other.partial"),
    ] {
        std::fs::write(path, b"foreign").unwrap();
    }
    let (recovered, existing) = folder.frames("fixture-revision", &plan_of(3)).unwrap();
    assert_ne!(
        owned.dir(),
        recovered.dir(),
        "the foreign numbered frame forces a new generation"
    );
    assert_eq!(existing, vec![false; 3]);
    for path in [
        &same_name,
        &dir.join("frame_notes.png"),
        &dir.join("other.partial"),
    ] {
        assert_eq!(std::fs::read(path).unwrap(), b"foreign");
    }
    drop(folder);
    let _ = std::fs::remove_dir_all(&dir);
}

mod repeats;
mod texts;
