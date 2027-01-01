use super::*;

/// The notes under the width and height of a video state the limits of [`video_dimension`].
#[test]
fn the_video_size_note_states_the_limits() {
    let section = include_str!(
        "../../../../ui/components/performance_graph/tilt_video_export_section.slint"
    );
    let limits =
        format!("in pixels, {MIN_VIDEO_DIM} to {MAX_EXPORT_DIM}. An odd number is made even.");
    assert_eq!(section.matches(&limits).count(), 2);
    for (asked, made) in [(501, 500), (1, 128), (9000, 8192)] {
        assert_eq!(video_dimension(asked), made, "{asked}");
    }
}

#[test]
fn the_ladder_round_trips_and_unknown_values_pick_the_nearest_rung() {
    for (i, rung) in BOUNCE_LADDER.iter().enumerate() {
        assert_eq!(bounce_index(*rung), i);
        assert_eq!(
            nearest_bounce_cap(i32::try_from(i).expect("ladder index fits i32")),
            *rung
        );
    }
    assert_eq!(bounce_index(16), 2);
    assert_eq!(bounce_index(1), 0);
    assert_eq!(bounce_index(999), 5);
    assert_eq!(bounce_index(44), 3);
    assert_eq!(nearest_bounce_cap(-3), 4);
    assert_eq!(nearest_bounce_cap(40), 128);
}

#[test]
fn the_export_dialogs_compute_choice_is_stored() {
    use crate::settings::model::SettingsFile;
    let stored = |word: &str| format!("[settings.output.still]\ncompute = \"{word}\"\n");
    for (text, read, word) in [
        (stored("Remote"), TiltVideoCompute::Remote, "Remote"),
        (stored("Local"), TiltVideoCompute::Local, "Local"),
        (stored("Both"), TiltVideoCompute::Both, "Both"),
        ("[settings]\n".to_owned(), TiltVideoCompute::Both, "Both"),
    ] {
        let file: SettingsFile = toml::from_str(&text).expect("parse");
        assert_eq!(file.settings.output.still.compute, read, "{text}");
        let written = toml::to_string_pretty(&file).expect("serialize");
        assert!(written.contains(&format!("\ncompute = \"{word}\"")), "{written}");
    }
}

#[test]
fn remote_availability_disabled_reasons() {
    let up = RemoteAvailability {
        configured: true,
        reachable_render_capable: true,
    };
    assert_eq!(
        RemoteAvailability::NONE.disabled_reason(),
        Some("Set up a coordinator in File > Remote Rendering... first.")
    );
    assert_eq!(RemoteAvailability::configured_only().disabled_reason(), None);
    assert_eq!(up.disabled_reason(), None);
}

/// The sweep, the axes, the 90° turn and the frame toggles come back from the file, and a
/// hand-edited file cannot seed an angle, step, frame rate or axis the section lacks.
#[test]
fn the_tilt_video_sweep_round_trips_and_is_limited_to_what_the_section_allows() {
    use crate::settings::model::SettingsFile;
    let mut file = SettingsFile::default();
    file.settings.output.tilt_video = TiltVideoOutput {
        start_angle_deg: -30,
        end_angle_deg: 45,
        step_millionths_deg: Some(250_000),
        fps_index: 2,
        axes: vec![1, 3],
        labels: TiltVideoLabels {
            quarter_turn: true,
            show_values: true,
        },
        metrics: TiltVideoMetrics {
            sweep: TiltSweepMetrics {
                metric_angle: false,
                ..TiltSweepMetrics::default()
            },
            ..TiltVideoMetrics::default()
        },
        keep_frames: true,
        stone_shadow: true,
        tray_reflection: true,
        ..TiltVideoOutput::default()
    };
    let text = toml::to_string(&file).expect("serialize");
    let parsed: SettingsFile = toml::from_str(&text).expect("parse");
    assert_eq!(
        parsed.settings.output.tilt_video,
        file.settings.output.tilt_video
    );

    let odd = OutputSettings {
        tilt_video: TiltVideoOutput {
            start_angle_deg: -200,
            end_angle_deg: 400,
            step_millionths_deg: Some(0),
            fps_index: 9,
            axes: vec![3, 7, 1, 3],
            ..TiltVideoOutput::default()
        },
        ..OutputSettings::default()
    }
    .sanitised()
    .tilt_video;
    assert_eq!((odd.start_angle_deg, odd.end_angle_deg), (-90, 90));
    assert_eq!(odd.step_millionths_deg, Some(TILT_STEP_MILLIONTHS_RANGE.0));
    assert_eq!(odd.fps_index, 2);
    assert_eq!(odd.axes, vec![1, 3]);

    // A step nobody stored stays unstored.
    let unstored = OutputSettings::default().sanitised().tilt_video;
    assert_eq!(unstored.step_millionths_deg, None);
    let mut file = SettingsFile::default();
    file.settings.output.tilt_video = unstored;
    let text = toml::to_string(&file).expect("serialize");
    let parsed: SettingsFile = toml::from_str(&text).expect("parse");
    assert_eq!(
        parsed.settings.output.tilt_video,
        file.settings.output.tilt_video
    );
}

