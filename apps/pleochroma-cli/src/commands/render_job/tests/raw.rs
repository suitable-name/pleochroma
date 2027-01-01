//! The benchmark outputs: `--raw-out`, `--progress-raw` and `--sample-offset`, and the
//! refusals where they cannot be honored.

use super::*;

/// Renders `job` on the CPU with `--raw-out` into `folder/name` and `extra` flags, and reads
/// the file back.
fn render_raw(folder: &Path, job: &str, name: &str, extra: &[&str]) -> crate::raw_image::RawImage {
    let raw = folder.join(name);
    let raw_text = raw.to_string_lossy().into_owned();
    let mut words = vec!["render", job, "--local", "cpu", "--raw-out", &raw_text];
    words.extend_from_slice(extra);
    let outcome = run_words(&words);
    assert_eq!(outcome.exit, EXIT_OK, "{}", outcome.stderr);
    read_raw(&raw)
}

#[test]
fn raw_out_writes_the_linear_image_and_leaves_the_png_as_it_was() {
    let folder = folder("render-job-raw-out");
    let job = write_job(&folder, &job_with(&folder.join("out.png"), still_kind()));
    let raw = folder.join("sub").join("still.plraw");
    let with = run_words(&[
        "render",
        &job,
        "--local",
        "cpu",
        "--raw-out",
        &raw.to_string_lossy(),
    ]);
    assert_eq!(with.exit, EXIT_OK, "{}", with.stderr);
    let image = read_raw(&raw);
    assert_eq!((image.width, image.height), (16, 16));
    assert_eq!(image.counts, vec![2; 16 * 16]);
    assert!(
        image
            .xyz
            .iter()
            .flatten()
            .all(|v| v.is_finite() && *v >= 0.0)
    );
    assert!(image.xyz.iter().flatten().any(|v| *v > 0.0), "a lit stone");

    // Off means identical: the picture is the one a render without the flag makes (the
    // name is taken, so the second one is "out (2).png").
    let without = run_words(&["render", &job, "--local", "cpu"]);
    assert_eq!(without.exit, EXIT_OK, "{}", without.stderr);
    assert_ne!(with.stdout, without.stdout);
    assert_eq!(
        std::fs::read(with.stdout.trim()).expect("the first picture"),
        std::fs::read(without.stdout.trim()).expect("the second picture")
    );
}

#[test]
fn a_sample_offset_continues_the_sample_sequence_and_zero_is_the_plain_render() {
    let folder = folder("render-job-offset");
    let two = write_job(&folder, &job_with(&folder.join("two.png"), still_of(2)));
    let first = render_raw(&folder, &two, "first.plraw", &[]);
    let zero = render_raw(&folder, &two, "zero.plraw", &["--sample-offset", "0"]);
    let second = render_raw(&folder, &two, "second.plraw", &["--sample-offset", "2"]);
    assert_eq!(zero, first, "--sample-offset 0 is today's render");
    assert_eq!(
        second.counts,
        vec![2; 16 * 16],
        "the same samples per pixel"
    );
    assert_ne!(second.xyz, first.xyz, "other sample indices, other samples");

    // Samples 0..2 and 2..4 together are samples 0..4 of one render.
    let four = write_job(&folder, &job_with(&folder.join("four.png"), still_of(4)));
    let both = render_raw(&folder, &four, "four.plraw", &[]);
    assert_eq!(both.counts, vec![4; 16 * 16]);
    for ((a, b), whole) in first.xyz.iter().zip(&second.xyz).zip(&both.xyz) {
        for channel in 0..3 {
            let mean = f32::midpoint(a[channel], b[channel]);
            assert!(
                (mean - whole[channel]).abs() <= 1e-5_f32.mul_add(whole[channel].abs(), 1e-6),
                "{mean} against {}",
                whole[channel]
            );
        }
    }
}

#[test]
fn progress_raw_writes_a_snapshot_at_each_power_of_two_and_the_final_image() {
    let folder = folder("render-job-progress");
    let job = write_job(&folder, &job_with(&folder.join("out.png"), still_of(64)));
    let steps = folder.join("steps");
    let raw = folder.join("final.plraw");
    let outcome = run_words(&[
        "render",
        &job,
        "--local",
        "cpu",
        "--raw-out",
        &raw.to_string_lossy(),
        "--progress-raw",
        &steps.to_string_lossy(),
    ]);
    assert_eq!(outcome.exit, EXIT_OK, "{}", outcome.stderr);
    for (name, count) in [
        ("spp_000016.plraw", 16),
        ("spp_000032.plraw", 32),
        ("spp_000064.plraw", 64),
    ] {
        let snapshot = read_raw(&steps.join(name));
        assert_eq!(snapshot.counts, vec![count; 16 * 16], "{name}");
        assert!(
            snapshot.xyz.iter().flatten().all(|v| v.is_finite()),
            "{name}"
        );
    }
    assert!(!steps.join("spp_000008.plraw").exists());
    assert_eq!(
        std::fs::read(steps.join("spp_000064.plraw")).expect("the last snapshot"),
        std::fs::read(&raw).expect("the final image"),
        "the last snapshot is the final image"
    );
}

