//! Tests of the vertical pass's plan: the camera, the crop commands and the caption file.
//!
//! The expected numbers come from a twin of the plan written in another language and run on the
//! same track; the picture those numbers give was looked at (a 4K master through ffmpeg).

use super::series_plan::{
    Camera, Event, Files, Geometry, ShotKind, Track, ZOOM_DETAIL, ass_file, cmd_file, ffmpeg_args,
    parts, plan,
};

/// Twelve seconds: the whole window, a click on Add Tier, two fields typed into, the stone, the
/// next step and the whole window again.
fn sample() -> Track {
    Track {
        fps: 30,
        window: (1920.0, 1080.0),
        scale: 2.0,
        frames: 360,
        title: "Pentalume Sapphire".to_owned(),
        footer: "pleochroma.com".to_owned(),
        font: "Segoe UI".to_owned(),
        events: vec![
            Event::Shot {
                t: 0,
                shot: ShotKind::Whole,
                rect: None,
            },
            Event::Step {
                t: 0,
                title: "P1 Five broad mains".to_owned(),
                detail: "44.6 deg, depth 0.7321".to_owned(),
                cut: false,
            },
            Event::Cursor {
                from_ms: 1400,
                to_ms: 2100,
                x: 1294.0,
                y: 340.0,
            },
            Event::Cursor {
                from_ms: 2500,
                to_ms: 3100,
                x: 1574.0,
                y: 667.0,
            },
            Event::Type {
                from_ms: 3200,
                to_ms: 3900,
                x: 1574.0,
                y: 667.0,
            },
            Event::Cursor {
                from_ms: 4100,
                to_ms: 4600,
                x: 1574.0,
                y: 871.0,
            },
            Event::Type {
                from_ms: 4700,
                to_ms: 6000,
                x: 1574.0,
                y: 871.0,
            },
            Event::Shot {
                t: 6400,
                shot: ShotKind::Region,
                rect: Some([65.0, 145.0, 848.0, 888.0]),
            },
            Event::Step {
                t: 8300,
                title: "G1 Five long sides".to_owned(),
                detail: String::new(),
                cut: false,
            },
            Event::Cursor {
                from_ms: 8300,
                to_ms: 9100,
                x: 1294.0,
                y: 340.0,
            },
            Event::Shot {
                t: 10200,
                shot: ShotKind::Whole,
                rect: None,
            },
        ],
    }
}

const fn close(camera: Camera, x: f64, y: f64, zoom: f64) -> bool {
    (camera.x - x).abs() < 1e-6 && (camera.y - y).abs() < 1e-6 && (camera.zoom - zoom).abs() < 1e-6
}

#[test]
fn the_padded_master_has_the_canvas_shape() {
    let geometry = Geometry::new((1920.0, 1080.0), 2.0);
    assert_eq!(geometry.master, (3840, 2160));
    assert_eq!(geometry.padded_h, 6828);
    assert_eq!(geometry.pad_top, 2334);
    assert!((geometry.whole - 0.5625).abs() < 1e-12);
    assert!((geometry.fill - 16.0 / 9.0).abs() < 1e-12);
    // The whole window: the full width, and the padded picture from its top.
    assert_eq!(geometry.crop(geometry.whole_camera()), [3840, 6826, 0, 0]);
}

#[test]
fn a_camera_never_leaves_the_window_where_the_window_covers_the_canvas() {
    let geometry = Geometry::new((1920.0, 1080.0), 2.0);
    // At the zoom where the window's height is the canvas's height the top is the window's top.
    let fill = geometry.clamp(Camera {
        x: -500.0,
        y: 2000.0,
        zoom: geometry.fill,
    });
    assert!(close(fill, 303.75, 540.0, 16.0 / 9.0), "{fill:?}");
    assert_eq!(geometry.crop(fill), [1216, 2160, 0, 2334]);
    // Zoomed out, the window stays in the middle of the canvas.
    let out = geometry.clamp(Camera {
        x: 100.0,
        y: 100.0,
        zoom: 0.1,
    });
    assert!(close(out, 960.0, 540.0, 0.5625), "{out:?}");
    // A point outside the middle half of the picture is centred along that axis (here x; its y is
    // inside, and at this zoom the window's height fills the canvas anyway).
    let pulled = geometry.include(fill, (1294.0, 340.0));
    assert!(close(pulled, 1294.0, 540.0, 16.0 / 9.0), "{pulled:?}");
    assert_eq!(geometry.include(pulled, (1200.0, 500.0)), pulled);
    // The middle half is 607.5 / 2 logical pixels wide: 150 to the left the camera rests, 160 to
    // the left it centres the point.
    assert_eq!(geometry.include(pulled, (1144.0, 500.0)), pulled);
    let left = geometry.include(pulled, (1134.0, 500.0));
    assert!(close(left, 1134.0, 540.0, 16.0 / 9.0), "{left:?}");
}

