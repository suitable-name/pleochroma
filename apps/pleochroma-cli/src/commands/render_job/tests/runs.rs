//! Whole runs of `render` and `tilt-video` on a tiny job: the picture, the refusals, the
//! resumed video, the token of a changed job and the estimator of a run.

use super::*;

#[test]
fn a_still_job_renders_a_png_and_prints_its_path() {
    let folder = folder("render-job-still");
    let png = folder.join("out.png");
    let job = write_job(&folder, &job_with(&png, still_kind()));
    let outcome = run_words(&["render", &job, "--local", "cpu"]);
    assert_eq!(outcome.exit, EXIT_OK, "{}", outcome.stderr);
    assert!(png.is_file(), "the picture is on disk");
    assert_eq!(outcome.stdout, format!("{}\n", png.display()));
    assert!(
        outcome.stderr.contains(&format!("wrote {}", png.display())),
        "{}",
        outcome.stderr
    );
}

/// `--engine ray` sets the samples of a video through the one accessor, and the
/// taps become its samples per pixel.
#[test]
fn engine_ray_sets_the_samples_of_a_tilt_video_to_its_taps() {
    let folder = folder("render-job-ray-video-samples");
    let video = write_job(&folder, &job_with(&folder.join("frames"), video_kind()));
    let words: Vec<String> = ["tilt-video", video.as_str(), "--engine", "ray"]
        .iter()
        .map(|part| (*part).to_string())
        .collect();
    let args = match crate::args::parse(&words) {
        Ok(crate::args::Command::TiltVideo(args)) => args,
        other => panic!("{words:?} should parse as a tilt-video command, got {other:?}"),
    };
    let ray = load_plain_job(&args).expect("loads");
    let taps = u32::from(ray.engine.ray.aa_taps);
    assert_eq!(ray.samples_per_pixel(), taps);
    assert_ne!(taps, 1, "the fixture's own samples were 1");
    let _ = std::fs::remove_dir_all(&folder);
}

/// The command line reads a job's samples and adaptive settings through the
/// crate's accessors; the helpers that copied them are gone, and so is the match on the
/// job's kind in `load_job`.
#[test]
fn the_command_line_reads_the_job_through_the_crates_accessors() {
    let source = include_str!("../../render_job.rs");
    let code = source
        .split("#[cfg(test)]")
        .next()
        .expect("the code comes first");
    for helper in ["fn job_samples_per_pixel(", "fn job_adaptive("] {
        assert!(!code.contains(helper), "{helper} is back");
    }
    let start = code.find("fn load_job(").expect("load_job exists");
    let body = &code[start..];
    let body = &body[..body.find("\n}").expect("load_job ends")];
    assert!(!body.contains("JobKind::"), "{body}");
    assert!(body.contains("set_samples_per_pixel("), "{body}");
    let compare = include_str!("../../image_compare/mod.rs");
    assert!(
        !compare.contains("JobKind"),
        "image-compare matches on the kind"
    );
}

/// The design's render physics (inclusions, play-of-color, surface finish, the machine and
/// the abraded edge) ride in the job's scene: a job that sets them is a usable job, and a
/// record no sender could produce is refused as a design problem, not rendered. The refusal
/// names the field ("effects.edge"): the job check now uses the peers' scene validator (test
/// wrong after T1).
#[test]
fn a_job_carrying_render_effects_renders_and_a_malformed_record_is_refused() {
    use pleochroma::optics::raytracer::surface::{FacetSurface, PolishPreset};

    let folder = folder("render-job-effects");
    let png = folder.join("out.png");
    let mut job = job_with(&png, still_kind());
    job.scene.effects.facet_surfaces =
        vec![FacetSurface::from_preset(PolishPreset::Commercial, 0.3).packed(); 4];
    job.scene.effects.edge.width = 0.02;
    job.scene.effects.edge.alpha = 0.3;
    let path = write_job(&folder, &job);
    let outcome = run_words(&["render", &path, "--local", "cpu"]);
    assert_eq!(outcome.exit, EXIT_OK, "{}", outcome.stderr);
    assert!(png.is_file(), "the picture is on disk");

    job.scene.effects.edge.alpha = 7.0;
    let bad = folder.join("bad.job.json");
    std::fs::write(&bad, serde_json::to_string_pretty(&job).unwrap()).unwrap();
    let outcome = run_words(&["render", &bad.to_string_lossy(), "--local", "cpu"]);
    assert_eq!(
        outcome.exit,
        crate::outcome::EXIT_DESIGN,
        "{}",
        outcome.stderr
    );
    assert!(
        outcome.stderr.contains("effects.edge"),
        "{}",
        outcome.stderr
    );
}

