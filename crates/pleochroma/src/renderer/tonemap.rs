//! Parallel batched CIE XYZ -> sRGB tone-mapping.
//!
//! `xyz_to_srgb_gamma` is costly and a full frame is tone-mapped on every progressive redraw,
//! so the conversion runs on parallel slice chunks rather than on one thread. The calling
//! thread takes part ([`crate::share_out`]).
//!
//! Each output pixel is a pure function of one input pixel (there is no stencil, unlike the
//! A-Trous denoiser), so flat contiguous slice chunks give bit-identical output for any
//! chunking or thread count.
//!
//! The scale applied to each XYZ value before tone-mapping is a parameter of
//! [`tonemap_to_rgba_with_threads`].
//!
//! A live view converts a frame many times a second, so [`tonemap_to_rgba_into`] and
//! [`tonemap_to_rgba_with_threads_into`] write into a buffer the caller keeps (or straight
//! into a display surface); the `Vec`-returning forms are thin wrappers around them.
//!
//! # The export's final 8-bit conversion
//!
//! [`tonemap_accumulation`] (float sum -> RGBA8 for an export's color space) lives here so the
//! viewer's still export and tilt video and a server's "final picture only" request share one
//! code path: the same float sum gives byte-identical PNGs in both.

pub mod live_cpu_budget;

use crate::{
    color::{ColorSpace, HighlightRule, ToneMap, highlight_rule},
    optics::raytracer::xyz_to_srgb_gamma,
    share_out::share_out,
};
use glam::Vec3;

/// Resolves a `--threads`-style argument to an actual thread count (`0` meaning "let
/// the OS decide").
///
/// Shared by the tone-mapper and the A-Trous denoiser, so both agree on what "auto" means.
///
/// `wasm32-unknown-unknown` has no OS threads (`std::thread::Scope::spawn` panics there), so
/// this always returns `1`. It is a separate `cfg`-gated `const fn` because the native body
/// calls `std::thread::available_parallelism`, which is not const.
#[cfg(target_arch = "wasm32")]
#[must_use]
pub const fn effective_thread_count(_threads: usize) -> usize {
    1
}

/// Resolves a `--threads`-style argument to an actual thread count.
///
/// `0` ("let the OS decide") becomes the OS's available parallelism (falling back to 8); any
/// other value is returned as given. The result depends on the argument and the machine only: a
/// caller that must leave cores to another stage passes its share.
#[cfg(not(target_arch = "wasm32"))]
#[must_use]
pub fn effective_thread_count(threads: usize) -> usize {
    if threads == 0 {
        std::thread::available_parallelism().map_or(8, std::num::NonZero::get)
    } else {
        threads
    }
}

/// Fewest pixels a scoped tone-map thread is given; a buffer that fits in one chunk of this
/// size is converted inline. Each pixel is a pure function of its own input, so the chunking
/// never changes the output.
const MIN_PIXELS_PER_CHUNK: usize = 4096;

/// Pixels per scoped thread when `pixels` are split across `threads` (0 counts as 1): an even
/// split, but never fewer than [`MIN_PIXELS_PER_CHUNK`]. A result of at least `pixels` means
/// "run inline, spawn nothing".
pub(crate) const fn pixels_per_chunk(pixels: usize, threads: usize) -> usize {
    let threads = if threads == 0 { 1 } else { threads };
    let even = pixels.div_ceil(threads);
    if even > MIN_PIXELS_PER_CHUNK {
        even
    } else {
        MIN_PIXELS_PER_CHUNK
    }
}

/// Tone-maps one pixel (`xyz` first multiplied by `scale`) to sRGB RGBA8.
///
/// The per-pixel step every sRGB function in this module runs; the adaptive-sampling error
/// metric calls it too, so it judges noise on exactly what the picture shows.
#[must_use]
pub fn tonemap_pixel(xyz: Vec3, scale: f32) -> [u8; 4] {
    xyz_to_srgb_gamma(xyz * scale)
}