/// The step comes from the key in millionths, else from the key in hundredths, else it is
/// 1 degree, always inside the range. The key in hundredths is never written.
#[test]
fn a_file_with_hundredths_is_still_read() {
    let read = |text: &str| toml::from_str::<TiltVideoOutput>(text).expect("parse");
    for (text, millionths) in [
        ("step_hundredths_deg = 25", 250_000),
        (
            "step_hundredths_deg = 25\nstep_millionths_deg = 125000",
            125_000,
        ),
        ("", 1_000_000),
        ("step_hundredths_deg = 0", 10_000),
        ("step_hundredths_deg = 1", 10_000),
        ("step_hundredths_deg = 500", 5_000_000),
        ("step_hundredths_deg = 900", 5_000_000),
        ("step_hundredths_deg = 4294967295", 5_000_000),
        ("step_millionths_deg = 9999", 10_000),
        ("step_millionths_deg = 10000", 10_000),
        ("step_millionths_deg = 5000000", 5_000_000),
        ("step_millionths_deg = 5000001", 5_000_000),
    ] {
        assert_eq!(read(text).step_millionths(), millionths, "{text:?}");
    }
    let written = toml::to_string(&read("step_hundredths_deg = 25")).expect("serialize");
    let table: toml::Table = toml::from_str(&written).expect("parse");
    assert!(!table.contains_key("step_hundredths_deg"), "{written}");
    assert!(!table.contains_key("step_millionths_deg"), "{written}");
}

/// The settings page names the step's key and its range.
#[test]
fn the_settings_page_names_the_step_key() {
    let row = include_str!("../../../../docs/settings.md")
        .lines()
        .find(|line| line.starts_with("| `[settings.output.tilt_video]`"))
        .expect("the table has the row");
    let fact = format!(
        "`step_millionths_deg` ({}..{}",
        TILT_STEP_MILLIONTHS_RANGE.0, TILT_STEP_MILLIONTHS_RANGE.1
    );
    assert!(row.contains(&fact), "{row}");
}

/// The tilt video's Stone Shadow and Tray Reflection are off by default, and a settings file
/// whose tilt video section predates them loads with both off.
#[test]
fn the_tilt_video_tray_effects_are_off_in_a_file_that_predates_them() {
    use crate::settings::model::SettingsFile;
    let fresh = TiltVideoOutput::default();
    assert!(!fresh.stone_shadow && !fresh.tray_reflection);
    let older: SettingsFile = toml::from_str(
        "[settings.output.tilt_video]
keep_frames = true
",
    )
    .expect("parse");
    let video = older.settings.output.tilt_video;
    assert!(video.keep_frames);
    assert!(!video.stone_shadow && !video.tray_reflection);
}

/// The regrouped tilt video section stores the same flat keys, and a file that lacks the
/// grouped keys loads the defaults.
#[test]
fn the_regrouped_tilt_video_keeps_its_flat_keys_and_defaults() {
    let text = toml::to_string(&TiltVideoOutput::default()).expect("serialize");
    let table: toml::Table = toml::from_str(&text).expect("parse");
    for key in [
        "quarter_turn",
        "show_values",
        "metric_brilliance",
        "metric_windowing",
        "metric_extinction",
        "metric_tilt_brilliance",
        "metric_angle",
        "keep_frames",
        "stone_shadow",
        "tray_reflection",
        "adaptive_sampling",
        "path_cache",
        "keep_video_cache",
    ] {
        assert!(table.contains_key(key), "{key} must stay a flat key");
    }
    for group in ["labels", "metrics", "accel"] {
        assert!(!table.contains_key(group), "{group} must not be a table");
    }
    let old: TiltVideoOutput =
        toml::from_str("keep_frames = true\nmetric_angle = false\n").expect("parse");
    assert!(old.keep_frames && !old.metrics.sweep.metric_angle);
    assert!(old.metrics.pose.metric_brilliance && old.metrics.pose.metric_windowing);
    assert!(!old.labels.quarter_turn && !old.accel.path_cache);
}

#[test]
fn a_settings_file_without_output_loads_the_defaults() {
    use crate::settings::model::SettingsFile;
    let parsed: SettingsFile = toml::from_str("[settings]\nexposure = 1.2\n").expect("parse");
    assert_eq!(parsed.settings.output, OutputSettings::default());
    let partial: SettingsFile =
        toml::from_str("[settings.output.still]\nsample_exponent = 12\n").expect("parse");
    assert_eq!(partial.settings.output.still.sample_exponent, 12);
    assert_eq!(
        partial.settings.output.tilt_video,
        TiltVideoOutput::default()
    );
}

#[test]
fn the_sizes_and_samples_of_a_still_have_one_table() {
    use pleochroma::renderer::engine::{EngineSpec, RayOptions, RenderEngine};
    let sizes = [0, 1, 2, 3, -1].map(|preset| still_size(preset, (800, 600)));
    assert_eq!(
        sizes,
        [(1920, 1080), (3840, 2160), (800, 600), (800, 600), (800, 600)]
    );
    let presets = [(1920, 1080), (3840, 2160), (1080, 1920), (800, 600)].map(still_size_preset);
    assert_eq!(presets, [0, 1, 2, 2]);

    let path_traced = StillOutput {
        sample_exponent: 10,
        ..StillOutput::default()
    };
    let ray_traced = StillOutput {
        engine: EngineSpec {
            engine: RenderEngine::from_index(1),
            ray: RayOptions {
                aa_taps: 16,
                fire: true,
            },
        },
        ..path_traced
    };
    assert_eq!(path_traced.picture_samples(), 1024);
    assert_eq!(ray_traced.picture_samples(), 16);
    assert_eq!(StillOutput::default().picture_size(), (1920, 1080));
    assert_eq!(still_samples(path_traced.engine, 40), 1 << 30);
}

#[test]
fn output_values_are_limited_to_their_controls() {
    let mut wild = OutputSettings::default();
    wild.still.sample_exponent = 99;
    wild.tilt_video.custom_width = 1;
    wild.tilt_video.filename_template = "  ".to_string();
    let tame = wild.sanitised();
    assert_eq!(tame.still.sample_exponent, 15);
    assert_eq!(tame.tilt_video.custom_width, 128);
    assert_eq!(
        tame.tilt_video.filename_template,
        DEFAULT_TILT_VIDEO_FILENAME_TEMPLATE
    );
}
