//! The MP4 that the real ffmpeg makes, where this machine has one.

use pleochroma_net::atomic_write::is_stage_name;

use super::{super::status::latest_frame, *};
use crate::gui::child_process::console_command;

/// Whether an ffmpeg with the H.264 encoder answers; `test` is reported as skipped if not.
fn real_ffmpeg(test: &str) -> bool {
    let ready = mp4_support() == Mp4Support::Ready;
    if !ready {
        pleochroma_cut_test_support::skip::report(test, "no ffmpeg with libx264 on PATH");
    }
    ready
}

/// The path of the video that `clip` makes, which must be an MP4 of the frames' size.
fn mp4_of(clip: &EncodeJob<'_>, shares: &mut Vec<f32>) -> PathBuf {
    let cancel = AtomicBool::new(false);
    let outcome = encode(clip, &cancel, mp4_support, &mut |share| shares.push(share));
    let EncodeOutcome::Mp4 {
        path,
        reduced_to: None,
    } = outcome
    else {
        panic!("expected an MP4: {outcome:?}");
    };
    path
}

#[test]
fn a_small_mp4_carries_its_tags_and_its_colors() {
    const COLOR: [u8; 3] = [200, 30, 60];
    if !real_ffmpeg("a_small_mp4_carries_its_tags_and_its_colors") {
        return;
    }
    for (space, tags, scaler) in [
        (ColorSpace::Srgb, "bt709/bt709/iec61966-2-1", "bt709"),
        (ColorSpace::DisplayP3, "bt709/smpte432/iec61966-2-1", "bt709"),
        (ColorSpace::Rec2020, "bt2020nc/bt2020/bt2020-10", "bt2020"),
    ] {
        let dir = encode_dir();
        let paths: Vec<PathBuf> = (1..=3)
            .map(|index| {
                let path = dir.join(format!("frame_{index}.png"));
                let pixel = image::Rgba([COLOR[0], COLOR[1], COLOR[2], 255]);
                image::RgbaImage::from_pixel(64, 64, pixel)
                    .save(&path)
                    .unwrap();
                path
            })
            .collect();
        let clip = EncodeJob {
            size: (64, 64),
            color_space: space,
            ..job(&dir, &paths)
        };
        let video = mp4_of(&clip, &mut Vec::new());

        let told = console_command("ffmpeg")
            .args(["-hide_banner", "-i"])
            .arg(&video)
            .output()
            .unwrap();
        let told = String::from_utf8_lossy(&told.stderr);
        assert!(
            told.contains(&format!("yuv420p(tv, {tags}")),
            "{space:?}: {told}"
        );

        let filter = format!("scale=in_color_matrix={scaler}:in_range=tv,format=rgb24");
        let decoded = console_command("ffmpeg")
            .args(["-hide_banner", "-i"])
            .arg(&video)
            .args(["-vf", &filter, "-frames:v", "1", "-f", "rawvideo", "pipe:1"])
            .output()
            .unwrap()
            .stdout;
        assert_eq!(decoded.len(), 64 * 64 * 3, "{space:?}");
        let middle = &decoded[(32 * 64 + 32) * 3..][..3];
        for (channel, wanted) in middle.iter().zip(COLOR) {
            assert!(channel.abs_diff(wanted) <= 5, "{space:?}: {middle:?}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

#[test]
fn a_real_encoder_makes_every_frame() {
    if !real_ffmpeg("a_real_encoder_makes_every_frame") {
        return;
    }
    let dir = encode_dir();
    let three = png_frames(&dir);
    let paths: Vec<PathBuf> = [0, 1, 2, 2, 0]
        .into_iter()
        .map(|index| three[index].clone())
        .collect();
    let long = "x".repeat(200);
    let clip = EncodeJob {
        out_name: &long,
        ..job(&dir, &paths)
    };
    let mut shares = Vec::new();
    let video = mp4_of(&clip, &mut shares);
    assert!(video.to_string_lossy().encode_utf16().count() <= 259);
    assert_eq!(shares.first(), Some(&0.0), "{shares:?}");
    assert_eq!(shares.last(), Some(&1.0), "{shares:?}");

    let counted = console_command("ffmpeg")
        .args(["-hide_banner", "-nostats", "-progress", "pipe:2", "-i"])
        .arg(&video)
        .args(["-map", "0:v", "-f", "null", "-"])
        .output()
        .unwrap();
    assert_eq!(latest_frame(&counted.stderr), Some(5));
    for entry in std::fs::read_dir(&dir).unwrap() {
        let name = entry.unwrap().file_name();
        assert!(!is_stage_name(&name.to_string_lossy()), "{name:?}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}
