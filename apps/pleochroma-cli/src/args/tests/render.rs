use super::*;

fn render_args(line: &str) -> RenderJobArgs {
    match parsed(line) {
        Command::Render(args) | Command::TiltVideo(args) => args,
        other => panic!("expected a render command, got {other:?}"),
    }
}

#[test]
fn verbose_is_off_by_default_and_a_flag_of_both_job_commands() {
    for line in ["render a.job.json", "tilt-video v.job.json"] {
        assert!(!render_args(line).verbose, "{line}");
    }
    for line in [
        "render a.job.json --verbose",
        "tilt-video --verbose v.job.json",
    ] {
        assert!(render_args(line).verbose, "{line}");
    }
    assert_ne!(error("solve --verbose"), "");
}

#[test]
fn render_defaults_to_both_engines_and_the_jobs_own_choices() {
    let args = render_args("render a.job.json");
    assert_eq!(args.kind, JobCommandKind::Render);
    assert_eq!(args.job, PathBuf::from("a.job.json"));
    assert_eq!(args.local, LocalEngines::CpuGpu);
    assert_eq!(args.out, None);
    assert_eq!(args.compute, None);
    assert_eq!(args.transfer, None);
    assert_eq!(args.remote, None);
    assert_eq!(args.cert_dir, None);
    assert!(!args.contribute_local && !args.restart && !args.quiet);
    assert_eq!(args.exposure, Exposure::AsJob);
    assert_eq!(args.highlights, HighlightRule::KeepColor);
    assert_eq!(args.material, None);
    assert_eq!(args.color_variant, None);
    assert_eq!(args.color_pattern, None);
    assert!(matches!(parsed("render a.job.json"), Command::Render(_)));
    assert!(matches!(
        parsed("tilt-video a.job.json"),
        Command::TiltVideo(_)
    ));
}

#[test]
fn render_takes_every_flag() {
    let args = render_args(
        "render a.job.json --out pic.png --local gpu --remote box:7878 --cert-dir certs \
         --compute both --transfer final --contribute-local --quiet --highlights whiten \
         --material Ruby --color-variant ruby.thai --color-pattern hexagonal-banding --meter",
    );
    assert_eq!(
        args,
        RenderJobArgs {
            stone_shadow: None,
            tray_reflection: None,
            stone_pose: None,
            engine: None,
            kind: JobCommandKind::Render,
            job: PathBuf::from("a.job.json"),
            out: Some(PathBuf::from("pic.png")),
            local: LocalEngines::Gpu,
            compute: Some(ComputeChoice::Both),
            transfer: Some(TransferChoice::FinalPicture),
            remote: Some("box:7878".to_string()),
            cert_dir: Some(PathBuf::from("certs")),
            contribute_local: true,
            restart: false,
            quiet: true,
            highlights: HighlightRule::Whiten,
            material: Some("Ruby".to_string()),
            color_variant: Some("ruby.thai".to_string()),
            color_pattern: Some("hexagonal-banding".to_string()),
            exposure: Exposure::Metered,
            raw_out: None,
            progress_raw: None,
            sample_offset: 0,
            #[cfg(feature = "adaptive-sampling")]
            adaptive: AdaptiveArgs::default(),
            path_cache: PathCacheArgs::default(),
            optics_tables: OpticsTables::Off,
            verbose: false,
        }
    );
}

#[test]
fn tilt_video_takes_every_flag() {
    let args = render_args(
        "tilt-video v.job.json --out-dir frames --restart --local cpu --compute local \
         --transfer full --quiet",
    );
    assert_eq!(
        args,
        RenderJobArgs {
            stone_shadow: None,
            tray_reflection: None,
            stone_pose: None,
            engine: None,
            kind: JobCommandKind::TiltVideo,
            job: PathBuf::from("v.job.json"),
            out: Some(PathBuf::from("frames")),
            local: LocalEngines::Cpu,
            compute: Some(ComputeChoice::Local),
            transfer: Some(TransferChoice::FullData),
            remote: None,
            cert_dir: None,
            contribute_local: false,
            restart: true,
            quiet: true,
            highlights: HighlightRule::KeepColor,
            material: None,
            color_variant: None,
            color_pattern: None,
            exposure: Exposure::AsJob,
            raw_out: None,
            progress_raw: None,
            sample_offset: 0,
            #[cfg(feature = "adaptive-sampling")]
            adaptive: AdaptiveArgs::default(),
            path_cache: PathCacheArgs::default(),
            optics_tables: OpticsTables::Off,
            verbose: false,
        }
    );
}

/// Without the `adaptive-sampling` feature the adaptive flags are not flags: every one is an
/// unknown word of both job commands.
#[cfg(not(feature = "adaptive-sampling"))]
#[test]
fn the_adaptive_flags_are_unknown_words_without_the_feature() {
    for flag in [
        "--adaptive",
        "--gpu-convergence",
        "--target-noise 0.02",
        "--min-spp 64",
        "--noise-metric relative",
    ] {
        for command in ["render a.job.json", "tilt-video v.job.json"] {
            let message = error(&format!("{command} {flag}"));
            let word = flag.split_whitespace().next().unwrap_or(flag);
            assert!(
                message.contains("unknown flag"),
                "{command} {flag}: {message}"
            );
            assert!(message.contains(word), "{command} {flag}: {message}");
        }
    }
}

