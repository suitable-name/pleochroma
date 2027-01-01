//! The encoders, the arguments of their calls and the names of the files.

use std::{
    borrow::Cow,
    fs::File,
    io::{ErrorKind, Write},
    process::Command,
};

use image::AnimationDecoder;
use pleochroma::color::reencode_rgba8;

use super::{
    ffmpeg::{feed, ffmpeg_output_arg, last_stderr_line, output_arguments, run_encoder, support_of},
    readme::{ffmpeg_command_line, shell_word},
    status::encoded_frames,
    *,
};

mod gif_times;
mod pipe;
mod real;

/// The clip of the frames `paths`, written into `dir`.
pub(super) const fn job<'a>(dir: &'a Path, paths: &'a [PathBuf]) -> EncodeJob<'a> {
    EncodeJob {
        out_dir: dir,
        frame_paths: paths,
        fps: 30,
        size: (8, 8),
        color_space: ColorSpace::Srgb,
        out_name: "clip",
    }
}

/// The video colors of sRGB.
pub(super) fn srgb() -> VideoColor {
    VideoColor::of(ColorSpace::Srgb).expect("sRGB has a row")
}

pub(super) fn encode_dir() -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "video-publication-{}",
        pleochroma_render_jobs::job::new_job_token()
    ));
    std::fs::create_dir(&path).unwrap();
    path
}

/// Three 8 x 8 frames in `color`, but for the red channel, which is the frame's number.
pub(super) fn png_frames(dir: &Path) -> Vec<PathBuf> {
    frames_of(dir, |index| [index, 42, 255, 255])
}

/// Three 8 x 8 frames, `frame_1.png` to `frame_3.png`, each in the color `color` gives it.
fn frames_of(dir: &Path, color: impl Fn(u8) -> [u8; 4]) -> Vec<PathBuf> {
    (1..=3)
        .map(|index| {
            let path = dir.join(format!("frame_{index}.png"));
            image::RgbaImage::from_pixel(8, 8, image::Rgba(color(index)))
                .save(&path)
                .unwrap();
            path
        })
        .collect()
}

/// The paths of `count` frames that need not exist.
fn frame_names(count: usize) -> Vec<PathBuf> {
    (1..=count)
        .map(|index| PathBuf::from(params::frame_file_name(index, count)))
        .collect()
}

/// The argument behind `option`.
fn after<'a>(arguments: &'a [String], option: &str) -> &'a str {
    let at = arguments
        .iter()
        .position(|argument| argument == option)
        .unwrap_or_else(|| panic!("no {option} in {arguments:?}"));
    &arguments[at + 1]
}

/// The delay and the first pixel of each picture of the GIF at `path`.
fn gif_pictures(path: &Path) -> Vec<((u32, u32), [u8; 4])> {
    let input = io::BufReader::new(File::open(path).unwrap());
    image::codecs::gif::GifDecoder::new(input)
        .unwrap()
        .into_frames()
        .collect_frames()
        .unwrap()
        .iter()
        .map(|frame| {
            (
                frame.delay().numer_denom_ms(),
                frame.buffer().get_pixel(0, 0).0,
            )
        })
        .collect()
}

#[test]
fn ffmpeg_requires_final_progress_and_the_exact_frame_count() {
    assert_eq!(encoded_frames(b"frame=1\nprogress=continue\n"), None);
    assert_eq!(
        encoded_frames(b"frame=1\nprogress=continue\nframe=9\nprogress=end\n"),
        Some(9)
    );
}

