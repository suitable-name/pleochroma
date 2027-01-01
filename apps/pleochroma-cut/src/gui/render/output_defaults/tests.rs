use super::*;
use crate::settings::model::{MAX_EXPORT_DIM, RemoteEndpoint, SettingsFile};
use pleochroma::renderer::accel::PathCacheSettings;
#[cfg(feature = "adaptive-sampling")]
use pleochroma::renderer::adaptive::TARGET_NOISE_PRESETS;

/// One setting of the tilt video section moved off its default.
type Change = fn(&MainWindow);

fn tilt_model(ui: &MainWindow) -> TiltVideoExportModel<'_> {
    ui.global::<TiltVideoExportModel>()
}

const CHANGES: [(&str, Change); 33] = [
    ("engine_index", |ui| tilt_model(ui).set_engine_index(1)),
    ("ray_taps", |ui| tilt_model(ui).set_ray_taps(8)),
    ("ray_fire", |ui| tilt_model(ui).set_ray_fire(false)),
    ("resolution_preset", |ui| tilt_model(ui).set_resolution_preset(3)),
    ("custom_width", |ui| tilt_model(ui).set_custom_width(640)),
    ("custom_height", |ui| tilt_model(ui).set_custom_height(360)),
    ("sample_exponent_raw", |ui| tilt_model(ui).set_sample_exponent_raw(12.0)),
    ("selected_bounce_index", |ui| {
        tilt_model(ui).set_selected_bounce_index(0);
    }),
    ("custom_bounces", |ui| tilt_model(ui).set_custom_bounces(20)),
    ("selected_color_space_index", |ui| {
        tilt_model(ui).set_selected_color_space_index(2);
    }),
    ("compute_target_index", |ui| {
        tilt_model(ui).set_compute_target_index(1);
    }),
    ("transfer_index", |ui| tilt_model(ui).set_transfer_index(1)),
    ("filename_template", |ui| {
        tilt_model(ui).set_filename_template("x".into());
    }),
    ("start_angle_deg", |ui| tilt_model(ui).set_start_angle_deg(-30)),
    ("end_angle_deg", |ui| tilt_model(ui).set_end_angle_deg(45)),
    ("step_text", |ui| tilt_model(ui).set_step_text("0.5".into())),
    ("fps_index", |ui| tilt_model(ui).set_fps_index(2)),
    ("video_axes", |ui| {
        tilt_model(ui).set_video_axes(ModelRc::new(VecModel::from(vec![2])));
    }),
    ("quarter_turn", |ui| tilt_model(ui).set_quarter_turn(true)),
    ("show_values", |ui| tilt_model(ui).set_show_values(true)),
    ("metric_brilliance", |ui| tilt_model(ui).set_metric_brilliance(false)),
    ("metric_windowing", |ui| tilt_model(ui).set_metric_windowing(false)),
    ("metric_extinction", |ui| tilt_model(ui).set_metric_extinction(false)),
    ("metric_tilt_brilliance", |ui| {
        tilt_model(ui).set_metric_tilt_brilliance(true);
    }),
    ("metric_angle", |ui| tilt_model(ui).set_metric_angle(false)),
    ("keep_frames", |ui| tilt_model(ui).set_keep_frames(true)),
    ("stone_shadow", |ui| tilt_model(ui).set_stone_shadow(true)),
    ("tray_reflection", |ui| tilt_model(ui).set_tray_reflection(true)),
    ("adaptive_sampling", |ui| tilt_model(ui).set_adaptive_sampling(true)),
    ("target_noise_index", |ui| tilt_model(ui).set_target_noise_index(2)),
    ("path_cache", |ui| tilt_model(ui).set_path_cache(true)),
    ("keep_video_cache", |ui| tilt_model(ui).set_keep_video_cache(true)),
    ("include_video", |ui| {
        ui.global::<OpticalModel>().set_include_video(true);
    }),
];

