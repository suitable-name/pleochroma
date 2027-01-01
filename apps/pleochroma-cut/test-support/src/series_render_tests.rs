//! Tests of the vertical pass's file handling (`series_render::render`): what it stages, what it
//! publishes and what it leaves alone when the encoder fails.

use super::{
    series_plan::{Event, ShotKind, Track},
    series_render::{
        Pass, Rendered, Wording, read_track, render, render_again, render_each, render_with,
        reworded,
    },
};
use crate::test_root::TestRoot;
use std::fs;

fn track() -> Track {
    Track {
        fps: 30,
        window: (1920.0, 1080.0),
        scale: 1.0,
        frames: 30,
        title: "Sample".to_owned(),
        footer: String::new(),
        font: "Segoe UI".to_owned(),
        events: vec![
            Event::Shot {
                t: 0,
                shot: ShotKind::Whole,
                rect: None,
            },
            Event::Step {
                t: 0,
                title: "First".to_owned(),
                detail: String::new(),
                opens_part: false,
            },
        ],
    }
}

#[test]
fn a_video_is_rendered_again_from_its_log() {
    let folder = TestRoot::new();
    let dir = folder.path();
    let mut logged = track();
    logged.events.push(Event::Cursor {
        from_ms: 100,
        to_ms: 800,
        x: 1294.0,
        y: 340.0,
    });
    let pass = |track: &Track| {
        render_with(dir, "a", "a.landscape.mp4", track, false, true, |_, _| {
            Ok(())
        })
        .unwrap();
    };
    let derived =
        || ["a.track.json", "a.cmd", "a.ass"].map(|name| fs::read(dir.join(name)).unwrap());

    pass(&logged);
    let first = derived();
    fs::remove_file(dir.join("a.cmd")).unwrap();
    fs::remove_file(dir.join("a.ass")).unwrap();
    let back = read_track(dir, "a").unwrap();
    assert_eq!(back, logged);
    pass(&back);
    assert_eq!(derived(), first);
}

#[test]
fn the_table_decides_the_texts_of_a_video_that_is_rendered_again() {
    let original = track();
    for (title, footer, expected_title) in [("Iris", "x", "Iris"), ("", "", "Sample")] {
        let back = reworded(
            track(),
            &Wording {
                title,
                footer,
                font: "y",
            },
        );
        assert_eq!(back.title, expected_title);
        assert_eq!(back.footer, footer);
        assert_eq!(back.font, "y");
        assert_eq!(back.events, original.events);
        assert_eq!(back.frames, original.frames);
        assert_eq!(back.fps, original.fps);
    }
}

#[test]
fn rendering_again_says_what_is_missing() {
    let folder = TestRoot::new();
    let dir = folder.path();
    let ffmpeg = dir.join("no-such-ffmpeg-for-the-test");
    let wording = Wording {
        title: "",
        footer: "",
        font: "Segoe UI",
    };
    let again = || render_again(&ffmpeg, dir, "a", &wording, false).unwrap_err();

    let error = again();
    assert!(error.starts_with("a.track.json cannot be read: "), "{error}");
    assert!(error.ends_with("; film the episode first"), "{error}");
    assert_eq!(folder.names(), [] as [String; 0]);

    fs::write(dir.join("a.track.json"), "{}").unwrap();
    let error = again();
    assert!(
        error.starts_with("a.track.json is not a recording log: "),
        "{error}"
    );
    assert_eq!(folder.names(), ["a.track.json"]);

    fs::write(
        dir.join("a.track.json"),
        serde_json::to_string(&track()).unwrap(),
    )
    .unwrap();
    assert_eq!(
        again(),
        "the recording a.landscape.mp4 is missing; film the episode first"
    );
    assert_eq!(folder.names(), ["a.track.json"]);

    fs::write(dir.join("a.landscape.mp4"), "master").unwrap();
    let error = again();
    assert!(error.contains("cannot start ffmpeg"), "{error}");
    assert!(dir.join("a.cmd").exists());
}

