use super::*;
use crate::{bridge::render_thread::DesignNames, settings::SettingsFile};
use pleochroma::{color::ColorSpace, renderer::engine::EngineSpec};
use pleochroma_cut_test_support::app_source::source;
use pleochroma_render_jobs::tilt;

/// A video over the first axis with the section's usual values.
fn video_settings() -> VideoSettings {
    VideoSettings {
        axes: vec![0],
        sweep: params::TiltSweep::of(-90.0, 90.0, params::TiltStep::DEFAULT),
        total_frames: 181,
        fps: 30,
        width: 1920,
        height: 1080,
        engine: EngineSpec::default(),
        samples_per_pixel: 64,
        max_bounces: 12,
        color_space: ColorSpace::Srgb,
    }
}

/// What `scene` says about a video of `material`, with the distance the video renders with.
fn named(
    names: &DesignNames,
    material: &str,
    scene: &SceneSnapshot,
) -> (TemplateContext, template::VideoTemplateExtras) {
    let video = video_settings();
    let mut facts = NamedScene::of_snapshot(scene);
    material.clone_into(&mut facts.material);
    let distance = named_distance(concat!("{", "distance}"), (video.width, video.height), || {
        frames::stone_radius(&facts.planes)
    });
    build_video_template_context(names, &facts, &video, distance)
}

#[test]
fn axes_label_reads_the_profile_azimuth_table() {
    assert_eq!(axes_label(&[0]), "0");
    assert_eq!(axes_label(&[1]), "45");
    assert_eq!(axes_label(&[0, 2]), "0+90");
    assert_eq!(axes_label(&[999]), "0");
    assert_eq!(axes_label(&[]), "0");
    // The folder name follows the play order.
    assert_eq!(axes_label(&[2, 0]), "90+0");
    for (index, degrees) in [(0, "0"), (1, "45"), (2, "90"), (3, "135"), (999, "0")] {
        assert_eq!(axis_degrees(index), degrees, "{index}");
    }
}

/// The chips' list keeps the order it is given, drops repeats and indices off the chart.
#[test]
fn axis_order_keeps_the_order_and_each_axis_once() {
    assert_eq!(axis_order([2, 0, 3]), vec![2, 0, 3]);
    assert_eq!(axis_order([1, 1, 3, 1]), vec![1, 3]);
    assert_eq!(axis_order([-1, 4, 2, 99]), vec![2]);
    assert_eq!(axis_order([]), [] as [usize; 0]);
}

/// Click order is play order. Taking an axis out moves the ones after it up.
#[test]
fn a_click_on_an_axis_chip_appends_or_removes_it_in_order() {
    assert_eq!(toggled_axes(&[], 2), vec![2]);
    assert_eq!(toggled_axes(&[2], 0), vec![2, 0]);
    assert_eq!(toggled_axes(&[2, 0], 3), vec![2, 0, 3]);
    // The first one out: the second becomes first, the third second.
    assert_eq!(toggled_axes(&[2, 0, 3], 2), vec![0, 3]);
    // Out and in again: it goes last.
    assert_eq!(toggled_axes(&[0, 3], 2), vec![0, 3, 2]);
    // The last one out: none chosen again.
    assert_eq!(toggled_axes(&[3], 3), [] as [usize; 0]);
}

#[test]
fn the_compute_pill_maps_to_the_engines_and_is_local_without_a_remote() {
    assert_eq!(compute_target_of(0, true), ComputeTarget::LocalOnly);
    assert_eq!(compute_target_of(1, true), ComputeTarget::RemoteOnly);
    assert_eq!(compute_target_of(2, true), ComputeTarget::Both);
    // An out-of-range index falls back to `Both`.
    assert_eq!(compute_target_of(7, true), ComputeTarget::Both);
    // No remote configured: the pill is hidden, so even a stale "Remote only" renders locally.
    for index in 0..3 {
        assert_eq!(compute_target_of(index, false), ComputeTarget::LocalOnly);
    }
}

/// No part of the video export reads the library row for a name: both the start and the
/// preview ask `design_naming` for the names of the stone in the picture.
#[test]
fn a_video_is_named_with_the_names_it_is_given() {
    for path in [
        "src/gui/tilt/video_export/naming.rs",
        "src/gui/tilt/video_export/mod.rs",
    ] {
        let code = source(path).code();
        assert!(!code.contains("get_current_detail"), "{path}");
        assert!(code.contains("design_naming("), "{path}");
    }
}

