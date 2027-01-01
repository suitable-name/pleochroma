//! Live export-progress thumbnail: [`ThumbSums`] box-downsamples the in-progress sums into a
//! small sRGB image, rate-limited so a fast export does not rebuild it on every batch.

use super::{round::rounded_u32, tonemap_png::tonemap_accumulation};
use glam::Vec3;
use pleochroma::color::ColorSpace;
use slint::{Rgba8Pixel, SharedPixelBuffer};
use std::time::{Duration, Instant};

/// Preview thumbnail's long edge in pixels: large enough to read the composition, small enough
/// that the downsample stays cheap. The pass visits every source pixel, so its cost follows the
/// export's resolution.
const PREVIEW_MAX_LONG_EDGE: u32 = 360;

/// Minimum time between preview regenerations, about two per second. Nobody can see a faster
/// change, and a 4K export ticks far more often than that.
const PREVIEW_MIN_INTERVAL: Duration = Duration::from_millis(500);

/// A source of "now" for [`PreviewThrottle`], so tests can script the instants.
/// Production uses [`SystemClock`].
pub(super) trait Clock {
    /// The current instant.
    fn now(&mut self) -> Instant;
}

/// The real wall clock: [`Instant::now`], what [`PreviewThrottle`] reads in production.
pub(super) struct SystemClock;

impl Clock for SystemClock {
    fn now(&mut self) -> Instant {
        Instant::now()
    }
}

/// Rate-limits preview regeneration for one whole export.
///
/// Generic over its clock so tests can use a fake. [`PreviewThrottle::new`] uses the wall clock.
pub(super) struct PreviewThrottle<C: Clock = SystemClock> {
    last: Option<Instant>,
    clock: C,
}

impl PreviewThrottle<SystemClock> {
    pub(super) const fn new() -> Self {
        Self {
            last: None,
            clock: SystemClock,
        }
    }
}

impl<C: Clock> PreviewThrottle<C> {
    /// Builds a throttle that reads `clock`. Test-only.
    #[cfg(test)]
    pub(super) const fn with_clock(clock: C) -> Self {
        Self { last: None, clock }
    }

    /// Runs pixel work only on a due tick, before its caller takes any frame snapshot.
    pub(super) fn on_due<T>(&mut self, generate: impl FnOnce() -> T) -> Option<T> {
        let now = self.clock.now();
        if self
            .last
            .is_some_and(|last| now.duration_since(last) < PREVIEW_MIN_INTERVAL)
        {
            return None;
        }
        self.last = Some(now);
        Some(generate())
    }
}

/// The sums of a picture folded into the pixels of its thumbnail, with no full-size copy.
///
/// # Combining the hybrid buffers
///
/// Each engine keeps its own buffer, and `run_export` sums them only at the end. The preview
/// adds one buffer after the other, so a mid-export thumbnail is not missing an engine's share.
///
/// # Normalising by samples actually done
///
/// Source pixels are sums, not averages. Normalisation happens in [`tonemap_accumulation`]
/// with `samples_done`. Using the export's target would make the preview nearly black for most
/// of the export.
///
/// # sRGB only
///
/// The thumbnail always uses the sRGB path, whatever the export's `ColorSpace`. Slint displays
/// sRGB bytes, and a preview cannot carry an ICC profile.
pub(in crate::bridge::export_thread) struct ThumbSums {
    /// The width and height of the picture.
    source: (usize, usize),
    /// The width and height of the thumbnail.
    size: (u32, u32),
    /// The thumbnail column of each source column. Recomputing it per pixel cost about 15 ms
    /// per preview at 4K.
    column: Vec<usize>,
    /// The source pixels of each thumbnail pixel.
    per_bucket: Vec<u32>,
    sum: Vec<Vec3>,
}

impl ThumbSums {
    /// An empty thumbnail of a `width` x `height` picture; it is never larger than that.
    #[must_use]
    pub fn new(width: u32, height: u32) -> Self {
        let long_edge = width.max(height).max(1);
        let scale = (f64::from(PREVIEW_MAX_LONG_EDGE) / f64::from(long_edge)).min(1.0);
        // `scale` is in (0, 1], so each rounded value is within 0..=width (or height).
        let size = (
            rounded_u32(f64::from(width) * scale).max(1),
            rounded_u32(f64::from(height) * scale).max(1),
        );
        let source = (width as usize, height as usize);
        let (columns, rows) = (size.0 as usize, size.1 as usize);
        // Source-to-bucket mapping by floored division. It covers every bucket because
        // `scale` never upsamples.
        let column: Vec<usize> = (0..source.0).map(|x| x * columns / source.0).collect();
        let mut across = vec![0_u32; columns];
        for &tx in &column {
            across[tx] += 1;
        }
        let mut down = vec![0_u32; rows];
        for y in 0..source.1 {
            down[y * rows / source.1] += 1;
        }
        let per_bucket = down
            .iter()
            .flat_map(|&high| across.iter().map(move |&wide| high * wide))
            .collect();
        Self {
            source,
            size,
            column,
            per_bucket,
            sum: vec![Vec3::ZERO; columns * rows],
        }
    }

