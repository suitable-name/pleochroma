//! Adaptive sampling: the flags, the job file's own settings and their refusals.

#[cfg(feature = "adaptive-sampling")]
use super::super::checks::collect_min_spp;
use super::*;
use pleochroma::renderer::adaptive::AdaptiveSettings;

#[cfg(feature = "adaptive-sampling")]
#[test]
fn exit_collection_adaptive_sampling_starts_from_64() {
    let job = job_with(Path::new("out.png"), still_of(8192));
    let minimum = |line: &[&str]| settings_for(line, &job).map(|settings| settings.min_spp);
    let plain = ["render", "a.job.json", "--local", "cpu"];
    let with = |extra: &[&'static str]| {
        let mut words = plain.to_vec();
        words.extend_from_slice(extra);
        words
    };
    assert_eq!(minimum(&with(&["--adaptive"])), Some(64));
    assert_eq!(minimum(&with(&["--target-noise", "0.02"])), Some(64));
    // A minimum on the command line wins; a branching run (the path cache needs it) keeps
    // the default of 512.
    assert_eq!(minimum(&with(&["--min-spp", "256"])), Some(256));
    assert_eq!(minimum(&with(&["--adaptive", "--path-cache"])), Some(512));
    assert_eq!(minimum(&plain), None, "adaptive sampling stays off");
}

#[cfg(feature = "adaptive-sampling")]
#[test]
fn the_collect_minimum_is_a_whole_number_of_passes_inside_the_cap() {
    assert_eq!(collect_min_spp(8192), 64);
    assert_eq!(collect_min_spp(64), 64);
    assert_eq!(collect_min_spp(50), 48);
    assert_eq!(collect_min_spp(16), 16);
    assert_eq!(collect_min_spp(10), 10);
    assert_eq!(collect_min_spp(1), 1);
    for max_spp in [1, 2, 10, 15, 16, 17, 48, 63, 64, 65, 100, 512, 4096] {
        let settings = AdaptiveSettings {
            min_spp: collect_min_spp(max_spp),
            ..AdaptiveSettings::provisional(max_spp)
        };
        assert!(settings.validate().is_ok(), "{max_spp}");
    }
}

/// A job of a 64 x 64 picture at `samples_per_pixel`, so that 16-pixel tiles can differ.
#[cfg(feature = "adaptive-sampling")]
fn larger_job(folder: &Path, samples_per_pixel: u32) -> String {
    let mut file = job_with(&folder.join("out.png"), still_of(samples_per_pixel));
    file.scene.width = 64;
    file.scene.height = 64;
    write_job(folder, &file)
}

#[cfg(feature = "adaptive-sampling")]
#[test]
fn an_adaptive_render_writes_each_pixels_own_count_below_the_cap() {
    let folder = folder("render-job-adaptive");
    let job = larger_job(&folder, 64);
    let raw = folder.join("adaptive.plraw");
    // A loose target: the background and the calm parts stop at the minimum. A tile stops
    // only when its eight neighbours are within twice the target, and in a 4 x 4 tile frame
    // every tile touches the stone, whose worst pixel reads near 1 on the relative scale at
    // 16 samples; 0.9 puts that limit at 1.8.
    let outcome = run_words(&[
        "render",
        &job,
        "--local",
        "cpu",
        "--raw-out",
        &raw.to_string_lossy(),
        "--min-spp",
        "16",
        "--target-noise",
        "0.9",
    ]);
    assert_eq!(outcome.exit, EXIT_OK, "{}", outcome.stderr);
    let image = read_raw(&raw);
    assert_eq!((image.width, image.height), (64, 64));
    assert!(
        image.counts.iter().all(|count| (16..=64).contains(count)),
        "no pixel stops before the minimum or passes the cap"
    );
    assert!(
        image.counts.iter().any(|&count| count < 64),
        "some pixels stop below max_spp"
    );
    assert!(
        image
            .xyz
            .iter()
            .flatten()
            .all(|v| v.is_finite() && *v >= 0.0)
    );
    assert!(image.xyz.iter().flatten().any(|v| *v > 0.0), "a lit stone");
    assert!(
        outcome.stderr.contains("Adaptive sampling: ")
            && outcome.stderr.contains("tiles converged"),
        "the log line: {}",
        outcome.stderr
    );
    assert!(
        Path::new(outcome.stdout.trim()).is_file(),
        "the picture is written"
    );

    // Deterministic: the same flags give the same file.
    let again = folder.join("again.plraw");
    let second = run_words(&[
        "render",
        &job,
        "--local",
        "cpu",
        "--raw-out",
        &again.to_string_lossy(),
        "--min-spp",
        "16",
        "--target-noise",
        "0.9",
    ]);
    assert_eq!(second.exit, EXIT_OK, "{}", second.stderr);
    assert_eq!(
        std::fs::read(&raw).expect("the first file"),
        std::fs::read(&again).expect("the second file")
    );
}