#[test]
fn a_pass_says_what_it_wrote() {
    let folder = TestRoot::new();
    let dir = folder.path();
    let pass = Pass {
        videos: vec![
            Rendered {
                output: dir.join("a.mp4"),
                frames: 3660,
            },
            Rendered {
                output: dir.join("b.mp4"),
                frames: 59,
            },
        ],
        captions: true,
        fps: 60,
    };
    assert_eq!(
        pass.lines(),
        [
            "tutorial-videos: wrote videos/series/a.mp4 (01:01, 3660 frames)",
            "tutorial-videos: wrote videos/series/b.mp4 (00:00, 59 frames)",
        ]
    );
    assert_eq!(pass.captions_note("series-a"), None);
    let silent = Pass {
        captions: false,
        ..pass.clone()
    };
    assert_eq!(
        silent.captions_note("series-a"),
        Some(
            "series-a: this ffmpeg has no `ass` filter, so the captions are not in the \
             picture; they are in the .ass file beside the video"
                .to_owned()
        )
    );
    let unknown_rate = Pass { fps: 0, ..pass };
    assert!(
        unknown_rate.lines()[0].ends_with("(61:00, 3660 frames)"),
        "{:?}",
        unknown_rate.lines()
    );

    let made = render_with(
        dir,
        "a",
        "a.landscape.mp4",
        &track(),
        false,
        true,
        |_, _| Ok(()),
    )
    .unwrap();
    assert_eq!(made.fps, 30);
}

#[test]
fn every_chosen_episode_is_tried_and_every_failure_is_told() {
    let mut ran = Vec::new();
    let outcome = render_each(
        &["a", "b", "c"],
        |slug| *slug,
        |slug| {
            ran.push(*slug);
            if *slug == "b" {
                Err("no log".to_owned())
            } else {
                Ok(())
            }
        },
    );
    assert_eq!(outcome, Err(vec!["b: no log".to_owned()]));
    assert_eq!(ran, ["a", "b", "c"]);
    assert_eq!(
        render_each(&["a", "b", "c"], |slug| *slug, |_| Ok(())),
        Ok(())
    );
    assert_eq!(
        render_each(
            &[] as &[&str],
            |slug| *slug,
            |_| panic!("nothing is chosen")
        ),
        Err(vec![
            "no episode of the table is named by the arguments".to_owned()
        ])
    );
}

/// `render` with an encoder that cannot start stops with an error, the
/// video before it stays byte for byte, no partial or staging file is left, and the derived
/// files (`.cmd`, `.ass`, `.track.json`) were staged and published before the encoder ran.
#[test]
fn a_failed_encoder_run_keeps_the_old_video_and_leaves_no_staging_file() {
    let folder = TestRoot::new();
    let dir = folder.path();
    fs::write(dir.join("a.mp4"), "old video").unwrap();
    fs::write(dir.join("a.landscape.mp4"), "master").unwrap();

    let error = render(
        &dir.join("no-such-ffmpeg-for-the-test"),
        dir,
        "a",
        &dir.join("a.landscape.mp4"),
        &track(),
        false,
    )
    .unwrap_err();
    assert!(error.contains("cannot start ffmpeg"), "{error}");
    assert_eq!(fs::read_to_string(dir.join("a.mp4")).unwrap(), "old video");
    assert_eq!(
        folder.names(),
        ["a.ass", "a.cmd", "a.landscape.mp4", "a.mp4", "a.track.json"]
    );
}