#[test]
fn quiet_leaves_out_the_progress_lines() {
    let folder = folder("render-job-quiet");
    let png = folder.join("out.png");
    let job = write_job(&folder, &job_with(&png, still_kind()));
    let outcome = run_words(&["render", &job, "--local", "cpu", "--quiet"]);
    assert_eq!(outcome.exit, EXIT_OK, "{}", outcome.stderr);
    assert!(!outcome.stderr.contains("render:"), "{}", outcome.stderr);
    assert!(png.is_file());
}

#[test]
fn a_still_file_under_tilt_video_is_a_command_line_mistake() {
    let folder = folder("render-job-wrong-kind");
    let job = write_job(&folder, &job_with(&folder.join("out.png"), still_kind()));
    let outcome = run_words(&["tilt-video", &job, "--local", "cpu"]);
    assert_eq!(outcome.exit, EXIT_USAGE, "{}", outcome.stderr);
    assert!(
        outcome.stderr.contains("pleochroma-cli render FILE"),
        "{}",
        outcome.stderr
    );

    let video = write_job(&folder, &job_with(&folder.join("frames"), video_kind()));
    let outcome = run_words(&["render", &video, "--local", "cpu"]);
    assert_eq!(outcome.exit, EXIT_USAGE, "{}", outcome.stderr);
    assert!(
        outcome.stderr.contains("pleochroma-cli tilt-video FILE"),
        "{}",
        outcome.stderr
    );
}

#[test]
fn a_missing_job_file_is_exit_3() {
    let missing = testing::temp_path("render-job-no-such-folder").join("none.job.json");
    let outcome = run_words(&["render", &missing.to_string_lossy(), "--local", "cpu"]);
    assert_eq!(outcome.exit, EXIT_IO, "{}", outcome.stderr);
    assert!(
        outcome.stderr.starts_with("error: cannot read"),
        "{}",
        outcome.stderr
    );
}

#[test]
fn a_job_file_of_a_newer_format_is_exit_2() {
    let folder = folder("render-job-newer");
    let job = job_with(&folder.join("out.png"), still_kind());
    let mut value: serde_json::Value =
        serde_json::from_str(&codec::to_text(&job).expect("the job encodes"))
            .expect("the text is JSON");
    value["format"] = serde_json::json!(99);
    let path = folder.join("newer.job.json");
    std::fs::write(&path, value.to_string()).expect("the job file can be written");
    let outcome = run_words(&["render", &path.to_string_lossy(), "--local", "cpu"]);
    assert_eq!(outcome.exit, EXIT_DESIGN, "{}", outcome.stderr);
    assert!(!folder.join("out.png").exists());
}

#[test]
fn a_tilt_video_resumes_from_its_frames_and_restart_renders_them_again() {
    let folder = folder("render-job-video");
    let frames = folder.join("frames");
    let job = write_job(&folder, &job_with(&frames, video_kind()));

    let first = run_words(&["tilt-video", &job, "--local", "cpu"]);
    assert_eq!(first.exit, EXIT_OK, "{}", first.stderr);
    let video = first.stdout.trim().to_string();
    let extension = Path::new(&video)
        .extension()
        .map(std::ffi::OsStr::to_ascii_lowercase);
    assert!(
        extension.is_some_and(|extension| extension == "mp4" || extension == "gif"),
        "{}",
        first.stdout
    );
    assert!(
        first.stderr.contains("frame 1 of 2 done"),
        "{}",
        first.stderr
    );
    assert!(
        first.stderr.contains("frame 2 of 2 done"),
        "{}",
        first.stderr
    );

    std::fs::remove_file(&video).expect("the video was written");
    let second = run_words(&["tilt-video", &job, "--local", "cpu"]);
    assert_eq!(second.exit, EXIT_OK, "{}", second.stderr);
    assert!(
        !second.stderr.contains("frame 1 of 2 done"),
        "frame 1 is reused: {}",
        second.stderr
    );
    assert!(Path::new(&video).is_file(), "the video is made again");

    let third = run_words(&["tilt-video", &job, "--local", "cpu", "--restart"]);
    assert_eq!(third.exit, EXIT_OK, "{}", third.stderr);
    assert!(
        third.stderr.contains("frame 1 of 2 done"),
        "{}",
        third.stderr
    );
    assert!(
        third.stderr.contains("frame 2 of 2 done"),
        "{}",
        third.stderr
    );
}