#[cfg(feature = "adaptive-sampling")]
#[test]
fn an_adaptive_render_takes_progress_snapshots_named_by_the_samples_done() {
    let folder = folder("render-job-adaptive-progress");
    let job = larger_job(&folder, 64);
    let steps = folder.join("steps");
    let raw = folder.join("final.plraw");
    // A target nothing meets: the stone runs to the cap while an empty background may stop.
    let outcome = run_words(&[
        "render",
        &job,
        "--local",
        "cpu",
        "--raw-out",
        &raw.to_string_lossy(),
        "--progress-raw",
        &steps.to_string_lossy(),
        "--min-spp",
        "16",
        "--target-noise",
        "0.000001",
    ]);
    assert_eq!(outcome.exit, EXIT_OK, "{}", outcome.stderr);
    for (name, samples) in [
        ("spp_000016.plraw", 16),
        ("spp_000032.plraw", 32),
        ("spp_000064.plraw", 64),
    ] {
        let snapshot = read_raw(&steps.join(name));
        assert!(
            snapshot
                .counts
                .iter()
                .all(|&count| (16..=samples).contains(&count)),
            "{name}"
        );
        assert!(snapshot.counts.contains(&samples), "{name}: a live tile");
    }
    assert_eq!(
        std::fs::read(steps.join("spp_000064.plraw")).expect("the last snapshot"),
        std::fs::read(&raw).expect("the final image"),
        "the last snapshot is the final image"
    );
}

#[cfg(feature = "adaptive-sampling")]
#[test]
fn an_adaptive_tilt_video_renders_every_frame_adaptively() {
    let folder = folder("render-job-adaptive-video");
    let job = write_job(&folder, &job_with(&folder.join("frames"), video_kind()));
    let raw = folder.join("raw");
    let outcome = run_words(&[
        "tilt-video",
        &job,
        "--local",
        "cpu",
        "--adaptive",
        "--raw-out",
        &raw.to_string_lossy(),
    ]);
    assert_eq!(outcome.exit, EXIT_OK, "{}", outcome.stderr);
    for name in ["frame_1.plraw", "frame_2.plraw"] {
        // One sample per pixel is the cap: nothing can stop earlier, and no pass is cut.
        assert_eq!(read_raw(&raw.join(name)).counts, vec![1; 16 * 16], "{name}");
    }
    assert!(
        outcome.stderr.contains("Adaptive sampling: "),
        "{}",
        outcome.stderr
    );
}

#[cfg(feature = "adaptive-sampling")]
#[test]
fn adaptive_flags_that_cannot_be_honored_are_refused_before_anything_renders() {
    let folder = folder("render-job-adaptive-refused");
    let png = folder.join("out.png");
    let job = write_job(&folder, &job_with(&png, still_of(64)));
    let refused = |extra: &[&str]| {
        let mut words = vec!["render", job.as_str(), "--local", "cpu"];
        words.extend_from_slice(extra);
        let outcome = run_words(&words);
        assert_eq!(outcome.exit, EXIT_USAGE, "{}", outcome.stderr);
        outcome.stderr
    };
    let message = refused(&["--adaptive", "--engine", "ray"]);
    assert!(message.contains("Path-Traced"), "{message}");
    // 24 is under the job's cap of 64 but not a whole number of 16-sample passes (100 would
    // be above the cap, which the sample-count rule names first).
    let message = refused(&["--min-spp", "24"]);
    assert!(message.contains("multiple of the pass size"), "{message}");
    let message = refused(&["--min-spp", "128"]);
    assert!(message.contains("sample counts"), "{message}");
    let message = refused(&["--target-noise", "1.5"]);
    assert!(message.contains("out of range"), "{message}");
    assert!(!png.exists(), "nothing was rendered");
}