#[test]
fn every_setting_of_the_section_changes_the_run_key() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let mut last = tilt_run_key(&ui, 0);
        for (name, change) in CHANGES {
            change(&ui);
            let next = tilt_run_key(&ui, 0);
            assert_ne!(next, last, "{name}");
            last = next;
        }
        assert_eq!(tilt_run_key(&ui, 0), last);
        assert_ne!(tilt_run_key(&ui, 1), last);
    });
}

#[test]
fn the_summaries_name_the_remembered_values() {
    let still = StillOutput::default();
    let text = still_summary(&still);
    assert!(
        text.starts_with("1920x1080, 1024 samples, 12 bounces"),
        "{text}"
    );
    let video = TiltVideoOutput::default();
    let text = tilt_summary(&video, TiltVideoCompute::Both);
    assert!(text.starts_with("1920x1080, 64 samples"), "{text}");
    assert!(text.ends_with("local + remote"), "{text}");
}

#[test]
fn a_remembered_ray_traced_export_is_named_with_its_hyphen() {
    use pleochroma::renderer::engine::RenderEngine;
    let ray = i32::from(RenderEngine::RayTraced.index());
    for (fire, said) in [(true, "on"), (false, "off")] {
        let engine = output_engine(ray, 16, fire);
        let named = format!(", Ray-Traced, 16 AA taps, Fire {said}, ");
        let still = StillOutput {
            engine,
            ..StillOutput::default()
        };
        let text = still_summary(&still);
        assert!(text.contains(&named), "{text}");
        let video = TiltVideoOutput {
            engine,
            ..TiltVideoOutput::default()
        };
        let text = tilt_summary(&video, TiltVideoCompute::Both);
        assert!(text.contains(&named), "{text}");
    }
}

/// A settings value with every remembered output default off its built-in value.
fn chosen() -> AppSettings {
    let mut settings = AppSettings::default();
    settings.output.still = StillOutput {
        engine: pleochroma::renderer::engine::EngineSpec::default(),
        size_preset: 2,
        custom_width: 2400,
        custom_height: 1600,
        sample_exponent: 12,
        bounces: 64,
        color_space_index: 1,
        compute: TiltVideoCompute::Local,
        transfer: Some(ExportTransfer::FinalPicture),
        adaptive_sampling: true,
        target_noise_index: 2,
        path_cache: true,
        keep_path_cache: true,
    };
    settings.output.tilt_video = TiltVideoOutput {
        engine: pleochroma::renderer::engine::EngineSpec::default(),
        resolution_preset: 3,
        custom_width: 640,
        custom_height: 360,
        sample_exponent: 8,
        bounces: 24,
        color_space_index: 2,
        transfer: Some(ExportTransfer::FinalPicture),
        filename_template: "video_{design}".to_string(),
        start_angle_deg: -30,
        end_angle_deg: 45,
        step_millionths_deg: Some(250_000),
        step_in_hundredths: None,
        fps_index: 2,
        axes: vec![1, 3],
        labels: TiltVideoLabels {
            quarter_turn: true,
            show_values: true,
        },
        metrics: TiltVideoMetrics {
            pose: TiltPoseMetrics {
                metric_brilliance: false,
                metric_windowing: true,
                metric_extinction: false,
            },
            sweep: TiltSweepMetrics {
                metric_tilt_brilliance: true,
                metric_angle: false,
            },
        },
        keep_frames: true,
        stone_shadow: true,
        tray_reflection: true,
        target_noise_index: 0,
        accel: TiltVideoAccel {
            adaptive_sampling: true,
            path_cache: true,
            keep_video_cache: true,
        },
    };
    settings.tilt_video_compute_target = TiltVideoCompute::Remote;
    settings
}