#[test]
fn the_camera_follows_the_cursor_comes_closer_for_typing_and_shows_the_stone() {
    let made = plan(&sample());
    assert_eq!(made.end_ms, 12_000);
    let moves: Vec<(u64, u64)> = made.segments.iter().map(|s| (s.start, s.stop)).collect();
    assert_eq!(
        moves,
        [
            (1400, 2100),
            (2500, 3100),
            (3200, 3550),
            (6400, 7001),
            (8300, 9100),
            (10200, 11095)
        ]
    );
    let fill = 16.0 / 9.0;
    let ends: Vec<Camera> = made.segments.iter().map(|s| s.to).collect();
    // In from the whole window onto the clicked button, with the glide; the field 280 to the
    // right is out of the middle half, so the camera centres on it.
    assert!(close(ends[0], 1294.0, 540.0, fill), "{:?}", ends[0]);
    assert!(close(ends[1], 1574.0, 540.0, fill), "{:?}", ends[1]);
    // Typing: closer, a little left of the field, and no second move for the next field.
    assert!(close(ends[2], 1520.0, 600.0, ZOOM_DETAIL), "{:?}", ends[2]);
    // The stone, the next step's first click (centred), and the whole window.
    assert!(close(ends[3], 489.0, 540.0, fill), "{:?}", ends[3]);
    assert!(close(ends[4], 1294.0, 540.0, fill), "{:?}", ends[4]);
    assert!(close(ends[5], 960.0, 540.0, 0.5625), "{:?}", ends[5]);
    assert_eq!(made.wholes, [(0, 1400), (10200, 12000)]);
    assert_eq!(made.steps.len(), 2);
}

#[test]
fn every_frame_has_the_crop_the_twin_gives() {
    let made = plan(&sample());
    for (frame, crop) in [
        (0, [3840, 6826, 0, 0]),
        (41, [3840, 6826, 0, 0]),
        (50, [2540, 4518, 890, 1156]),
        (62, [1218, 2164, 1978, 2332]),
        (100, [1160, 2062, 2526, 2430]),
        (110, [1080, 1920, 2500, 2574]),
        (150, [1080, 1920, 2500, 2574]),
        (200, [1140, 2026, 1528, 2466]),
        (215, [1216, 2160, 370, 2334]),
        (260, [1216, 2160, 1126, 2334]),
        (330, [3746, 6658, 62, 84]),
        (359, [3840, 6826, 0, 0]),
    ] {
        assert_eq!(made.crop_of_frame(frame, 30), crop, "frame {frame}");
    }
}

#[test]
fn the_command_file_has_a_line_for_every_frame_the_camera_moves_in() {
    let made = plan(&sample());
    let (text, first) = cmd_file(&made, 360, 30);
    assert_eq!(first, [3840, 6826, 0, 0]);
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 123);
    assert_eq!(
        lines[0],
        "1.38333 crop@cam w 3832, crop@cam h 6814, crop@cam x 4, crop@cam y 8;"
    );
    assert_eq!(
        lines[122],
        "11.08333 crop@cam w 3840, crop@cam h 6826, crop@cam x 0, crop@cam y 0;"
    );
    // Every size and offset is even: the master is a 4:2:0 picture.
    for line in &lines {
        for number in line
            .split(|c: char| !c.is_ascii_digit())
            .filter(|part| !part.is_empty())
            .skip(2)
        {
            let value: i64 = number.parse().expect("a number");
            assert_eq!(value % 2, 0, "{line}");
        }
    }
}

#[test]
fn the_caption_file_has_the_bar_the_lines_and_the_title() {
    let track = sample();
    let made = plan(&track);
    let text = ass_file(&made, &track);
    let events: Vec<&str> = text
        .lines()
        .filter(|line| line.starts_with("Dialogue:"))
        .collect();
    // Two bars, three caption lines (the second step has no detail), two titles, two footers.
    assert_eq!(events.len(), 9, "{text}");
    assert_eq!(
        events[0],
        "Dialogue: 0,0:00:00.00,0:00:08.30,Bar,,0,0,0,,{\\an7\\pos(0,0)\\fad(160,160)\\p1}m 94 250 \
         l 986 250 b 1004 250 1020 265 1020 284 l 1020 352 b 1020 370 1004 386 986 386 l 94 386 \
         b 75 386 60 370 60 352 l 60 284 b 60 265 75 250 94 250{\\p0}"
    );
    assert_eq!(
        events[1],
        "Dialogue: 1,0:00:00.00,0:00:08.30,Step,,0,0,0,,{\\an5\\pos(540,298)\\fad(160,160)}P1 Five \
         broad mains"
    );
    assert_eq!(
        events[2],
        "Dialogue: 1,0:00:00.00,0:00:08.30,Detail,,0,0,0,,{\\an5\\pos(540,350)\\fad(160,160)}44.6 \
         deg, depth 0.7321"
    );
    // A caption with one line stands in the middle of the bar.
    assert_eq!(
        events[4],
        "Dialogue: 1,0:00:08.30,0:00:12.00,Step,,0,0,0,,{\\an5\\pos(540,318)\\fad(160,160)}G1 Five \
         long sides"
    );
    assert_eq!(
        events[5],
        "Dialogue: 1,0:00:00.00,0:00:01.40,Title,,0,0,0,,{\\an5\\pos(540,531)\\fad(160,320)}Pentalume \
         Sapphire"
    );
    assert_eq!(
        events[8],
        "Dialogue: 1,0:00:10.20,0:00:12.00,Footer,,0,0,0,,{\\an5\\pos(540,1333)\\fad(160,320)}\
         pleochroma.com"
    );
    assert!(text.contains("PlayResX: 1080\nPlayResY: 1920\n"), "{text}");
    assert!(
        text.contains(
            "Style: Bar,Segoe UI,10,&H00241A16,&H00000000,&H00F6823B,&H00000000,0,0,0,0,100,100,0,\
             0,1,2,0,7,0,0,0,1\n"
        ),
        "{text}"
    );
}

