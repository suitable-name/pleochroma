//! The command line's changes to the picture: the material, the color variant and pattern, the
//! stone shadow, the tray reflection, the stone pose and the meter.

use super::*;
use glam::Vec3;
use pleochroma::render_setup::{measure_model_width, stone_width_for_scale};

/// A zoned job file (format 5) keeps its zones through `load_job`, and the overrides that
/// replace the stone's color drop them and recompute the format: `--material Diamond` gives
/// format 1, while `--engine ray` keeps the zones (the Ray-Traced engine renders them) and
/// gives format 10.
#[test]
fn overrides_that_replace_the_stones_color_drop_the_file_zones() {
    let folder = folder("render-job-zoned-overrides");
    let mut job = job_with(&folder.join("out.png"), still_kind());
    job.zoning = Some(pleochroma::optics::materials::ametrine_zoning());
    job.scene.material.absorption_unit = pleochroma::optics::materials::AbsorptionUnit::PerMm;
    job.format = pleochroma_render_jobs::job::format_for(&job);
    assert_eq!(job.format, 5);
    let file = write_job(&folder, &job);

    let kept = load_plain_job(&render_args_of(&["render", &file])).expect("loads");
    assert_eq!(kept.zoning, job.zoning, "the zones are used as written");
    assert_eq!(kept.format, 5);

    let ray =
        load_plain_job(&render_args_of(&["render", &file, "--engine", "ray"])).expect("loads");
    assert_eq!(
        ray.zoning, job.zoning,
        "the Ray-Traced engine renders the zones"
    );
    assert_eq!(ray.format, 10);

    let diamond = load_plain_job(&render_args_of(&["render", &file, "--material", "Diamond"]))
        .expect("loads");
    assert!(diamond.zoning.is_none(), "a new material has its own color");
    assert_eq!(diamond.format, 1);
    let _ = std::fs::remove_dir_all(&folder);
}

/// `--color-pattern` and a zoned `--material` put zones on a material; the job holds
/// them in its own field (where they survive the file), the scene's material holds none, and
/// the job passes the gate every executor runs first. It was refused before.
#[test]
fn a_color_pattern_and_a_zoned_material_keep_their_zones_in_the_jobs_own_field() {
    let folder = folder("render-job-zones-field");
    let png = folder.join("out.png");
    let mut sapphire = job_with(&png, still_kind());
    apply_material(&mut sapphire, "Sapphire").expect("Sapphire is built in");
    let sapphire = write_job(&folder, &sapphire);
    let patterned = load_plain_job(&render_args_of(&[
        "render",
        &sapphire,
        "--color-pattern",
        "Parti Color",
    ]))
    .expect("loads");
    assert_eq!(patterned.validate(), Ok(()));
    assert!(
        patterned.zoning.is_some(),
        "the pattern's zones are the job's"
    );
    assert!(patterned.scene.material.zoning.is_none());
    assert_eq!(patterned.format, 5);

    let diamond = write_job(&folder, &job_with(&png, still_kind()));
    let ametrine = load_plain_job(&render_args_of(&[
        "render",
        &diamond,
        "--material",
        "Ametrine",
    ]))
    .expect("loads");
    assert_eq!(ametrine.validate(), Ok(()));
    assert!(ametrine.zoning.is_some(), "Ametrine's zones are the job's");
    assert!(ametrine.scene.material.zoning.is_none());
    assert_eq!(ametrine.format, 5);
    let _ = std::fs::remove_dir_all(&folder);
}