/// [`tonemap_pixel`] before the 8-bit rounding: sRGB channels transfer-encoded in `0..=1`.
///
/// The adaptive-sampling error metric uses it, so noise below one display step still counts.
#[must_use]
pub fn tonemap_pixel_unquantized(xyz: Vec3, scale: f32) -> [f32; 3] {
    tonemap_pixel_unquantized_under(xyz, scale, highlight_rule())
}

/// [`tonemap_pixel_unquantized`] under an explicit highlight rule instead of the process-wide
/// one, so a caller (and a test) can fix the rule it judges by.
#[must_use]
pub fn tonemap_pixel_unquantized_under(xyz: Vec3, scale: f32, rule: HighlightRule) -> [f32; 3] {
    ColorSpace::Srgb.encode_unquantized_with(
        xyz * scale,
        ToneMap::AcesFilmic { exposure: 1.0 },
        rule,
    )
}

/// Tone-maps one contiguous slice of `colors` (each value first multiplied by `scale`)
/// into the corresponding `dst` byte slice. `dst` must be exactly `colors.len() * 4`
/// bytes. Pure function of its inputs -- no cross-pixel state -- which is what makes
/// chunked parallelisation in [`tonemap_to_rgba_with_threads`] bit-identical regardless
/// of chunk boundaries or thread count.
fn tonemap_chunk(colors: &[Vec3], dst: &mut [u8], scale: f32) {
    debug_assert_eq!(dst.len(), colors.len() * 4);
    for (i, xyz) in colors.iter().enumerate() {
        let rgba = tonemap_pixel(*xyz, scale);
        let p = i * 4;
        dst[p] = rgba[0];
        dst[p + 1] = rgba[1];
        dst[p + 2] = rgba[2];
        dst[p + 3] = rgba[3];
    }
}

/// Tone-maps `colors` into the caller's `out` buffer, allocating nothing.
///
/// Each value is scaled by `scale` first. `min(colors.len(), out.len() / 4)` pixels are
/// converted into the leading bytes of `out`; any bytes beyond that are left untouched,
/// so a caller that sizes `out` as `colors.len() * 4` converts everything. Parallelised
/// across up to `threads` threads, the calling one among them (`threads == 0` auto-detects,
/// see [`effective_thread_count`]).
///
/// Because [`tonemap_chunk`] is a pure per-pixel function with no cross-pixel
/// dependency, the output is bit-identical for any `threads >= 1`, including thread
/// counts that do not evenly divide the pixel count and thread counts that exceed it.
pub fn tonemap_to_rgba_with_threads_into(
    colors: &[Vec3],
    scale: f32,
    threads: usize,
    out: &mut [u8],
) {
    let pixels = colors.len().min(out.len() / 4);
    let colors = &colors[..pixels];
    let out = &mut out[..pixels * 4];
    if colors.is_empty() {
        return;
    }

    let num_threads = effective_thread_count(threads).max(1);
    let chunk_len = pixels_per_chunk(pixels, num_threads);

    // One chunk (small image, or `threads == 1`) runs on the calling thread alone.
    share_out(
        colors
            .chunks(chunk_len)
            .zip(out.chunks_mut(chunk_len * 4))
            .collect(),
        |(colors, bytes)| tonemap_chunk(colors, bytes, scale),
    );
}

/// Same as [`tonemap_to_rgba_with_threads_into`] with the OS-decided ("auto") thread count.
///
/// The allocation-free entry point for a caller that reuses its byte buffer (or writes
/// straight into a display surface) every frame.
pub fn tonemap_to_rgba_into(colors: &[Vec3], scale: f32, out: &mut [u8]) {
    tonemap_to_rgba_with_threads_into(colors, scale, 0, out);
}

/// Tone-maps `colors` into a fresh `colors.len() * 4`-byte RGBA buffer.
///
/// [`tonemap_to_rgba_with_threads_into`] into a new allocation; see it for the scale,
/// threading and bit-identity contract.
#[must_use]
pub fn tonemap_to_rgba_with_threads(colors: &[Vec3], scale: f32, threads: usize) -> Vec<u8> {
    let mut out = vec![0u8; colors.len() * 4];
    tonemap_to_rgba_with_threads_into(colors, scale, threads, &mut out);
    out
}

