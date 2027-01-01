use super::*;
use crate::bridge::{remote::live_lane::LiveLane, sample_cursor::LiveEpoch};
use glam::Vec3;
use pleochroma_net::{
    messages::{FrameHeader, PreviewHeader, StreamEvent},
    radiance,
};
use std::{sync::Arc, time::Instant};

/// The color bytes (R, G, B) of an RGBA picture; the alpha byte is opaque either way.
fn color_channels(rgba: &[u8]) -> Vec<u8> {
    rgba.as_chunks::<4>()
        .0
        .iter()
        .flat_map(|pixel| [pixel[0], pixel[1], pixel[2]])
        .collect()
}

fn every_pixel_is_opaque(rgba: &[u8]) -> bool {
    rgba.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 255)
}

/// Every color byte of the picture is lit. Alpha alone never satisfies this.
fn is_lit(rgba: &[u8]) -> bool {
    color_channels(rgba).iter().all(|&byte| byte != 0)
}

fn snapshot(width: u32, height: u32, samples_done: u32, radiance: f32) -> PreviewSnapshot {
    PreviewSnapshot {
        width,
        height,
        samples_done,
        buffer: vec![Vec3::splat(radiance); (width * height) as usize],
        lost: pleochroma_net::messages::LostLight::NONE,
    }
}

/// A valid preview is shown scaled to the frame's size, as a picture of
/// its own, before any sample-bearing frame exists.
#[test]
fn a_valid_preview_scales_to_the_frame() {
    let rgba = preview_rgba(&snapshot(2, 2, 4, 4.0), 8, 6).expect("a valid preview");
    assert_eq!(rgba.len(), 8 * 6 * 4);
    assert!(every_pixel_is_opaque(&rgba));
    assert!(is_lit(&rgba), "a lit preview has color in every pixel");
}

/// A live epoch of 4 x 4 pixels with its first chunk in flight, and that chunk's accumulator,
/// into which the preview events arrive.
struct LivePreview {
    epoch: Arc<LiveEpoch>,
    accumulator: Arc<Mutex<Accumulator>>,
}

impl LivePreview {
    fn new() -> Self {
        let epoch = Arc::new(LiveEpoch::new(4, 4, 64).for_scene(3));
        let mut lane = LiveLane::new(Arc::clone(&epoch), false);
        let chunk = lane.next_chunk(1, Instant::now()).expect("a first chunk");
        chunk.start();
        Self {
            epoch,
            accumulator: chunk.accumulator,
        }
    }

    /// A 2 x 2 `PREVIEW` of 4 samples, every pixel the sum `radiance`.
    fn deliver(&self, radiance_sum: f32) {
        let bytes = radiance::encode(&[Vec3::splat(radiance_sum); 4]);
        let header = PreviewHeader::for_payload(1, 2, 2, 4, &bytes);
        self.accumulator
            .lock()
            .expect("not poisoned")
            .apply(&StreamEvent::Preview(header), Some(&bytes))
            .expect("the preview applies");
    }

    fn picture(&self) -> Vec<u8> {
        preview_picture(&self.epoch, &self.accumulator)
            .expect("the preview is shown before any sample")
            .as_bytes()
            .to_vec()
    }

    fn assert_nothing_committed(&self, when: &str) {
        assert_eq!(self.epoch.remote_done(), 0, "{when}: the epoch's credit");
        let held = self.accumulator.lock().expect("not poisoned");
        let summed = held.buffer().iter().any(|sum| *sum != Vec3::ZERO);
        let samples = held.samples_done();
        drop(held);
        assert_eq!(samples, 0, "{when}: the chunk's samples");
        assert!(!summed, "{when}: a preview is never summed");
    }
}