#[test]
fn a_tilt_video_writes_a_raw_file_per_rendered_frame_named_like_its_png() {
    let folder = folder("render-job-video-raw");
    let job = write_job(&folder, &job_with(&folder.join("frames"), video_kind()));
    let raw = folder.join("raw");
    let first = run_words(&[
        "tilt-video",
        &job,
        "--local",
        "cpu",
        "--raw-out",
        &raw.to_string_lossy(),
    ]);
    assert_eq!(first.exit, EXIT_OK, "{}", first.stderr);
    for name in ["frame_1.plraw", "frame_2.plraw"] {
        let image = read_raw(&raw.join(name));
        assert_eq!((image.width, image.height), (16, 16), "{name}");
        assert_eq!(image.counts, vec![1; 16 * 16], "{name}");
    }

    // A resumed run renders no frame, so it writes no raw file, and says so.
    std::fs::remove_file(raw.join("frame_1.plraw")).expect("the file is there");
    // The first run's video is removed, so that the second run encodes it again.
    let _ = std::fs::remove_file(first.stdout.trim());
    let second = run_words(&[
        "tilt-video",
        &job,
        "--local",
        "cpu",
        "--raw-out",
        &raw.to_string_lossy(),
    ]);
    assert_eq!(second.exit, EXIT_OK, "{}", second.stderr);
    assert!(!raw.join("frame_1.plraw").exists());
    assert!(
        second.stderr.contains("no raw file was written"),
        "{}",
        second.stderr
    );
}

#[test]
fn benchmark_flags_that_cannot_be_honored_are_refused_before_anything_renders() {
    let folder = folder("render-job-raw-refused");
    let png = folder.join("out.png");
    let job = write_job(&folder, &job_with(&png, still_kind()));
    let raw = folder.join("never.plraw");
    let raw_text = raw.to_string_lossy().into_owned();
    let steps = folder.join("never-steps");
    let steps_text = steps.to_string_lossy().into_owned();
    let remote = ["--remote", "box:7878", "--cert-dir", "no-certs"];
    let refused = |extra: &[&str]| {
        let mut words = vec!["render", job.as_str(), "--local", "cpu"];
        words.extend_from_slice(extra);
        let outcome = run_words(&words);
        assert_eq!(outcome.exit, EXIT_USAGE, "{}", outcome.stderr);
        outcome.stderr
    };

    let refused_remote = |extra: &[&str]| {
        let mut all = remote.to_vec();
        all.extend_from_slice(extra);
        refused(&all)
    };
    let message = refused_remote(&[
        "--compute",
        "remote",
        "--transfer",
        "final",
        "--raw-out",
        &raw_text,
    ]);
    assert!(message.contains("--transfer full"), "{message}");
    let message = refused_remote(&[
        "--compute",
        "both",
        "--transfer",
        "full",
        "--progress-raw",
        &steps_text,
    ]);
    assert!(
        message.contains("cannot follow a coordinator"),
        "{message}"
    );
    let message = refused(&["--engine", "ray", "--sample-offset", "5"]);
    assert!(message.contains("Path-Traced"), "{message}");
    let message = refused(&["--sample-offset", "4294967295"]);
    assert!(message.contains("largest sample index"), "{message}");
    let message = refused(&["--sample-offset", "-1"]);
    assert!(message.contains("--sample-offset"), "{message}");
    let message = refused(&["--raw-out", &folder.to_string_lossy()]);
    assert!(message.contains("is a folder"), "{message}");

    let video = write_job(&folder, &job_with(&folder.join("frames"), video_kind()));
    let outcome = run_words(&["tilt-video", &video, "--progress-raw", &steps_text]);
    assert_eq!(outcome.exit, EXIT_USAGE, "{}", outcome.stderr);
    assert!(
        outcome.stderr.contains("--progress-raw is for \"render\""),
        "{}",
        outcome.stderr
    );
    assert!(!raw.exists() && !steps.exists() && !png.exists());
}