/// A pass whose encoder succeeds publishes the video from the exclusive
/// partial file (named in the ffmpeg arguments, with `./` in front) and leaves nothing else.
#[test]
fn a_finished_encoder_run_publishes_the_video_once() {
    let folder = TestRoot::new();
    let dir = folder.path();
    fs::write(dir.join("a.mp4"), "old video").unwrap();
    let mut seen = Vec::new();
    let pass = render_with(
        dir,
        "a",
        "a.landscape.mp4",
        &track(),
        false,
        true,
        |name, args| {
            seen.push(name.to_owned());
            let part = args
                .iter()
                .find(|arg| {
                    std::path::Path::new(arg.as_str())
                        .extension()
                        .is_some_and(|extension| extension.eq_ignore_ascii_case("part"))
                })
                .expect("the output is the partial file");
            let part = part
                .strip_prefix("./")
                .expect("a name never starts with a dash");
            fs::write(dir.join(part), "new video").map_err(|error| error.to_string())
        },
    )
    .unwrap();
    assert_eq!(seen, ["a"]);
    assert!(pass.captions);
    assert_eq!(pass.videos.len(), 1);
    assert_eq!(pass.videos[0].output, dir.join("a.mp4"));
    assert_eq!(pass.videos[0].frames, 30);
    assert_eq!(fs::read_to_string(dir.join("a.mp4")).unwrap(), "new video");
    assert_eq!(folder.names(), ["a.ass", "a.cmd", "a.mp4", "a.track.json"]);
}

#[test]
fn a_part_that_does_not_rest_is_refused_before_anything_is_written() {
    let folder = TestRoot::new();
    let dir = folder.path();
    let mut unrested = track();
    unrested.frames = 90;
    unrested.events.extend([
        Event::Step {
            t: 1000,
            title: "C1".to_owned(),
            detail: String::new(),
            opens_part: true,
        },
        Event::Shot {
            t: 1000,
            shot: ShotKind::Region,
            rect: Some([1200.0, 100.0, 500.0, 900.0]),
        },
    ]);
    let error = render_with(
        dir,
        "a",
        "a.landscape.mp4",
        &unrested,
        true,
        true,
        |_, _| panic!("the encoder must not start"),
    )
    .unwrap_err();
    assert!(
        error.starts_with("a: the part that starts with \"C1\""),
        "{error}"
    );
    assert_eq!(folder.names(), [] as [String; 0]);

    let pass = render_with(
        dir,
        "a",
        "a.landscape.mp4",
        &unrested,
        false,
        true,
        |_, _| Ok(()),
    )
    .unwrap();
    assert_eq!(pass.videos.len(), 1);
}

#[test]
fn a_video_whose_camera_never_moves_has_no_command_filter() {
    let graph_of = |track: &Track, dir: &std::path::Path| {
        let mut graph = String::new();
        render_with(
            dir,
            "a",
            "a.landscape.mp4",
            track,
            false,
            true,
            |_, args| {
                let at = args
                    .iter()
                    .position(|arg| arg == "-vf")
                    .expect("a filter graph");
                graph.clone_from(&args[at + 1]);
                Ok(())
            },
        )
        .unwrap();
        graph
    };

    let still = TestRoot::new();
    let graph = graph_of(&track(), still.path());
    assert!(graph.starts_with("pad=1920:"), "{graph}");
    assert!(!graph.contains("sendcmd"), "{graph}");
    assert_eq!(fs::read_to_string(still.path().join("a.cmd")).unwrap(), "");

    let mut moving = track();
    moving.events.push(Event::Cursor {
        from_ms: 100,
        to_ms: 800,
        x: 1294.0,
        y: 340.0,
    });
    let moved = TestRoot::new();
    let graph = graph_of(&moving, moved.path());
    assert!(graph.starts_with("sendcmd=f=./a.cmd,pad=1920:"), "{graph}");
    assert_ne!(fs::read_to_string(moved.path().join("a.cmd")).unwrap(), "");
}

/// A stem that starts with a dash would be read as an ffmpeg option; the
/// pass refuses it before it writes anything.
#[test]
fn a_dash_name_is_refused_before_anything_is_written() {
    let folder = TestRoot::new();
    let dir = folder.path();
    let error = render(
        &dir.join("no-such-ffmpeg-for-the-test"),
        dir,
        "-o",
        &dir.join("a.landscape.mp4"),
        &track(),
        false,
    )
    .unwrap_err();
    assert!(error.contains("dash"), "{error}");
    assert_eq!(folder.names(), [] as [String; 0]);
}