#[test]
fn a_color_variant_renders_and_an_unknown_one_is_refused_with_the_keys() {
    let folder = folder("render-job-variant");
    let png = folder.join("out.png");
    let job = write_job(&folder, &job_with(&png, still_kind()));
    let outcome = run_words(&[
        "render",
        &job,
        "--local",
        "cpu",
        "--color-variant",
        "canary",
    ]);
    assert_eq!(outcome.exit, EXIT_OK, "{}", outcome.stderr);
    assert!(png.is_file(), "the picture is on disk");

    let outcome = run_words(&[
        "render",
        &job,
        "--local",
        "cpu",
        "--color-variant",
        "ruby.thai",
    ]);
    assert_eq!(outcome.exit, EXIT_USAGE, "{}", outcome.stderr);
    assert!(
        outcome
            .stderr
            .contains("Diamond has no color variant \"ruby.thai\""),
        "{}",
        outcome.stderr
    );
    assert!(
        outcome.stderr.contains("diamond.canary"),
        "{}",
        outcome.stderr
    );

    let mut custom = job_with(&png, still_kind());
    custom.scene.material.name = "Fantasy Glass".to_string();
    let custom = write_job(&folder, &custom);
    let outcome = run_words(&["render", &custom, "--local", "cpu", "--color-variant", "x"]);
    assert_eq!(outcome.exit, EXIT_USAGE, "{}", outcome.stderr);
    assert!(
        outcome.stderr.contains("not a built-in material"),
        "{}",
        outcome.stderr
    );
}

#[test]
fn whiten_with_a_finished_remote_picture_is_refused_before_connecting() {
    let folder = folder("render-job-highlights-remote");
    let job = write_job(&folder, &job_with(&folder.join("out.png"), still_kind()));
    let outcome = run_words(&[
        "render",
        &job,
        "--remote",
        "box:7878",
        "--cert-dir",
        "no-certs",
        "--compute",
        "remote",
        "--transfer",
        "final",
        "--highlights",
        "whiten",
    ]);
    assert_eq!(outcome.exit, EXIT_USAGE, "{}", outcome.stderr);
    assert!(
        outcome.stderr.contains("--transfer full"),
        "{}",
        outcome.stderr
    );
    assert!(!folder.join("out.png").exists());
}

#[test]
fn a_changed_job_gets_a_token_of_its_own_and_the_same_change_the_same_token() {
    let token = "9f2c4a7d1e0b48c3a65d2f71c8e4b903";
    let variant = changed_token(token, "color-variant=thai");
    assert_eq!(variant.len(), 32);
    assert!(
        variant
            .chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()),
        "{variant}"
    );
    assert_ne!(variant, token);
    assert_eq!(variant, changed_token(token, "color-variant=thai"));
    assert_ne!(variant, changed_token(token, "highlights=whiten"));
    assert_ne!(
        variant,
        changed_token("0f2c4a7d1e0b48c3a65d2f71c8e4b903", "color-variant=thai")
    );

    let parsed = |line: &str| match crate::args::parse(
        &line
            .split_whitespace()
            .map(str::to_string)
            .collect::<Vec<_>>(),
    ) {
        Ok(crate::args::Command::Render(args)) => args,
        other => panic!("{other:?}"),
    };
    assert_eq!(command_line_changes(&parsed("render a.job.json")), "");
    assert_eq!(
        command_line_changes(&parsed(
            "render a.job.json --color-variant Thai --highlights whiten"
        )),
        "color-variant=thai;highlights=whiten"
    );
    assert_eq!(
        command_line_changes(&parsed("render a.job.json --highlights keep-color")),
        "",
        "the default rule changes nothing"
    );
    assert_eq!(
        command_line_changes(&parsed("render a.job.json --meter")),
        "meter"
    );
    // The shadow changes the picture, so either word renews the token, and differently.
    let on = command_line_changes(&parsed("render a.job.json --stone-shadow on"));
    let off = command_line_changes(&parsed("render a.job.json --stone-shadow off"));
    assert_eq!(on, "stone-shadow=true");
    assert_eq!(off, "stone-shadow=false");
    assert_ne!(changed_token(token, &on), token);
    assert_ne!(changed_token(token, &on), changed_token(token, &off));
    // The reflection changes the picture too, so it renews the token, and differently.
    let mirror = command_line_changes(&parsed("render a.job.json --tray-reflection 4"));
    assert_eq!(mirror, "tray-reflection=0.04");
    assert_ne!(changed_token(token, &mirror), token);
    assert_ne!(changed_token(token, &mirror), changed_token(token, &on));
}