#[test]
fn the_estimator_flag_is_an_unknown_option() {
    for command in ["render a.job.json", "tilt-video v.job.json"] {
        let name = command.split_whitespace().next().unwrap_or(command);
        assert_eq!(
            error(&format!("{command} --estimator collect")),
            format!("unknown flag \"--estimator\" for \"{name}\" (see --help)"),
            "{command}"
        );
    }
    for command in ["solve", "optimize", "info"] {
        assert!(
            !error(&format!("{command} --estimator collect")).is_empty(),
            "{command}"
        );
    }
}

#[test]
fn the_highlight_rule_and_the_color_variant_are_checked_words() {
    for (word, rule) in [
        ("whiten", HighlightRule::Whiten),
        ("keep-color", HighlightRule::KeepColor),
        ("KEEP-COLOR", HighlightRule::KeepColor),
    ] {
        assert_eq!(
            render_args(&format!("tilt-video v.job.json --highlights {word}")).highlights,
            rule,
            "{word}"
        );
    }
    let message = error("render a.job.json --highlights pink");
    assert!(
        message.contains("unknown highlight rule \"pink\""),
        "{message}"
    );
    assert!(message.contains("whiten or keep-color"), "{message}");
    assert_eq!(
        render_args("render a.job.json --color-variant thai").color_variant,
        Some("thai".to_string())
    );
    assert!(error("render a.job.json --color-variant").contains("--color-variant"));
}

#[test]
fn the_local_engines_have_three_words() {
    for (word, engines) in [
        ("cpu", LocalEngines::Cpu),
        ("gpu", LocalEngines::Gpu),
        ("cpu+gpu", LocalEngines::CpuGpu),
    ] {
        assert_eq!(
            render_args(&format!("render a.job.json --local {word}")).local,
            engines,
            "{word}"
        );
    }
    assert!(error("render a.job.json --local tpu").contains("unknown engines \"tpu\""));
    assert!(error("render a.job.json --compute some").contains("unknown compute choice"));
    assert!(error("render a.job.json --transfer some").contains("unknown transfer choice"));
}

#[test]
fn a_flag_of_the_other_render_command_is_refused_and_the_command_named() {
    let message = error("tilt-video v.job.json --out pic.png");
    assert!(message.contains("--out is for \"render\""), "{message}");
    assert!(message.contains("--out-dir"), "{message}");
    for flag in ["--out-dir frames", "--restart"] {
        let message = error(&format!("render a.job.json {flag}"));
        assert!(message.contains("is for \"tilt-video\""), "{message}");
        assert!(message.contains("\"render\""), "{message}");
    }
    assert_eq!(
        error("render a.job.json --frob"),
        "unknown flag \"--frob\" for \"render\" (see --help)"
    );
}

#[test]
fn a_render_command_needs_exactly_one_job_file_and_every_value() {
    assert!(error("render").contains("needs a job file"));
    assert!(error("tilt-video --quiet").contains("needs a job file"));
    assert!(
        error("render a.job.json b.job.json").contains("unexpected extra argument \"b.job.json\"")
    );
    assert_eq!(
        error("render a.job.json --out"),
        "--out needs a value (see --help)"
    );
    assert_eq!(
        error("render a.job.json --local"),
        "--local needs a value (see --help)"
    );
    assert_eq!(
        error("render a.job.json --remote"),
        "--remote needs a value (see --help)"
    );
}

#[test]
fn an_empty_remote_is_refused() {
    let words = vec![
        "render".to_string(),
        "a.job.json".to_string(),
        "--remote".to_string(),
        String::new(),
        "--cert-dir".to_string(),
        "certs".to_string(),
    ];
    let message = parse(&words).expect_err("an empty address");
    assert!(message.contains("--remote needs HOST:PORT"), "{message}");
}

#[test]
fn remote_and_cert_dir_go_together() {
    assert!(
        error("render a.job.json --remote box:7878")
            .contains("--remote and --cert-dir go together")
    );
    assert!(
        error("tilt-video v.job.json --cert-dir certs")
            .contains("--remote and --cert-dir go together")
    );
}

#[test]
fn a_remote_compute_choice_needs_a_remote() {
    for choice in ["remote", "both"] {
        let message = error(&format!("render a.job.json --compute {choice}"));
        assert_eq!(message, "--compute remote needs --remote and --cert-dir");
        let args = render_args(&format!(
            "render a.job.json --compute {choice} --remote box:7878 --cert-dir certs"
        ));
        assert!(args.remote.is_some());
    }
    // Local needs no remote.
    assert!(
        render_args("render a.job.json --compute local")
            .remote
            .is_none()
    );
}