/// `--color-pattern` changes the color of the job's stone only: its Crystal Axis and edge
/// rounding stay, and the pattern's zones stand in the job's own field.
#[test]
fn a_color_pattern_keeps_the_jobs_axis_through_the_command_line() {
    let folder = folder("render-job-pattern-axis");
    let mut job = job_with(&folder.join("out.png"), still_kind());
    apply_material(&mut job, "Sapphire").expect("Sapphire is built in");
    job.scene.material.c_axis = Vec3::X;
    job.scene.material.edge_rounding_radius = 0.02;
    let file = write_job(&folder, &job);
    let patterned = load_plain_job(&render_args_of(&[
        "render",
        &file,
        "--color-pattern",
        "Parti Color",
    ]))
    .expect("loads");
    assert_eq!(patterned.scene.material.c_axis, Vec3::X);
    assert_eq!(
        patterned.scene.material.edge_rounding_radius.to_bits(),
        0.02_f32.to_bits()
    );
    assert_eq!(patterned.validate(), Ok(()));
    assert!(
        patterned.zoning.is_some(),
        "the pattern's zones are the job's"
    );
    assert!(patterned.scene.material.zoning.is_none());
    let _ = std::fs::remove_dir_all(&folder);
}

/// `--material` switches the look of an effect material on, as the Stone tab does: precious
/// opal its play-of-color (white opal also its milky body), moonstone its adularescence; a
/// plain material leaves the job's effects alone.
#[test]
fn an_effect_material_brings_its_look_into_the_job() {
    let mut job = job_with(Path::new("out.png"), still_kind());
    apply_material(&mut job, "Precious Opal (White)").expect("built in");
    assert!(job.scene.effects.structure.is_some(), "play-of-color on");
    assert!(job.scene.material.scattering_sigma_s > 0.0, "milky body");

    let mut job = job_with(Path::new("out.png"), still_kind());
    apply_material(&mut job, "moonstone").expect("built in");
    assert_eq!(
        job.scene
            .effects
            .inclusions
            .as_ref()
            .map(|i| i.preset.as_str()),
        Some(pleochroma::optics::materials::MOONSTONE_PRESET)
    );

    let mut job = job_with(Path::new("out.png"), still_kind());
    apply_material(&mut job, "Sapphire").expect("built in");
    assert!(
        job.scene.effects.is_none(),
        "a plain material sets no effect"
    );
}

#[test]
fn another_material_keeps_the_stone_width_and_an_unknown_one_is_refused() {
    let mut job = job_with(Path::new("out.png"), still_kind());
    let before = job.scene.material.clone();
    apply_material(&mut job, " ruby ").expect("Ruby is built in");
    assert_eq!(job.scene.material.name, "Ruby");
    assert_eq!(job.design.material, "Ruby");
    let model_width = measure_model_width(&job.scene.planes);
    let width = stone_width_for_scale(
        before.absorption_unit,
        before.absorption_path_scale,
        model_width,
    )
    .expect("a width");
    let expected = pleochroma::render_setup::absorption_path_scale_for(
        job.scene.material.absorption_unit,
        width,
        model_width,
    )
    .expect("a scale");
    assert!(
        (job.scene.material.absorption_path_scale - expected).abs() < 1e-5 * expected,
        "{} against {expected}",
        job.scene.material.absorption_path_scale
    );

    let folder = folder("render-job-material");
    let job = write_job(&folder, &job_with(&folder.join("out.png"), still_kind()));
    let outcome = run_words(&[
        "render",
        &job,
        "--local",
        "cpu",
        "--material",
        "Unobtainium",
    ]);
    assert_eq!(outcome.exit, EXIT_USAGE, "{}", outcome.stderr);
    assert!(
        outcome.stderr.contains("is not a built-in material") && outcome.stderr.contains("Ruby"),
        "{}",
        outcome.stderr
    );
    assert_eq!(
        command_line_changes(&match crate::args::parse(
            &[
                "render",
                "a.job.json",
                "--material",
                "Ruby",
                "--color-variant",
                "thai"
            ]
            .map(str::to_string),
        ) {
            Ok(crate::args::Command::Render(args)) => args,
            other => panic!("{other:?}"),
        }),
        "material=ruby;color-variant=thai"
    );
}