#[test]
fn a_caption_cannot_carry_markup_into_the_file() {
    let mut track = sample();
    track.events.push(Event::Step {
        t: 11_000,
        title: "A {\\b1}bold\nname".to_owned(),
        detail: String::new(),
        cut: false,
    });
    let text = ass_file(&plan(&track), &track);
    assert!(text.contains("}A (/b1)bold name\n"), "{text}");
}

#[test]
fn the_ffmpeg_run_pads_crops_scales_and_burns_the_captions_in() {
    let made = plan(&sample());
    let args = ffmpeg_args(
        &made,
        [3840, 6826, 0, 0],
        30,
        None,
        Files {
            master: "p.landscape.mp4",
            commands: "p.cmd",
            captions: Some("p.ass"),
            output: "p.mp4",
        },
    );
    let graph = &args[7];
    assert_eq!(
        graph,
        "sendcmd=f=p.cmd,pad=3840:6828:0:2334:color=0x090B10,crop@cam=w=3840:h=6826:x=0:y=0,\
         scale=1080:1920:flags=lanczos,ass=p.ass"
    );
    assert_eq!(&args[4..7], ["-i", "p.landscape.mp4", "-vf"]);
    assert_eq!(args.last().map(String::as_str), Some("p.mp4"));
    assert_eq!(&args[8..10], ["-r", "30"]);
    let files = Files {
        master: "m.mp4",
        commands: "c.cmd",
        captions: None,
        output: "o.mp4",
    };
    let plain = ffmpeg_args(&made, [3840, 6826, 0, 0], 30, None, files);
    assert!(!plain[7].contains("ass="), "{}", plain[7]);
    // A part: the seek stands before the input, the frame count after the filters.
    let part = ffmpeg_args(&made, [3840, 6826, 0, 0], 30, Some((249, 111)), files);
    assert_eq!(&part[4..8], ["-ss", "8.30000", "-i", "m.mp4"]);
    assert_eq!(&part[10..12], ["-frames:v", "111"]);
}

#[test]
fn a_design_is_one_video_unless_a_step_is_marked_as_a_cut() {
    let track = sample();
    let whole = parts(&track);
    assert_eq!(whole.len(), 1);
    assert_eq!(whole[0].track, track);
    assert_eq!(whole[0].first_frame, 0);

    let mut marked = sample();
    for event in &mut marked.events {
        if let Event::Step { t: 8300, cut, .. } = event {
            *cut = true;
        }
    }
    let two = parts(&marked);
    assert_eq!(two.len(), 2);
    assert_eq!((two[0].first_frame, two[0].track.frames), (0, 249));
    assert_eq!((two[1].first_frame, two[1].track.frames), (249, 111));
    assert_eq!(two[0].track.footer, "Part 1 of 2 \u{b7} pleochroma.com");
    assert_eq!(two[1].track.footer, "Part 2 of 2 \u{b7} pleochroma.com");
    // The first part ends on the whole window, 1.3 s before its end.
    assert_eq!(
        two[0].track.events.last(),
        Some(&Event::Shot {
            t: 7000,
            shot: ShotKind::Whole,
            rect: None
        })
    );
    // The second part starts on it, with its own step at its first frame.
    assert_eq!(
        two[1].track.events[..2],
        [
            Event::Shot {
                t: 0,
                shot: ShotKind::Whole,
                rect: None
            },
            Event::Step {
                t: 0,
                title: "G1 Five long sides".to_owned(),
                detail: String::new(),
                cut: true
            }
        ]
    );
    assert_eq!(
        two[1].track.events[2],
        Event::Cursor {
            from_ms: 0,
            to_ms: 800,
            x: 1294.0,
            y: 340.0
        }
    );
    // Each part is planned like a video of its own.
    let second = plan(&two[1].track);
    assert_eq!(second.end_ms, 3700);
    assert_eq!(second.steps.len(), 1);
}

#[test]
fn a_track_reads_back_from_its_file() {
    let track = sample();
    let text = serde_json::to_string(&track).expect("a track is plain data");
    assert!(text.contains("\"kind\":\"cursor\""), "{text}");
    assert!(text.contains("\"shot\":\"whole\""), "{text}");
    assert!(text.contains("\"rect\":[65.0,145.0,848.0,888.0]"), "{text}");
    let back: Track = serde_json::from_str(&text).expect("it reads back");
    assert_eq!(back, track);
}
