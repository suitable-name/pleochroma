use super::running::{RUNNING, RunningExport};
use super::super::{
    stone_measures::{StoneMeasures, Wanted},
    test_presets::{preset, usable},
};
use super::*;
use crate::{
    gui::render::stone_pose::product_shot,
    settings::{LightingPreset as SavedLightingPreset, model::PresetShadowFlags},
};
use pleochroma::{render_setup::StonePose, renderer::env_map::HdrOrientation};
use std::{sync::Mutex, time::Instant};

/// In a fan-out the note about a finished picture does not take the bar back.
#[test]
fn a_note_after_the_picture_leaves_the_dialogs_bar_alone() {
    let now = Instant::now();
    let mut timeline = PictureTimeline::default();
    let tick = export_thread::ExportProgress::Tracing(export_thread::TracingTick {
        fraction: 1.0,
        samples_done: 100,
        samples_total: 100,
        preview: None,
    });
    let note = export_thread::ExportProgress::Note("The picture lost light.".to_owned());
    let first = dialog_progress(&mut timeline, (0, 3), &tick, now);
    let second = dialog_progress(&mut timeline, (0, 3), &note, now);
    for view in [&first, &second] {
        assert!((view.bar - 1.0 / 3.0).abs() < 1e-6, "{view:?}");
        assert!(view.stage_text.is_empty(), "{view:?}");
    }
    assert_eq!(first.samples, Some((100, 100)));
    assert_eq!(second.samples, None);
}

/// A worker that could not be launched is booked as one failure
/// under its message, the index moves on (so the queue can finish and the next export
/// starts) and nothing counts as completed or cancelled.
#[test]
fn a_failed_worker_launch_is_one_failure_and_the_queue_moves_on() {
    let launch = export_thread::ExportOutcome::Failed(export_thread::ExportFailure::render(
        "could not start",
    ));
    let (mut completed, mut failures, mut cancelled, mut index) =
        (Vec::<PathBuf>::new(), Vec::<String>::new(), false, 3_usize);
    let mut handle = None;
    record_job_outcome(
        &mut handle,
        &mut JobTally {
            completed: &mut completed,
            failures: &mut failures,
            cancelled: &mut cancelled,
            current_index: &mut index,
        },
        launch,
    );
    assert_eq!(failures, vec!["could not start".to_string()]);
    assert_eq!(completed, [] as [PathBuf; 0]);
    assert!(!cancelled);
    assert_eq!(index, 4);
    assert!(handle.is_none());
}

/// A queue of `jobs` that traces nothing: 16 x 16, 1 sample, 4 bounces, sRGB, local, no hold.
pub(super) fn queue_of(jobs: VecDeque<ExportJob>) -> ExportQueue {
    let engine = SceneSnapshot::capture(&Mutex::new(RenderContext::default()))
        .expect("Diamond resolves")
        .engine;
    ExportQueue {
        total: jobs.len(),
        jobs,
        current_index: 0,
        completed: Vec::new(),
        failures: Vec::new(),
        cancelled: false,
        current_handle: None,
        hold: None,
        export_dir: PathBuf::from("out"),
        template: String::new(),
        names: DesignNames::default(),
        width: 16,
        height: 16,
        spp: 1,
        bounces: 4,
        colorspace: "sRGB".to_owned(),
        params: export_thread::ExportParams {
            engine,
            width: 16,
            height: 16,
            samples_per_pixel: 1,
            max_bounces: 4,
        },
        adaptive: None,
        path_cache: None,
        color_space: ColorSpace::Srgb,
        remote: export_thread::RemoteSelection::local_only(),
        local_compute: RenderContext::default().local_compute_target,
        timeline: PictureTimeline::default(),
        residency: super::super::preset_maps::Residency::default(),
    }
}