#[test]
fn a_tilt_video_made_with_branching_is_refused_by_a_plain_run_and_restart_renders_it() {
    let folder = folder("render-job-video-estimator");
    let frames = folder.join("frames");
    let job = write_job(&folder, &job_with(&frames, video_kind()));

    // The job records branching, and `--path-cache` renders with it, so this run keeps the
    // job's token and its frame folder.
    let first = run_words(&["tilt-video", &job, "--local", "cpu", "--path-cache"]);
    assert_eq!(first.exit, EXIT_OK, "{}", first.stderr);
    let video = first.stdout.trim().to_string();
    std::fs::remove_file(&video).expect("the video was written");

    // A plain run renders with exit collection: another token, another picture, so the
    // folder of the branching run is refused, with the way out in the message.
    // The refusal names the two estimators (`check_estimator`), not the
    // generic foreign-folder text.
    let refused = run_words(&["tilt-video", &job, "--local", "cpu"]);
    assert_eq!(refused.exit, EXIT_DESIGN, "{}", refused.stderr);
    assert!(
        refused
            .stderr
            .contains("used the branching estimator. This run uses collect"),
        "{}",
        refused.stderr
    );
    assert!(refused.stderr.contains("--restart"), "{}", refused.stderr);
    assert!(
        !refused.stderr.contains("--estimator"),
        "{}",
        refused.stderr
    );

    let again = run_words(&["tilt-video", &job, "--local", "cpu", "--restart"]);
    assert_eq!(again.exit, EXIT_OK, "{}", again.stderr);
    assert!(
        again.stderr.contains("frame 2 of 2 done"),
        "{}",
        again.stderr
    );
}

#[test]
fn the_cache_flags_make_a_run_branching_with_a_note() {
    // No flags: the apps' estimator, silently.
    let plain = render_args_of(&["render", "a.job.json"]);
    assert_eq!(effective_estimator(&plain), Estimator::APP_DEFAULT);
    assert_eq!(estimator_notes(&plain), [] as [&str; 0]);
    for flags in [&["--path-cache"][..], &["--persist-cache"]] {
        let mut words = vec!["render", "a.job.json"];
        words.extend_from_slice(flags);
        let args = render_args_of(&words);
        assert_eq!(
            effective_estimator(&args),
            Estimator::Branching,
            "{flags:?}"
        );
        assert_eq!(
            estimator_notes(&args),
            [IMPLIED_BRANCHING_NOTE],
            "{flags:?}"
        );
    }
    assert_eq!(
        IMPLIED_BRANCHING_NOTE,
        "Estimator: branching for this run (the path cache needs it)."
    );
}

#[test]
fn a_run_with_the_path_cache_flag_prints_the_branching_note_once() {
    let folder = folder("render-job-cache-implies-branching");
    let png = folder.join("out.png");
    let job = write_job(&folder, &job_with(&png, still_kind()));
    let outcome = run_words(&["render", &job, "--local", "cpu", "--path-cache"]);
    assert_eq!(outcome.exit, EXIT_OK, "{}", outcome.stderr);
    assert_eq!(
        outcome.stderr.matches(IMPLIED_BRANCHING_NOTE).count(),
        1,
        "{}",
        outcome.stderr
    );
    assert!(
        !outcome.stderr.contains("Path cache off: exit collection"),
        "branching keeps the cache: {}",
        outcome.stderr
    );
}