/// A still job of `samples_per_pixel` whose file asks for adaptive sampling with `target`
/// and `min_spp`.
fn adaptive_job(folder: &Path, samples_per_pixel: u32, target: f32, min_spp: u32) -> String {
    let mut file = job_with(&folder.join("out.png"), still_of(samples_per_pixel));
    file.scene.width = 64;
    file.scene.height = 64;
    if let JobKind::Still(still) = &mut file.kind {
        still.accel.adaptive = Some(AdaptiveSettings {
            target_noise: target,
            min_spp,
            ..AdaptiveSettings::provisional(samples_per_pixel)
        });
    }
    write_job(folder, &file)
}

/// A job whose file asks for adaptive sampling renders at its own samples per pixel in a build
/// without the feature, and the executor's note says that adaptive sampling is off.
#[cfg(not(feature = "adaptive-sampling"))]
#[test]
fn a_job_that_asks_for_adaptive_sampling_renders_without_it_and_says_so() {
    let folder = folder("render-job-adaptive-off");
    let job_path = adaptive_job(&folder, 64, 0.5, 32);
    let raw = folder.join("job.plraw");
    let outcome = run_words(&[
        "render",
        &job_path,
        "--local",
        "cpu",
        "--raw-out",
        &raw.to_string_lossy(),
    ]);
    assert_eq!(outcome.exit, EXIT_OK, "{}", outcome.stderr);
    assert_eq!(
        outcome
            .stderr
            .matches("Adaptive sampling off: this build has no adaptive sampling.")
            .count(),
        1,
        "{}",
        outcome.stderr
    );
    assert!(!outcome.stderr.contains("Adaptive sampling: "));
    let image = read_raw(&raw);
    assert!(
        image.counts.iter().all(|count| *count == 64),
        "every pixel gets the job's samples per pixel"
    );
}

/// The settings `adaptive_settings` picks for `line` (a `render` command line) and `job`.
#[cfg(feature = "adaptive-sampling")]
fn settings_for(line: &[&str], job: &RenderJobFile) -> Option<AdaptiveSettings> {
    let words: Vec<String> = line.iter().map(|part| (*part).to_string()).collect();
    let Ok(crate::args::Command::Render(args)) = crate::args::parse(&words) else {
        panic!("{line:?} should parse as a render command");
    };
    adaptive_settings(&args, job, effective_estimator(&args)).expect("the settings are usable")
}

/// The settings come back whatever computes: a coordinator takes a share of the tiles.
#[cfg(feature = "adaptive-sampling")]
#[test]
fn an_adaptive_job_may_go_to_a_coordinator() {
    let folder = folder("render-job-adaptive-coordinator");
    let job = job_with(&folder.join("out.png"), still_of(64));
    let flags = settings_for(&["render", "a.job.json", "--adaptive"], &job);
    assert!(flags.is_some(), "adaptive is on");
    let command = |compute: &'static str| {
        [
            "render",
            "a.job.json",
            "--adaptive",
            "--compute",
            compute,
            "--remote",
            "10.0.0.5:7878",
            "--cert-dir",
            "certs",
        ]
    };
    for compute in ["local", "both", "remote"] {
        assert_eq!(settings_for(&command(compute), &job), flags, "{compute}");
    }

    // The job's own settings and compute choice, without a flag.
    let job_path = adaptive_job(&folder, 64, 0.5, 32);
    let mut own = codec::from_text(&std::fs::read_to_string(&job_path).unwrap()).unwrap();
    own.compute.target = ComputeChoice::Both;
    let settings = settings_for(&["render", &job_path], &own).expect("adaptive is on");
    assert_eq!((settings.min_spp, settings.max_spp), (32, 64));

    let mut ray = job;
    ray.engine.engine = pleochroma::renderer::engine::RenderEngine::RayTraced;
    let args = render_args_of(&command("both"));
    let refused = adaptive_settings(&args, &ray, effective_estimator(&args))
        .expect_err("the Ray-Traced engine has nothing to converge");
    assert_eq!(refused.message, crate::args::engine_refusals::ADAPTIVE);
    assert!(
        refused.message.to_ascii_lowercase().contains("path-traced"),
        "{}",
        refused.message
    );
}

