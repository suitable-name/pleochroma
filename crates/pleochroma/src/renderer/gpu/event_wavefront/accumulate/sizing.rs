//! Chunk sizing and the commit of a finished pass for the event wavefront accumulation loop.

#[cfg(test)]
use crate::geometry::tool::GPU_MAX_TOOL_PRIMITIVES;
use glam::Vec3;

use crate::{
    geometry::tool::ToolPrimitive,
    renderer::{buffers::EwHit, gpu::event_wavefront::EwError},
};

/// Target wall-clock duration for one dispatch-to-drain cycle, in milliseconds.
#[cfg(target_arch = "wasm32")]
pub const TARGET_CHUNK_MS: f64 = 30.0;
#[cfg(not(target_arch = "wasm32"))]
pub const TARGET_CHUNK_MS: f64 = 150.0;

/// Default output-buffer budget for a single dispatch, in bytes.
pub const CHUNK_BUDGET_BYTES: usize = 64 * 1024 * 1024;

/// Output bytes of the smallest chunk the timing may ask for (64 KiB), as in the frame engine.
pub const MIN_CHUNK_BYTES: usize = 64 * 1024;

/// Ray tuples of the smallest chunk the timing may ask for: [`MIN_CHUNK_BYTES`] of output at
/// one XYZ triplet (twelve bytes) a tuple.
///
/// A chunk pays a fixed cost whatever its size: its dispatches, the submission and one
/// readback, which a browser resolves a frame or more later. Where that cost alone reaches
/// [`TARGET_CHUNK_MS`], the estimate of a small chunk is nearly all overhead and asks for a
/// smaller chunk still. Without this floor the chunks end at one pixel and a frame does not
/// finish.
pub const MIN_CHUNK_TUPLES: usize = MIN_CHUNK_BYTES / (3 * size_of::<f32>());

/// Tuples the very first dispatch uses before an EMA measurement exists.
pub const FIRST_DISPATCH_MAX_TUPLES: usize = 1_000_000;

/// Smoothing factor for exponential moving average of chunk duration.
pub const CHUNK_TIMING_EMA_ALPHA: f64 = 0.3;

/// Memory footprint per ray across the core, chan, hit and `out_xyz` buffers (the XYZ triple
/// and the lost-light word).
pub const BYTES_PER_RAY: usize = 128 + 288 + size_of::<EwHit>() + 16;

/// Maximum workgroups per compute dimension supported on WebGPU baseline.
pub const MAX_WORKGROUPS_PER_DIMENSION: usize = 65_535;

/// Workgroup thread size.
pub const WORKGROUP_SIZE: usize = 64;

/// The most rays one chunk can hold on a device with storage bindings limited to
/// `max_storage_binding` bytes.
///
/// The `ray_chan` binding (288 bytes per ray) must fit one binding and one dispatch addresses
/// `MAX_WORKGROUPS_PER_DIMENSION` workgroups of `WORKGROUP_SIZE`.
#[must_use]
pub fn max_rays_per_chunk(max_storage_binding: u64) -> usize {
    max_rays_in_limits(
        max_storage_binding,
        u32::try_from(MAX_WORKGROUPS_PER_DIMENSION).unwrap_or(u32::MAX),
    )
}

pub(super) fn max_rays_in_limits(max_storage_binding: u64, max_workgroups: u32) -> usize {
    use super::EwKernel;
    use crate::renderer::buffers::{EwRayChan, EwRayCore};

    let bytes = max_storage_binding.min(isize::MAX as u64);
    let channel_rays = bytes / size_of::<EwRayChan>() as u64;
    let core_rays =
        (bytes / size_of::<EwRayCore>() as u64).saturating_sub(EwKernel::FLAG_RECORDS as u64);
    let workgroups = u64::from(max_workgroups).min(MAX_WORKGROUPS_PER_DIMENSION as u64);
    usize::try_from(
        channel_rays
            .min(core_rays)
            .min(workgroups * WORKGROUP_SIZE as u64),
    )
    .expect("one dispatch fits the host word size")
}