#[test]
fn a_fresh_install_seeds_the_built_in_still_defaults() {
    let controls = still_controls(&AppSettings::default());
    assert_eq!(
        controls,
        StillControls {
            engine: StillOutput::default().engine,
            size_preset: 0,
            custom_width: 1920,
            custom_height: 1080,
            sample_exponent_raw: 10.0,
            color_space_index: 0,
            compute_target_index: TiltVideoCompute::Both.index(),
            bounce_index: 2,
            custom_bounces: 12,
            transfer_index: ExportTransfer::FullData.index(),
            adaptive_sampling: false,
            target_noise_index: 1,
            path_cache: false,
            keep_path_cache: false,
        }
    );
}

/// The "Path Cache" boxes come back when the dialogs open, are written back by a run, and
/// are off on a fresh install.
#[test]
fn the_path_cache_boxes_are_remembered_for_the_still_and_the_tilt_video() {
    let settings = chosen();
    let still = still_controls(&settings);
    assert!(still.path_cache && still.keep_path_cache);
    let tilt = tilt_controls(&settings);
    assert!(tilt.accel.path_cache && tilt.accel.keep_video_cache);

    let mut controls = still_controls(&settings);
    controls.path_cache = false;
    controls.keep_path_cache = false;
    let written = still_from_controls(&controls, None, false);
    assert!(!written.path_cache && !written.keep_path_cache);
    let mut next = AppSettings::default();
    next.output.still = written;
    assert!(!still_controls(&next).path_cache);

    let mut controls = tilt_controls(&settings);
    controls.accel.keep_video_cache = false;
    let written = tilt_from_controls(&controls, &TiltVideoOutput::default(), false);
    assert!(written.accel.path_cache && !written.accel.keep_video_cache);

    let fresh = still_controls(&AppSettings::default());
    assert!(!fresh.path_cache && !fresh.keep_path_cache);
    let fresh = tilt_controls(&AppSettings::default());
    assert!(!fresh.accel.path_cache && !fresh.accel.keep_video_cache);
}

#[test]
fn the_dialog_choice_becomes_path_cache_settings_and_keeping_is_persisting() {
    use pleochroma::renderer::engine::{EngineSpec, RenderEngine};
    let path = EngineSpec::default();
    let branching = Estimator::Branching;
    assert_eq!(
        path_cache_choice_with(false, true, path, branching),
        None,
        "box off"
    );
    let in_render = path_cache_choice_with(true, false, path, branching).expect("the box is on");
    assert!(!in_render.persist);
    let kept = path_cache_choice_with(true, true, path, branching).expect("the box is on");
    assert!(kept.persist);
    assert_eq!(kept.compression, PathCacheSettings::default().compression);
    // The Ray-Traced renderer has no light paths to cache.
    let ray = EngineSpec {
        engine: RenderEngine::RayTraced,
        ..EngineSpec::default()
    };
    assert_eq!(path_cache_choice_with(true, true, ray, branching), None);
}

/// Exit collection, the app's default estimator, does not use the path cache: a ticked box
/// and a ticked keep box still ask for none.
#[test]
fn exit_collection_asks_for_no_path_cache() {
    use pleochroma::renderer::engine::EngineSpec;
    let path = EngineSpec::default();
    let collect = Estimator::ExitCollection;
    assert_eq!(path_cache_choice_with(true, false, path, collect), None);
    assert_eq!(path_cache_choice_with(true, true, path, collect), None);
    assert!(path_cache_choice_with(true, true, path, Estimator::Branching).is_some());
}