#[test]
fn a_color_pattern_is_refused_with_a_variant_an_unknown_name_or_a_material_without_any() {
    let folder = folder("render-job-pattern");
    let png = folder.join("out.png");
    let mut sapphire = job_with(&png, still_kind());
    apply_material(&mut sapphire, "Sapphire").expect("Sapphire is built in");
    let sapphire = write_job(&folder, &sapphire);
    let outcome = run_words(&[
        "render",
        &sapphire,
        "--local",
        "cpu",
        "--color-variant",
        "cornflower",
        "--color-pattern",
        "parti-color",
    ]);
    assert_eq!(outcome.exit, EXIT_USAGE, "{}", outcome.stderr);
    assert!(
        outcome.stderr.contains("without --color-variant"),
        "{}",
        outcome.stderr
    );

    let outcome = run_words(&[
        "render",
        &sapphire,
        "--local",
        "cpu",
        "--color-pattern",
        "zebra",
    ]);
    assert_eq!(outcome.exit, EXIT_USAGE, "{}", outcome.stderr);
    assert!(
        outcome.stderr.contains("Hexagonal Banding") && outcome.stderr.contains("Parti Color"),
        "{}",
        outcome.stderr
    );

    let diamond = write_job(&folder, &job_with(&png, still_kind()));
    let outcome = run_words(&[
        "render",
        &diamond,
        "--local",
        "cpu",
        "--color-pattern",
        "split",
    ]);
    assert_eq!(outcome.exit, EXIT_USAGE, "{}", outcome.stderr);
    assert!(
        outcome.stderr.contains("has no typical color patterns"),
        "{}",
        outcome.stderr
    );
    assert!(!png.exists());
}

#[test]
fn a_variant_keeps_the_stone_width_of_the_job() {
    let mut job = job_with(Path::new("out.png"), still_kind());
    let before = job.scene.material.clone();
    apply_color_variant(&mut job, "diamond.canary").expect("Diamond has Canary");
    let model_width = measure_model_width(&job.scene.planes);
    let width = pleochroma::render_setup::stone_width_for_scale(
        before.absorption_unit,
        before.absorption_path_scale,
        model_width,
    )
    .expect("a width");
    let expected = pleochroma::render_setup::absorption_path_scale_for(
        job.scene.material.absorption_unit,
        width,
        model_width,
    )
    .expect("a scale");
    assert!(
        (job.scene.material.absorption_path_scale - expected).abs() < 1e-5 * expected,
        "{} against {expected}",
        job.scene.material.absorption_path_scale
    );
    assert_ne!(job.scene.material.absorption, before.absorption);
}

/// `--stone-shadow` is laid over the job's own setting and the format follows it (3 with the
/// shadow, the engine's own format without); a light with no backdrop is refused.
#[test]
fn the_stone_shadow_override_recomputes_the_format_and_refuses_as_lit() {
    let folder = folder("render-job-stone-shadow");
    let load = |job: &RenderJobFile, word: &str| {
        let path = write_job(&folder, job);
        let args = match crate::args::parse(
            &["render", &path, "--stone-shadow", word].map(str::to_string),
        ) {
            Ok(crate::args::Command::Render(args)) => args,
            other => panic!("{other:?}"),
        };
        load_plain_job(&args)
    };

    let mut plain = job_with(&folder.join("out.png"), still_kind());
    plain.scene.backdrop = 1.0;
    let on = load(&plain, "on").expect("a studio light with a backdrop takes the shadow");
    assert!(on.scene.stone_shadow);
    assert_eq!(on.format, 3);
    assert_eq!(on.validate(), Ok(()));

    let mut shadowed = plain.clone();
    shadowed.scene.stone_shadow = true;
    shadowed.format = pleochroma_render_jobs::job::format_for(&shadowed);
    assert_eq!(shadowed.format, 3);
    let off = load(&shadowed, "off").expect("off needs nothing");
    assert!(!off.scene.stone_shadow);
    assert_ne!(
        off.format, 3,
        "a shadow-free job drops back to its engine's format"
    );
    assert_eq!(off.format, pleochroma_render_jobs::job::format_for(&off));
    assert_eq!(off.validate(), Ok(()));

    let mut as_lit = plain;
    as_lit.scene.backdrop = 0.0;
    let refused = load(&as_lit, "on").unwrap_err();
    assert!(
        refused
            .message
            .contains("Stone shadow needs a studio light with a backdrop."),
        "{}",
        refused.message
    );
}

