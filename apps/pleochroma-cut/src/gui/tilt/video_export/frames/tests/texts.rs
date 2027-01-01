//! The texts of a video's frames and legend: the angle's one format, the axis named by its
//! angle, and how the texts end a video (fonts that do not open, a failed diagnostic pass and a
//! letter too large to draw).

use super::*;

/// Fonts that do not open end the video with `Failed` and the reason, after the frames already on
/// disk (`frames_done` is carried), and fonts that open give the shaper.
///
/// Fails when the error is thrown away (frames would be written without their text), the reason
/// is not in the message, or the frames on disk are not counted.
#[test]
fn fonts_that_do_not_open_end_the_video_with_their_reason() {
    let broken = frame_text(Err(TextError::Font("damaged face".to_string())), 3);
    match broken {
        Err(FramesOutcome::Failed {
            message,
            frames_done,
        }) => {
            assert_eq!(frames_done, 3);
            assert!(message.contains("cannot be drawn"), "{message}");
            assert!(message.contains("damaged face"), "{message}");
        }
        Err(FramesOutcome::Done(_) | FramesOutcome::Cancelled { .. }) => {
            panic!("a font failure is a Failed outcome")
        }
        Ok(_) => panic!("the failed open must not give a shaper"),
    }
    let srgb = pleochroma::color::ColorSpace::Srgb;
    assert!(frame_text(overlay::OverlayText::new(srgb), 0).is_ok());
}

/// The legend names each axis by its angle, never by its place in the list.
#[test]
fn the_legend_names_the_axis_by_its_angle() {
    let mut request = request(Path::new("unused"));
    request.start_deg = -90.0;
    request.end_deg = 90.0;
    request.step_deg = params::TiltStep::nearest(0.1).degrees();

    request.axes = vec![2];
    assert_eq!(
        sweep_line(&request),
        "Sweep about the 90 degree axis; start -90; end 90; step 0.1 degrees; every frame is \
         traced at its exact signed pose."
    );
    request.axes = vec![0, 2];
    assert_eq!(
        sweep_line(&request),
        "Sweep about the 0, 90 degree axes in turn, each rocked 0 -> end -> start -> 0; start \
         -90; end 90; step 0.1 degrees; every frame is traced at its exact signed pose."
    );
    request.axes = vec![3, 1];
    let line = sweep_line(&request);
    assert!(line.contains("the 135, 45 degree axes"), "{line}");
}

/// The frames of a video over `sweep` (start, end, step; three frames) at 128 x 128, with the
/// angle readout when `shown`, as RGBA pixels.
fn angle_frames(name: &str, sweep: (f64, f64, f64), shown: bool) -> Vec<Vec<u8>> {
    let dir = test_dir(name);
    let mut request = request(&dir);
    (request.width, request.height) = (128, 128);
    (request.start_deg, request.end_deg, request.step_deg) = sweep;
    if shown {
        request.selection = metrics::MetricSelection::of([metrics::Metric::Angle]);
        request.curves = vec![metrics::MetricCurves {
            brilliance: vec![50.0; 181],
            windowing: vec![5.0; 181],
            extinction: vec![5.0; 181],
        }];
    }
    let outcome = render_frames(
        &request,
        false,
        &AtomicBool::new(false),
        &mut Recorder::default(),
    );
    let FramesOutcome::Done(paths) = outcome else {
        panic!("expected every frame to render");
    };
    let pixels = paths
        .iter()
        .map(|path| image::open(path).unwrap().to_rgba8().into_raw())
        .collect();
    let _ = std::fs::remove_dir_all(&dir);
    pixels
}

/// Every frame of a video prints its angle in the one format its sweep asks for.
#[test]
fn every_frame_of_a_video_uses_one_angle_format() {
    let srgb = pleochroma::color::ColorSpace::Srgb;
    let mut text = overlay::OverlayText::new(srgb).expect("the fonts open");
    for (name, sweep) in [("fine", (0.0, 0.1, 0.05)), ("coarse", (-2.0, 2.0, 2.0))] {
        let (start, end, step) = sweep;
        let format = overlay::AngleFormat::for_sweep(start, end, step);
        let mut expected = angle_frames(&format!("angle_plain_{name}"), sweep, false);
        let shown = angle_frames(&format!("angle_shown_{name}"), sweep, true);
        assert_eq!(expected.len(), 3, "{name}");
        let poses = params::frame_poses(&[0], start, end, step);
        for (frame, pose) in expected.iter_mut().zip(&poses) {
            let readings = [metrics::MetricReading {
                metric: metrics::Metric::Angle,
                value: pleochroma::cast::f64_to_f32(pose.tilt_deg),
            }];
            overlay::draw_overlay(&mut text, frame, 128, 128, &readings, format);
        }
        assert_eq!(shown, expected, "{name}");
    }
}

/// A video whose diagnostic pass failed says why, and only a cancelled pass is a cancel.
#[test]
fn a_failed_diagnostic_pass_keeps_its_reason_in_the_video() {
    assert!(matches!(
        diagnostics_stopped(DiagnosticError::Failed("x".to_owned()), 3),
        FramesOutcome::Failed { message, frames_done: 3 } if message == "x"
    ));
    assert!(matches!(
        diagnostics_stopped(DiagnosticError::Refused("y"), 3),
        FramesOutcome::Failed { message, frames_done: 3 } if message == "y"
    ));
    assert!(matches!(
        diagnostics_stopped(DiagnosticError::Cancelled, 3),
        FramesOutcome::Cancelled { frames_done: 3 }
    ));
}

/// A letter too large to draw fails the video and names the frame; a frame whose letters were all
/// drawn goes on.
///
/// The too-large letter is a capital of 4000 px drawn through the shaper the loop uses. Fails when
/// the count of skipped glyphs is not checked after the frame's texts, or the frame is named by
/// its zero-based index.
#[test]
fn a_letter_too_large_to_draw_fails_the_video_naming_its_frame() {
    let mut text = overlay::OverlayText::new(pleochroma::color::ColorSpace::Srgb)
        .expect("the fonts open");
    assert!(
        skipped_letters(&text, (4, 10), 4).is_none(),
        "nothing drawn yet"
    );
    let run = text.shape("H", 4000.0);
    let mut rgba = vec![0_u8; 16 * 16 * 4];
    text.draw(&mut rgba, (16, 16), &run, (0.0, 8.0), [255; 3]);
    assert!(text.skipped_glyphs() > 0, "fixture: the letter is left out");
    match skipped_letters(&text, (4, 10), 4) {
        Some(FramesOutcome::Failed {
            message,
            frames_done,
        }) => {
            assert_eq!(frames_done, 4);
            assert!(message.starts_with("Frame 5 of 10:"), "{message}");
            assert!(message.contains("too large"), "{message}");
        }
        _ => panic!("a skipped letter is a Failed outcome"),
    }
}