/// The end of a queue lets go of the scenes it will not render and of the held map.
#[test]
fn a_finished_or_cancelled_queue_holds_no_scene_and_no_map() {
    use super::super::map_files::MapFiles;
    use pleochroma::renderer::env_map::EnvironmentMap;

    let mut scene =
        SceneSnapshot::capture(&Mutex::new(RenderContext::default())).expect("Diamond resolves");
    let own_map = Arc::new(EnvironmentMap::uniform(2, 2, [0.5; 3]));
    let weak_scene = Arc::downgrade(&own_map);
    scene.env_map = Some(own_map);
    let mut queue = queue_of(VecDeque::from([
        ExportJob::ready(scene.clone(), "A".to_owned()),
        ExportJob::ready(scene.clone(), "B".to_owned()),
    ]));
    let mut landing = ExportJob::ready(scene, "C".to_owned());
    landing.pending_map = Some(
        MapFiles::default()
            .pending("a.hdr")
            .expect("a path that was not looked at"),
    );
    let map = Arc::new(EnvironmentMap::uniform(2, 2, [1.0; 3]));
    let weak_map = Arc::downgrade(&map);
    land(&mut queue.residency, &mut landing, Ok(map), true);
    drop(landing);
    assert!(weak_map.upgrade().is_some(), "the residency holds the map");

    queue.let_go();
    assert!(queue.jobs.is_empty());
    assert!(queue.residency.key().is_none());
    assert!(weak_map.upgrade().is_none());
    assert!(weak_scene.upgrade().is_none(), "the scenes are gone");
}

/// Cancel and the end of the handle both stop the queue; without a queue nothing happens.
#[test]
fn the_running_export_is_cancelled_by_cancel_and_by_its_end() {
    RunningExport::default().cancel();

    let queue = Arc::new(Mutex::new(queue_of(VecDeque::new())));
    let running = RunningExport(Some(Arc::clone(&queue)));
    running.cancel();
    running.cancel();
    assert!(queue.lock().unwrap().cancelled);

    let other = Arc::new(Mutex::new(queue_of(VecDeque::new())));
    drop(RunningExport(Some(Arc::clone(&other))));
    assert!(other.lock().unwrap().cancelled);
}

/// The handle is let go when the last picture is done, also for a cancelled queue.
#[test]
fn an_export_is_forgotten_when_its_last_picture_is_done() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        crate::gui::messages::install(&ui);
        let ctx = Arc::new(Mutex::new(RenderContext::default()));
        let model = ui.global::<ExportModel>();
        for cancelled in [false, true] {
            let scene = SceneSnapshot::capture(&ctx).expect("Diamond resolves");
            let mut job = ExportJob::ready(scene, "Sky".to_owned());
            job.refusal = Some("no map".to_owned());
            let mut queue = queue_of(VecDeque::from([job]));
            queue.cancelled = cancelled;
            model.set_is_exporting(true);
            begin_queue(&ui, &ctx, queue);
            assert!(RUNNING.peek(|running| running.0.is_none()));
            assert!(!model.get_is_exporting());
            assert_eq!(model.get_has_error(), !cancelled);
            if cancelled {
                assert_eq!(model.get_status_message(), "Export cancelled.");
            }
            let status = model.get_status_message();
            cancel_running();
            assert_eq!(model.get_status_message(), status);
            assert_eq!(model.get_has_error(), !cancelled);
        }
        crate::gui::window_local::release_all();
    });
}