/// `--tray-reflection` is laid over the job's own setting and the format follows it (4 with a
/// reflection, whatever the shadow, the engine's own format without); a light with no backdrop
/// is refused.
#[test]
fn the_tray_reflection_override_recomputes_the_format_and_refuses_as_lit() {
    let folder = folder("render-job-tray-reflection");
    let load = |job: &RenderJobFile, percent: &str| {
        let path = write_job(&folder, job);
        let args = match crate::args::parse(
            &["render", &path, "--tray-reflection", percent].map(str::to_string),
        ) {
            Ok(crate::args::Command::Render(args)) => args,
            other => panic!("{other:?}"),
        };
        load_plain_job(&args)
    };

    let mut plain = job_with(&folder.join("out.png"), still_kind());
    plain.scene.backdrop = 1.0;
    let on = load(&plain, "4").expect("a studio light with a backdrop takes the reflection");
    assert!((on.scene.tray_reflection - 0.04).abs() < f32::EPSILON);
    assert_eq!(on.format, 4);
    assert_eq!(on.validate(), Ok(()));

    let mut mirrored = plain.clone();
    mirrored.scene.tray_reflection = 0.04;
    mirrored.format = pleochroma_render_jobs::job::format_for(&mirrored);
    assert_eq!(mirrored.format, 4);
    let off = load(&mirrored, "0").expect("zero needs nothing");
    assert!(off.scene.tray_reflection.abs() < f32::EPSILON);
    assert_ne!(
        off.format, 4,
        "a reflection-free job drops back to its engine's format"
    );
    assert_eq!(off.format, pleochroma_render_jobs::job::format_for(&off));
    assert_eq!(off.validate(), Ok(()));

    let mut as_lit = plain;
    as_lit.scene.backdrop = 0.0;
    let refused = load(&as_lit, "4").unwrap_err();
    assert!(
        refused
            .message
            .contains("Tray reflection needs a studio light with a backdrop."),
        "{}",
        refused.message
    );
}

/// Under the Grading tray an explicit tray option is refused with its sentence, and
/// switching one off loads. Fails when the command line's value is taken or cleaned away.
#[test]
fn the_tray_options_are_refused_under_the_grading_tray() {
    let folder = folder("render-job-grading-tray");
    let mut job = job_with(&folder.join("out.png"), still_kind());
    job.scene.lighting_preset = pleochroma::optics::raytracer::LightingPreset::IsoHemisphere;
    job.scene.backdrop = 1.0;
    let path = write_job(&folder, &job);
    let load = |flag: &str, value: &str| {
        let args = match crate::args::parse(&["render", &path, flag, value].map(str::to_string)) {
            Ok(crate::args::Command::Render(args)) => args,
            other => panic!("{other:?}"),
        };
        load_plain_job(&args)
    };
    for (flag, value, sentence) in [
        (
            "--stone-shadow",
            "on",
            "Stone shadow needs a studio light with a backdrop.",
        ),
        (
            "--tray-reflection",
            "4",
            "Tray reflection needs a studio light with a backdrop.",
        ),
    ] {
        let refused = load(flag, value).unwrap_err();
        assert!(refused.message.contains(sentence), "{}", refused.message);
    }
    for (flag, value) in [("--stone-shadow", "off"), ("--tray-reflection", "0")] {
        let loaded = load(flag, value).expect("off and zero ask for nothing");
        assert!(!loaded.scene.stone_shadow);
        assert_eq!(loaded.scene.tray_reflection.to_bits(), 0.0_f32.to_bits());
    }
    let _ = std::fs::remove_dir_all(&folder);
}