/// Same as [`tonemap_to_rgba_with_threads`] with the OS-decided ("auto") thread count.
///
/// The usual entry point for a fresh buffer. The explicit-thread-count form is for tests and
/// callers that manage their own thread budget.
#[must_use]
pub fn tonemap_to_rgba(colors: &[Vec3], scale: f32) -> Vec<u8> {
    tonemap_to_rgba_with_threads(colors, scale, 0)
}

/// [`tonemap_chunk`]'s twin for any non-`Srgb` [`ColorSpace`]: `ColorSpace::encode` with
/// `ToneMap::AcesFilmic { exposure: 1.0 }`, which reproduces `xyz_to_srgb_gamma`'s
/// gamut compression and tone curve exactly, so only the primaries and transfer curve
/// change -- never exposure or tone-curve shape. Pure per pixel, like [`tonemap_chunk`].
fn tonemap_chunk_in(colors: &[Vec3], dst: &mut [u8], scale: f32, color_space: ColorSpace) {
    debug_assert_eq!(dst.len(), colors.len() * 4);
    for (i, xyz) in colors.iter().enumerate() {
        let rgba = color_space.encode(*xyz * scale, ToneMap::AcesFilmic { exposure: 1.0 });
        dst[i * 4..i * 4 + 4].copy_from_slice(&rgba);
    }
}

/// Tone-maps `colors` (each scaled by `scale`) into `color_space` via
/// [`tonemap_chunk_in`], parallelised exactly like [`tonemap_to_rgba_with_threads`].
///
/// (`threads == 0` auto-detects). Bit-identical for any thread count.
#[must_use]
pub fn tonemap_wide_gamut_with_threads(
    colors: &[Vec3],
    scale: f32,
    color_space: ColorSpace,
    threads: usize,
) -> Vec<u8> {
    let mut out = vec![0u8; colors.len() * 4];
    if colors.is_empty() {
        return out;
    }
    let num_threads = effective_thread_count(threads).max(1);
    let chunk_len = pixels_per_chunk(colors.len(), num_threads);
    share_out(
        colors
            .chunks(chunk_len)
            .zip(out.chunks_mut(chunk_len * 4))
            .collect(),
        |(colors, bytes)| tonemap_chunk_in(colors, bytes, scale, color_space),
    );
    out
}