/// A failed picture of a fan-out is told under its own name, a
/// single picture's failure is told as it is, and a finished one is left alone. Fails when
/// the name is dropped from a fan-out's failure.
#[test]
fn a_failed_picture_of_a_fan_out_is_told_under_its_name() {
    assert_eq!(failure_name("", 1), None);
    assert_eq!(failure_name("", 2).as_deref(), Some("Current View"));
    assert_eq!(failure_name("Mood", 2).as_deref(), Some("Mood"));
    let failed = || {
        export_thread::ExportOutcome::Failed(export_thread::ExportFailure::output(
            "could not start",
        ))
    };
    let told = |name: Option<&str>| match named_outcome(failed(), name) {
        export_thread::ExportOutcome::Failed(failure) => failure,
        other => panic!("a failure stays a failure: {other:?}"),
    };
    assert_eq!(
        told(Some("Mood")),
        export_thread::ExportFailure::output("Mood: could not start")
    );
    assert_eq!(
        told(None),
        export_thread::ExportFailure::output("could not start")
    );
    assert!(matches!(
        named_outcome(
            export_thread::ExportOutcome::Completed(PathBuf::from("gem.png")),
            Some("Mood")
        ),
        export_thread::ExportOutcome::Completed(path) if path == std::path::Path::new("gem.png")
    ));
    assert!(matches!(
        named_outcome(export_thread::ExportOutcome::Cancelled, Some("Mood")),
        export_thread::ExportOutcome::Cancelled
    ));
}

/// The export's bounce cap comes from the export dialog, not from the live viewport: a
/// snapshot captured at one bounce count is overridden by `apply_export_bounce_cap`.
#[test]
fn apply_export_bounce_cap_overrides_the_snapshot_not_the_viewport_default() {
    let viewport_ctx = Mutex::new(RenderContext {
        max_bounces: 12, // the viewport's own setting, left untouched by this test
        ..Default::default()
    });
    let captured = SceneSnapshot::capture(&viewport_ctx).expect("Diamond resolves");
    assert_eq!(
        captured.max_bounces, 12,
        "capture must still read the viewport's own setting by itself"
    );

    let exported = apply_export_bounce_cap(captured, 64);
    assert_eq!(
        exported.max_bounces, 64,
        "the export dialog's own bounce cap must win over the captured viewport value"
    );
}

/// Pins the pill mapping. `gui::color_space_from_index` follows the same convention and has
/// its own test in `gui::startup_settings`.
#[test]
fn compute_target_from_index_maps_all_three_pill_values() {
    assert_eq!(compute_target_from_index(0), ComputeTarget::LocalOnly);
    assert_eq!(compute_target_from_index(1), ComputeTarget::RemoteOnly);
    assert_eq!(compute_target_from_index(2), ComputeTarget::Both);
}

#[test]
fn compute_target_from_index_falls_back_to_both_for_unknown_values() {
    assert_eq!(compute_target_from_index(-1), ComputeTarget::Both);
    assert_eq!(compute_target_from_index(99), ComputeTarget::Both);
}

/// A preset without a camera pose leaves the base capture's camera untouched, as the live
/// apply does (see `settings::model::LightingPreset`).
#[test]
fn apply_preset_to_scene_leaves_camera_untouched_when_the_preset_carries_none() {
    let base = SceneSnapshot::capture(&Mutex::new(RenderContext {
        yaw: 1.23,
        pitch: 0.44,
        camera_pan: [0.2, 0.1],
        ..Default::default()
    }))
    .expect("Diamond resolves");
    let preset = preset("Mood Only", None, usable());
    let overlaid =
        apply_preset_to_scene(base.clone(), &preset, 1.5, 1.0, &StoneMeasures::default());
    assert_eq!(overlaid.yaw, base.yaw);
    assert_eq!(overlaid.pitch, base.pitch);
    assert_eq!(overlaid.camera_pan, base.camera_pan);
    assert_eq!(
        overlaid.distance.to_bits(),
        base.distance.to_bits(),
        "a lighting-only preset keeps the zoom of the picture it is applied to"
    );
    assert_eq!(overlaid.light_yaw, preset.light_yaw_deg.to_radians());
}