#[cfg(test)]
#[test]
fn event_chunk_capacity_accounts_for_every_ray_binding_and_dispatch_record() {
    for groups in [1u32, 2, 65_535] {
        for rays in [1u64, 2, 63, 64, 65, 4097] {
            let allocation = ((rays + 18) * 128)
                .max(rays * 288)
                .max(rays * 240)
                .max(rays * 16);
            for bytes in [allocation - 1, allocation, allocation + 1] {
                let cap = max_rays_in_limits(bytes, groups);
                let fits = |rays: u128| {
                    let bytes = u128::from(bytes);
                    (rays + 18) * 128 <= bytes
                        && rays * 288 <= bytes
                        && rays * 240 <= bytes
                        && rays * 16 <= bytes
                        && rays <= u128::from(groups) * 64
                };
                assert!(cap == 0 || fits(cap as u128));
                assert!(!fits(cap as u128 + 1));
                let requested = u32::try_from(rays).expect("fixture size");
                let whole = chunk_pixels_with_ray_limit(usize::MAX, requested, 1, cap);
                assert_eq!(whole, usize::from(fits(u128::from(rays))));
            }
        }
    }
}

/// Refuses a sample count that one pixel's rays cannot fit in a chunk: the chunk is at least one
/// pixel, so `spp` rays must fit [`max_rays_per_chunk`].
///
/// # Errors
///
/// [`EwError::InvalidBufferSize`] with the ray limit as `expected` and `spp` as `actual`.
#[cfg(test)]
pub fn check_samples_per_pixel(spp: u32, max_storage_binding: u64) -> Result<(), EwError> {
    check_samples_with_ray_limit(spp, max_rays_per_chunk(max_storage_binding))
}

pub(super) const fn check_samples_with_ray_limit(spp: u32, limit: usize) -> Result<(), EwError> {
    if spp as usize > limit {
        return Err(EwError::InvalidBufferSize {
            expected: limit,
            actual: spp as usize,
        });
    }
    Ok(())
}

/// Computes the pixel count for a single chunk within a given byte budget and device limits.
#[must_use]
pub fn chunk_pixels_for(
    budget_bytes: usize,
    spp: u32,
    num_pixels: usize,
    max_storage_binding: u64,
) -> usize {
    chunk_pixels_with_ray_limit(
        budget_bytes,
        spp,
        num_pixels,
        max_rays_per_chunk(max_storage_binding),
    )
}

pub(super) fn chunk_pixels_with_ray_limit(
    budget_bytes: usize,
    spp: u32,
    num_pixels: usize,
    ray_limit: usize,
) -> usize {
    if spp == 0 {
        return num_pixels;
    }
    let spp = spp as usize;
    let soft_pixels = (budget_bytes / BYTES_PER_RAY / spp).max(1);
    soft_pixels.min(ray_limit / spp).min(num_pixels)
}

/// The tool count of a stone as the shader's `num_tools`.
pub(super) fn tool_count_u32(tools: &[ToolPrimitive]) -> u32 {
    u32::try_from(tools.len()).expect("a stone's tool count is bounded by GPU_MAX_TOOL_PRIMITIVES")
}

/// Refuses a stone with more tools than the kernels trace (the same limit the megakernel route
/// declines at, `renderer::gpu_backend::scene_routes_to_gpu_with_tools`).
///
/// # Errors
///
/// [`EwError::TooManyTools`] beyond [`GPU_MAX_TOOL_PRIMITIVES`].
#[cfg(test)]
pub const fn check_tool_limit(tools: &[ToolPrimitive]) -> Result<(), EwError> {
    if tools.len() > GPU_MAX_TOOL_PRIMITIVES {
        return Err(EwError::TooManyTools {
            tools: tools.len(),
            limit: GPU_MAX_TOOL_PRIMITIVES,
        });
    }
    Ok(())
}

