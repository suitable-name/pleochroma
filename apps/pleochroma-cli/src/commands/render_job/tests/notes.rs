//! What a run says: the progress sink's lines and the Ray-Traced notice.

use super::*;

/// The percent of a progress fraction is rounded, clamped and never a cast of a bad float.
#[test]
fn the_progress_percent_rounds_clamps_and_survives_a_bad_fraction() {
    use super::super::sink::percent_of;
    assert_eq!(percent_of(0.0), 0);
    assert_eq!(percent_of(0.004), 0);
    assert_eq!(percent_of(0.006), 1);
    assert_eq!(percent_of(0.5), 50);
    assert_eq!(percent_of(0.994), 99);
    assert_eq!(percent_of(1.0), 100);
    assert_eq!(percent_of(7.5), 100);
    assert_eq!(percent_of(-3.0), 0);
    assert_eq!(percent_of(f32::NAN), 0);
}

#[test]
fn the_sink_prints_plain_lines_per_ten_percent_and_each_note_once() {
    let mut buffer: Vec<u8> = Vec::new();
    {
        let mut sink = StreamSink::new(&mut buffer, "render", false, false);
        let at = |fraction: f32, note: Option<&str>| JobProgress {
            frames_done: 0,
            frames_total: 1,
            fraction,
            eta_secs: None,
            stage: None,
            note: note.map(str::to_string),
        };
        sink.progress(&at(0.04, None));
        sink.progress(&at(0.12, Some("slow")));
        sink.progress(&at(0.15, Some("slow")));
        sink.progress(&at(0.4, None));
        sink.finish();
    }
    let text = String::from_utf8(buffer).expect("text");
    assert_eq!(text, "note: slow\nrender: 12%\nrender: 40%\n");
}

#[test]
fn a_terminal_sink_rewrites_one_line_and_ends_it() {
    let mut buffer: Vec<u8> = Vec::new();
    {
        let mut sink = StreamSink::new(&mut buffer, "render", true, false);
        let at = |fraction: f32| JobProgress {
            frames_done: 0,
            frames_total: 1,
            fraction,
            eta_secs: None,
            stage: None,
            note: None,
        };
        sink.progress(&at(0.5));
        sink.progress(&at(1.0));
        sink.finish();
    }
    let text = String::from_utf8(buffer).expect("text");
    assert_eq!(text, "\rrender  50%\rrender  100%\n");
}

/// A plain run names a stage once, a terminal run in its rewritten line, a quiet run never.
#[test]
fn a_plain_run_prints_a_stage_once_and_a_quiet_or_terminal_run_never() {
    let at = |fraction: f32, stage: Option<JobStage>| JobProgress {
        frames_done: 0,
        frames_total: 1,
        fraction,
        eta_secs: None,
        stage,
        note: None,
    };
    let shadow = |f| Some(JobStage::StoneShadow { fraction: f });
    let messages = [
        at(0.0, shadow(0.0)),
        at(0.0, shadow(0.5)),
        at(0.0, shadow(0.99)),
        at(0.12, None),
        at(0.6, Some(JobStage::Diagnostics)),
        at(0.7, Some(JobStage::Diagnostics)),
    ];
    let run = |terminal: bool, quiet: bool, messages: &[JobProgress]| {
        let mut buffer: Vec<u8> = Vec::new();
        {
            let mut sink = StreamSink::new(&mut buffer, "render", terminal, quiet);
            for message in messages {
                sink.progress(message);
            }
            sink.finish();
        }
        String::from_utf8(buffer).expect("text")
    };
    assert_eq!(
        run(false, false, &messages),
        "render: Computing the stone shadow...\nrender: 12%\n\
         render: Tracing Optical Diagnostics\nrender: 60%\nrender: 70%\n"
    );
    assert_eq!(run(false, true, &messages), "");
    assert_eq!(
        run(true, false, &[at(0.0, shadow(0.45))]),
        "\rrender  Computing the stone shadow... 45%\n"
    );
}

/// A plain run names the encoding once, whatever its percent; a quiet run says nothing.
#[test]
fn the_command_line_says_once_that_it_encodes() {
    for (quiet, expected) in [(false, "render: Encoding the video...\n"), (true, "")] {
        let mut buffer: Vec<u8> = Vec::new();
        {
            let mut sink = StreamSink::new(&mut buffer, "render", false, quiet);
            for fraction in [0.1, 0.2, 0.3] {
                sink.progress(&JobProgress {
                    frames_done: 3,
                    frames_total: 3,
                    fraction: 1.0,
                    eta_secs: None,
                    stage: Some(JobStage::Encoding { fraction }),
                    note: None,
                });
            }
            sink.finish();
        }
        assert_eq!(String::from_utf8(buffer).expect("text"), expected, "quiet {quiet}");
    }
}

/// The lines of a run's standard error that carry the Ray-Traced notice.
fn ray_notices(stderr: &str) -> Vec<&str> {
    stderr
        .lines()
        .filter(|line| line.contains("Ray-Traced leaves out"))
        .collect()
}

/// A `render` run writes the Ray-Traced notice of a silky sapphire once
/// to its progress writer, the next runs of the same process carry no stale one (Path-Traced, a
/// clear stone) and the run's other lines stay. Removing the `notes.extend(ray_note(&job))` of
/// `run`, or the loop that hands the notes to the sink, fails here.
#[test]
fn every_front_end_reports_what_ray_traced_leaves_out() {
    const NOTICE: &str = "note: Ray-Traced leaves out inclusions and double refraction. \
                          Path-Traced shows them.";
    let folder = folder("render-job-ray-notice");
    let png = folder.join("out.png");
    let mut job = job_with(&png, still_kind());
    job.scene.material = GemMaterial::sapphire();
    job.scene.effects.inclusions = Some(InclusionSpec {
        preset: "Fine Silk".to_owned(),
        density: 0.35,
        turn_deg: None,
        sheen: None,
        color: None,
    });
    let silk = write_job(&folder, &job);

    let ray = run_words(&["render", &silk, "--engine", "ray", "--local", "cpu"]);
    assert_eq!(ray.exit, EXIT_OK, "{}", ray.stderr);
    assert_eq!(ray_notices(&ray.stderr), [NOTICE], "{}", ray.stderr);
    assert!(ray.stderr.contains("wrote "), "{}", ray.stderr);
    assert!(!ray.stdout.contains("leaves out"), "{}", ray.stdout);

    // Path-Traced shows everything, and the run's own notes are still written.
    let path = run_words(&["render", &silk, "--local", "cpu", "--path-cache"]);
    assert_eq!(path.exit, EXIT_OK, "{}", path.stderr);
    assert_eq!(
        ray_notices(&path.stderr),
        [] as [&str; 0],
        "{}",
        path.stderr
    );
    assert!(
        path.stderr
            .contains(&format!("note: {IMPLIED_BRANCHING_NOTE}")),
        "{}",
        path.stderr
    );

    // A clear cubic stone loses nothing.
    let clear = write_job(&folder, &job_with(&png, still_kind()));
    let clear = run_words(&["render", &clear, "--engine", "ray", "--local", "cpu"]);
    assert_eq!(clear.exit, EXIT_OK, "{}", clear.stderr);
    assert_eq!(
        ray_notices(&clear.stderr),
        [] as [&str; 0],
        "{}",
        clear.stderr
    );
    let _ = std::fs::remove_dir_all(&folder);
}