/// The "Adaptive Sampling" box and the "Target Noise" combo come back when the dialogs open,
/// are written back by a run, and a hand-edited index cannot select a fourth entry.
#[test]
fn adaptive_sampling_is_remembered_for_the_still_and_the_tilt_video() {
    let settings = chosen();
    let still = still_controls(&settings);
    assert!(still.adaptive_sampling);
    assert_eq!(still.target_noise_index, 2);
    let tilt = tilt_controls(&settings);
    assert!(tilt.accel.adaptive_sampling);
    assert_eq!(tilt.target_noise_index, 0);

    let mut controls = still_controls(&settings);
    controls.adaptive_sampling = false;
    controls.target_noise_index = 1;
    let written = still_from_controls(&controls, None, false);
    assert!(!written.adaptive_sampling);
    assert_eq!(written.target_noise_index, 1);
    let mut next = AppSettings::default();
    next.output.still = written;
    assert!(!still_controls(&next).adaptive_sampling);
    assert_eq!(still_controls(&next).target_noise_index, 1);

    let mut controls = tilt_controls(&settings);
    controls.accel.adaptive_sampling = false;
    controls.target_noise_index = 2;
    let written = tilt_from_controls(&controls, &TiltVideoOutput::default(), false);
    assert!(!written.accel.adaptive_sampling);
    assert_eq!(written.target_noise_index, 2);

    // Off and Standard on a fresh install; a wild index is limited to the three entries.
    let fresh = still_controls(&AppSettings::default());
    assert!(!fresh.adaptive_sampling);
    assert_eq!(fresh.target_noise_index, 1);
    let mut wild = AppSettings::default();
    wild.output.still.target_noise_index = 9;
    wild.output.tilt_video.target_noise_index = -4;
    assert_eq!(still_controls(&wild).target_noise_index, 2);
    assert_eq!(tilt_controls(&wild).target_noise_index, 0);
}

#[test]
fn the_dialogs_open_with_the_last_used_values() {
    let settings = chosen();
    let still = still_controls(&settings);
    assert_eq!(
        (
            still.size_preset,
            still.custom_width,
            still.custom_height,
            still.sample_exponent_raw.to_bits(),
            still.color_space_index,
            still.compute_target_index,
            still.bounce_index,
            still.transfer_index,
        ),
        (
            2,
            2400,
            1600,
            12.0f32.to_bits(),
            1,
            TiltVideoCompute::Local.index(),
            4,
            ExportTransfer::FinalPicture.index(),
        )
    );
    let tilt = tilt_controls(&settings);
    assert_eq!(tilt.resolution_preset, 3);
    assert_eq!((tilt.custom_width, tilt.custom_height), (640, 360));
    assert_eq!(tilt.sample_exponent_raw.to_bits(), 8.0f32.to_bits());
    assert_eq!(tilt.bounce_index, 3);
    assert_eq!(tilt.color_space_index, 2);
    // The compute pill is the standing tilt-video preference.
    assert_eq!(tilt.compute_target_index, TiltVideoCompute::Remote.index());
    assert_eq!(tilt.transfer_index, ExportTransfer::FinalPicture.index());
    assert_eq!(tilt.filename_template, "video_{design}");
    // The sweep, the axes, the 90° turn and the frame toggles.
    assert_eq!((tilt.start_angle_deg, tilt.end_angle_deg), (-30, 45));
    assert_eq!(tilt.step_text, "0.25");
    assert_eq!(tilt.fps_index, 2);
    assert_eq!(tilt.video_axes, vec![1, 3]);
    assert!(tilt.labels.quarter_turn && tilt.labels.show_values && tilt.keep_frames);
    assert!(tilt.stone_shadow && tilt.tray_reflection);
    assert!(!tilt.metrics.pose.metric_brilliance && tilt.metrics.sweep.metric_tilt_brilliance);
}

/// A typed step survives the settings file unchanged.
#[test]
fn a_typed_tilt_step_comes_back_exactly() {
    for (typed, shown, stored) in [
        ("0.01", "0.01", 10_000),
        ("0.05", "0.05", 50_000),
        ("0.125", "0.125", 125_000),
        ("0.333", "0.333", 333_000),
        ("5.0", "5", 5_000_000),
    ] {
        let controls = TiltControls {
            step_text: typed.to_owned(),
            ..tilt_controls(&AppSettings::default())
        };
        let mut file = SettingsFile::default();
        file.settings.output.tilt_video =
            tilt_from_controls(&controls, &TiltVideoOutput::default(), false);
        assert_eq!(
            file.settings.output.tilt_video.step_millionths_deg,
            Some(stored),
            "{typed}"
        );
        let text = toml::to_string(&file).expect("serialize");
        let parsed: SettingsFile = toml::from_str(&text).expect("parse");
        assert_eq!(tilt_controls(&parsed.settings).step_text, shown, "{typed}");
    }
}