/// The lit preview and a preview with black RGB under an unchanged opaque
/// alpha are told apart by their color bytes, through the real preview event, and neither one
/// commits a sample. An "any byte is nonzero" check would pass the black picture on its
/// alpha; this fails when the preview loses its radiance, or when a preview credits work.
#[test]
fn preview_color_is_checked_apart_from_alpha_and_commits_no_samples() {
    let live = LivePreview::new();
    live.assert_nothing_committed("before delivery");

    live.deliver(4.0);
    let lit = live.picture();
    assert!(every_pixel_is_opaque(&lit));
    assert!(is_lit(&lit), "the control is lit in R, G and B");
    live.assert_nothing_committed("after the lit preview");

    live.deliver(0.0);
    let black = live.picture();
    assert!(every_pixel_is_opaque(&black), "alpha stays 255");
    assert!(
        color_channels(&black).iter().all(|&byte| byte == 0),
        "black radiance is black in R, G and B"
    );
    assert!(!is_lit(&black), "the color check must fail on this picture");
    live.assert_nothing_committed("after the black preview");

    // The credit counter does move for a sample-bearing frame: the checks above are not vacuous.
    let bytes = radiance::encode(&[Vec3::splat(1.0); 16]);
    let header = FrameHeader::for_payload_sized(1, 0, 1, (4, 4), &bytes);
    live.accumulator
        .lock()
        .expect("not poisoned")
        .apply(&StreamEvent::Frame(header), Some(&bytes))
        .expect("the frame applies");
    assert_eq!(live.epoch.remote_done(), 1);
    assert!(
        !preview_may_show(live.epoch.remote_done()),
        "once a sample is accepted the preview no longer shows"
    );
}

/// The scaled picture repeats each source pixel: column `x * 2 / width`, row `y * 2 / height`.
#[test]
fn the_scaled_preview_repeats_each_source_pixel() {
    let buffer = vec![
        Vec3::new(1.0, 0.0, 0.0),
        Vec3::new(0.0, 1.0, 0.0),
        Vec3::new(0.0, 0.0, 1.0),
        Vec3::ONE,
    ];
    let small = tonemap_running_average(2, 2, 1, &buffer);
    let preview = PreviewSnapshot {
        width: 2,
        height: 2,
        samples_done: 1,
        buffer,
        lost: pleochroma_net::messages::LostLight::NONE,
    };
    for (width, height) in [(5_usize, 3_usize), (2, 2), (3, 5)] {
        let scaled = preview_rgba(
            &preview,
            u32::try_from(width).expect("small"),
            u32::try_from(height).expect("small"),
        )
        .expect("a valid preview");
        assert_eq!(scaled.len(), width * height * 4);
        for y in 0..height {
            for x in 0..width {
                let from = (y * 2 / height * 2 + x * 2 / width) * 4;
                let to = (y * width + x) * 4;
                assert_eq!(
                    scaled[to..to + 4],
                    small[from..from + 4],
                    "{width}x{height} at {x},{y}"
                );
            }
        }
    }
}

/// Previews that cannot be shown honestly show nothing: no samples
/// (black passed off as an image), a buffer of the wrong length, a preview larger than the
/// frame, and an empty one.
#[test]
fn a_malformed_or_sampleless_preview_is_not_shown() {
    assert!(
        preview_rgba(&snapshot(2, 2, 0, 4.0), 8, 8).is_none(),
        "no samples"
    );
    let mut short = snapshot(2, 2, 4, 4.0);
    short.buffer.pop();
    assert!(
        preview_rgba(&short, 8, 8).is_none(),
        "buffer shorter than width * height"
    );
    assert!(
        preview_rgba(&snapshot(16, 16, 4, 4.0), 8, 8).is_none(),
        "larger than the frame"
    );
    assert!(
        preview_rgba(&snapshot(0, 2, 4, 4.0), 8, 8).is_none(),
        "empty"
    );
}

/// A preview never replaces a sample-bearing frame.
#[test]
fn a_preview_shows_only_before_the_first_accepted_sample() {
    assert!(preview_may_show(0));
    assert!(!preview_may_show(1));
}