/// A video lit by an HDR map is named by the map's file, one lit by a rig by the rig.
#[test]
fn a_video_lit_by_a_map_is_named_by_it() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("loft.hdr");
    let pixels = vec![image::Rgb([0.5_f32, 0.5, 0.25]); 64];
    let mut bytes = Vec::new();
    image::codecs::hdr::HdrEncoder::new(&mut bytes)
        .encode(&pixels, 16, 4)
        .expect("the map encodes");
    std::fs::write(&path, &bytes).expect("the map is written");
    let map = crate::bridge::render_thread::load_env_map(&path.to_string_lossy())
        .expect("the map loads");
    let mut scene =
        SceneSnapshot::capture(&Mutex::new(RenderContext::default())).expect("Diamond resolves");
    let names = DesignNames::default();
    let (rig_lit, _) = named(&names, "Spinel", &scene);
    assert_eq!(rig_lit.lighting, scene.lighting_preset.label());
    scene.env_map = Some(map);
    let (map_lit, _) = named(&names, "Spinel", &scene);
    assert_eq!(map_lit.lighting, "loft.hdr");
}

/// The real design and material must reach the rendered folder name.
///
/// The path runs through `build_video_template_context`, which `live_template_context` feeds
/// the "Resolves to" preview from. The pair here differs from the hard-coded sample, so a
/// fallback to the sample would show.
#[test]
fn preview_reflects_the_real_open_design_and_material_not_the_hard_coded_sample() {
    let scene =
        SceneSnapshot::capture(&Mutex::new(RenderContext::default())).expect("Diamond resolves");
    let names = DesignNames {
        title: "40.014 Eleets".into(),
        designer: "Sample Designer".into(),
        shape: "Round".into(),
        ri: "1.71".into(),
    };
    let (ctx, extras) = named(&names, "Spinel", &scene);
    assert_eq!(ctx.design, "40.014 Eleets");
    assert_eq!(ctx.designer, "Sample Designer");
    assert_eq!(ctx.shape, "Round");
    assert_eq!(ctx.ri, "1.71");
    assert_eq!(ctx.material, "Spinel");
    // `{distance}` is the distance the video renders with, whatever the viewport's zoom.
    let zoomed = SceneSnapshot::capture(&Mutex::new(RenderContext {
        distance: 9.0,
        ..RenderContext::default()
    }))
    .expect("Diamond resolves");
    let (zoomed_ctx, _) = named(&names, "Spinel", &zoomed);
    assert_eq!(
        zoomed_ctx.distance.to_bits(),
        super::frames::video_distance(&scene.active_planes, 1920, 1080).to_bits()
    );
    assert_eq!(ctx.distance.to_bits(), zoomed_ctx.distance.to_bits());

    let name = template::resolve_folder_name(template::DEFAULT_VIDEO_TEMPLATE, &ctx, &extras);
    assert!(
        name.contains("40.014 Eleets"),
        "expected the real design name in {name:?}"
    );
    assert!(
        name.contains("Spinel"),
        "expected the real material in {name:?}"
    );
    assert!(
        !name.contains("Sample Design"),
        "must not fall back to the hard-coded sample in {name:?}"
    );
}

#[test]
fn the_chips_ask_rust_what_a_text_means() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let folder = tempfile::tempdir().expect("a folder");
        let store = Arc::new(SettingsPersister::spawn(
            folder.path().join("settings.toml"),
            SettingsFile::default(),
        ));
        let ui = MainWindow::new().expect("the window is built");
        setup_video_export_callback(&ui, &Arc::new(Mutex::new(RenderContext::default())), &store);
        let model = ui.global::<TiltVideoExportModel>();
        for (text, degrees) in [
            ("0.5", 0.5_f32),
            ("0,5", 0.5),
            ("0.1", 0.1),
            ("1/4", 0.25),
            ("abc", 0.0),
            ("", 0.0),
            ("30", 0.0),
        ] {
            assert_eq!(
                model.invoke_step_value(text.into()).to_bits(),
                degrees.to_bits(),
                "{text:?}"
            );
        }
    });
}