/// Tone-maps a finished accumulation buffer to RGBA8 for `color_space`.
///
/// `accum` is summed XYZ radiance of `samples_per_pixel` samples per pixel,
/// `width * height` long. This is the export's one final 8-bit conversion (see the
/// module doc comment). `ColorSpace::Srgb` takes [`tonemap_to_rgba`] (the live viewport's own
/// `xyz_to_srgb_gamma` path, so an sRGB export matches the screen); every other space
/// takes [`tonemap_wide_gamut_with_threads`].
///
/// `samples_per_pixel == 0`, or an `accum` that is not `width * height` long, gives a black
/// frame of `width * height` pixels (empty when that product overflows `usize`), the same
/// as the live frame path for a frame with no samples.
#[must_use]
pub fn tonemap_accumulation(
    width: u32,
    height: u32,
    samples_per_pixel: u32,
    accum: &[Vec3],
    color_space: ColorSpace,
) -> Vec<u8> {
    let pixels = (width as usize).checked_mul(height as usize);
    let (colors, inv_samples) = if samples_per_pixel != 0 && pixels == Some(accum.len()) {
        (
            std::borrow::Cow::Borrowed(accum),
            1.0 / samples_per_pixel as f32,
        )
    } else {
        (
            std::borrow::Cow::Owned(vec![Vec3::ZERO; pixels.unwrap_or(0)]),
            1.0,
        )
    };
    if color_space == ColorSpace::Srgb {
        tonemap_to_rgba(&colors, inv_samples)
    } else {
        tonemap_wide_gamut_with_threads(&colors, inv_samples, color_space, 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Deterministic test-only xorshift32 PRNG, a copy of the one in `renderer::denoise`'s tests.
    struct Xorshift32(u32);
    impl Xorshift32 {
        const fn new(seed: u32) -> Self {
            Self(if seed == 0 { 0xdead_beef } else { seed })
        }
        const fn next_u32(&mut self) -> u32 {
            let mut x = self.0;
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            self.0 = x;
            x
        }
        /// A value in `0..=1`, narrowed to `f32` (the color precision) through `glam`'s own
        /// `as_vec2`, so no lossy cast is written out here.
        fn next_f32(&mut self) -> f32 {
            let unit = f64::from(self.next_u32()) / f64::from(u32::MAX);
            glam::DVec2::new(unit, 0.0).as_vec2().x
        }
    }

    /// Irregular pixel count (doesn't divide evenly across most thread counts) with a
    /// wide dynamic range, including some out-of-gamut and near-zero values, so the
    /// tone-mapping/gamut-mapping edge cases actually get exercised rather than
    /// degenerating to a uniform buffer.
    fn irregular_colors(len: usize, seed: u32) -> Vec<Vec3> {
        let mut rng = Xorshift32::new(seed);
        (0..len)
            .map(|_| {
                Vec3::new(
                    rng.next_f32() * 4.0,
                    rng.next_f32() * 4.0,
                    rng.next_f32() * 4.0,
                )
            })
            .collect()
    }

    /// The test generator narrows through `glam`: its draws stay in `0..=1` and reach both
    /// ends of the range's neighbourhood, so `irregular_colors` keeps its dynamic range.
    #[test]
    fn the_test_generator_draws_stay_in_the_unit_interval() {
        let mut rng = Xorshift32::new(0x1234_5678);
        let draws: Vec<f32> = (0..4096).map(|_| rng.next_f32()).collect();
        assert!(draws.iter().all(|d| (0.0..=1.0).contains(d)));
        assert!(draws.iter().any(|d| *d < 0.05) && draws.iter().any(|d| *d > 0.95));
    }

    #[test]
    fn a_refused_helper_changes_no_result() {
        let colors: Vec<Vec3> = (0..20_000)
            .map(|i| Vec3::splat(i as f32 / 20_000.0))
            .collect();
        let run = || {
            (
                tonemap_to_rgba_with_threads(&colors, 0.5, 4),
                tonemap_wide_gamut_with_threads(&colors, 0.5, ColorSpace::DisplayP3, 4),
            )
        };
        let expected = run();
        let refused = crate::share_out::refuse_helpers(0);
        assert_eq!(run(), expected);
        assert_eq!(refused.refused(), 2);
    }

    #[test]
    fn tonemap_is_thread_count_invariant() {
        let colors = irregular_colors(10_007, 0x1234_5678);
        let scale = 0.37;

        let reference = tonemap_to_rgba_with_threads(&colors, scale, 1);
        for threads in [2usize, 3, 8, 16, 200] {
            let out = tonemap_to_rgba_with_threads(&colors, scale, threads);
            assert_eq!(out, reference, "threads={threads}");
        }

        let auto = tonemap_to_rgba(&colors, scale);
        assert_eq!(auto, reference, "auto thread count");
    }

    #[test]
    fn matches_the_single_threaded_reference_loop() {
        let colors = irregular_colors(2_503, 0xabcd_ef01);
        let scale = 1.0;

        let parallel = tonemap_to_rgba(&colors, scale);

        let mut expected = vec![0u8; colors.len() * 4];
        for (i, xyz) in colors.iter().enumerate() {
            let rgba = xyz_to_srgb_gamma(*xyz * scale);
            expected[i * 4] = rgba[0];
            expected[i * 4 + 1] = rgba[1];
            expected[i * 4 + 2] = rgba[2];
            expected[i * 4 + 3] = rgba[3];
        }

        assert_eq!(parallel, expected);
    }

    #[test]
    fn empty_input_does_not_panic() {
        let colors: Vec<Vec3> = Vec::new();
        assert_eq!(tonemap_to_rgba(&colors, 1.0), Vec::<u8>::new());
    }

    /// Zero samples per pixel, or an accumulation of the wrong length, is a black frame of the
    /// stated size in every color space, never NaN-derived pixels.
    ///
    /// Every byte is opaque black, in Display P3 too. Fails
    /// when either path of either space gives a colored or transparent fallback.
    #[test]
    fn tonemap_accumulation_degenerate_input_is_a_black_frame() {
        let accum = [Vec3::splat(4.0); 6];
        for color_space in [ColorSpace::Srgb, ColorSpace::DisplayP3] {
            let no_samples = tonemap_accumulation(3, 2, 0, &accum, color_space);
            let wrong_length = tonemap_accumulation(3, 2, 4, &accum[..5], color_space);
            for frame in [no_samples, wrong_length] {
                assert_eq!(frame.len(), 6 * 4, "{color_space:?}");
                assert_eq!(
                    frame.as_chunks::<4>().0,
                    [[0, 0, 0, 255]; 6],
                    "{color_space:?}"
                );
            }
            // The same buffer with its samples counted is bright, not the fallback.
            let bright = tonemap_accumulation(3, 2, 4, &accum, color_space);
            assert!(
                bright
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .all(|&[r, g, b, a]| r > 0 && g > 0 && b > 0 && a == 255),
                "{color_space:?}: {bright:?}"
            );
        }
    }

    /// A buffer is never split into chunks under the minimum chunk size, so a small frame
    /// spawns no thread (a chunk of at least `pixels` runs inline), and a large one gets at
    /// most one chunk per thread. Also the helper `frame_denoise` uses.
    #[test]
    fn small_buffers_run_inline_and_chunks_keep_the_minimum_size() {
        for threads in [0usize, 1, 2, 24, 32, 200] {
            for pixels in [1usize, 100, MIN_PIXELS_PER_CHUNK] {
                assert!(
                    pixels_per_chunk(pixels, threads) >= pixels,
                    "{pixels} pixels on {threads} threads must run inline"
                );
            }
            let chunk = pixels_per_chunk(10 * MIN_PIXELS_PER_CHUNK, threads);
            assert!(chunk >= MIN_PIXELS_PER_CHUNK, "threads={threads}");
            assert!(
                (10 * MIN_PIXELS_PER_CHUNK).div_ceil(chunk) <= threads.max(1),
                "threads={threads}"
            );
        }
        // 4097 pixels on 32 threads is two chunks of the minimum size, not 32 tiny ones.
        assert_eq!(
            pixels_per_chunk(MIN_PIXELS_PER_CHUNK + 1, 32),
            MIN_PIXELS_PER_CHUNK
        );
    }

    #[test]
    fn single_pixel_does_not_panic() {
        let colors = vec![Vec3::new(0.5, 0.5, 0.5)];
        let out = tonemap_to_rgba_with_threads(&colors, 1.0, 8);
        assert_eq!(out.len(), 4);
    }

    /// Writing into a caller-provided buffer gives exactly the bytes the allocating form
    /// returns, for every thread count, and a reused (dirty) buffer is fully overwritten.
    #[test]
    fn into_variant_matches_the_allocating_form() {
        let colors = irregular_colors(3_001, 0x5a5a_1234);
        let scale = 0.61;
        let expected = tonemap_to_rgba_with_threads(&colors, scale, 1);

        let mut reused = vec![0xAB_u8; colors.len() * 4];
        for threads in [1usize, 2, 7, 64] {
            reused.fill(0xAB);
            tonemap_to_rgba_with_threads_into(&colors, scale, threads, &mut reused);
            assert_eq!(reused, expected, "threads={threads}");
        }

        reused.fill(0xAB);
        tonemap_to_rgba_into(&colors, scale, &mut reused);
        assert_eq!(reused, expected, "auto thread count");
    }

    /// A mismatched buffer is handled without a panic: only the pixels that fit are
    /// converted and the rest of `out` is left as it was.
    #[test]
    fn into_variant_converts_only_what_fits() {
        let colors = irregular_colors(10, 0x0102_0304);
        let full = tonemap_to_rgba(&colors, 1.0);

        let mut short = vec![0xCD_u8; 4 * 6 + 3];
        tonemap_to_rgba_into(&colors, 1.0, &mut short);
        assert_eq!(short[..24], full[..24]);
        assert_eq!(short[24..], [0xCD; 3]);

        let mut long = vec![0xCD_u8; 4 * 12];
        tonemap_to_rgba_into(&colors, 1.0, &mut long);
        assert_eq!(long[..40], full[..]);
        assert_eq!(long[40..], [0xCD; 8]);
    }

    /// Serial, unrefactored reference of [`tonemap_accumulation`]: the baseline of the
    /// byte-identity pins below.
    fn pre_move_export_tonemap(
        samples_per_pixel: u32,
        accum: &[Vec3],
        color_space: ColorSpace,
    ) -> Vec<u8> {
        let inv_samples = 1.0 / samples_per_pixel as f32;
        let mut out = vec![0u8; accum.len() * 4];
        for (i, xyz) in accum.iter().enumerate() {
            let rgba = if color_space == ColorSpace::Srgb {
                xyz_to_srgb_gamma(*xyz * inv_samples)
            } else {
                color_space.encode(*xyz * inv_samples, ToneMap::AcesFilmic { exposure: 1.0 })
            };
            out[i * 4..i * 4 + 4].copy_from_slice(&rgba);
        }
        out
    }

    /// FNV-1a 64 over `bytes` -- a dependency-free fingerprint for the pin below.
    fn fnv1a64(bytes: &[u8]) -> u64 {
        bytes.iter().fold(crate::fnv::FNV1A_OFFSET, |hash, &b| {
            (hash ^ u64::from(b)).wrapping_mul(crate::fnv::FNV1A_PRIME)
        })
    }

    const EVERY_COLOR_SPACE: [ColorSpace; 4] = [
        ColorSpace::Srgb,
        ColorSpace::DisplayP3,
        ColorSpace::Rec2020,
        ColorSpace::AcesCg,
    ];

    /// [`tonemap_accumulation`] matches [`pre_move_export_tonemap`] for every color space, on a
    /// buffer big enough to be split across threads.
    #[test]
    fn tonemap_accumulation_matches_the_pre_move_export_code() {
        let (width, height) = (97_u32, 61_u32);
        let accum = irregular_colors((width * height) as usize, 0x0bad_cafe);
        for color_space in EVERY_COLOR_SPACE {
            assert_eq!(
                tonemap_accumulation(width, height, 37, &accum, color_space),
                pre_move_export_tonemap(37, &accum, color_space),
                "{color_space:?}"
            );
            for threads in [1_usize, 3, 16] {
                assert_eq!(
                    tonemap_wide_gamut_with_threads(&accum, 1.0 / 37.0, color_space, threads),
                    tonemap_wide_gamut_with_threads(&accum, 1.0 / 37.0, color_space, 1),
                    "{color_space:?} threads={threads}"
                );
            }
        }
    }

    /// Pins the output bytes of a small fixed buffer per color space, so a change to the shared
    /// tone curve (which would silently change every export and final picture) fails here first.
    /// The hashes are those of [`pre_move_export_tonemap`].
    #[test]
    fn tonemap_accumulation_output_is_pinned() {
        // Pinned with the sRGB encode's final 8-bit quantisation at round-to-nearest and the
        // exact gamut walk (`gamut::project_to_gamut_bounded`).
        const PINNED: [(ColorSpace, u64); 4] = [
            (ColorSpace::Srgb, 0x5dbf_cf4c_40d1_e876),
            (ColorSpace::DisplayP3, 0xb1f3_9121_50b0_fb5b),
            (ColorSpace::Rec2020, 0x7a77_a795_e391_16e5),
            (ColorSpace::AcesCg, 0xcae3_4b44_248c_244d),
        ];
        let (width, height) = (8_u32, 5_u32);
        let accum = irregular_colors((width * height) as usize, 0x1357_9bdf);
        let actual = PINNED.map(|(color_space, _)| {
            let before = fnv1a64(&pre_move_export_tonemap(16, &accum, color_space));
            let after = fnv1a64(&tonemap_accumulation(
                width,
                height,
                16,
                &accum,
                color_space,
            ));
            assert_eq!(before, after, "{color_space:?}");
            (color_space, after)
        });
        assert_eq!(actual, PINNED, "actual hashes: {actual:#x?}");
    }
}