/// A preset with a camera pose overlays it on the export path too, its pan included; an
/// older pose without a pan centres the stone.
#[test]
fn apply_preset_to_scene_overlays_camera_when_the_preset_carries_one() {
    let base = SceneSnapshot::capture(&Mutex::new(RenderContext {
        yaw: 1.23,
        pitch: 0.44,
        camera_pan: [0.2, 0.1],
        ..Default::default()
    }))
    .expect("Diamond resolves");
    let mut preset = SavedLightingPreset {
        camera_yaw: Some(0.75),
        camera_pitch: Some(0.3),
        camera_roll: Some(std::f32::consts::FRAC_PI_2),
        camera_pan: Some([0.4, -0.3]),
        ..preset("Full Shot", None, usable())
    };
    let measures = StoneMeasures::default();
    let overlaid = apply_preset_to_scene(base.clone(), &preset, 1.5, 1.0, &measures);
    assert_eq!(overlaid.yaw, 0.75);
    assert_eq!(overlaid.pitch, 0.3);
    assert_eq!(overlaid.camera_roll, std::f32::consts::FRAC_PI_2);
    assert_eq!(overlaid.camera_pan, [0.4, -0.3]);
    preset.camera_pan = None;
    let older = apply_preset_to_scene(base, &preset, 1.5, 1.0, &measures);
    assert_eq!(older.camera_pan, [0.0, 0.0], "an older view is centered");
}

/// A queued picture's camera stops at the poles only, as the live apply does, and keeps
/// every other angle bit for bit, 1.48 and its neighbors included.
#[test]
fn a_queued_pitch_is_limited_at_the_poles_only() {
    use std::f32::consts::FRAC_PI_2;
    let stop = 1.48_f32;
    let below = f32::from_bits(stop.to_bits() - 1);
    let above = f32::from_bits(stop.to_bits() + 1);
    let base =
        SceneSnapshot::capture(&Mutex::new(RenderContext::default())).expect("Diamond resolves");
    let mut preset = crate::settings::model::built_in_presets().remove(0);
    preset.camera_yaw = Some(0.6);
    for (stored, expected) in [
        (2.0, FRAC_PI_2),
        (-2.0, -FRAC_PI_2),
        (FRAC_PI_2, FRAC_PI_2),
        (-FRAC_PI_2, -FRAC_PI_2),
        (stop, stop),
        (-stop, -stop),
        (below, below),
        (above, above),
        (-below, -below),
        (-above, -above),
    ] {
        preset.camera_pitch = Some(stored);
        let overlaid =
            apply_preset_to_scene(base.clone(), &preset, 1.5, 1.0, &StoneMeasures::default());
        assert_eq!(overlaid.pitch.to_bits(), expected.to_bits(), "{stored}");
    }
}

/// A preset with a camera pose brings its Stone Pose to the export (stone as designed when it
/// records none); a lighting-only preset keeps the base capture's pose.
#[test]
fn apply_preset_to_scene_follows_the_stone_pose_rules() {
    let mut base =
        SceneSnapshot::capture(&Mutex::new(RenderContext::default())).expect("Diamond resolves");
    let posed = StonePose::from_array([90.0, 30.0, 10.0]);
    base.stone_pose = posed;
    let mut preset = crate::settings::model::built_in_presets().remove(0);
    let measures = StoneMeasures::default();
    let mood = apply_preset_to_scene(base.clone(), &preset, 1.5, 1.0, &measures);
    assert_eq!(mood.stone_pose, posed, "lighting-only keeps the pose");
    preset.camera_yaw = Some(0.75);
    preset.camera_pitch = Some(0.3);
    let designed = apply_preset_to_scene(base.clone(), &preset, 1.5, 1.0, &measures);
    assert_eq!(designed.stone_pose, StonePose::IDENTITY, "no pose recorded");
    preset.stone_pose = Some([45.0, 10.0, 0.0]);
    let shot = apply_preset_to_scene(base, &preset, 1.5, 1.0, &measures);
    assert_eq!(shot.stone_pose, StonePose::from_array([45.0, 10.0, 0.0]));
}