#[test]
fn the_section_counts_and_names_what_the_run_renders() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let folder = tempfile::tempdir().expect("temp dir");
        let (settings, _outcome) = SettingsPersister::load(folder.path().join("settings.toml"))
            .expect("the settings load");
        setup_video_export_callback(
            &ui,
            &Arc::new(Mutex::new(RenderContext::default())),
            &Arc::new(settings),
        );
        let model = ui.global::<TiltVideoExportModel>();
        let rows = |axes: &[i32]| slint::ModelRc::new(slint::VecModel::from(axes.to_vec()));
        let counts = |step: &str, axes: &[i32]| {
            (
                model.invoke_frame_count(-90.0, 90.0, step.into(), rows(axes)),
                model.invoke_rendered_frame_count(-90.0, 90.0, step.into(), rows(axes)),
            )
        };

        for (axes, expected) in [
            (&[][..], (1801, 1801)),
            (&[2], (1801, 1801)),
            (&[0, 2], (7201, 3602)),
            (&[0, 0], (1801, 1801)),
            (&[0, 9], (1801, 1801)),
        ] {
            assert_eq!(counts("0.1", axes), expected, "{axes:?}");
        }
        assert_eq!(counts("0.001", &[0, 2]), (0, 0));

        model.set_step_text("0.1".into());
        let name =
            model.invoke_preview_video_folder_name("{step}_{frames}".into(), 0, rows(&[]), "".into());
        assert_eq!(name, "0.1_1801");
    });
}

/// What a text that is no step is answered with.
const NO_STEP: &str = "The tilt step must be between 0.01 and 5 degrees.";

/// A window with the section's callbacks, over a fresh settings store in `folder`.
fn section_window(
    folder: &std::path::Path,
) -> (
    MainWindow,
    Arc<Mutex<RenderContext>>,
    Arc<SettingsPersister>,
) {
    let store = Arc::new(SettingsPersister::spawn(
        folder.join("settings.toml"),
        SettingsFile::default(),
    ));
    let render_ctx = Arc::new(Mutex::new(RenderContext::default()));
    let ui = MainWindow::new().expect("the window is built");
    setup_video_export_callback(&ui, &render_ctx, &store);
    (ui, render_ctx, store)
}

#[test]
fn the_section_asks_the_rule_with_its_values_in_order() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let folder = tempfile::tempdir().expect("a folder");
        let (ui, _render_ctx, _store) = section_window(folder.path());
        let model = ui.global::<TiltVideoExportModel>();
        let base = HiddenTiltVideoValues {
            color_space_index: 0,
            bounce_index: 2,
            transfer_index: 0,
            uses_coordinator: false,
            filename_template: "".into(),
        };
        let answers = [
            base.clone(),
            HiddenTiltVideoValues {
                transfer_index: 1,
                ..base.clone()
            },
            HiddenTiltVideoValues {
                transfer_index: 1,
                uses_coordinator: true,
                ..base.clone()
            },
            HiddenTiltVideoValues {
                bounce_index: 0,
                ..base.clone()
            },
            HiddenTiltVideoValues {
                color_space_index: 2,
                bounce_index: 2,
                ..base
            },
        ]
        .map(|values| model.invoke_advanced_in_use(values));
        assert_eq!(answers, [false, false, true, true, true]);
    });
}

#[test]
fn the_section_says_before_the_render_that_the_video_is_smaller() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let folder = tempfile::tempdir().expect("a folder");
        let (ui, _render_ctx, _store) = section_window(folder.path());
        let model = ui.global::<TiltVideoExportModel>();
        let note = params::size_note(8192, 8192);
        assert_ne!(note, "");
        assert_eq!(model.invoke_video_size_note(6, 0, 0), note.as_str());
        assert_eq!(model.invoke_video_size_note(8, 0, 0), "");
        assert_eq!(model.invoke_video_size_note(12, 8192, 8192), note.as_str());
    });
}

/// The verdict about ffmpeg becomes the note of the section; a lost question shows none.
#[test]
fn the_section_shows_what_ffmpeg_can_make() {
    use encode::Mp4Support;
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let model = ui.global::<TiltVideoExportModel>();
        for (answer, note) in [
            (Ok(Mp4Support::NoProgram), Mp4Support::NoProgram.note()),
            (Ok(Mp4Support::Ready), ""),
            (Ok(Mp4Support::NoEncoder), Mp4Support::NoEncoder.note()),
            (Err(Lost::Panicked), ""),
        ] {
            model.set_encoder_note("before".into());
            show_encoder(&ui, answer);
            assert_eq!(model.get_encoder_note(), note);
        }
    });
}