/// The stored step comes back as text, and a text that is no step keeps the step stored before.
#[test]
fn the_typed_step_is_remembered_and_a_half_typed_one_is_not() {
    for (millionths, text) in [(250_000, "0.25"), (125_000, "0.125")] {
        let mut settings = chosen();
        settings.output.tilt_video.step_millionths_deg = Some(millionths);
        assert_eq!(tilt_controls(&settings).step_text, text);
    }
    let previous = chosen().output.tilt_video;
    assert_eq!(previous.step_millionths_deg, Some(250_000));
    for (typed, stored) in [("0.5", 500_000), ("abc", 250_000), ("", 250_000)] {
        let controls = TiltControls {
            step_text: typed.to_owned(),
            ..tilt_controls(&chosen())
        };
        let written = tilt_from_controls(&controls, &previous, false);
        assert_eq!(written.step_millionths_deg, Some(stored), "{typed:?}");
    }
}

/// No chosen axis stays "the chart's axis" instead of becoming four unticked chips.
#[test]
fn no_chosen_axis_stays_the_charts_axis() {
    assert_eq!(axis_list(&[]), [] as [i32; 0]);
    assert_eq!(axes_of(&[]), [] as [u8; 0]);
    // The play order survives the round trip; repeats and indices off the chart do not.
    assert_eq!(axes_of(&axis_list(&[2, 0])), vec![2, 0]);
    assert_eq!(axis_list(&[3, 3, 9, 1]), vec![3, 1]);
    assert_eq!(axes_of(&[-1, 2, 7, 2, 0]), vec![2, 0]);
    let fresh = tilt_controls(&AppSettings::default());
    assert_eq!(fresh.video_axes, [] as [i32; 0]);
    assert_eq!(
        (fresh.start_angle_deg, fresh.end_angle_deg, fresh.fps_index),
        (-90, 90, 1)
    );
    assert_eq!(fresh.step_text, "1");
}

#[test]
fn what_a_run_used_is_written_back_and_seeds_the_next_dialog() {
    let settings = chosen();
    let still = still_from_controls(&still_controls(&settings), None, true);
    assert_eq!(still, settings.output.still);
    let tilt = tilt_from_controls(
        &tilt_controls(&settings),
        &settings.output.tilt_video,
        true,
    );
    assert_eq!(tilt, settings.output.tilt_video);

    // The user changed controls in the dialog before starting.
    let mut controls = still_controls(&settings);
    controls.sample_exponent_raw = 6.0;
    controls.bounce_index = 0;
    controls.transfer_index = ExportTransfer::FullData.index();
    let written = still_from_controls(&controls, settings.output.still.transfer, true);
    assert_eq!((written.sample_exponent, written.bounces), (6, 4));
    assert_eq!(written.transfer, Some(ExportTransfer::FullData));
    let mut next = AppSettings::default();
    next.output.still = written;
    assert_eq!(
        still_controls(&next).sample_exponent_raw.to_bits(),
        6.0f32.to_bits()
    );
    assert_eq!(still_controls(&next).bounce_index, 0);
}