#[cfg(feature = "adaptive-sampling")]
#[test]
fn a_job_that_asks_for_adaptive_sampling_gets_it_without_flags() {
    let folder = folder("render-job-adaptive-from-job");
    let job_path = adaptive_job(&folder, 64, 0.5, 32);
    let job = codec::from_text(&std::fs::read_to_string(&job_path).unwrap()).unwrap();
    let settings = settings_for(&["render", &job_path], &job).expect("adaptive is on");
    assert_eq!(settings.target_noise.to_bits(), 0.5_f32.to_bits());
    assert_eq!((settings.min_spp, settings.max_spp), (32, 64));

    // A stale cap in the file gives way to the job's own samples.
    let mut stale = job;
    if let JobKind::Still(still) = &mut stale.kind
        && let Some(adaptive) = still.accel.adaptive.as_mut()
    {
        adaptive.max_spp = 9;
    }
    let settings = settings_for(&["render", &job_path], &stale).expect("adaptive is on");
    assert_eq!(settings.max_spp, 64);

    // The render uses it: no pixel stops before the file's minimum.
    let raw = folder.join("job.plraw");
    let outcome = run_words(&[
        "render",
        &job_path,
        "--local",
        "cpu",
        "--raw-out",
        &raw.to_string_lossy(),
    ]);
    assert_eq!(outcome.exit, EXIT_OK, "{}", outcome.stderr);
    let image = read_raw(&raw);
    assert!(
        image.counts.iter().all(|count| (32..=64).contains(count)),
        "counts follow the job's minimum and cap"
    );
    assert!(
        outcome.stderr.contains("Adaptive sampling: "),
        "{}",
        outcome.stderr
    );
}

#[cfg(feature = "adaptive-sampling")]
#[test]
fn a_job_without_adaptive_sampling_renders_as_before() {
    let folder = folder("render-job-no-adaptive");
    let job = job_with(&folder.join("out.png"), still_of(64));
    assert_eq!(settings_for(&["render", "a.job.json"], &job), None);
}

#[cfg(feature = "adaptive-sampling")]
#[test]
fn the_flags_override_the_adaptive_settings_of_the_job() {
    let folder = folder("render-job-adaptive-override");
    let job_path = adaptive_job(&folder, 64, 0.5, 32);
    let job = codec::from_text(&std::fs::read_to_string(&job_path).unwrap()).unwrap();
    let settings = settings_for(
        &[
            "render",
            &job_path,
            "--min-spp",
            "16",
            "--target-noise",
            "0.25",
        ],
        &job,
    )
    .expect("adaptive is on");
    assert_eq!(settings.target_noise.to_bits(), 0.25_f32.to_bits());
    assert_eq!((settings.min_spp, settings.max_spp), (16, 64));
    // The flags are the whole answer: the job's own target does not leak into them.
    let settings = settings_for(&["render", &job_path, "--adaptive"], &job).expect("on");
    assert_eq!(
        settings.target_noise.to_bits(),
        AdaptiveSettings::provisional(64).target_noise.to_bits()
    );
}

#[cfg(feature = "adaptive-sampling")]
#[test]
fn the_adaptive_settings_of_a_job_are_refused_where_they_cannot_run() {
    let folder = folder("render-job-adaptive-from-job-refused");
    let job_path = adaptive_job(&folder, 64, 0.5, 32);
    let png = folder.join("out.png");
    let refused = |extra: &[&str]| {
        let mut words = vec!["render", job_path.as_str()];
        words.extend_from_slice(extra);
        let outcome = run_words(&words);
        assert_eq!(outcome.exit, EXIT_USAGE, "{}", outcome.stderr);
        outcome.stderr
    };
    let message = refused(&["--engine", "ray"]);
    assert!(message.contains("Path-Traced"), "{message}");
    assert!(!png.exists(), "nothing was rendered");
}