#[test]
fn the_help_pages_of_the_render_commands() {
    assert_eq!(parsed("render --help"), Command::Help(Topic::Render));
    assert_eq!(parsed("help tilt-video"), Command::Help(Topic::TiltVideo));
    assert_eq!(
        parsed("tilt-video a.job.json -h"),
        Command::Help(Topic::TiltVideo)
    );
    let root = crate::help::text(Topic::Root);
    assert!(root.contains("render"), "{root}");
    assert!(root.contains("tilt-video"), "{root}");
    assert!(crate::help::text(Topic::Render).contains("--out FILE.png"));
    assert!(crate::help::text(Topic::TiltVideo).contains("--restart"));
    let message = error("frobnicate x");
    assert!(
        message.contains("render, tilt-video, image-compare or sapphire"),
        "{message}"
    );
}

#[test]
fn render_engine_is_an_explicit_override_and_unknown_words_are_refused() {
    use pleochroma::renderer::engine::RenderEngine;
    assert_eq!(render_args("render a.job.json").engine, None);
    for command in ["render", "tilt-video"] {
        assert_eq!(
            render_args(&format!("{command} a.job.json --engine ray")).engine,
            Some(RenderEngine::RayTraced)
        );
        assert_eq!(
            render_args(&format!("{command} a.job.json --engine path")).engine,
            Some(RenderEngine::PathTraced)
        );
        assert!(error(&format!("{command} a.job.json --engine unknown")).contains("--engine"));
    }
}

#[test]
fn stone_shadow_is_an_explicit_render_and_tilt_video_override() {
    assert_eq!(render_args("render a.job.json").stone_shadow, None);
    assert_eq!(
        render_args("render a.job.json --stone-shadow on").stone_shadow,
        Some(true)
    );
    assert_eq!(
        render_args("render a.job.json --stone-shadow off").stone_shadow,
        Some(false)
    );
    assert!(parse(&argv("render a.job.json --stone-shadow maybe")).is_err());
    // A tilt video takes the same override and draws the scene it gives.
    assert_eq!(
        render_args("tilt-video a.job.json --out-dir v --stone-shadow on").stone_shadow,
        Some(true)
    );
    assert_eq!(
        render_args("tilt-video a.job.json --out-dir v --stone-shadow off").stone_shadow,
        Some(false)
    );
    assert!(parse(&argv("tilt-video a.job.json --stone-shadow maybe")).is_err());
}

/// `--tray-reflection` takes the percent of the app's slider and keeps the fraction the scene
/// carries; `render` and `tilt-video` both take it.
#[test]
fn tray_reflection_is_a_percent_render_and_tilt_video_override() {
    assert_eq!(render_args("render a.job.json").tray_reflection, None);
    assert_eq!(
        render_args("render a.job.json --tray-reflection 0").tray_reflection,
        Some(0.0)
    );
    assert_eq!(
        render_args("render a.job.json --tray-reflection 4").tray_reflection,
        Some(0.04)
    );
    assert_eq!(
        render_args("render a.job.json --tray-reflection 12.5").tray_reflection,
        Some(0.125)
    );
    assert_eq!(
        render_args("render a.job.json --tray-reflection 100").tray_reflection,
        Some(1.0)
    );
    for bad in ["-1", "100.5", "nan", "inf", "much"] {
        let refusal = error(&format!("render a.job.json --tray-reflection {bad}"));
        assert!(
            refusal.contains("--tray-reflection needs a percent from 0 to 100"),
            "{bad}: {refusal}"
        );
    }
    assert!(parse(&argv("render a.job.json --tray-reflection")).is_err());
    // A tilt video takes the same percent override.
    assert_eq!(
        render_args("tilt-video a.job.json --out-dir v --tray-reflection 4").tray_reflection,
        Some(0.04)
    );
    let refusal = error("tilt-video a.job.json --tray-reflection 101");
    assert!(
        refusal.contains("--tray-reflection needs a percent from 0 to 100"),
        "{refusal}"
    );
}

/// `--stone-pose` takes tilt and turn, or tilt, turn and spin, in degrees; it is a still-render
/// override only, and anything else is refused with the one sentence.
#[test]
fn stone_pose_takes_two_or_three_degrees_for_a_still_render() {
    assert_eq!(render_args("render a.job.json").stone_pose, None);
    assert_eq!(
        render_args("render a.job.json --stone-pose 90,30").stone_pose,
        Some([90.0, 30.0, 0.0])
    );
    assert_eq!(
        render_args("render a.job.json --stone-pose 45,120.5,270").stone_pose,
        Some([45.0, 120.5, 270.0])
    );
    for bad in ["90", "90,", ",30", "1,2,3,4", "a,b", "nan,0", "0,inf"] {
        let refusal = error(&format!("render a.job.json --stone-pose {bad}"));
        assert!(
            refusal.contains("--stone-pose takes TILT,TURN or TILT,TURN,SPIN in degrees"),
            "{bad}: {refusal}"
        );
    }
    assert!(parse(&argv("render a.job.json --stone-pose")).is_err());
    let refusal = error("tilt-video a.job.json --stone-pose 90,30");
    assert!(
        refusal.contains("--stone-pose is for \"render\", not \"tilt-video\""),
        "{refusal}"
    );
}