/// One finished chunk of a pass: its first pixel and its per-pixel XYZ triplets (three floats
/// per pixel), as the readback returned them.
pub(super) type PassChunk = (usize, Vec<f32>);

/// The finished chunks of one pass over a frame: each chunk starts where the previous one ended,
/// and the chunks are added to the caller's buffer only once every one has finished
/// ([`Self::commit`]).
///
/// The pass loop drives this by hand instead of handing a closure to a generic runner: the future
/// of an `AsyncFnMut` closure cannot be proven `Send` for the browser build (a higher-ranked
/// lifetime error), a plain loop in the async fn can.
#[derive(Default)]
pub(super) struct PassChunks {
    chunks: Vec<PassChunk>,
    next_pixel: usize,
}

impl PassChunks {
    /// The first pixel of the next chunk; the pass is done when it reaches the frame's pixel count.
    pub(super) const fn next_pixel(&self) -> usize {
        self.next_pixel
    }

    /// Keeps the chunk `(pixels, triplets)` that started at [`Self::next_pixel`].
    ///
    /// # Errors
    ///
    /// [`EwError::InvalidBufferSize`] if the chunk has no pixels, runs past the frame's
    /// `total_pixels`, or its triplets are not three floats per pixel; nothing is kept then.
    pub(super) fn push(
        &mut self,
        total_pixels: usize,
        (pixels, triplets): (usize, Vec<f32>),
    ) -> Result<(), EwError> {
        let (sums, remainder) = triplets.as_chunks::<3>();
        if pixels == 0
            || pixels > total_pixels - self.next_pixel
            || sums.len() != pixels
            || !remainder.is_empty()
        {
            return Err(EwError::InvalidBufferSize {
                expected: pixels,
                actual: sums.len(),
            });
        }
        let read_pixels = sums.len();
        self.chunks.push((self.next_pixel, triplets));
        self.next_pixel += read_pixels;
        Ok(())
    }

    /// Adds every chunk to `accum` and returns the number of pixels the pass covered.
    pub(super) fn commit(self, accum: &mut [Vec3]) -> usize {
        commit_pass(accum, &self.chunks);
        self.next_pixel
    }
}

/// Adds a completed pass to the caller's accumulator: every chunk's triplets, pixel by pixel,
/// from the chunk's first pixel on.
///
/// The chunks are kept as they were read back and added only here, so a pass needs no
/// full-frame buffer of its own and an error in a later chunk leaves `accum` untouched.
fn commit_pass(accum: &mut [Vec3], chunks: &[PassChunk]) {
    for (pixel_offset, chunk) in chunks {
        for (sum, triplet) in accum[*pixel_offset..]
            .iter_mut()
            .zip(chunk.as_chunks::<3>().0)
        {
            *sum += Vec3::new(triplet[0], triplet[1], triplet[2]);
        }
    }
}

/// Adds a completed live pass to the caller's two accumulators: `pass_sum[i]` and `pass_half[i]`
/// belong to the frame pixel `pixels[i]`.
///
/// The one place a live pass writes the caller's buffers, called only after every chunk has
/// finished, so an error in a later chunk leaves both buffers as they were. It cannot fail.
pub(super) fn commit_live_pass(
    (sum, half_b): (&mut [Vec3], &mut [Vec3]),
    pixels: &[u32],
    (pass_sum, pass_half): (&[Vec3], &[Vec3]),
) {
    for ((&pixel, add_sum), add_half) in pixels.iter().zip(pass_sum).zip(pass_half) {
        sum[pixel as usize] += *add_sum;
        half_b[pixel as usize] += *add_half;
    }
}