/// A saved lighting is a complete look: its glare and head shadow reach the exported scene,
/// and one without an HDR map clears the map the live view had loaded.
#[test]
fn apply_preset_to_scene_carries_the_whole_look() {
    let base = SceneSnapshot::capture(&Mutex::new(RenderContext {
        surface_glare: 1.0,
        head_shadow_deg: 16.0,
        env_map: Some(Arc::new(
            pleochroma::renderer::env_map::EnvironmentMap::uniform(2, 2, [1.0, 1.0, 1.0]),
        )),
        ..Default::default()
    }))
    .expect("Diamond resolves");
    assert!(base.env_map.is_some());
    let preset = SavedLightingPreset {
        surface_glare: 0.25,
        head_shadow_deg: 5.0,
        ..preset("Look", None, usable())
    };
    let overlaid = apply_preset_to_scene(base, &preset, 1.5, 1.0, &StoneMeasures::default());
    assert_eq!(overlaid.surface_glare.to_bits(), 0.25_f32.to_bits());
    assert_eq!(overlaid.head_shadow_deg.to_bits(), 5.0_f32.to_bits());
    assert!(overlaid.env_map.is_none(), "no saved map means the rig");
}

/// The export's overlay of a saved lighting is [`light_scene`] and a camera: what lights the
/// picture is the same for both.
#[test]
fn a_preset_lights_the_check_set_and_the_export_alike() {
    let mut base =
        SceneSnapshot::capture(&Mutex::new(RenderContext::default())).expect("Diamond resolves");
    base.env_map = Some(Arc::new(
        pleochroma::renderer::env_map::EnvironmentMap::uniform(2, 2, [1.0, 1.0, 1.0]),
    ));
    base.light_yaw = 1.0;
    base.surface_glare = 0.25;
    base.exposure = 3.0;
    let named = SavedLightingPreset {
        shadow_flags: PresetShadowFlags {
            env_map_follows_camera: true,
            ..PresetShadowFlags::OFF
        },
        env_map_yaw_deg: 90.0,
        ..preset("Turned", Some("turn.hdr"), usable())
    };
    let mut presets: Vec<SavedLightingPreset> = crate::settings::model::built_in_presets()
        .into_iter()
        .filter(|p| p.name == "Light Tent" || p.name == "Daylight Bright")
        .collect();
    assert_eq!(presets.len(), 2);
    presets.push(named);
    let lit = |scene: &SceneSnapshot| {
        format!(
            "{:?}",
            (
                scene.light_yaw,
                scene.light_pitch,
                scene.lighting_preset,
                scene.surface_glare,
                scene.backdrop,
                scene.head_shadow_deg,
                scene.tray,
                scene.hdr_orientation,
                scene.exposure,
            )
        )
    };
    let camera = |scene: &SceneSnapshot| [scene.yaw, scene.pitch, scene.distance].map(f32::to_bits);
    let measures = StoneMeasures::default();
    for preset in &presets {
        let values = preset.values().sanitised();
        let overlaid = apply_preset_to_scene(base.clone(), preset, 1.5, 1.0, &measures);
        let plain = light_scene(base.clone(), &values, None);
        assert_eq!(lit(&overlaid), lit(&plain), "{}", preset.name);
        assert!(overlaid.env_map.is_none() && plain.env_map.is_none());
        assert_eq!(camera(&plain), camera(&base), "{}", preset.name);
        assert_eq!(plain.stone_pose, base.stone_pose);
        let (exposure, turn) = if values.env_map_path.is_some() {
            let turn = HdrOrientation {
                yaw: 90.0_f32.to_radians(),
                follows_camera: true,
            };
            (0.8, turn)
        } else {
            let metered = pleochroma::optics::raytracer::metered_exposure(
                values.exposure,
                plain.lighting_preset,
                plain.light_yaw,
                plain.light_pitch,
            );
            (metered, HdrOrientation::default())
        };
        assert_eq!(plain.exposure.to_bits(), exposure.to_bits(), "{}", preset.name);
        assert_eq!(plain.hdr_orientation, turn, "{}", preset.name);
    }
}