#[test]
fn a_run_without_the_remote_does_not_pin_the_transfer() {
    let controls = StillControls {
        transfer_index: ExportTransfer::FullData.index(),
        ..still_controls(&AppSettings::default())
    };
    assert_eq!(still_from_controls(&controls, None, false).transfer, None);
    assert_eq!(
        still_from_controls(&controls, Some(ExportTransfer::FinalPicture), false).transfer,
        Some(ExportTransfer::FinalPicture),
        "an earlier choice survives a local run"
    );
    let tilt = tilt_controls(&AppSettings::default());
    let fresh = TiltVideoOutput::default();
    assert_eq!(tilt_from_controls(&tilt, &fresh, false).transfer, None);
    let chose = TiltVideoOutput {
        transfer: Some(ExportTransfer::FinalPicture),
        ..TiltVideoOutput::default()
    };
    assert_eq!(
        tilt_from_controls(&tilt, &chose, false).transfer,
        Some(ExportTransfer::FinalPicture),
        "an earlier choice survives a local run"
    );
}

#[test]
fn a_transfer_nobody_chose_follows_the_remote_endpoints_default() {
    let mut settings = AppSettings {
        remote: Some(RemoteEndpoint {
            export_transfer: ExportTransfer::FinalPicture,
            ..RemoteEndpoint::default()
        }),
        ..AppSettings::default()
    };
    assert_eq!(
        still_controls(&settings).transfer_index,
        ExportTransfer::FinalPicture.index()
    );
    assert_eq!(
        tilt_controls(&settings).transfer_index,
        ExportTransfer::FinalPicture.index()
    );
    // A choice that was made wins over the endpoint.
    settings.output.still.transfer = Some(ExportTransfer::FullData);
    assert_eq!(
        still_controls(&settings).transfer_index,
        ExportTransfer::FullData.index()
    );
}

#[test]
fn a_hand_edited_file_cannot_seed_an_impossible_control() {
    let mut settings = AppSettings::default();
    settings.output.still.sample_exponent = 99;
    settings.output.still.size_preset = 9;
    settings.output.still.bounces = 16;
    settings.output.tilt_video.resolution_preset = 99;
    settings.output.tilt_video.filename_template = "  ".to_string();
    let still = still_controls(&settings);
    assert_eq!(still.sample_exponent_raw.to_bits(), 15.0f32.to_bits());
    assert_eq!(still.size_preset, 2);
    // The picker index is exact (`exact_bounce_index`): a count off the ladder
    // reads as the custom value (-1) and keeps its 16, instead of snapping to the 12 rung.
    assert_eq!(
        (still.bounce_index, still.custom_bounces),
        (-1, 16),
        "16 bounces is a custom value, not the 12 rung"
    );
    let tilt = tilt_controls(&settings);
    assert_eq!(tilt.resolution_preset, params::CUSTOM_RESOLUTION_INDEX);
    assert_ne!(tilt.filename_template.trim(), "");
}

/// A slider position that drifted off an integer still lands on a legal exponent.
#[test]
fn the_samples_slider_is_remembered_as_a_whole_exponent_inside_the_export_range() {
    assert_eq!(exponent_of(10.4), 10);
    assert_eq!(exponent_of(10.6), 11);
    assert_eq!(exponent_of(-3.0), EXPORT_SAMPLES_EXPONENT_RANGE.0);
    assert_eq!(exponent_of(99.0), EXPORT_SAMPLES_EXPONENT_RANGE.1);
}

#[cfg(feature = "adaptive-sampling")]
#[test]
fn the_dialog_choice_becomes_the_settings_with_the_samples_as_the_cap() {
    use pleochroma::renderer::engine::{EngineSpec, RenderEngine};
    let path = EngineSpec::default();
    assert_eq!(adaptive_choice(false, 1, path, 1024), None, "box off");
    for (index, (_, target)) in TARGET_NOISE_PRESETS.iter().enumerate() {
        let settings = adaptive_choice(true, i32::try_from(index).unwrap(), path, 1024)
            .expect("the box is on");
        assert_eq!(settings.target_noise.to_bits(), target.to_bits());
        assert_eq!(settings.max_spp, 1024);
        assert_eq!(settings.validate(), Ok(()));
    }
    // An index off the combo reads as the nearest entry; small caps stay valid.
    let wild = adaptive_choice(true, 40, path, 8).expect("on");
    assert_eq!(
        wild.target_noise.to_bits(),
        TARGET_NOISE_PRESETS[TARGET_NOISE_PRESETS.len() - 1]
            .1
            .to_bits()
    );
    assert_eq!(wild.validate(), Ok(()));
    // The Ray-Traced renderer has no noise to converge.
    let ray = EngineSpec {
        engine: RenderEngine::RayTraced,
        ..EngineSpec::default()
    };
    assert_eq!(adaptive_choice(true, 1, ray, 16), None);
}