/// Sizing for the next chunk from EMA timing and budget constraints.
///
/// With a measurement the chunk aims at [`TARGET_CHUNK_MS`], between [`MIN_CHUNK_TUPLES`]
/// worth of pixels (the floor) and `byte_budget_pixels` (the ceiling), and never more than
/// `num_pixels`. The byte budget wins where it is smaller than the floor.
#[must_use]
pub fn next_chunk_pixels(
    ema_ns_per_tuple: Option<f64>,
    byte_budget_pixels: usize,
    spp: u32,
    num_pixels: usize,
) -> usize {
    let spp_usize = (spp as usize).max(1);
    let Some(ns_per_tuple) = ema_ns_per_tuple.filter(|v| *v > 0.0) else {
        let first_dispatch_pixels = (FIRST_DISPATCH_MAX_TUPLES / spp_usize).max(1);
        return byte_budget_pixels
            .min(first_dispatch_pixels)
            .min(num_pixels)
            .max(1);
    };
    let target_tuples = (TARGET_CHUNK_MS * 1.0e6 / ns_per_tuple).max(1.0);
    // `target_tuples` >= 1.0; truncated to a non-negative usize.
    let target_pixels =
        crate::cast::f64_to_usize((target_tuples / spp_usize as f64).floor()).max(1);
    let min_pixels = (MIN_CHUNK_TUPLES / spp_usize)
        .max(1)
        .min(byte_budget_pixels)
        .min(num_pixels);
    target_pixels
        .clamp(min_pixels, byte_budget_pixels)
        .min(num_pixels)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The value chunk `first_pixel / 2` of the three-chunk test pass returns, per component.
    fn chunk_value(first_pixel: usize) -> f32 {
        match first_pixel {
            0 => 0.5,
            2 => 1.5,
            _ => 2.5,
        }
    }

    /// A pass of three chunks of two pixels whose second chunk fails
    /// returns that error and leaves the caller's buffer as it was (no first rows one pass
    /// ahead); a pass whose chunks all finish adds every chunk's triplets. A per-chunk add
    /// would change `accum` before the failure and fail the first half.
    #[test]
    fn a_failed_chunk_leaves_the_callers_buffer_untouched() {
        let start = Vec3::new(1.0, 2.0, 3.0);
        let mut accum = vec![start; 6];
        let mut calls = 0;
        let mut chunks = PassChunks::default();
        let result = loop {
            if chunks.next_pixel() >= accum.len() {
                break Ok(chunks.commit(&mut accum));
            }
            calls += 1;
            if calls == 2 {
                break Err(EwError::ChunkTimeout);
            }
            let first_pixel = chunks.next_pixel();
            if let Err(error) = chunks.push(6, (2, vec![chunk_value(first_pixel); 6])) {
                break Err(error);
            }
        };
        assert!(matches!(result, Err(EwError::ChunkTimeout)));
        assert_eq!(calls, 2, "the pass stops at the failed chunk");
        assert_eq!(accum, vec![start; 6]);

        let mut chunks = PassChunks::default();
        while chunks.next_pixel() < accum.len() {
            let first_pixel = chunks.next_pixel();
            chunks
                .push(6, (2, vec![chunk_value(first_pixel); 6]))
                .expect("a whole chunk");
        }
        assert_eq!(chunks.commit(&mut accum), 6);
        let sum = |value: f32| start + Vec3::splat(value);
        let expected = [sum(0.5), sum(0.5), sum(1.5), sum(1.5), sum(2.5), sum(2.5)];
        assert_eq!(accum, expected);
    }

    #[test]
    fn short_event_readback_never_commits_or_reports_completed_pixels() {
        let start = Vec3::splat(1.0);
        let mut accum = vec![start; 4];
        let mut chunks = PassChunks::default();
        let result = loop {
            if chunks.next_pixel() >= accum.len() {
                break Ok(chunks.commit(&mut accum));
            }
            let read_pixels = if chunks.next_pixel() == 0 { 2 } else { 1 };
            if let Err(error) = chunks.push(4, (2, vec![2.0; 3 * read_pixels])) {
                break Err(error);
            }
        };
        assert!(matches!(
            result,
            Err(EwError::InvalidBufferSize {
                expected: 2,
                actual: 1
            })
        ));
        assert_eq!(accum, vec![start; 4]);
    }

    /// The live commit adds the pass's sums and odd-sample sums to the listed pixels of
    /// both caller buffers and to no other pixel; a pass that fails before the commit (nothing
    /// is called) leaves both as they were.
    #[test]
    fn a_live_commit_adds_to_both_buffers_at_the_live_pixels_only() {
        let start = Vec3::new(1.0, 2.0, 3.0);
        let (mut sum, mut half_b) = (vec![start; 5], vec![start; 5]);
        let (pass_sum, pass_half) = (
            [Vec3::splat(0.5), Vec3::splat(1.5)],
            [Vec3::ONE, Vec3::NEG_ONE],
        );
        commit_live_pass((&mut sum, &mut half_b), &[3, 1], (&pass_sum, &pass_half));
        assert_eq!(sum[3], start + Vec3::splat(0.5));
        assert_eq!(sum[1], start + Vec3::splat(1.5));
        assert_eq!(half_b[3], start + Vec3::ONE);
        assert_eq!(half_b[1], start + Vec3::NEG_ONE);
        for pixel in [0, 2, 4] {
            assert_eq!((sum[pixel], half_b[pixel]), (start, start));
        }
    }

    /// One pixel's rays must fit one chunk: a sample count above the ray limit is refused
    /// before any buffer is sized for it.
    #[test]
    fn samples_per_pixel_above_the_ray_limit_are_refused() {
        // A 128 MiB binding holds 466 033 rays of 288 bytes.
        let binding = 128 * 1024 * 1024;
        assert_eq!(max_rays_per_chunk(binding), 466_033);
        assert!(check_samples_per_pixel(466_033, binding).is_ok());
        assert!(matches!(
            check_samples_per_pixel(466_034, binding),
            Err(EwError::InvalidBufferSize {
                expected: 466_033,
                actual: 466_034
            })
        ));
        // A large binding is capped by what one dispatch addresses.
        assert_eq!(
            max_rays_per_chunk(u64::MAX / 2),
            MAX_WORKGROUPS_PER_DIMENSION * WORKGROUP_SIZE
        );
        let binding = 128 * (super::super::EwKernel::FLAG_RECORDS as u64 + 1);
        assert!(check_samples_per_pixel(1, binding).is_ok());
        assert!(check_samples_per_pixel(1, binding - 1).is_err());
    }

    /// After a first dispatch of the first-dispatch cap timed out (the failure hook the
    /// renderer's `note_chunk_failure` uses), the next chunk is smaller than that cap instead of
    /// the same size again. Holds for the native and the wasm target time.
    #[test]
    fn the_chunk_after_a_first_chunk_timeout_is_smaller_than_the_one_that_timed_out() {
        use super::super::clock::{FIRST_CHUNK_DEADLINE_MS, ema_after_failure};

        let first = next_chunk_pixels(None, usize::MAX, 1, usize::MAX);
        assert_eq!(first, FIRST_DISPATCH_MAX_TUPLES);
        // The first chunk ran the ten-second first deadline without finishing.
        let ema = ema_after_failure(
            None,
            &EwError::ChunkTimeout,
            FIRST_CHUNK_DEADLINE_MS * 1.0e6,
            first,
        );
        assert!(ema.is_some(), "a timeout must leave an estimate");
        let next = next_chunk_pixels(ema, usize::MAX, 1, usize::MAX);
        assert!(
            (1..first).contains(&next),
            "the next chunk is {next} pixels"
        );
        // Another error leaves no estimate: the cap would repeat.
        let lost = EwError::DeviceLost("lost".to_owned());
        let unchanged = ema_after_failure(None, &lost, FIRST_CHUNK_DEADLINE_MS * 1.0e6, first);
        assert_eq!(
            next_chunk_pixels(unchanged, usize::MAX, 1, usize::MAX),
            first
        );
    }
}