#[test]
fn a_refused_encoder_check_leaves_the_start_free() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let folder = tempfile::tempdir().expect("a folder");
        let (ui, _render_ctx, _store) = section_window(folder.path());
        let model = ui.global::<TiltVideoExportModel>();
        model.set_encoder_note("why".into());

        let fault = crate::harness_support::refuse_next_thread("video-encoder-check");
        model.invoke_check_encoder();
        // Without an event loop the answer does not land by itself.
        show_encoder(&ui, Err(Lost::NotStarted("no more threads".into())));

        assert!(fault.reached());
        assert_eq!(model.get_encoder_note(), "");
        assert!(!model.get_has_error());
        assert!(!model.get_is_exporting());
    });
}

#[test]
fn the_section_asks_the_step_functions() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let folder = tempfile::tempdir().expect("a folder");
        let (ui, _render_ctx, _store) = section_window(folder.path());
        let model = ui.global::<TiltVideoExportModel>();
        let rows = |axes: &[i32]| slint::ModelRc::new(slint::VecModel::from(axes.to_vec()));
        assert_eq!(model.invoke_step_problem("1".into()), "");
        assert_eq!(model.invoke_step_problem("abc".into()), NO_STEP);
        for (text, count) in [("0.25", 721), ("abc", 0)] {
            assert_eq!(
                model.invoke_frame_count(-90.0, 90.0, text.into(), slint::ModelRc::default()),
                count,
                "{text}"
            );
        }
        assert_eq!(
            model.invoke_rendered_frame_count(-90.0, 90.0, "0.1".into(), rows(&[0, 2])),
            3602
        );
        for (text, name) in [("0.25", "0.25_721"), ("abc", "")] {
            model.set_step_text(text.into());
            let resolved = model.invoke_preview_video_folder_name(
                "{step}_{frames}".into(),
                0,
                slint::ModelRc::default(),
                "".into(),
            );
            assert_eq!(resolved, name, "{text}");
        }
    });
}

#[test]
fn an_unreadable_step_refuses_the_start_and_the_queue_before_the_folder_is_asked() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let folder = tempfile::tempdir().expect("a folder");
        let (ui, render_ctx, store) = section_window(folder.path());
        let model = ui.global::<TiltVideoExportModel>();
        model.set_step_text("abc".into());

        direct::handle_start_video_export(
            &ui,
            &render_ctx,
            &store,
            &Arc::new(Mutex::new(None)),
            0,
        );
        assert!(model.get_has_error());
        assert_eq!(model.get_status_message(), NO_STEP);
        assert!(!model.get_is_exporting());
        assert_eq!(model.get_step_text(), "abc");

        let answers = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let sink = std::rc::Rc::clone(&answers);
        prepare_queued_video(&ui, &render_ctx, &store, 0, move |_, answer| {
            sink.borrow_mut()
                .push(answer.map(|request| request.is_some()));
        });
        assert_eq!(*answers.borrow(), [Err(NO_STEP.to_owned())]);
    });
}

#[test]
fn a_readable_step_is_not_refused() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let model = ui.global::<TiltVideoExportModel>();
        for (text, refusal) in [("0,25", None), ("5", None), ("5.01", Some(NO_STEP))] {
            model.set_step_text(text.into());
            assert_eq!(step_refusal(&ui).as_deref(), refusal, "{text}");
        }
    });
}

#[test]
fn the_name_and_the_export_read_one_settings_value() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let render_ctx = Arc::new(Mutex::new(RenderContext::default()));
        let model = ui.global::<TiltVideoExportModel>();
        model.set_engine_index(1);
        model.set_ray_taps(8);
        model.set_start_angle_deg(-30);
        model.set_end_angle_deg(30);
        model.set_step_text("0.5".into());
        set_video_axes(&model, &[2, 0]);
        model.set_fps_index(2);
        model.set_resolution_preset(8);
        model.set_sample_exponent_raw(6.0);
        model.set_selected_color_space_index(1);

        let video = VideoSettings::from_model(&ui, 3).expect("the step is readable");
        assert_eq!(video.axes, vec![2, 0]);
        assert_eq!(video.total_frames, 481);
        assert_eq!(video.fps, 60);
        assert_eq!((video.width, video.height), (1920, 1080));
        assert_eq!(video.samples_per_pixel, 8);
        assert_eq!(video.color_space, ColorSpace::DisplayP3);

        let (ctx, extras) =
            live_template_context(&ui, &render_ctx, 3, "", &KeptRadius::default())
                .expect("the step is readable");
        assert_eq!((ctx.spp, ctx.width, ctx.height), (8, 1920, 1080));
        assert_eq!(ctx.colorspace, "Display P3");
        assert_eq!(extras.axis_label, "90+0");
        assert_eq!((extras.fps, extras.total_frames), (60, 481));

        set_video_axes(&model, &[]);
        let alone = VideoSettings::from_model(&ui, 3).expect("the step is readable");
        assert_eq!(alone.axes, vec![3]);

        model.set_start_angle_deg(10);
        model.set_end_angle_deg(-10);
        let empty = VideoSettings::from_model(&ui, 3).expect("the step is readable");
        assert_eq!(empty.total_frames, 0);
    });
}