/// The bytes of a small Radiance HDR picture.
fn small_hdr() -> Vec<u8> {
    let pixels: Vec<image::Rgb<f32>> = (0..64)
        .map(|i| image::Rgb([(i as f32).mul_add(0.01, 0.2), 0.5, 0.25]))
        .collect();
    let mut bytes = Vec::new();
    image::codecs::hdr::HdrEncoder::new(&mut bytes)
        .encode(&pixels, 16, 4)
        .expect("the map encodes");
    bytes
}

/// The file name of a picture says the same before and after its map is decoded; a map that
/// has no file leaves the rig's name.
#[test]
fn an_export_names_the_map_before_and_after_it_is_decoded() {
    use super::super::{map_files::MapFiles, preset_maps::Residency};
    use pleochroma::renderer::env_map::EnvironmentMap;

    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("loft.hdr");
    std::fs::write(&path, small_hdr()).expect("the map is written");
    let text = path.to_string_lossy().into_owned();
    let base =
        SceneSnapshot::capture(&Mutex::new(RenderContext::default())).expect("Diamond resolves");
    let rig = base.lighting_preset.label().to_string();
    let settings = ExportSettingsView {
        width: 16,
        height: 16,
        spp: 1,
        bounces: 4,
        colorspace: "sRGB",
    };
    let named =
        |job: &ExportJob| template_context(&DesignNames::default(), settings, job).lighting;

    let plain = ExportJob::ready(base.clone(), String::new());
    assert_eq!(plain.map_path(), None);
    assert_eq!(named(&plain), rig);

    let mut in_memory = base.clone();
    in_memory.env_map = Some(Arc::new(EnvironmentMap::uniform(2, 2, [1.0; 3])));
    let unfiled = ExportJob::ready(in_memory, String::new());
    assert_eq!(unfiled.map_path(), None);
    assert_eq!(named(&unfiled), rig);

    let mut job = ExportJob::ready(base, "Loft".to_owned());
    job.pending_map = Some(
        MapFiles::default()
            .pending(&text)
            .expect("a path that was not looked at"),
    );
    assert_eq!(job.map_path(), Some(text));
    assert_eq!(named(&job), "loft.hdr");

    let mut residency = Residency::default();
    let mut jobs = VecDeque::from([job]);
    let Some(Step::Decode {
        mut job,
        path: asked,
        needed_later,
    }) = next_step(&mut jobs, &mut residency)
    else {
        panic!("the map has to be decoded");
    };
    land(
        &mut residency,
        &mut job,
        crate::bridge::render_thread::load_env_map(&asked),
        needed_later,
    );
    assert!(job.pending_map.is_none() && job.scene.env_map.is_some());
    assert_eq!(named(&job), "loft.hdr");
}

/// A saved lighting carries its map rotation into the fanned-out scene: a preset with a map
/// sets the preset's yaw and follow switch, the turn survives the deferred decode of the map
/// that comes with the job, and one without a map clears the base capture's turn along with
/// its map.
#[test]
fn the_saved_maps_orientation_reaches_the_scene_through_the_deferred_decode() {
    use super::super::{
        map_files::MapFiles,
        preset_maps::Residency,
    };
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("turn.hdr");
    std::fs::write(&path, small_hdr()).expect("the map is written");
    let base =
        SceneSnapshot::capture(&Mutex::new(RenderContext::default())).expect("Diamond resolves");
    let map = path.to_string_lossy().into_owned();
    let mut preset = SavedLightingPreset {
        shadow_flags: PresetShadowFlags {
            env_map_follows_camera: true,
            ..PresetShadowFlags::OFF
        },
        env_map_yaw_deg: 90.0,
        ..preset("Turned", Some(&map), usable())
    };
    let measures = StoneMeasures::default();
    let turned = apply_preset_to_scene(base, &preset, 1.5, 1.0, &measures);
    assert!(
        turned.env_map.is_none(),
        "the saved map is decoded later and comes with the job"
    );
    let expected = HdrOrientation {
        yaw: 90.0_f32.to_radians(),
        follows_camera: true,
    };
    assert_eq!(
        turned.hdr_orientation, expected,
        "the saved lighting's turn reaches the exported scene"
    );
    // The deferred path: the map is decoded with the job and lands in the scene; the turn the
    // overlay laid out stays with it.
    let path_text = path.to_string_lossy().into_owned();
    let job = ExportJob {
        scene: turned.clone(),
        preset_label: preset.name.clone(),
        refusal: None,
        pending_map: Some(
            MapFiles::default()
                .pending(&path_text)
                .expect("a path that was not looked at"),
        ),
    };
    let mut residency = Residency::default();
    let mut jobs = VecDeque::from([job]);
    let Some(Step::Decode {
        mut job,
        path: asked,
        needed_later,
    }) = next_step(&mut jobs, &mut residency)
    else {
        panic!("the map has to be decoded");
    };
    assert_eq!((asked, needed_later), (path_text.clone(), false));
    land(
        &mut residency,
        &mut job,
        crate::bridge::render_thread::load_env_map(&path_text),
        false,
    );
    assert!(job.refusal.is_none(), "{:?}", job.refusal);
    assert!(
        job.scene.env_map.is_some(),
        "the decoded map comes with the job"
    );
    assert_eq!(
        job.scene.hdr_orientation, expected,
        "the turn survives the decode"
    );
    preset.env_map_path = None;
    let studio = apply_preset_to_scene(turned, &preset, 1.5, 1.0, &measures);
    assert!(studio.env_map.is_none());
    assert_eq!(studio.hdr_orientation, HdrOrientation::default());
}