/// The four forms of the answer to `ffmpeg -encoders`, and the sentence of each verdict.
#[test]
fn the_section_knows_what_ffmpeg_can_do() {
    for (answer, expected) in [
        (Err(ErrorKind::NotFound.into()), Mp4Support::NoProgram),
        (Ok((false, "libx264")), Mp4Support::NoProgram),
        (
            Ok((true, " V..... mpeg4  MPEG-4\n")),
            Mp4Support::NoEncoder,
        ),
        (Ok((true, " V..... libx264  H.264\n")), Mp4Support::Ready),
        (Ok((true, "")), Mp4Support::NoEncoder),
    ] {
        let row = format!("{answer:?}");
        assert_eq!(support_of(answer), expected, "{row}");
    }
    assert_eq!(Mp4Support::Ready.note(), "");
    assert_eq!(
        Mp4Support::NoProgram.note(),
        "ffmpeg was not found, so the video becomes an animated GIF with 256 colors. The PNG frames are kept. For an MP4, install ffmpeg (ffmpeg.org) and open this section again."
    );
    assert_eq!(
        Mp4Support::NoEncoder.note(),
        "This ffmpeg has no H.264 encoder (libx264), so the video becomes an animated GIF with 256 colors. The PNG frames are kept."
    );
}

#[test]
fn a_corrupt_png_leaves_the_previous_gif_and_names_the_file() {
    for damaged in [0, 1] {
        let dir = encode_dir();
        let paths = png_frames(&dir);
        let cancel = AtomicBool::new(false);
        let none = Mp4Support::NoProgram;
        let completed = encode_with_muxer(&job(&dir, &paths), srgb(), &cancel, none, &mut |_| {});
        let EncodeOutcome::Gif { path, .. } = completed else {
            panic!("expected a GIF")
        };
        let original = std::fs::read(&path).unwrap();
        assert_eq!(original.last(), Some(&0x3b), "a complete GIF has a trailer");
        assert_eq!(gif_pictures(&path).len(), 3);
        std::fs::write(&paths[damaged], b"corrupt PNG").unwrap();
        let outcome = encode_with_muxer(&job(&dir, &paths), srgb(), &cancel, none, &mut |_| {});
        let EncodeOutcome::FramesOnly { error } = outcome else {
            panic!("expected a failed encode: {outcome:?}");
        };
        assert!(error.contains(paths[damaged].to_str().unwrap()));
        assert_eq!(std::fs::read(path).unwrap(), original);
        assert!(!dir.join("clip (2).gif").exists());
        assert!(std::fs::read_dir(&dir).unwrap().all(|entry| {
            !entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with(".pleochroma-stage-")
        }));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

#[test]
fn cancellation_after_one_gif_frame_publishes_neither_an_animation_nor_instructions() {
    let dir = encode_dir();
    let paths = png_frames(&dir);
    let target = dir.join("clip.gif");
    let cancel = AtomicBool::new(false);
    std::fs::write(&target, b"previous GIF").unwrap();
    let mut frame_checks = 0;
    let mut shares = 0;
    let result = staged_output(&target, &cancel, |stage| {
        mux_gif(
            &job(&dir, &paths),
            stage,
            || {
                frame_checks += 1;
                if frame_checks == 2 {
                    cancel.store(true, Ordering::Relaxed);
                }
                cancelled(&cancel)
            },
            &mut |_| shares += 1,
        )
    });
    assert!(result.unwrap_err().contains("cancelled"));
    assert_eq!(shares, 1, "one frame was encoded before the stop");
    assert_eq!(frame_checks, 2);
    assert_eq!(std::fs::read(&target).unwrap(), b"previous GIF");
    assert!(!dir.join("clip (2).gif").exists());
    assert!(!dir.join("README.txt").exists());
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 4);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_finished_encode_takes_the_next_free_name_on_every_drive() {
    for refuse_links in [false, true] {
        let folder = tempfile::tempdir().expect("output directory");
        let requested = folder.path().join("clip.mp4");
        fs::write(&requested, b"other movie").expect("existing movie");
        let links = refuse_links
            .then(|| pleochroma_net::atomic_write::refuse_hard_links_in(folder.path()));
        let mut writes = 0;
        let chosen = staged_output(&requested, &AtomicBool::new(false), |stage| {
            writes += 1;
            stage.write_all(b"new").map_err(|error| error.to_string())
        })
        .expect("publish finished encode");
        assert_eq!(chosen, folder.path().join("clip (2).mp4"));
        assert_eq!(fs::read(chosen).expect("new movie"), b"new");
        assert_eq!(fs::read(&requested).expect("existing movie"), b"other movie");
        assert_eq!(writes, 1);
        if let Some(links) = links {
            assert!(links.refused() > 0);
        }
        assert_eq!(fs::read_dir(folder.path()).expect("list outputs").count(), 2);
    }
}

#[test]
fn a_late_video_file_gets_the_next_suffix_without_reencoding() {
    let folder = tempfile::tempdir().expect("output directory");
    let requested = folder.path().join("clip.mp4");
    let second = folder.path().join("clip (2).mp4");
    fs::write(&requested, b"other movie").expect("existing movie");
    let cancel = AtomicBool::new(false);
    let mut writes = 0;
    let stages = std::cell::RefCell::new(Vec::new());
    let chosen = staged_output_with(
        &requested,
        &cancel,
        |stage| {
            writes += 1;
            stage.write_all(b"new").map_err(|error| error.to_string())
        },
        |stage, target| {
            stages.borrow_mut().push(stage.path().to_path_buf());
            if target == second {
                fs::write(target, b"late movie").expect("late movie");
            }
            stage.publish_new(target)
        },
    )
    .expect("retry placement");
    assert_eq!(chosen, folder.path().join("clip (3).mp4"));
    assert_eq!(writes, 1);
    let stages = stages.into_inner();
    assert_eq!(stages.len(), 2);
    assert_eq!(stages[0], stages[1]);
    assert_eq!(fs::read(chosen).expect("new movie"), b"new");
    assert_eq!(fs::read(second).expect("late movie"), b"late movie");
    assert_eq!(fs::read(requested).expect("existing movie"), b"other movie");
    assert_eq!(fs::read_dir(folder.path()).expect("list outputs").count(), 3);
}

#[test]
fn cancelled_and_failed_video_writes_leave_the_existing_movie_whole() {
    let folder = tempfile::tempdir().expect("output directory");
    let requested = folder.path().join("clip.mp4");
    fs::write(&requested, b"other movie").expect("existing movie");
    let cancel = AtomicBool::new(false);
    let cancelled = staged_output(&requested, &cancel, |stage| {
        stage.write_all(b"partial").map_err(|error| error.to_string())?;
        cancel.store(true, Ordering::Relaxed);
        Ok(())
    });
    assert_eq!(cancelled, Err("Video encoding was cancelled".to_owned()));
    cancel.store(false, Ordering::Relaxed);

    let failed = staged_output(&requested, &cancel, |stage| {
        stage.write_all(b"partial").map_err(|error| error.to_string())?;
        Err("encoder stopped".to_owned())
    });
    assert_eq!(failed, Err(format!("{}: encoder stopped", requested.display())));

    let failed = staged_output_with(
        &requested,
        &cancel,
        |stage| stage.write_all(b"new").map_err(|error| error.to_string()),
        |stage, _| Err(PublishError::for_test(io::Error::other("drive vanished"), stage)),
    );
    assert_eq!(failed, Err(format!("{}: drive vanished", requested.display())));

    let impossible = requested.join("child.mp4");
    let failed = staged_output(&impossible, &cancel, |_| panic!("cannot stage the movie"));
    assert!(
        failed
            .expect_err("bad output folder")
            .starts_with(&impossible.display().to_string())
    );
    assert_eq!(fs::read(requested).expect("existing movie"), b"other movie");
    assert_eq!(fs::read_dir(folder.path()).expect("list outputs").count(), 1);
}

#[test]
fn an_existing_foreign_mp4_is_preserved_and_the_reserved_path_is_reported() {
    let dir = encode_dir();
    let existing = dir.join("clip.mp4");
    let partial = existing.with_extension("mp4.partial");
    std::fs::write(&existing, b"other movie").unwrap();
    std::fs::write(&partial, b"other partial").unwrap();
    let published = staged_output(&existing, &AtomicBool::new(false), |stage| {
        stage
            .write_all(b"new complete movie")
            .map_err(|error| error.to_string())
    })
    .unwrap();
    assert_eq!(published, dir.join("clip (2).mp4"));
    assert_eq!(std::fs::read(published).unwrap(), b"new complete movie");
    assert_eq!(std::fs::read(existing).unwrap(), b"other movie");
    assert_eq!(std::fs::read(partial).unwrap(), b"other partial");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// An encoder that cannot even be launched leaves neither a stage nor a final MP4 behind: the
/// "cancel or failure leaves no partial MP4" guarantee at the encode layer itself.
#[test]
fn mux_mp4_leaves_no_output_when_ffmpeg_cannot_run() {
    let dir = std::env::temp_dir().join(format!(
        "tilt_video_encode_test_{}_{}",
        std::process::id(),
        line!()
    ));
    std::fs::create_dir(&dir).unwrap();
    let out = dir.join("clip.mp4");
    let frames = [PathBuf::from("frame_1.png")];
    let result = staged_output(&out, &AtomicBool::new(false), |stage| {
        run_encoder(
            Command::new("pleochroma-no-such-program"),
            &frames,
            stage.path(),
            &AtomicBool::new(false),
            &mut |_| {},
        )
    });
    assert!(result.unwrap_err().contains("Failed to launch ffmpeg"));
    assert!(!out.exists());
    assert_eq!(
        std::fs::read_dir(&dir).unwrap().count(),
        0,
        "no staged file remains"
    );
    std::fs::remove_dir(&dir).unwrap();
}

/// A relative output path reaches ffmpeg as the same file seen from the current directory;
/// an absolute one is passed unchanged.
#[test]
fn ffmpeg_gets_the_output_as_an_absolute_path() {
    let relative = Path::new("work").join("video").join("clip.mp4.partial");
    let resolved = ffmpeg_output_arg(&relative).expect("resolves");
    assert!(resolved.is_absolute());
    assert_eq!(
        resolved,
        std::env::current_dir()
            .expect("current dir")
            .join(&relative)
    );
    let absolute = std::env::temp_dir().join("clip.mp4.partial");
    assert_eq!(ffmpeg_output_arg(&absolute).expect("resolves"), absolute);
}

/// A writer whose every write fails with the kind it holds.
struct Fails(ErrorKind);

impl Write for Fails {
    fn write(&mut self, _: &[u8]) -> io::Result<usize> {
        Err(self.0.into())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn a_picture_that_cannot_be_read_is_the_error_and_a_broken_pipe_is_not() {
    let dir = encode_dir();
    let good = dir.join("good.png");
    let missing = dir.join("missing.png");
    std::fs::write(&good, b"picture").unwrap();

    let error = feed(&[good.clone(), missing.clone()], &mut Vec::new()).unwrap_err();
    assert!(error.starts_with(&missing.display().to_string()), "{error}");
    let gone = feed(std::slice::from_ref(&good), &mut Fails(ErrorKind::BrokenPipe));
    assert_eq!(gone, Ok(()));
    let denied = feed(std::slice::from_ref(&good), &mut Fails(ErrorKind::PermissionDenied));
    let denied = denied.unwrap_err();
    assert!(
        denied.starts_with("ffmpeg did not take the pictures: "),
        "{denied}"
    );
    let mut out = Vec::new();
    assert_eq!(feed(&[], &mut out), Ok(()));
    assert_eq!(out, [] as [u8; 0]);
    assert_eq!(feed(&[good.clone(), good], &mut out), Ok(()));
    assert_eq!(out, b"picturepicture");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_refused_feeder_is_a_failed_mp4() {
    let dir = encode_dir();
    let paths = png_frames(&dir);
    let status = dir.join("status");
    let command = pipe::stand_in("read", &dir.join("copy"), paths.len(), &status);
    let fault = crate::harness_support::refuse_next_thread("video-frames-feed");
    let error = run_encoder(
        command,
        &paths,
        &status,
        &AtomicBool::new(false),
        &mut |_| {},
    )
    .unwrap_err();
    assert!(fault.reached());
    assert!(
        error.starts_with("The video encoder could not start"),
        "{error}"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn last_stderr_line_picks_the_last_non_empty_line() {
    assert_eq!(
        last_stderr_line(b"frame=  1 fps=0.0\nUnknown encoder 'libx264'\n\n"),
        " -- Unknown encoder 'libx264'"
    );
    assert_eq!(last_stderr_line(b""), "");
    assert_eq!(last_stderr_line(b"\n\n   \n"), "");
}

#[test]
fn write_readme_embeds_the_exact_ffmpeg_command() {
    let dir = encode_dir();
    let frames = frame_names(12);
    let clip = EncodeJob {
        fps: 24,
        ..job(&dir, &frames)
    };
    let path = write_readme(&clip, srgb(), &dir, &AtomicBool::new(false)).unwrap();
    let body = std::fs::read_to_string(&path).unwrap();
    assert!(body.contains(&ffmpeg_command_line(&clip, srgb(), "clip")));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_mp4_states_its_matrix_primaries_transfer_and_range() {
    let arguments = output_arguments(12, (1920, 1080), srgb());
    assert_eq!(after(&arguments, "-frames:v"), "12");
    assert_eq!(
        after(&arguments, "-vf"),
        "scale=flags=bicubic+accurate_rnd+full_chroma_int:out_color_matrix=bt709:out_range=tv,format=yuv420p,setparams=range=tv:color_primaries=bt709:color_trc=iec61966-2-1:colorspace=bt709"
    );
    for (option, value) in [
        ("-color_primaries", "bt709"),
        ("-color_trc", "iec61966-2-1"),
        ("-colorspace", "bt709"),
        ("-color_range", "tv"),
        ("-c:v", "libx264"),
        ("-pix_fmt", "yuv420p"),
        ("-crf", "18"),
    ] {
        assert_eq!(after(&arguments, option), value, "{option}");
    }
}

#[test]
fn the_readme_command_makes_the_same_video_as_the_app() {
    let dir = Path::new("out");
    let head = "ffmpeg -n -xerror -start_number 1 -start_number_range 1 -framerate 30 -i";
    let frames = frame_names(12);
    let line = ffmpeg_command_line(&job(dir, &frames), srgb(), "clip");
    assert_eq!(
        line,
        format!(
            "{head} \"frame_%02d.png\" -frames:v 12 -vf \"scale=flags=bicubic+accurate_rnd+full_chroma_int:out_color_matrix=bt709:out_range=tv,format=yuv420p,setparams=range=tv:color_primaries=bt709:color_trc=iec61966-2-1:colorspace=bt709\" -c:v libx264 -pix_fmt yuv420p -crf 18 -color_primaries bt709 -color_trc iec61966-2-1 -colorspace bt709 -color_range tv \"clip.mp4\""
        )
    );
    let arguments = output_arguments(12, (8, 8), srgb());
    let words: Vec<_> = arguments.iter().map(|word| shell_word(word)).collect();
    assert_eq!(
        line,
        format!("{head} \"frame_%02d.png\" {} \"clip.mp4\"", words.join(" "))
    );
    let three = frame_names(3);
    let short = ffmpeg_command_line(&job(dir, &three), srgb(), "clip");
    assert!(short.contains("-i \"frame_%01d.png\" -frames:v 3 "), "{short}");

    assert_eq!(arguments.iter().filter(|word| word.contains(',')).count(), 1);
    for word in &arguments {
        assert!(!word.is_empty(), "{arguments:?}");
        assert!(!word.contains([' ', '"', '\'', '$', '`', '\\', '&', '|', '<', '>', ';', '%']));
    }
    for plain in ["-crf", "bt709", "iec61966-2-1"] {
        assert!(matches!(shell_word(plain), Cow::Borrowed(word) if word == plain));
    }
    for (word, quoted) in [("a,b", "\"a,b\""), ("a b", "\"a b\""), ("", "\"\"")] {
        assert_eq!(shell_word(word), quoted);
    }
}

#[test]
fn a_linear_picture_is_refused_before_any_encoder() {
    let dir = encode_dir();
    let paths = png_frames(&dir);
    let linear = EncodeJob {
        color_space: ColorSpace::AcesCg,
        ..job(&dir, &paths)
    };
    let mut shares = Vec::new();
    let none: fn() -> Mp4Support = || Mp4Support::NoProgram;
    let outcome = encode(&linear, &AtomicBool::new(false), none, &mut |share| {
        shares.push(share);
    });
    let EncodeOutcome::FramesOnly { error, .. } = outcome else {
        panic!("expected only frames: {outcome:?}");
    };
    assert_eq!(error, "ACEScg pictures cannot be made into a video.");
    assert_eq!(shares, [] as [f32; 0]);
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 3);
    assert_eq!(VideoColor::of(ColorSpace::AcesCg), None);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn an_empty_job_and_a_cancelled_one_make_nothing() {
    let dir = encode_dir();
    let none: fn() -> Mp4Support = || Mp4Support::NoProgram;
    let outcome = encode(&job(&dir, &[]), &AtomicBool::new(false), none, &mut |_| {});
    let EncodeOutcome::FramesOnly { error, .. } = outcome else {
        panic!("expected only frames: {outcome:?}");
    };
    assert_eq!(error, "There are no frames to encode");
    let frames = frame_names(3);
    let stopped = encode(&job(&dir, &frames), &AtomicBool::new(true), none, &mut |_| {});
    assert!(matches!(stopped, EncodeOutcome::Cancelled), "{stopped:?}");
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn every_offered_color_space_has_its_own_video_tags() {
    for (space, primaries, transfer, matrix, scaler) in [
        (ColorSpace::Srgb, "bt709", "iec61966-2-1", "bt709", "bt709"),
        (ColorSpace::DisplayP3, "smpte432", "iec61966-2-1", "bt709", "bt709"),
        (ColorSpace::Rec2020, "bt2020", "bt2020-10", "bt2020nc", "bt2020"),
    ] {
        let color = VideoColor::of(space).expect("an offered space has a row");
        let arguments = output_arguments(3, (8, 8), color);
        assert_eq!(after(&arguments, "-color_primaries"), primaries, "{space:?}");
        assert_eq!(after(&arguments, "-color_trc"), transfer, "{space:?}");
        assert_eq!(after(&arguments, "-colorspace"), matrix, "{space:?}");
        let filter = after(&arguments, "-vf");
        assert!(filter.contains(&format!("out_color_matrix={scaler}:")), "{filter}");
        let tags = format!("color_primaries={primaries}:color_trc={transfer}:colorspace={matrix}");
        assert!(filter.ends_with(&tags), "{filter}");
    }
}

#[test]
fn a_gif_of_a_wide_picture_shows_the_srgb_color() {
    for space in [ColorSpace::Rec2020, ColorSpace::Srgb] {
        let mut pixel = [200, 40, 40, 255];
        reencode_rgba8(&mut pixel, ColorSpace::Srgb, space);
        let dir = encode_dir();
        let paths = frames_of(&dir, |_| pixel);
        let wide = EncodeJob {
            color_space: space,
            ..job(&dir, &paths)
        };
        let color = VideoColor::of(space).expect("an offered space has a row");
        let outcome = encode_with_muxer(
            &wide,
            color,
            &AtomicBool::new(false),
            Mp4Support::NoProgram,
            &mut |_| {},
        );
        let EncodeOutcome::Gif { path, .. } = outcome else {
            panic!("expected a GIF: {outcome:?}");
        };
        let shown = gif_pictures(&path)[0].1;
        for (channel, wanted) in shown.iter().zip([200_u8, 40, 40]) {
            assert!(channel.abs_diff(wanted) <= 8, "{space:?}: {shown:?}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

#[test]
fn a_size_above_the_limit_is_scaled_and_keeps_its_frames() {
    let large = output_arguments(3, (8192, 8192), srgb());
    let large = after(&large, "-vf");
    assert!(large.starts_with("scale=5968:5968:flags="), "{large}");
    assert!(large.contains(":out_range=tv,setsar=1,format=yuv420p"), "{large}");
    let full = output_arguments(3, (1920, 1080), srgb());
    let full = after(&full, "-vf");
    assert!(full.starts_with("scale=flags="), "{full}");
    assert!(!full.contains("setsar"), "{full}");

    let path = PathBuf::from("out/v.mp4");
    for (outcome, needed) in [
        (
            EncodeOutcome::Mp4 {
                path: path.clone(),
                reduced_to: None,
            },
            false,
        ),
        (
            EncodeOutcome::Mp4 {
                path: path.clone(),
                reduced_to: Some((5968, 5968)),
            },
            true,
        ),
        (
            EncodeOutcome::Gif {
                path,
                mp4_failure_reason: None,
            },
            true,
        ),
        (
            EncodeOutcome::FramesOnly {
                error: "no".to_owned(),
            },
            true,
        ),
        (EncodeOutcome::Cancelled, true),
    ] {
        assert_eq!(outcome.needs_the_frames(), needed, "{outcome:?}");
    }
}

#[test]
fn a_long_design_name_still_gives_a_path_windows_programs_open() {
    let x = |count: usize| "x".repeat(count);
    let gem = |count: usize| "\u{1F48E}".repeat(count);
    for (folder, name, stem) in [
        (161, x(120), x(88)),
        (60, x(40), x(40)),
        (161, x(88), x(88)),
        (161, gem(120), gem(44)),
        (162, gem(120), gem(43)),
        (161, format!("{}. {}", x(86), "y".repeat(32)), x(86)),
        (241, x(120), x(8)),
        (242, x(120), "video".to_owned()),
        (255, x(120), "video".to_owned()),
        (60, String::new(), "video".to_owned()),
    ] {
        let folder_path = PathBuf::from("d".repeat(folder));
        assert_eq!(video_stem(&folder_path, &name), stem, "{folder}: {name}");
    }
}

#[test]
fn both_kinds_of_video_take_the_cut_name() {
    let dir = encode_dir();
    let paths = png_frames(&dir);
    let long = "x".repeat(200);
    for name in [long.as_str(), "clip"] {
        let clip = EncodeJob {
            out_name: name,
            ..job(&dir, &paths)
        };
        let outcome = encode_with_muxer(
            &clip,
            srgb(),
            &AtomicBool::new(false),
            Mp4Support::NoProgram,
            &mut |_| {},
        );
        let EncodeOutcome::Gif { path, .. } = outcome else {
            panic!("expected a GIF: {outcome:?}");
        };
        assert!(path.is_file());
        assert!(path.to_string_lossy().encode_utf16().count() <= 259);
        let stem = path.file_stem().and_then(|stem| stem.to_str()).unwrap();
        assert!(name.starts_with(stem), "{stem}");
        if name == "clip" {
            assert_eq!(path, dir.join("clip.gif"));
        }
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_command_in_the_readme_takes_the_cut_name() {
    let dir = encode_dir();
    let frames = frame_names(3);
    let long = "x".repeat(200);
    let cut = format!("\"{}.mp4\"", video_stem(&dir, &long));
    assert!(dir.join(cut.trim_matches('"')).to_string_lossy().encode_utf16().count() <= 259);
    for (name, output) in [
        (long.as_str(), cut.as_str()),
        ("clip", "\"clip.mp4\""),
        ("Stein \u{e4}", "\"tilt-video.mp4\""),
    ] {
        let clip = EncodeJob {
            out_name: name,
            ..job(&dir, &frames)
        };
        let path = write_readme(&clip, srgb(), &dir, &AtomicBool::new(false)).unwrap();
        let body = std::fs::read_to_string(path).unwrap();
        assert!(body.contains(output), "{name}: {body}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}
