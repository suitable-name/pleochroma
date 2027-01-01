//! The host side of the light the GPU transport kernels lose to a crystal boundary solve.
//!
//! A transport kernel counts the lost solves of a path (`CRYSTAL_LOST`, `08e2_crystal_bounce.wgsl`)
//! and writes one word per tuple behind the XYZ triples of its output. The reduce kernels
//! (`reduce_xyz.wgsl`, `reduce_xyz_live.wgsl`) sum them into [`VALUES_PER_PIXEL`] values per pixel
//! behind the pixel sums, which [`record_tail`] turns into the [`FrameSolveReport`] the CPU
//! tracer fills too. Every value is a whole number below 2^24, so its `f32` form is exact.
//!
//! The counts saturate (3 failed solves per channel and path, 63 per channel and pixel of a chunk,
//! 7 paths with a non-finite incident wave per channel and pixel of a chunk): a large count is a lower
//! bound, while the pixels and channels named are exact.

use crate::{
    cast::f32_to_u32,
    optics::raytracer::{FieldSolveFailures, FrameSolveReport, NUM_CHANNELS, PixelSolveFailures},
};

/// Output values per ray tuple: the XYZ triple and, behind all triples, the lost word.
pub(super) const VALUES_PER_TUPLE: usize = 4;

/// Values per pixel of a reduce output's tail: the failed solves of channels 0..3 and of 4..7
/// (6 bits each), the channels with a non-finite incident wave (3 bits each), and the tuples
/// that lost light.
pub(super) const VALUES_PER_PIXEL: usize = 4;

/// The failures of one pixel's tail values; `None` for a pixel that lost nothing.
fn decode(values: [u32; VALUES_PER_PIXEL]) -> Option<PixelSolveFailures> {
    let [low, high, non_finite, samples] = values;
    if samples == 0 {
        return None;
    }
    let mut channels = FieldSolveFailures::NONE;
    for channel in 0..NUM_CHANNELS {
        let (word, field) = if channel < 4 {
            (low, channel)
        } else {
            (high, channel - 4)
        };
        for _ in 0..(word >> (6 * field)) & 63 {
            channels.record(channel);
        }
        for _ in 0..(non_finite >> (3 * channel)) & 7 {
            channels.record_non_finite_incident(channel);
        }
    }
    Some(PixelSolveFailures { samples, channels })
}

/// Records the tail of one chunk's reduce output in `report`; `pixel_of` names the frame pixel of
/// the chunk's pixel `i`.
pub(super) fn record_tail(
    report: &mut FrameSolveReport,
    tail: &[f32],
    pixel_of: impl Fn(usize) -> u32,
) {
    for (local, values) in tail.as_chunks::<VALUES_PER_PIXEL>().0.iter().enumerate() {
        if let Some(lost) = decode(values.map(f32_to_u32)) {
            report.add_pixel(pixel_of(local), lost);
        }
    }
}

/// Records a resident run's packed words (`resident_lost`, `reduce_xyz_resident.wgsl`), three per
/// frame pixel in frame order: the fields in the low 24 bits, the tuple count in the top bytes.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn record_packed(report: &mut FrameSolveReport, words: &[u32]) {
    for (pixel, packed) in (0u32..).zip(words.as_chunks::<3>().0) {
        let [low, high, non_finite] = packed.map(|word| word & 0x00ff_ffff);
        let [a, b, c] = packed.map(|word| word >> 24);
        if let Some(lost) = decode([low, high, non_finite, a | (b << 8) | (c << 16)]) {
            report.add_pixel(pixel, lost);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{FrameSolveReport, record_packed, record_tail};

    /// Fails if the packed resident words put a field or the split tuple count on another
    /// channel or pixel, or give a clean pixel an entry.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn the_resident_words_name_the_pixel_channel_and_count() {
        // Pixel 1: channel 1 63 failed, channel 5 2 failed, channel 7 3 non-finite, and
        // 0x030201 tuples split over the top bytes.
        let words = [0, 0, 0, 0x0100_0fc0, 0x0200_0080, 0x0360_0000];
        let mut report = FrameSolveReport::default();
        record_packed(&mut report, &words);
        assert_eq!(report.pixel_count(), 1);
        let pixel = report.pixel(1).expect("the second pixel lost light");
        assert_eq!(pixel.samples, 0x0003_0201);
        assert_eq!(pixel.channels.channel(1), 63);
        assert_eq!(pixel.channels.channel(5), 2);
        assert_eq!(pixel.channels.non_finite_incident_channel(7), 3);
    }

    /// Fails if a field of the pixel tail is read as another channel's or kind's, or if a
    /// clean pixel gets an entry.
    #[test]
    fn the_pixel_tail_names_the_pixel_channel_and_kind() {
        // Channel 1: 63 failed; channel 5: 2 failed; channel 7: 3 non-finite; 9 tuples.
        // 63 << 6, 2 << 6 and 3 << 21.
        let lossy = [4032.0, 128.0, 6_291_456.0, 9.0];
        let tail: Vec<f32> = [[0.0; 4], lossy].concat();
        let mut report = FrameSolveReport::default();
        record_tail(&mut report, &tail, |local| {
            40 + u32::try_from(local).expect("two pixels")
        });
        assert_eq!(report.pixel_count(), 1);
        let pixel = report.pixel(41).expect("the second pixel lost light");
        assert_eq!(pixel.samples, 9);
        let expected = [0, 63, 0, 0, 0, 2, 0, 0]
            .into_iter()
            .zip([0, 0, 0, 0, 0, 0, 0, 3]);
        for (channel, (failed, non_finite)) in expected.enumerate() {
            assert_eq!(pixel.channels.channel(channel), failed, "{channel}");
            assert_eq!(
                pixel.channels.non_finite_incident_channel(channel),
                non_finite,
                "{channel}"
            );
        }
    }
}