/// A saved lighting with the Stone Shadow on reaches the fanned-out scene, and one with it
/// off clears what the base capture had.
#[test]
fn apply_preset_to_scene_carries_the_stone_shadow() {
    let base =
        SceneSnapshot::capture(&Mutex::new(RenderContext::default())).expect("Diamond resolves");
    assert!(!base.tray.stone_shadow());
    let mut preset = SavedLightingPreset {
        shadow_flags: PresetShadowFlags::SHADOW,
        ..preset("Shadow", None, usable())
    };
    let measures = StoneMeasures::default();
    let on = apply_preset_to_scene(base, &preset, 1.5, 1.0, &measures);
    assert!(
        on.tray.stone_shadow(),
        "the saved lighting's shadow reaches the scene"
    );
    preset.shadow_flags.stone_shadow = false;
    let off = apply_preset_to_scene(on, &preset, 1.5, 1.0, &measures);
    assert!(
        !off.tray.stone_shadow(),
        "a saved lighting without it clears it"
    );
}

/// A saved lighting with a Tray Reflection reaches the fanned-out scene, and one without it
/// clears what the base capture had.
#[test]
fn apply_preset_to_scene_carries_the_tray_reflection() {
    let base = SceneSnapshot::capture(&Mutex::new(RenderContext {
        tray_reflection: 0.5,
        ..Default::default()
    }))
    .expect("Diamond resolves");
    assert_eq!(base.tray.reflection().to_bits(), 0.5f32.to_bits());
    let mut preset = SavedLightingPreset {
        tray_reflection: 0.04,
        ..preset("Glossy", None, usable())
    };
    let measures = StoneMeasures::default();
    let on = apply_preset_to_scene(base, &preset, 1.5, 1.0, &measures);
    assert_eq!(on.tray.reflection().to_bits(), 0.04f32.to_bits());
    preset.tray_reflection = 0.0;
    let off = apply_preset_to_scene(on, &preset, 1.5, 1.0, &measures);
    assert_eq!(off.tray.reflection().to_bits(), 0);
}