#[test]
fn remembering_one_output_keeps_what_another_writer_stored() {
    let dir = tempfile::tempdir().expect("a temporary folder");
    let store = SettingsPersister::spawn(dir.path().join("settings.toml"), SettingsFile::default());
    let mut controls = still_controls(&store.snapshot().settings);
    controls.custom_width = 99_999;
    // Another writer, after the controls were read.
    store.update(|s| {
        s.settings.output.tilt_video.bounces = 24;
        s.settings.output.still.transfer = Some(ExportTransfer::FinalPicture);
        s.settings.tilt_video_compute_target = TiltVideoCompute::Local;
    });
    let (output, compute) = change_output(&store, |output| {
        output.still = still_from_controls(&controls, output.still.transfer, false);
    })
    .expect("the store is open");
    assert_eq!(compute, TiltVideoCompute::Local);
    assert_eq!(output, store.snapshot().settings.output);
    assert_eq!(output.tilt_video.bounces, 24);
    assert_eq!(output.still.transfer, Some(ExportTransfer::FinalPicture));
    assert_eq!(output.still.custom_width, MAX_EXPORT_DIM);
}

#[test]
fn a_closed_store_changes_and_reports_nothing() {
    let dir = tempfile::tempdir().expect("a temporary folder");
    let store = SettingsPersister::spawn(dir.path().join("settings.toml"), SettingsFile::default());
    store.close_without_flushing();
    let ran = std::cell::Cell::new(false);
    let answer = change_output(&store, |output| {
        ran.set(true);
        output.still.bounces = 64;
    });
    assert_eq!(answer, None);
    assert!(!ran.get());
    assert_eq!(store.snapshot().settings.output, OutputSettings::default());
}

#[test]
fn a_dialog_that_closes_stores_its_own_block_and_the_two_lines() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = MainWindow::new().expect("a window");
        let dir = tempfile::tempdir().expect("a temporary folder");
        let file = SettingsFile {
            settings: chosen(),
            ..SettingsFile::default()
        };
        let store = SettingsPersister::spawn(dir.path().join("settings.toml"), file);
        let settings = store.snapshot().settings;
        seed_still_dialog(&ui, &settings);
        seed_tilt_dialog(&ui, &settings);

        ui.global::<ExportModel>().set_custom_width(2000);
        remember_still(&ui, &store, false);
        let stored = store.snapshot().settings.output;
        assert_eq!(stored.still.custom_width, 2000);
        assert_eq!(stored.tilt_video, chosen().output.sanitised().tilt_video);

        ui.global::<TiltVideoExportModel>().set_custom_width(1000);
        remember_tilt(&ui, &store, false);
        let stored = store.snapshot().settings.output;
        assert_eq!(stored.tilt_video.custom_width, 1000);
        assert_eq!(stored.still.custom_width, 2000);
        let lines = ui.global::<SettingsModel>();
        assert_eq!(
            lines.get_still_output_summary().as_str(),
            still_summary(&stored.still)
        );
        assert_eq!(
            lines.get_tilt_output_summary().as_str(),
            tilt_summary(&stored.tilt_video, TiltVideoCompute::Remote)
        );

        store.close_without_flushing();
        lines.set_still_output_summary("kept".into());
        remember_still(&ui, &store, false);
        assert_eq!(lines.get_still_output_summary().as_str(), "kept");
    });
}