/// A job file stored with both tray options under the Grading tray loads without them
/// and says which; an option the command line switches off is not mentioned. Fails when the
/// command line drops them without a note.
#[test]
fn a_stored_grading_tray_job_says_which_tray_options_were_switched_off() {
    let folder = folder("render-job-grading-tray-note");
    let mut job = job_with(&folder.join("out.png"), still_kind());
    job.scene.lighting_preset = pleochroma::optics::raytracer::LightingPreset::IsoHemisphere;
    job.scene.backdrop = 1.0;
    job.scene.stone_shadow = true;
    job.scene.tray_reflection = 0.04;
    // Format 4 with both, as such a file was written when the tray took them.
    job.format = 4;
    let path = folder.join("tiny.job.json");
    std::fs::write(&path, serde_json::to_string(&job).expect("the job is JSON"))
        .expect("the job file can be written");
    let path = path.to_string_lossy().into_owned();
    let note_of = |words: &[&str]| {
        let mut line = vec!["render", path.as_str()];
        line.extend_from_slice(words);
        let (loaded, note) = load_job(&render_args_of(&line)).expect("a stored job loads");
        assert!(!loaded.scene.stone_shadow);
        note
    };

    assert_eq!(
        note_of(&[]).as_deref(),
        Some(
            "Stone Shadow and Tray Reflection of the job file switched off: the Grading \
             tray does not take them."
        )
    );
    assert_eq!(
        note_of(&["--stone-shadow", "off"]).as_deref(),
        Some("Tray Reflection of the job file switched off: the Grading tray does not take it.")
    );
    assert_eq!(
        note_of(&["--stone-shadow", "off", "--tray-reflection", "0"]),
        None
    );
    let _ = std::fs::remove_dir_all(&folder);
}

/// A video whose overlay curves are of an older figure model takes a change from the
/// command line; the run measures the curves. Fails when `load_job` demands current curves.
#[test]
fn a_video_with_stale_curves_takes_an_option() {
    let folder = folder("render-job-stale-curves");
    let mut job = job_with(&folder.join("frames"), video_kind());
    let pleochroma_render_jobs::JobKind::TiltVideo(video) = &mut job.kind else {
        panic!("a video");
    };
    video.overlay = pleochroma_render_jobs::job::OverlaySelection::default()
        .with(pleochroma_render_jobs::job::OverlayMetric::Brilliance, true);
    let curve = vec![0.5_f32; 181];
    video.set_curves(
        vec![pleochroma_render_jobs::job::MetricCurvesData {
            brilliance: curve.clone(),
            windowing: curve.clone(),
            extinction: curve,
        }],
        1,
    );
    let path = write_job(&folder, &job);
    let args = match crate::args::parse(
        &["tilt-video", &path, "--stone-shadow", "off"].map(str::to_string),
    ) {
        Ok(crate::args::Command::TiltVideo(args)) => args,
        other => panic!("{other:?}"),
    };
    let loaded = load_plain_job(&args).expect("a stale video loads");
    assert!(!loaded.scene.stone_shadow);
    assert_eq!(loaded.kind, job.kind);
    assert!(loaded.validate().is_err(), "the curves are still stale");
    let _ = std::fs::remove_dir_all(&folder);
}