    /// Adds one full-size buffer of `width * height` sums. A buffer of another length belongs
    /// to another picture and is left out.
    pub fn add(&mut self, sums: &[Vec3]) {
        let (width, height) = self.source;
        if sums.len() != width * height {
            tracing::error!(
                "a buffer of {} sums is not the {width}x{height} picture of the thumbnail",
                sums.len()
            );
            return;
        }
        if width == 0 {
            return;
        }
        let (columns, rows) = (self.size.0 as usize, self.size.1 as usize);
        for (y, line) in sums.chunks_exact(width).enumerate() {
            let start = (y * rows / height) * columns;
            for (&tx, value) in self.column.iter().zip(line) {
                self.sum[start + tx] += *value;
            }
        }
    }

    /// The thumbnail of `samples_done` samples, ready for the window thread.
    #[must_use]
    pub fn into_picture(self, samples_done: u32) -> SharedPixelBuffer<Rgba8Pixel> {
        let (width, height) = self.size;
        let mean: Vec<Vec3> = self
            .sum
            .iter()
            .zip(&self.per_bucket)
            .map(|(sum, count)| *sum / (*count).max(1) as f32)
            .collect();
        let rgba = tonemap_accumulation(
            width,
            height,
            samples_done.max(1),
            &mean,
            ColorSpace::Srgb,
        );
        let mut buffer = SharedPixelBuffer::<Rgba8Pixel>::new(width, height);
        // Reinterprets the RGBA8 bytes as `Rgba8Pixel` without copying.
        let dst = buffer.make_mut_slice();
        let src: &[Rgba8Pixel] = bytemuck::cast_slice(&rgba);
        dst.copy_from_slice(src);
        buffer
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The thumbnail of `buffers` added one after the other.
    fn picture(
        (width, height): (u32, u32),
        buffers: &[&[Vec3]],
        samples_done: u32,
    ) -> SharedPixelBuffer<Rgba8Pixel> {
        let mut thumb = ThumbSums::new(width, height);
        for buffer in buffers {
            thumb.add(buffer);
        }
        thumb.into_picture(samples_done)
    }

    /// The red, green and blue bytes of every pixel, alpha left out (the preview is opaque, so
    /// alpha says nothing about what was drawn).
    fn rgb_bytes(picture: &SharedPixelBuffer<Rgba8Pixel>) -> Vec<[u8; 3]> {
        picture
            .as_slice()
            .iter()
            .map(|px| [px.r, px.g, px.b])
            .collect()
    }

    #[test]
    fn a_thumbnail_of_two_buffers_is_the_thumbnail_of_their_sum() {
        let (width, height) = (720_u32, 4_u32);
        let pixels = width * height;
        let a: Vec<Vec3> = (0..pixels)
            .map(|i| Vec3::splat((i % 7) as f32 * 0.25))
            .collect();
        let b: Vec<Vec3> = (0..pixels)
            .map(|i| Vec3::splat((i % 5) as f32 * 0.5))
            .collect();
        let both: Vec<Vec3> = a.iter().zip(&b).map(|(x, y)| *x + *y).collect();
        let one_after_the_other = picture((width, height), &[&a, &b], 3);
        assert_eq!(
            (one_after_the_other.width(), one_after_the_other.height()),
            (360, 2)
        );
        assert_eq!(
            one_after_the_other.as_slice(),
            picture((width, height), &[&both], 3).as_slice()
        );
        assert_ne!(
            one_after_the_other.as_slice(),
            picture((width, height), &[&a], 3).as_slice()
        );
    }

    #[test]
    fn a_buffer_of_another_size_is_left_out() {
        let left_out = picture((4, 4), &[&[Vec3::ONE; 15]], 1);
        assert_eq!((left_out.width(), left_out.height()), (4, 4));
        assert!(rgb_bytes(&left_out).iter().all(|px| *px == [0, 0, 0]));
        assert!(left_out.as_slice().iter().all(|px| px.a == 255));

        let nothing = picture((0, 0), &[&[]], 0);
        assert_eq!((nothing.width(), nothing.height()), (1, 1));
        assert!(
            nothing
                .as_slice()
                .iter()
                .all(|px| (px.r, px.g, px.b, px.a) == (0, 0, 0, 255))
        );
    }

    /// A uniform accum buffer (every pixel identical) must downsample to a uniform
    /// thumbnail of the expected dimensions -- the simplest possible correctness check
    /// on the bucket mapping and averaging.
    #[test]
    fn a_thumbnail_of_a_uniform_buffer_is_uniform_and_correctly_sized() {
        let width = 37;
        let height = 21;
        let accum = vec![Vec3::new(1.0, 0.5, 0.25); (width * height) as usize];
        let gpu_accum = vec![Vec3::ZERO; accum.len()];

        let thumb = picture((width, height), &[&accum, &gpu_accum], 4);

        assert!(thumb.width() <= width && thumb.height() <= height);
        assert_eq!(
            thumb.as_slice().len(),
            (thumb.width() * thumb.height()) as usize
        );
        let first = thumb.as_slice()[0];
        for px in thumb.as_slice() {
            assert_eq!(
                *px, first,
                "a uniform source buffer must downsample uniformly"
            );
        }
    }

    /// Long-edge cap: an image already smaller than `PREVIEW_MAX_LONG_EDGE` must not be
    /// upsampled -- the preview is a downsample-only operation.
    #[test]
    fn a_thumbnail_never_upsamples_a_small_export() {
        let accum = vec![Vec3::ONE; 8 * 8];
        let gpu_accum = vec![Vec3::ZERO; accum.len()];
        let thumb = picture((8, 8), &[&accum, &gpu_accum], 1);
        assert_eq!((thumb.width(), thumb.height()), (8, 8));
    }

    /// The opaque black control: nothing in any lane is black RGB, and its alpha is 255, which
    /// is no contribution.
    #[test]
    fn a_thumbnail_of_empty_buffers_is_opaque_black() {
        let accum = vec![Vec3::ZERO; 4 * 4];
        let thumb = picture((4, 4), &[&accum, &accum], 1);
        assert!(rgb_bytes(&thumb).iter().all(|px| *px == [0, 0, 0]));
        assert!(thumb.as_slice().iter().all(|px| px.a == 255));
    }

    /// The GPU's contribution must not be dropped: a red-only `gpu_accum` over an empty CPU
    /// `accum` gives red pixels, their RGB different from the opaque black control.
    ///
    /// The buffers hold CIE XYZ and the tone curve runs on luminance (Y), so the red is the XYZ
    /// of the sRGB red primary (an X-only value has no luminance and is black).
    #[test]
    fn a_thumbnail_includes_the_gpu_buffers_contribution() {
        let accum = vec![Vec3::ZERO; 4 * 4];
        let gpu_accum = vec![Vec3::new(0.4124, 0.2126, 0.0193) * 8.0; accum.len()];
        let control = picture((4, 4), &[&accum, &accum], 1);
        let rgba = picture((4, 4), &[&accum, &gpu_accum], 1);
        assert_ne!(
            rgb_bytes(&rgba),
            rgb_bytes(&control),
            "the lane changed the picture"
        );
        assert!(
            rgb_bytes(&rgba)
                .iter()
                .all(|px| px[0] > px[1] && px[0] > px[2])
        );
    }

    /// The remote lane's sums must not be dropped either: a blue-only
    /// `remote_accum` gives blue pixels, not the opaque black control. The blue is the XYZ of the
    /// sRGB blue primary (the buffers hold XYZ and the tone curve runs on luminance).
    #[test]
    fn a_thumbnail_includes_the_remote_buffers_contribution() {
        let accum = vec![Vec3::ZERO; 4 * 4];
        let remote_accum = vec![Vec3::new(0.1805, 0.0722, 0.9505) * 4.0; accum.len()];
        let control = picture((4, 4), &[&accum, &accum], 1);
        let rgba = picture((4, 4), &[&accum, &accum, &remote_accum], 1);
        assert_ne!(
            rgb_bytes(&rgba),
            rgb_bytes(&control),
            "the lane changed the picture"
        );
        assert!(
            rgb_bytes(&rgba)
                .iter()
                .all(|px| px[2] > px[0] && px[2] > px[1])
        );
    }

    /// A render without a card shows what one with an untouched card buffer shows.
    #[test]
    fn a_thumbnail_without_a_card_is_that_of_an_empty_card() {
        let accum: Vec<Vec3> = (0..37 * 21).map(|i| Vec3::splat(i as f32 * 0.01)).collect();
        let zeros = vec![Vec3::ZERO; accum.len()];
        assert_eq!(
            picture((37, 21), &[&accum], 4).as_slice(),
            picture((37, 21), &[&accum, &zeros], 4).as_slice()
        );
    }

    /// A [`Clock`] that returns a fixed sequence of instants, one per call.
    struct FakeClock {
        times: std::vec::IntoIter<Instant>,
    }

    impl FakeClock {
        fn new(times: Vec<Instant>) -> Self {
            Self {
                times: times.into_iter(),
            }
        }
    }

    impl Clock for FakeClock {
        fn now(&mut self) -> Instant {
            self.times
                .next()
                .expect("FakeClock ran out of scheduled instants")
        }
    }

    /// The first call emits, a call before `PREVIEW_MIN_INTERVAL` is withheld, and a call after
    /// it emits again.
    #[test]
    fn preview_throttle_emits_first_then_withholds_until_the_interval_elapses() {
        let base = Instant::now();
        let mut throttle = PreviewThrottle::with_clock(FakeClock::new(vec![
            base,
            base + PREVIEW_MIN_INTERVAL / 2,
            base + PREVIEW_MIN_INTERVAL + Duration::from_millis(1),
        ]));

        assert!(
            throttle.on_due(|| ()).is_some(),
            "the first call must always produce a preview"
        );
        assert!(
            throttle.on_due(|| ()).is_none(),
            "a call made before the interval elapses must be rate-limited"
        );
        assert!(
            throttle.on_due(|| ()).is_some(),
            "a call made after the interval elapses must emit again"
        );
    }
}