#[test]
fn a_step_that_cannot_be_read_has_no_name_and_no_export() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let folder = tempfile::tempdir().expect("a folder");
        let (ui, render_ctx, _store) = section_window(folder.path());
        let model = ui.global::<TiltVideoExportModel>();
        model.set_step_text("abc".into());

        assert_eq!(
            VideoSettings::from_model(&ui, 0),
            Err(NO_STEP.to_owned())
        );
        assert!(live_template_context(&ui, &render_ctx, 0, "", &KeptRadius::default()).is_none());
        let name = model.invoke_preview_video_folder_name(
            "{step}".into(),
            0,
            slint::ModelRc::default(),
            "".into(),
        );
        assert_eq!(name, "");
    });
}

#[test]
fn a_scene_without_a_material_shows_the_sample_name() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let folder = tempfile::tempdir().expect("a folder");
        let store = Arc::new(SettingsPersister::spawn(
            folder.path().join("settings.toml"),
            SettingsFile::default(),
        ));
        let ui = MainWindow::new().expect("the window is built");
        let render_ctx = Arc::new(Mutex::new(RenderContext {
            material_unresolved: Some("x".into()),
            ..RenderContext::default()
        }));
        setup_video_export_callback(&ui, &render_ctx, &store);
        let name = ui
            .global::<TiltVideoExportModel>()
            .invoke_preview_video_folder_name(
                "{design}".into(),
                0,
                slint::ModelRc::default(),
                "".into(),
            );
        assert_eq!(name, "Sample Design");
    });
}

/// `{distance}` is worked out only when the template asks for it, and the stone is measured
/// once, not once for each name.
#[test]
fn a_name_without_a_distance_measures_no_stone() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let folder = tempfile::tempdir().expect("a folder");
        let (ui, render_ctx, _store) = section_window(folder.path());
        let model = ui.global::<TiltVideoExportModel>();
        let name = |raw_template: &str| {
            model.invoke_preview_video_folder_name(
                raw_template.into(),
                0,
                slint::ModelRc::default(),
                "".into(),
            )
        };
        let planes = Arc::clone(&render_ctx.lock().unwrap().active_planes);

        let before = frames::radii_measured();
        assert!(name(template::DEFAULT_VIDEO_TEMPLATE).contains("Diamond"));
        assert_eq!(frames::radii_measured(), before);

        let shown: Vec<_> = [8, 2, 6]
            .into_iter()
            .map(|preset| {
                model.set_resolution_preset(preset);
                (preset, name("{distance}"))
            })
            .collect();
        assert_eq!(frames::radii_measured(), before + 1);
        for (preset, shown) in shown {
            let (width, height) = params::resolve_resolution(preset, 0, 0);
            let mut wanted = sample_template_context();
            wanted.distance = frames::video_distance(&planes, width, height);
            let wanted = template::resolve_folder_name(
                "{distance}",
                &wanted,
                &sample_template_extras(),
            );
            assert_eq!(shown, wanted.as_str(), "{preset}");
        }

        let measured = frames::radii_measured();
        render_ctx.lock().unwrap().active_planes = Arc::new(planes.as_ref().clone());
        let _ = name("{distance}");
        assert_eq!(frames::radii_measured(), measured + 1);
    });
}

