//! How the videos are recorded.

use pleochroma_cut::harness_privacy::PRIVATE_ON_SCREEN;
use std::path::PathBuf;
use uiprobe::recording::RecorderOptions;

/// How many frames in a row may show the picture of a window that does not change.
///
/// The first frame of every recorder call, timers, animations and input always render.
/// Only a result a worker posts during a still hold can appear late, by at most 6 frames (0.2 s at 30 fps).
const STILL_REUSE_FRAMES: u32 = 6;

/// How a tutorial or a design video is recorded.
#[must_use]
pub fn recorder_options(
    fps: u32,
    output: PathBuf,
    encode_size: Option<(u32, u32)>,
) -> RecorderOptions {
    RecorderOptions {
        fps,
        output,
        encode_size,
        forbidden_texts: vec![PRIVATE_ON_SCREEN.to_owned()],
        still_reuse_frames: STILL_REUSE_FRAMES,
        ..RecorderOptions::default()
    }
}