/// A base capture of a stone that is not closed asked for nothing, so it never looked; a
/// preset that turns the shadow on must still leave the remote scene without it.
#[test]
fn apply_preset_to_scene_keeps_a_stone_that_is_not_closed_out_of_the_remote_scene() {
    let base = SceneSnapshot::capture(&Mutex::new(RenderContext {
        active_planes: Arc::new(Vec::new()),
        ..Default::default()
    }))
    .expect("Diamond resolves");
    assert!(
        base.tray.stone_closed(),
        "nothing was asked for, so nothing looked"
    );
    let preset = SavedLightingPreset {
        shadow_flags: PresetShadowFlags::SHADOW,
        tray_reflection: 0.04,
        ..preset("Shadow", None, usable())
    };
    let overlaid = apply_preset_to_scene(base, &preset, 1.5, 1.0, &StoneMeasures::default());
    assert!(!overlaid.tray.stone_closed());
    assert!(!overlaid.remote_stone_shadow());
    assert_eq!(overlaid.remote_tray_reflection().to_bits(), 0);
}

/// The "Presentation" built-in lays the stone out like the Product Shot button on the export
/// path: the pose, the camera and the pan come from the design and the picture's shape, and the
/// shadow and the reflection come with the look. The same preset without the flag leaves the
/// base capture's pose and camera alone.
#[test]
fn apply_preset_to_scene_lays_a_product_shot_preset_out_like_the_button() {
    let base = SceneSnapshot::capture(&Mutex::new(RenderContext {
        yaw: 1.23,
        pitch: 0.44,
        camera_pan: [0.2, 0.1],
        ..Default::default()
    }))
    .expect("Diamond resolves");
    let mut preset = crate::settings::model::built_in_presets()
        .into_iter()
        .find(|p| p.name == "Presentation")
        .expect("the Presentation built-in exists");
    assert!(preset.flags.product_shot);
    let measures = StoneMeasures::of(
        &base.active_planes,
        &base.tools,
        Wanted {
            corners: true,
            radius: true,
            look: true,
        },
    );
    let expected = product_shot(
        &measures.corners,
        base.yaw,
        base.stone_pose.spin_deg,
        1.5,
    )
    .expect("the Diamond closes a solid");

    let laid = apply_preset_to_scene(base.clone(), &preset, 1.5, 1.5, &measures);
    assert_eq!(laid.stone_pose, expected.pose);
    assert_eq!(laid.yaw.to_bits(), base.yaw.to_bits(), "the yaw is kept");
    assert_eq!(laid.pitch.to_bits(), expected.pitch.to_bits());
    assert_eq!(laid.camera_roll.to_bits(), expected.roll.to_bits());
    assert_eq!(laid.distance.to_bits(), expected.distance.to_bits());
    assert_eq!(laid.camera_pan, expected.pan);
    assert!(
        laid.tray.stone_shadow(),
        "the Presentation look has the shadow"
    );
    assert_eq!(
        laid.tray.reflection().to_bits(),
        crate::settings::model::PRESENTATION_TRAY_REFLECTION.to_bits()
    );

    // The picture's shape matters: a tall picture pulls the eye back to fit the stone's width.
    let tall = apply_preset_to_scene(base.clone(), &preset, 1.5, 0.5, &measures);
    assert!(tall.distance > laid.distance);

    preset.flags.product_shot = false;
    let mood = apply_preset_to_scene(base.clone(), &preset, 1.5, 1.5, &measures);
    assert_eq!(mood.stone_pose, base.stone_pose);
    assert_eq!(mood.camera_pan, base.camera_pan);
    assert_eq!(mood.pitch.to_bits(), base.pitch.to_bits());
}

/// A job scene of a stone that is not closed resolves to a snapshot that is not closed, and
/// the scene built back from it carries no shadow.
#[test]
fn a_job_scene_of_a_stone_that_is_not_closed_carries_no_shadow() {
    use crate::gui::render_jobs::convert::{scene_from_snapshot, snapshot_from_scene};
    let base =
        SceneSnapshot::capture(&Mutex::new(RenderContext::default())).expect("Diamond resolves");
    let mut scene = scene_from_snapshot(&base, 16, 16);
    scene.planes.clear();
    scene.stone_shadow = true;
    let snapshot = snapshot_from_scene(&scene, None);
    assert!(!snapshot.tray.stone_closed());
    assert!(!scene_from_snapshot(&snapshot, 16, 16).stone_shadow);
}