#[test]
fn the_section_counts_the_longest_video() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let folder = tempfile::tempdir().expect("a folder");
        let (ui, _render_ctx, _store) = section_window(folder.path());
        let model = ui.global::<TiltVideoExportModel>();
        let rows = |axes: &[i32]| slint::ModelRc::new(slint::VecModel::from(axes.to_vec()));
        let counts = |step: &str, axes: &[i32]| {
            (
                model.invoke_rendered_frame_count(-90.0, 90.0, step.into(), rows(axes)),
                model.invoke_frame_count(-90.0, 90.0, step.into(), rows(axes)),
            )
        };
        assert_eq!(counts("0.01", &[0, 1, 2, 3]), (72_004, 144_001));
        assert_eq!(counts("0.01", &[2]), (18_001, 18_001));
        assert_eq!(counts("0.01", &[]), (18_001, 18_001));
        assert_eq!(counts("abc", &[0, 1, 2, 3]), (0, 0));
    });
}

#[test]
fn the_section_makes_no_pose_list() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let folder = tempfile::tempdir().expect("a folder");
        let (ui, _render_ctx, _store) = section_window(folder.path());
        let model = ui.global::<TiltVideoExportModel>();
        let axes = slint::ModelRc::new(slint::VecModel::from(vec![0, 1, 2, 3]));
        let before = params::poses_listed();
        let rendered = model.invoke_rendered_frame_count(-90.0, 90.0, "0.01".into(), axes);
        assert_eq!(rendered, 72_004);
        assert_eq!(params::poses_listed(), before);
    });
}

/// CPU end-to-end smoke test of the per-frame pipeline at 128x128 with three frames.
///
/// It covers frame angles, render, overlay and PNG write. It calls the pieces directly, not
/// the Slint callbacks (which need a live `MainWindow`), so it runs headless.
#[test]
fn end_to_end_cpu_render_at_128x128_with_a_handful_of_frames_and_overlay() {
    use crate::bridge::render_thread::RenderContext;
    use std::sync::{Mutex, atomic::AtomicBool};

    let scene =
        SceneSnapshot::capture(&Mutex::new(RenderContext::default())).expect("Diamond resolves");
    let start_deg = -2.0;
    let end_deg = 2.0;
    let step_deg = 2.0; // 3 frames: -2, 0, 2
    let total_frames = tilt::frame_count(start_deg, end_deg, step_deg);
    assert_eq!(total_frames, 3);

    let dir = std::env::temp_dir().join(format!("tilt_video_e2e_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let curves = metrics::MetricCurves {
        brilliance: vec![50.0; 181],
        windowing: vec![5.0; 181],
        extinction: vec![5.0; 181],
    };
    let selection =
        metrics::MetricSelection::of([metrics::Metric::Brilliance, metrics::Metric::Angle]);
    let cancel = AtomicBool::new(false);
    let config = render::VideoComputeConfig {
        remote: crate::bridge::export_thread::RemoteSelection::local_only(),
        local_compute: crate::settings::LocalComputeTarget::Cpu,
    };
    let gpu = pleochroma::renderer::gpu_backend::GpuBackend::disabled();
    let mut carry = crate::bridge::export_thread::AccumulationCarry::default();

    for index in 0..total_frames {
        let tilt_deg = tilt::frame_angle_deg(start_deg, end_deg, step_deg, index, total_frames);
        let (cam_yaw, cam_pitch) =
            crate::gui::tilt::tilt_hover_preview::camera_pose_for_axis_tilt(0, tilt_deg);
        let outcome = render::render_frame_rgba(
            &render::FrameRequest {
                scene: &scene,
                width: 128,
                height: 128,
                samples_per_pixel: 1,
                pose: (cam_yaw, cam_pitch),
                color_space: ColorSpace::Srgb,
            },
            &config,
            &gpu,
            &mut carry,
            &cancel,
            |_| {},
        );
        let render::FrameOutcome::Rendered(mut rgba) = outcome else {
            panic!("expected a rendered frame");
        };
        assert_eq!(rgba.len(), 128 * 128 * 4);
        let readings = metrics::readings_for_frame(selection, &curves, tilt_deg);
        overlay::draw_overlay(
            &mut overlay::OverlayText::new(ColorSpace::Srgb).expect("the fonts open"),
            &mut rgba,
            128,
            128,
            &readings,
            overlay::AngleFormat::for_sweep(start_deg, end_deg, step_deg),
        );

        let path = dir.join(params::frame_file_name(index + 1, total_frames));
        let image = image::RgbaImage::from_raw(128, 128, rgba).expect("buffer matches dimensions");
        image.save(&path).expect("frame must save");
        assert!(path.exists());
        let saved = image::open(&path).expect("saved frame must be readable");
        assert_eq!((saved.width(), saved.height()), (128, 128));
    }

    let _ = std::fs::remove_dir_all(&dir);
}
