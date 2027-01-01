//! The times of the pictures of a GIF.

use super::{super::gif::gif_shots, super::gif::GifShot, *};

#[test]
fn a_gif_lasts_as_long_as_the_section_says_at_every_frame_rate() {
    for fps in [1_u32, 24, 25, 30, 50, 60, 120] {
        for total in [3_usize, 181, 1801] {
            let row = format!("{total} frames at {fps}");
            let shots = gif_shots(total, fps);
            let sum: u64 = shots.iter().map(|shot| u64::from(shot.hundredths)).sum();
            let length = (total as u64 * 100 + u64::from(fps) / 2) / u64::from(fps);
            assert_eq!(sum, length, "{row}");
            assert!(shots.windows(2).all(|pair| pair[0].frame <= pair[1].frame), "{row}");
            assert_eq!(shots.last().map(|shot| shot.frame), Some(total - 1), "{row}");
            if fps <= 50 {
                assert_eq!(shots.len(), total, "{row}");
            } else {
                assert!(shots.iter().all(|shot| shot.hundredths >= 2), "{row}");
            }
        }
    }
    let shots = gif_shots(181, 60);
    assert_eq!(shots.len(), 151);
    assert_eq!(shots.iter().map(|shot| shot.hundredths).sum::<u32>(), 302);
}

/// `gif_shots` as `(frame, hundredths)`.
fn shot_list(total: usize, fps: u32) -> Vec<(usize, u32)> {
    gif_shots(total, fps)
        .into_iter()
        .map(|GifShot { frame, hundredths }| (frame, hundredths))
        .collect()
}

#[test]
fn the_first_delays_and_the_smallest_clips_are_exact() {
    assert_eq!(
        shot_list(6, 30),
        [(0, 3), (1, 4), (2, 3), (3, 3), (4, 4), (5, 3)]
    );
    assert_eq!(shot_list(3, 60), [(0, 2), (2, 3)]);
    assert_eq!(shot_list(3, 120), [(2, 3)]);
    assert_eq!(shot_list(1, 120), [(0, 2)]);
    assert_eq!(shot_list(1, 30), [(0, 3)]);
    assert_eq!(shot_list(0, 30), [] as [(usize, u32); 0]);
    assert_eq!(shot_list(2, 0), [(0, 100), (1, 100)]);

    let below = shot_list(100, 49);
    assert!(below.iter().map(|shot| shot.0).eq(0..100), "{below:?}");
    assert!(below.iter().all(|shot| shot.1 == 2 || shot.1 == 3), "{below:?}");
    assert_eq!(below.iter().map(|shot| shot.1).sum::<u32>(), 204);
    let at_limit = shot_list(100, 50);
    assert_eq!(at_limit.len(), 100);
    assert!(at_limit.iter().all(|shot| shot.1 == 2), "{at_limit:?}");
    let above = shot_list(100, 51);
    assert_eq!(above.len(), 98);
    assert!(above.iter().all(|shot| shot.1 == 2), "{above:?}");
    assert_eq!(above.last(), Some(&(99, 2)));
}

#[test]
fn the_written_gif_has_the_planned_times_and_repeats() {
    let dir = encode_dir();
    let paths = png_frames(&dir);
    let fast = EncodeJob {
        fps: 60,
        out_name: "fast",
        ..job(&dir, &paths)
    };
    let slow: &[((u32, u32), u8)] = &[((30, 1), 1), ((40, 1), 2), ((30, 1), 3)];
    let quick: &[((u32, u32), u8)] = &[((20, 1), 1), ((30, 1), 3)];
    for (clip, expected) in [(job(&dir, &paths), slow), (fast, quick)] {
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
        let shown: Vec<_> = gif_pictures(&path)
            .into_iter()
            .map(|(delay, pixel)| (delay, pixel[0]))
            .collect();
        assert_eq!(shown, expected);
        let bytes = std::fs::read(&path).unwrap();
        assert!(bytes.windows(11).any(|window| window == b"NETSCAPE2.0"));
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_bar_of_a_gif_counts_frames_and_ends_full() {
    let third = 1.0 / 3.0;
    for (fps, expected) in [
        (30, &[0.0, third, 2.0 * third, 1.0][..]),
        (60, &[0.0, third, 1.0]),
    ] {
        let dir = encode_dir();
        let paths = png_frames(&dir);
        let clip = EncodeJob {
            fps,
            ..job(&dir, &paths)
        };
        let mut shares: Vec<f32> = Vec::new();
        encode_with_muxer(
            &clip,
            srgb(),
            &AtomicBool::new(false),
            Mp4Support::NoProgram,
            &mut |share| shares.push(share),
        );
        assert_eq!(shares.len(), expected.len(), "{shares:?}");
        for (share, wanted) in shares.iter().zip(expected) {
            assert!((share - wanted).abs() < 0.001, "{shares:?}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
