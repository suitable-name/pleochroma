//! What the encoders report while they run.

use std::time::{Duration, Instant};

use super::{
    status::{TailShare, encoded_frames, latest_frame},
    tests::{encode_dir, job, png_frames, srgb},
    *,
};

/// Compares reported shares to within 0.001.
fn assert_close(shares: &[f32], expected: &[f32]) {
    assert_eq!(shares.len(), expected.len(), "{shares:?}");
    for (share, wanted) in shares.iter().zip(expected) {
        assert!((share - wanted).abs() < 0.001, "{shares:?}");
    }
}

#[test]
fn the_gif_encoder_reports_each_frame() {
    let dir = encode_dir();
    let paths = png_frames(&dir);
    let cancel = AtomicBool::new(false);
    let mut shares = Vec::new();

    let outcome = encode_with_muxer(&job(&dir, &paths), srgb(), &cancel, Mp4Support::NoProgram, &mut |share| {
        shares.push(share);
    });

    assert!(matches!(outcome, EncodeOutcome::Gif { .. }), "{outcome:?}");
    assert_close(&shares, &[0.0, 1.0 / 3.0, 2.0 / 3.0, 1.0]);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_latest_frame_is_read_while_ffmpeg_runs() {
    let rows: [(&[u8], Option<usize>, Option<usize>); 5] = [
        (b"frame=1\nprogress=continue\nframe=9\n", Some(9), None),
        (
            b"frame=1\nprogress=continue\nframe=9\nprogress=end\n",
            Some(9),
            Some(9),
        ),
        (b"Unknown encoder 'libx264'\n", None, None),
        (b"", None, None),
        (b"frame=x\nprogress=end\n", None, None),
    ];
    for (text, latest, encoded) in rows {
        let shown = String::from_utf8_lossy(text);
        assert_eq!(latest_frame(text), latest, "{shown:?}");
        assert_eq!(encoded_frames(text), encoded, "{shown:?}");
    }
}

#[test]
fn the_status_of_ffmpeg_is_read_four_times_a_second() {
    let t0 = Instant::now();
    let mut tail = TailShare {
        total: 10,
        next: None,
    };
    let mut reads = 0;
    for (after, answer, expected) in [
        (0, Some("frame=2\n"), Some(0.2_f32)),
        (249, Some("frame=3\n"), None),
        (250, Some("frame=3\n"), Some(0.3)),
        (500, None, None),
        (750, Some(""), None),
        (1000, Some("frame=12\n"), Some(1.0)),
    ] {
        let share = tail.poll(t0 + Duration::from_millis(after), || {
            reads += 1;
            answer.map_or_else(
                || Err(io::Error::other("unreadable")),
                |text: &str| Ok(text.as_bytes().to_vec()),
            )
        });
        assert_eq!(share, expected, "{after} ms");
    }
    assert_eq!(reads, 5);
}

/// Neither encoder can read the second frame, with or without ffmpeg on the machine.
#[test]
fn a_failed_mp4_starts_the_bar_again_for_the_gif() {
    let dir = encode_dir();
    let paths = png_frames(&dir);
    std::fs::write(&paths[1], b"corrupt PNG").unwrap();
    let cancel = AtomicBool::new(false);
    let mut shares = Vec::new();

    let outcome = encode_with_muxer(&job(&dir, &paths), srgb(), &cancel, Mp4Support::Ready, &mut |share| {
        shares.push(share);
    });

    assert!(
        matches!(outcome, EncodeOutcome::FramesOnly { .. }),
        "{outcome:?}"
    );
    assert_close(&shares[..1], &[0.0]);
    assert_close(&shares[shares.len().saturating_sub(2)..], &[0.0, 1.0 / 3.0]);
    std::fs::remove_dir_all(&dir).unwrap();
}