/// The values of the tilt video section are in the settings file, not only in the session.
#[test]
fn the_video_settings_are_there_after_a_restart() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let dir = tempfile::tempdir().expect("a temporary folder");
        let path = dir.path().join("settings.toml");
        let store = SettingsPersister::spawn(path.clone(), SettingsFile::default());
        let first = MainWindow::new().expect("a window");
        tilt_model(&first).set_start_angle_deg(-30);
        tilt_model(&first).set_fps_index(2);
        remember_tilt(&first, &store, false);
        store.flush();

        let (again, _) = SettingsPersister::load(path).expect("the settings load");
        let second = MainWindow::new().expect("a second window");
        seed_tilt_dialog(&second, &again.snapshot().settings);
        assert_eq!(tilt_model(&second).get_start_angle_deg(), -30);
        assert_eq!(tilt_model(&second).get_fps_index(), 2);
    });
}

#[test]
fn an_unknown_colour_space_reads_as_srgb() {
    assert_eq!(color_space_name(7), "sRGB");
    assert_eq!(color_space_name(-1), "sRGB");
}

#[test]
fn the_remembered_values_name_the_color_space() {
    for (index, name) in [
        (0, "sRGB"),
        (1, "Display P3"),
        (2, "Rec.2020"),
        (-1, "sRGB"),
        (3, "sRGB"),
        (99, "sRGB"),
    ] {
        assert_eq!(color_space_name(index), name, "{index}");
    }
    let text = tilt_summary(&chosen().output.tilt_video, TiltVideoCompute::Both);
    assert!(text.contains("Rec.2020"), "{text}");
}

#[test]
fn the_pills_offer_the_names_of_the_color_spaces() {
    use pleochroma::color::ColorSpace;
    use pleochroma_cut_test_support::app_source::parts;

    let names = [ColorSpace::Srgb, ColorSpace::DisplayP3, ColorSpace::Rec2020].map(ColorSpace::label);
    for path in [
        "ui/components/performance_graph/tilt_video_quality.slint",
        "ui/components/render_jobs/job_edit_dialog.slint",
    ] {
        let literals: Vec<String> = parts(path)
            .iter()
            .flat_map(pleochroma_rules::SourceText::literals)
            .map(|literal| literal.text)
            .collect();
        let found = literals
            .windows(names.len())
            .filter(|window| window.iter().map(String::as_str).eq(names))
            .count();
        assert_eq!(found, 1, "{path}");
    }
}

#[test]
fn custom_bounces_survive_open_edit_save_and_reseed_in_each_export() {
    let mut settings = AppSettings::default();
    settings.output.still.size_preset = 2;
    settings.output.still.custom_width = 3840;
    settings.output.still.custom_height = 2160;
    settings.output.still.bounces = 20;
    settings.output.tilt_video.bounces = 20;
    let mut still = still_controls(&settings);
    let mut tilt = tilt_controls(&settings);
    assert_eq!((still.bounce_index, still.custom_bounces), (-1, 20));
    assert_eq!((tilt.bounce_index, tilt.custom_bounces), (-1, 20));
    still.sample_exponent_raw = 11.0;
    tilt.sample_exponent_raw = 9.0;
    settings.output.still = still_from_controls(&still, None, false);
    settings.output.tilt_video =
        tilt_from_controls(&tilt, &settings.output.tilt_video, false);
    assert_eq!(
        (
            settings.output.still.custom_width,
            settings.output.still.custom_height
        ),
        (3840, 2160)
    );
    assert_eq!(settings.output.still.sample_exponent, 11);
    assert_eq!(settings.output.tilt_video.sample_exponent, 9);
    assert_eq!(still_controls(&settings).custom_bounces, 20);
    assert_eq!(tilt_controls(&settings).custom_bounces, 20);
}