/// Another material on the command line makes the overlay curves of a video stale, so the run
/// measures them for the new stone; without one they are used as they are, and a video without
/// an overlay has none to measure. Fails when the curves of the job's own material stay.
#[test]
fn another_material_makes_the_overlay_curves_stale() {
    use pleochroma_render_jobs::job::{
        MetricCurvesData, OverlayMetric, OverlaySelection, TILT_CURVES_FIGURE_MODEL,
    };
    let folder = folder("render-job-material-curves");
    let load = |job: &RenderJobFile, words: &[&str]| {
        let path = write_job(&folder, job);
        let line: Vec<String> = ["tilt-video", path.as_str()]
            .iter()
            .chain(words)
            .map(|word| (*word).to_owned())
            .collect();
        let args = match crate::args::parse(&line) {
            Ok(crate::args::Command::TiltVideo(args)) => args,
            other => panic!("{other:?}"),
        };
        load_plain_job(&args).expect("the video loads")
    };
    let plain = job_with(&folder.join("frames"), video_kind());
    let mut shown = plain.clone();
    let pleochroma_render_jobs::JobKind::TiltVideo(video) = &mut shown.kind else {
        panic!("a video");
    };
    video.overlay = OverlaySelection::default().with(OverlayMetric::Brilliance, true);
    let curve = vec![0.5_f32; 181];
    video.set_curves(
        vec![MetricCurvesData {
            brilliance: curve.clone(),
            windowing: curve.clone(),
            extinction: curve,
        }],
        TILT_CURVES_FIGURE_MODEL,
    );
    let stale = |job: &RenderJobFile| job.video().expect("a video").curves_are_stale();
    assert!(!stale(&load(&shown, &[])));
    let ruby = load(&shown, &["--material", "Ruby"]);
    assert_eq!(ruby.scene.material.name, "Ruby");
    assert!(stale(&ruby));
    assert_eq!(ruby.validate_stored(), Ok(()));
    assert_eq!(load(&plain, &["--material", "Ruby"]).validate(), Ok(()));
    let _ = std::fs::remove_dir_all(&folder);
}

/// `--stone-pose` is clamped into the pose's ranges, laid over the job's scene, and the format
/// follows it: 8 with a pose, the job's own format without.
#[test]
fn the_stone_pose_override_sets_the_scene_pose_and_format_eight() {
    let folder = folder("render-job-stone-pose");
    let plain = job_with(&folder.join("out.png"), still_kind());
    let path = write_job(&folder, &plain);
    let load = |value: &str| {
        let args =
            match crate::args::parse(&["render", &path, "--stone-pose", value].map(str::to_string))
            {
                Ok(crate::args::Command::Render(args)) => args,
                other => panic!("{other:?}"),
            };
        load_plain_job(&args)
    };

    let posed = load("90,30").expect("a pose is accepted");
    assert_eq!(posed.scene.stone_pose, [90.0, 30.0, 0.0]);
    assert_eq!(posed.format, 8);
    assert_eq!(posed.validate(), Ok(()));
    let text = codec::to_text(&posed).expect("encode posed job");
    assert!(text.contains("\"format\": 8") || text.contains("\"format\":8"));

    let clamped = load("400,30,10").expect("a tilt past 180 is clamped");
    assert!((clamped.scene.stone_pose[0] - 180.0).abs() < f32::EPSILON);
    assert!((clamped.scene.stone_pose[2] - 10.0).abs() < f32::EPSILON);

    let identity = load("0,0,0").expect("the identity pose needs nothing");
    assert_eq!(identity.format, plain.format);
    let args = match crate::args::parse(
        &["render", "a.job.json", "--stone-pose", "90,30"].map(str::to_string),
    ) {
        Ok(crate::args::Command::Render(args)) => args,
        other => panic!("{other:?}"),
    };
    assert_eq!(command_line_changes(&args), "stone-pose=90,30,0");
}

/// `--meter` gives the job the exposure the app's live view would use: the job's own
/// exposure as the compensation on the rig's meter at the job's light pose.
#[test]
fn the_meter_reads_the_job_exposure_as_the_compensation() {
    let mut job = job_with(Path::new("out.png"), still_kind());
    job.scene.exposure = 1.5;
    let scene = job.scene.clone();
    apply_meter(&mut job);
    let expected = pleochroma::optics::raytracer::metered_exposure(
        1.5,
        scene.lighting_preset,
        scene.light_yaw,
        scene.light_pitch,
    );
    assert_eq!(job.scene.exposure.to_bits(), expected.to_bits());
    let paper = pleochroma::render_setup::Backdrop::White.resolve(
        scene.lighting_preset,
        scene.light_yaw,
        scene.light_pitch,
    ) * job.scene.exposure;
    assert!(
        1.5_f32
            .mul_add(
                -pleochroma::optics::raytracer::METERED_PAPER_RADIANCE,
                paper
            )
            .abs()
            < 1e-3,
        "white paper at {paper}"
    );
}
