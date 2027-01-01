//! Denoise + tone-map one displayed frame: a raw accumulation-buffer running sum plus its
//! first-hit guide buffers in, a displayable RGBA byte buffer out.
//!
//! Denoise and tone-map one displayed frame: running sum and first-hit guides in, RGBA bytes out.
//!
//! This is the viewer's live-view pipeline (average, À-Trous denoise, tone-map). The GUI
//! re-exports it, and a coordinator that streams finished 8-bit frames gets the same picture
//! from the same merged sum. Guides come from [`crate::renderer::guide_pass`], the denoiser
//! from [`crate::renderer::denoise`] and the tone curve from [`crate::renderer::tonemap`].
//! The test `denoised_output_is_pinned_to_the_pre_move_gui_code` pins the output bytes.
//!
//! CPU only (the denoiser and tone-mapper split their work over helper threads and the calling
//! one): no `GpuBackend` turn is needed.

use crate::{
    renderer::{
        denoise::{AtrousDenoiser, AtrousParams, GBuffers},
        frame_scene::frame_pixel_count,
        tonemap::{effective_thread_count, pixels_per_chunk, tonemap_to_rgba_with_threads_into},
    },
    share_out::share_out,
};
use glam::Vec3;
use std::sync::atomic::{AtomicBool, Ordering};

/// Denoises and tone-maps one frame into a fresh `width * height * 4` RGBA byte buffer.
///
/// [`denoise_and_tonemap_frame_into`] into a new allocation; see it for what is computed
/// and what the caller must uphold.
pub fn denoise_and_tonemap_frame(
    frame: FirstHitSnapshot<'_>,
    scratch: &mut DenoiseScratch<'_>,
) -> Vec<u8> {
    let bytes = frame_pixel_count(frame.width, frame.height)
        .checked_mul(4)
        .unwrap_or(0);
    let mut rgba = vec![0u8; bytes];
    denoise_and_tonemap_frame_into(frame, scratch, &mut rgba);
    rgba
}

/// Denoises and tone-maps one frame into the caller's `width * height * 4` RGBA buffer.
///
/// Runs the À-Trous denoiser over the running average of `frame.accum_buffer`, then
/// tone-maps the result. The denoiser never reads the raw sum back into the estimator:
/// filtered output fed into progressive accumulation would bias it. A frame with no
/// samples yet (`current_sample_count == 0`) is black.
///
/// `scratch` and `rgba` are caller-owned and written in place, so steady-state use does no
/// per-frame heap allocation. `rgba` should hold exactly `width * height * 4` bytes; see
/// [`tonemap_to_rgba_into`](crate::renderer::tonemap::tonemap_to_rgba_into) for what a
/// mismatched length converts.
///
/// Denoising is nonlinear: call this once, on the whole merged sum, never per source.
/// The guide buffers depend only on pose and geometry, so they may come from traced
/// samples (the GUI's local loop) or from [`crate::renderer::guide_pass`]'s prepass (a
/// remote-sourced or coordinator-merged image) with the same result for the same guides.
pub fn denoise_and_tonemap_frame_into(
    frame: FirstHitSnapshot<'_>,
    scratch: &mut DenoiseScratch<'_>,
    rgba: &mut [u8],
) {
    denoise_and_tonemap_frame_with_params_into(frame, scratch, &AtrousParams::default(), rgba);
}

/// [`denoise_and_tonemap_frame_into`] with caller-chosen filter parameters.
///
/// The GUI's display thread lowers `num_passes` while the camera orbits (strides 1, 2, 4
/// instead of 1 to 16): a frame replaced within a fraction of a second does not need the
/// widest passes. With `AtrousParams::default()` the output is byte-identical to
/// [`denoise_and_tonemap_frame_into`].
pub fn denoise_and_tonemap_frame_with_params_into(
    frame: FirstHitSnapshot<'_>,
    scratch: &mut DenoiseScratch<'_>,
    params: &AtrousParams,
    rgba: &mut [u8],
) {
    let _ = denoise_and_tonemap_frame_with_params_into_cancellable(
        frame,
        scratch,
        params,
        rgba,
        &AtomicBool::new(false),
    );
}

/// Denoises and tone-maps a frame, stopping when it becomes obsolete.
///
/// Returns `false` on cancellation; scratch and RGBA output may then be partial and
/// must not be displayed. The flag must not be cleared during this call. With an
/// unset flag, results match [`denoise_and_tonemap_frame_with_params_into`] exactly.
#[must_use]
pub fn denoise_and_tonemap_frame_with_params_into_cancellable(
    frame: FirstHitSnapshot<'_>,
    scratch: &mut DenoiseScratch<'_>,
    params: &AtrousParams,
    rgba: &mut [u8],
    cancel: &AtomicBool,
) -> bool {
    denoise_and_tonemap_frame_with_params_threads_into_cancellable(
        frame, scratch, params, 0, rgba, cancel,
    )
}

/// [`denoise_and_tonemap_frame_with_params_into_cancellable`] on `threads` worker threads
/// (`0` means the machine's count, the convention of
/// [`effective_thread_count`](crate::renderer::tonemap::effective_thread_count)).
///
/// A live view that must leave cores to the tracer passes its share here; the denoiser and the
/// tone-mapper both use exactly that count. The picture is bit-identical for every count.
#[must_use]
pub fn denoise_and_tonemap_frame_with_params_threads_into_cancellable(
    frame: FirstHitSnapshot<'_>,
    scratch: &mut DenoiseScratch<'_>,
    params: &AtrousParams,
    threads: usize,
    rgba: &mut [u8],
    cancel: &AtomicBool,
) -> bool {
    if cancel.load(Ordering::Relaxed) {
        return false;
    }
    if frame.current_sample_count == 0 {
        scratch.filtered_buf.clear();
        scratch
            .filtered_buf
            .resize(frame_pixel_count(frame.width, frame.height), Vec3::ZERO);
        return tonemap_cancellable(scratch.filtered_buf, threads, rgba, cancel);
    }

    let inv_samples = 1.0 / frame.current_sample_count as f32;
    scratch.avg_color_buf.clear();
    for values in frame.accum_buffer.chunks(1024) {
        if cancel.load(Ordering::Relaxed) {
            return false;
        }
        scratch
            .avg_color_buf
            .extend(values.iter().map(|v| *v * inv_samples));
    }

    let gbuffers = GBuffers {
        color: scratch.avg_color_buf,
        depth: frame.first_hit_depth,
        normal: frame.first_hit_normal,
        facet_id: frame.first_hit_facet_id,
        // An empty slice is "no signature" (a caller that has none), not a length error.
        path_sig: (!frame.first_hit_path_sig.is_empty()).then_some(frame.first_hit_path_sig),
        width: frame.width as usize,
        height: frame.height as usize,
        spp: frame.current_sample_count,
    };
    if !scratch.denoiser.denoise_into_with_threads_cancellable(
        &gbuffers,
        params,
        scratch.filtered_buf,
        threads,
        cancel,
    ) {
        return false;
    }

    // `filtered_buf` is already averaged and filtered, so no further scaling.
    tonemap_cancellable(scratch.filtered_buf, threads, rgba, cancel)
}

/// Converts in parallel on `threads` threads (`0` = the machine's count), checking
/// cancellation between pixel blocks.
fn tonemap_cancellable(
    colors: &[Vec3],
    threads: usize,
    rgba: &mut [u8],
    cancel: &AtomicBool,
) -> bool {
    let count = colors.len().min(rgba.len() / 4);
    if count == 0 || cancel.load(Ordering::Relaxed) {
        return !cancel.load(Ordering::Relaxed);
    }
    let threads = effective_thread_count(threads).max(1);
    let per_thread = pixels_per_chunk(count, threads);
    #[cfg(test)]
    let audit = super::thread_audit::WorkAudit::active(super::thread_audit::Stage::Tonemap);
    let convert = |partition: usize, colors: &[Vec3], rgba: &mut [u8]| {
        for (block, (pixels, bytes)) in colors.chunks(1024).zip(rgba.chunks_mut(4096)).enumerate() {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            tonemap_to_rgba_with_threads_into(pixels, 1.0, 1, bytes);
            #[cfg(test)]
            if let Some(audit) = &audit {
                let start = partition * per_thread + block * 1024;
                audit.completed(0, start..start + pixels.len());
            }
            #[cfg(not(test))]
            let _ = (partition, block);
        }
    };
    share_out(
        colors[..count]
            .chunks(per_thread)
            .zip(rgba[..count * 4].chunks_mut(per_thread * 4))
            .enumerate()
            .collect(),
        |(partition, (pixels, bytes))| convert(partition, pixels, bytes),
    );
    !cancel.load(Ordering::Relaxed)
}

/// One frame's accumulated radiance plus its first-hit guide buffers, as read by
/// [`denoise_and_tonemap_frame`]. `Copy`: every field is a shared reference or a scalar.
#[derive(Clone, Copy)]
pub struct FirstHitSnapshot<'a> {
    /// Image width in pixels.
    pub width: u32,
    /// Image height in pixels.
    pub height: u32,
    /// Samples per pixel summed into `accum_buffer` (the running-average divisor).
    pub current_sample_count: u32,
    /// Summed XYZ radiance, `width * height` long, row-major.
    pub accum_buffer: &'a [Vec3],
    /// First-hit depth per pixel (`1.0e6` for a miss).
    pub first_hit_depth: &'a [f32],
    /// First-hit normal per pixel ([`Vec3::ZERO`] for a miss).
    pub first_hit_normal: &'a [Vec3],
    /// First-hit facet index per pixel (`-1` for a miss).
    pub first_hit_facet_id: &'a [i32],
    /// First-hit path signature per pixel (`0` for a miss or when the material has no
    /// index), as in `GuideBuffers::path_sig`. Empty means none: the denoiser then filters
    /// on the other guides alone.
    pub first_hit_path_sig: &'a [u32],
}

/// Buffers reused across frames so that steady-state calls do not allocate; see
/// [`denoise_and_tonemap_frame_into`].
pub struct DenoiseScratch<'a> {
    /// The persistent denoiser (its ping-pong buffers are resized only on a size change).
    pub denoiser: &'a mut AtrousDenoiser,
    /// Receives the running average (`accum_buffer / current_sample_count`).
    pub avg_color_buf: &'a mut Vec<Vec3>,
    /// Receives the filtered average, then tone-mapped.
    pub filtered_buf: &'a mut Vec<Vec3>,
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod stage_thread_tests;
#[cfg(test)]
mod tonemap_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        geometry::{cuts::StandardGemCuts, plane::GpuFacetPlane},
        optics::raytracer::{Camera, intersect_polyhedron, xyz_to_srgb_gamma},
        renderer::{guide_pass::generate_guide_buffers, tonemap::tonemap_to_rgba},
    };

    /// FNV-1a 64 over `bytes`: a dependency-free fingerprint for the pin below.
    fn fnv1a64(bytes: &[u8]) -> u64 {
        bytes.iter().fold(crate::fnv::FNV1A_OFFSET, |hash, &b| {
            (hash ^ u64::from(b)).wrapping_mul(crate::fnv::FNV1A_PRIME)
        })
    }

    /// The pin fixture: a 24x16 view of the standard round brilliant at a fixed pose, and
    /// a deterministic, noisy 3-sample sum (noisy enough that the denoiser really filters).
    /// The GUI's `render_thread::denoise` test rebuilds this fixture and asserts the same hash.
    const PIN_SIZE: (u32, u32) = (24, 16);
    const PIN_SAMPLES: u32 = 3;
    const PIN_POSE: (f32, f32, f32) = (0.60, 0.45, 2.4);

    fn pin_accum() -> Vec<Vec3> {
        (0..(PIN_SIZE.0 * PIN_SIZE.1) as usize)
            .map(|i| {
                Vec3::new(
                    ((i * 37) % 101) as f32 * 0.03,
                    ((i * 53) % 97) as f32 * 0.02,
                    ((i * 71) % 89) as f32 * 0.025,
                )
            })
            .collect()
    }

    /// Reference guides: one serial first-hit query per pixel. Each pixel is a pure function
    /// of its own ray, so this matches `generate_guide_buffers` whatever the row chunking.
    fn pre_move_guides(
        (width, height): (u32, u32),
        camera: &Camera,
        planes: &[GpuFacetPlane],
    ) -> (Vec<f32>, Vec<Vec3>, Vec<i32>) {
        let mut depth = Vec::new();
        let mut normal = Vec::new();
        let mut facet_id = Vec::new();
        for y in 0..height {
            for x in 0..width {
                let ray =
                    camera.generate_ray(x as f32, y as f32, width as f32, height as f32, 0.0, 0.0);
                let hit = intersect_polyhedron(ray, planes);
                depth.push(hit.map_or(1.0e6, |h| h.t));
                normal.push(hit.map_or(Vec3::ZERO, |h| h.normal));
                facet_id.push(hit.map_or(-1, |h| {
                    i32::try_from(h.facet_idx).expect("the facet index fits i32")
                }));
            }
        }
        (depth, normal, facet_id)
    }

    /// Reference denoise and tone-map with fresh buffers instead of caller scratch.
    fn pre_move_denoise_and_tonemap(
        (width, height): (u32, u32),
        samples: u32,
        accum: &[Vec3],
        (depth, normal, facet_id): &(Vec<f32>, Vec<Vec3>, Vec<i32>),
    ) -> Vec<u8> {
        let inv_samples = 1.0 / samples as f32;
        let avg: Vec<Vec3> = accum.iter().map(|v| *v * inv_samples).collect();
        let gbuffers = GBuffers {
            color: &avg,
            depth,
            normal,
            facet_id,
            path_sig: None,
            width: width as usize,
            height: height as usize,
            spp: samples,
        };
        let mut filtered = Vec::new();
        AtrousDenoiser::new().denoise_into(&gbuffers, &AtrousParams::default(), &mut filtered);
        tonemap_to_rgba(&filtered, 1.0)
    }

    /// Checks the guide prepass, denoiser and tone-map against the reference steps, then
    /// against a pinned hash that catches a change to any of them.
    #[test]
    fn denoised_output_is_pinned_to_the_pre_move_gui_code() {
        // Under the default highlight rule (`HighlightRule::KeepColor`). Background pixels
        // (negative facet id) pass through unfiltered; the sRGB encode rounds to nearest.
        // Pinned with the exact gamut walk (`gamut::project_to_gamut_bounded`).
        const PINNED: u64 = 0xe69b_333f_9a39_7df9;
        let planes = StandardGemCuts::standard_round_brilliant();
        let camera = Camera::new(PIN_POSE.0, PIN_POSE.1, PIN_POSE.2, 42.0)
            .expect("a fixed pose is a valid camera");
        let accum = pin_accum();

        let before = pre_move_denoise_and_tonemap(
            PIN_SIZE,
            PIN_SAMPLES,
            &accum,
            &pre_move_guides(PIN_SIZE, &camera, &planes),
        );

        let guides = generate_guide_buffers(PIN_SIZE.0, PIN_SIZE.1, &camera, &planes);
        let mut denoiser = AtrousDenoiser::new();
        let (mut avg_color_buf, mut filtered_buf) = (Vec::new(), Vec::new());
        let after = denoise_and_tonemap_frame(
            FirstHitSnapshot {
                width: PIN_SIZE.0,
                height: PIN_SIZE.1,
                current_sample_count: PIN_SAMPLES,
                accum_buffer: &accum,
                first_hit_depth: &guides.depth,
                first_hit_normal: &guides.normal,
                first_hit_facet_id: &guides.facet_id,
                // No path signature, as in the reference path.
                first_hit_path_sig: &[],
            },
            &mut DenoiseScratch {
                denoiser: &mut denoiser,
                avg_color_buf: &mut avg_color_buf,
                filtered_buf: &mut filtered_buf,
            },
        );

        assert_eq!(after, before, "the moved pipeline differs from the GUI's");
        assert_ne!(
            after,
            tonemap_to_rgba(&accum, 1.0 / PIN_SAMPLES as f32),
            "the fixture must actually be filtered, not the taper's identity copy"
        );
        let hash = fnv1a64(&before);
        assert_eq!(hash, PINNED, "pre-move hash: {hash:#018x}");
    }

    /// Live CPU budget: the thread count of the display and guide stages is
    /// an argument, not hidden per-thread state. `effective_thread_count` returns its argument
    /// whatever the calling thread did before, and the denoised frame and the guide prepass
    /// are bit-identical for every count the live view may pass.
    #[test]
    fn the_thread_count_is_an_argument_and_changes_no_byte() {
        use crate::renderer::{
            guide_pass::{GuideBuffers, GuideRun, generate_guide_buffers_into_geom_threads},
            tonemap::effective_thread_count,
        };
        assert_eq!(effective_thread_count(3), 3);
        assert_eq!(effective_thread_count(1), 1);
        assert!(effective_thread_count(0) >= 1);

        let planes = StandardGemCuts::standard_round_brilliant();
        let camera = Camera::new(PIN_POSE.0, PIN_POSE.1, PIN_POSE.2, 42.0)
            .expect("a fixed pose is a valid camera");
        let accum = pin_accum();
        let reference = generate_guide_buffers(PIN_SIZE.0, PIN_SIZE.1, &camera, &planes);
        let never = AtomicBool::new(false);
        let mut denoiser = AtrousDenoiser::new();
        let (mut avg_color_buf, mut filtered_buf) = (Vec::new(), Vec::new());
        let mut baseline = vec![0u8; (PIN_SIZE.0 * PIN_SIZE.1 * 4) as usize];
        for threads in [0usize, 1, 3, 64] {
            let mut guides = GuideBuffers::miss(PIN_SIZE.0, PIN_SIZE.1);
            assert!(generate_guide_buffers_into_geom_threads(
                PIN_SIZE.0,
                PIN_SIZE.1,
                &camera,
                crate::geometry::tool::StoneGeometry::planes_only(&planes),
                GuideRun {
                    n_d: 0.0,
                    threads,
                    cancel: &never,
                },
                &mut guides,
            ));
            assert_eq!(guides.depth, reference.depth, "guides at {threads} threads");
            assert_eq!(guides.facet_id, reference.facet_id);

            let mut rgba = vec![0u8; baseline.len()];
            assert!(
                denoise_and_tonemap_frame_with_params_threads_into_cancellable(
                    FirstHitSnapshot {
                        width: PIN_SIZE.0,
                        height: PIN_SIZE.1,
                        current_sample_count: PIN_SAMPLES,
                        accum_buffer: &accum,
                        first_hit_depth: &guides.depth,
                        first_hit_normal: &guides.normal,
                        first_hit_facet_id: &guides.facet_id,
                        first_hit_path_sig: &guides.path_sig,
                    },
                    &mut DenoiseScratch {
                        denoiser: &mut denoiser,
                        avg_color_buf: &mut avg_color_buf,
                        filtered_buf: &mut filtered_buf,
                    },
                    &AtrousParams::default(),
                    threads,
                    &mut rgba,
                    &never,
                )
            );
            if threads == 0 {
                baseline = rgba;
            } else {
                assert_eq!(rgba, baseline, "frame at {threads} threads");
            }
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn audited_frame(
        width: u32,
        height: u32,
        threads: usize,
        cancel: &AtomicBool,
    ) -> (bool, Vec<u8>) {
        let pixels = (width * height) as usize;
        let accum: Vec<_> = (0..pixels)
            .map(|i| Vec3::new((i % 31) as f32, (i % 19) as f32, (i % 13) as f32) * 0.03)
            .collect();
        let depth = vec![1.0; pixels];
        let normal = vec![Vec3::Y; pixels];
        let facets = vec![0; pixels];
        let snapshot = FirstHitSnapshot {
            width,
            height,
            current_sample_count: 3,
            accum_buffer: &accum,
            first_hit_depth: &depth,
            first_hit_normal: &normal,
            first_hit_facet_id: &facets,
            first_hit_path_sig: &[],
        };
        let mut rgba = vec![0u8; pixels * 4];
        let complete = denoise_and_tonemap_frame_with_params_threads_into_cancellable(
            snapshot,
            &mut DenoiseScratch {
                denoiser: &mut AtrousDenoiser::new(),
                avg_color_buf: &mut Vec::new(),
                filtered_buf: &mut Vec::new(),
            },
            &AtrousParams {
                num_passes: 2,
                ..AtrousParams::default()
            },
            threads,
            &mut rgba,
            cancel,
        );
        (complete, rgba)
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn frame_filter_rows_and_tonemap_blocks_are_owned_once_across_thread_splits() {
        use crate::renderer::thread_audit::{Stage, WorkAudit};
        let cancel = AtomicBool::new(false);
        for (width, height, max_tonemap) in [
            (127, 1, 1),
            (127, 2, 1),
            (127, 3, 1),
            (63, 65, 1),
            (64, 64, 1),
            (65, 65, 2),
            (129, 129, 4),
        ] {
            let (complete, expected) = audited_frame(width, height, 1, &cancel);
            assert!(complete);
            for threads in [1, 2, 4] {
                for (stage, workers, extent, phases) in [
                    (
                        Stage::DenoiseFilter,
                        threads.min(height as usize),
                        height as usize,
                        2,
                    ),
                    (
                        Stage::Tonemap,
                        threads.min(max_tonemap),
                        (width * height) as usize,
                        1,
                    ),
                ] {
                    let ((complete, rgba), audit) =
                        WorkAudit::capture(stage, workers, None, || {
                            audited_frame(width, height, threads, &cancel)
                        });
                    assert!(complete);
                    audit.assert_exact_partitions(extent, phases);
                    assert_eq!(rgba, expected);
                }
            }
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn cancelling_after_real_filter_work_keeps_tonemap_unwritten() {
        use crate::renderer::thread_audit::{Stage, WorkAudit};
        use std::sync::Arc;
        for threads in [1, 2, 4] {
            let stop = Arc::new(AtomicBool::new(false));
            let ((complete, rgba), audit) = WorkAudit::capture(
                Stage::DenoiseFilter,
                threads,
                Some(Arc::clone(&stop)),
                || audited_frame(65, 33, threads, &stop),
            );
            assert!(!complete);
            audit.assert_stopped_in_first_phase(33);
            assert!(rgba.iter().all(|&byte| byte == 0));
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn cancelling_after_tonemap_blocks_leaves_a_known_unwritten_tail() {
        use crate::renderer::thread_audit::{Stage, WorkAudit};
        use std::sync::Arc;
        for threads in [1, 2, 4] {
            let stop = Arc::new(AtomicBool::new(false));
            let ((complete, rgba), audit) =
                WorkAudit::capture(Stage::Tonemap, threads, Some(Arc::clone(&stop)), || {
                    audited_frame(129, 129, threads, &stop)
                });
            assert!(!complete);
            audit.assert_stopped_in_first_phase(129 * 129);
            let written = rgba
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|pixel| pixel[3] == 255)
                .count();
            assert_eq!(written, threads * 1024);
            assert_eq!(&rgba[rgba.len() - 4..], &[0; 4]);
        }
    }

    /// Writing into a reused byte buffer gives the bytes the allocating form returns, and
    /// the scratch carries no history between calls.
    #[test]
    fn the_into_form_matches_the_allocating_form() {
        let planes = StandardGemCuts::standard_round_brilliant();
        let camera = Camera::new(PIN_POSE.0, PIN_POSE.1, PIN_POSE.2, 42.0)
            .expect("a fixed pose is a valid camera");
        let accum = pin_accum();
        let guides = generate_guide_buffers(PIN_SIZE.0, PIN_SIZE.1, &camera, &planes);
        let snapshot = FirstHitSnapshot {
            width: PIN_SIZE.0,
            height: PIN_SIZE.1,
            current_sample_count: PIN_SAMPLES,
            accum_buffer: &accum,
            first_hit_depth: &guides.depth,
            first_hit_normal: &guides.normal,
            first_hit_facet_id: &guides.facet_id,
            first_hit_path_sig: &guides.path_sig,
        };

        let mut denoiser = AtrousDenoiser::new();
        let (mut avg_color_buf, mut filtered_buf) = (Vec::new(), Vec::new());
        let mut scratch = DenoiseScratch {
            denoiser: &mut denoiser,
            avg_color_buf: &mut avg_color_buf,
            filtered_buf: &mut filtered_buf,
        };
        let allocated = denoise_and_tonemap_frame(snapshot, &mut scratch);
        let mut reused = vec![0x5A_u8; (PIN_SIZE.0 * PIN_SIZE.1 * 4) as usize];
        denoise_and_tonemap_frame_into(snapshot, &mut scratch, &mut reused);
        assert_eq!(reused, allocated);

        reused.fill(0x5A);
        let cancelled = AtomicBool::new(true);
        assert!(!denoise_and_tonemap_frame_with_params_into_cancellable(
            snapshot,
            &mut scratch,
            &AtrousParams::default(),
            &mut reused,
            &cancelled,
        ));
        assert!(reused.iter().all(|byte| *byte == 0x5A));
        assert!(denoise_and_tonemap_frame_with_params_into_cancellable(
            snapshot,
            &mut scratch,
            &AtrousParams::default(),
            &mut reused,
            &AtomicBool::new(false),
        ));
        assert_eq!(
            reused, allocated,
            "a cancelled frame cannot contaminate the next frame"
        );
    }

    /// A flag raised from another thread mid-call: every call either reports the cancel or
    /// returns the uncancelled bytes, and the scratch carries nothing into the next frame.
    #[test]
    fn a_concurrent_cancel_never_returns_a_partial_frame_as_complete() {
        const SIDE: u32 = 256;
        let pixels = (SIDE * SIDE) as usize;
        let accum: Vec<Vec3> = (0..pixels)
            .map(|i| {
                Vec3::new(
                    ((i * 37) % 101) as f32 * 0.03,
                    ((i * 53) % 97) as f32 * 0.02,
                    ((i * 71) % 89) as f32 * 0.025,
                )
            })
            .collect();
        let depth: Vec<f32> = (0..pixels)
            .map(|i| ((i % 64) as f32).mul_add(0.01, 1.0))
            .collect();
        let normal = vec![Vec3::Y; pixels];
        let facet_id: Vec<i32> = (0..pixels)
            .map(|i| i32::try_from((i / 16) % 8).expect("the facet fits i32"))
            .collect();
        let snapshot = FirstHitSnapshot {
            width: SIDE,
            height: SIDE,
            current_sample_count: 3,
            accum_buffer: &accum,
            first_hit_depth: &depth,
            first_hit_normal: &normal,
            first_hit_facet_id: &facet_id,
            first_hit_path_sig: &[],
        };

        let mut denoiser = AtrousDenoiser::new();
        let (mut avg_color_buf, mut filtered_buf) = (Vec::new(), Vec::new());
        let mut scratch = DenoiseScratch {
            denoiser: &mut denoiser,
            avg_color_buf: &mut avg_color_buf,
            filtered_buf: &mut filtered_buf,
        };
        let reference = denoise_and_tonemap_frame(snapshot, &mut scratch);

        let cancel = AtomicBool::new(false);
        let mut rgba = vec![0_u8; pixels * 4];
        std::thread::scope(|scope| {
            scope.spawn(|| {
                for _ in 0..20_000 {
                    std::hint::spin_loop();
                }
                cancel.store(true, Ordering::Relaxed);
            });
            // Whether a call finishes before the flag rises is a race; both outcomes are valid.
            for _ in 0..100 {
                rgba.fill(0);
                let finished = denoise_and_tonemap_frame_with_params_into_cancellable(
                    snapshot,
                    &mut scratch,
                    &AtrousParams::default(),
                    &mut rgba,
                    &cancel,
                );
                if finished {
                    assert_eq!(rgba, reference, "a finished call is the uncancelled frame");
                } else {
                    break;
                }
            }
        });

        let mut after = vec![0_u8; pixels * 4];
        assert!(denoise_and_tonemap_frame_with_params_into_cancellable(
            snapshot,
            &mut scratch,
            &AtrousParams::default(),
            &mut after,
            &AtomicBool::new(false),
        ));
        assert_eq!(after, reference, "the scratch survives a cancelled frame");
    }

    /// At a high sample count the À-Trous taper drops its color sigma below
    /// `taper_identity_epsilon`, so `denoise_into` copies its input. Once converged, the
    /// displayed image must be bit-identical to tone-mapping the raw accumulation average.
    #[test]
    fn denoise_and_tonemap_frame_is_identity_at_high_sample_counts() {
        // taper(50000) ~= 0.009, comfortably under the 0.02 identity threshold.
        const HIGH_SAMPLE_COUNT: u32 = 50_000;

        let width = 6u32;
        let height = 5u32;
        let pixel_count = (width * height) as usize;
        // Non-uniform, edge-having synthetic frame: a bug that filters anyway (rather
        // than taking the identity short-circuit) would visibly smear it.
        let accum_buffer: Vec<Vec3> = (0..pixel_count)
            .map(|i| {
                let x = i % width as usize;
                Vec3::new(
                    1.0 + x as f32,
                    0.5 * x as f32,
                    0.1f32.mul_add(-(x as f32), 2.0),
                )
            })
            .collect();
        let first_hit_depth: Vec<f32> = (0..pixel_count)
            .map(|i| (i as f32).mul_add(0.01, 1.0))
            .collect();
        let first_hit_normal: Vec<Vec3> = vec![Vec3::Y; pixel_count];
        let first_hit_facet_id: Vec<i32> = (0..pixel_count)
            .map(|i| i32::try_from(i % width as usize).expect("the column fits i32"))
            .collect();

        let mut denoiser = AtrousDenoiser::new();
        let mut avg_color_buf = Vec::new();
        let mut filtered_buf = Vec::new();
        let denoised_bytes = denoise_and_tonemap_frame(
            FirstHitSnapshot {
                width,
                height,
                current_sample_count: HIGH_SAMPLE_COUNT,
                accum_buffer: &accum_buffer,
                first_hit_depth: &first_hit_depth,
                first_hit_normal: &first_hit_normal,
                first_hit_facet_id: &first_hit_facet_id,
                first_hit_path_sig: &[],
            },
            &mut DenoiseScratch {
                denoiser: &mut denoiser,
                avg_color_buf: &mut avg_color_buf,
                filtered_buf: &mut filtered_buf,
            },
        );

        // Ground truth: tone-map the raw accumulation average with no denoiser.
        // The running average is formed with the reciprocal, as production does.
        let inv_samples = 1.0 / HIGH_SAMPLE_COUNT as f32;
        let mut expected_bytes = vec![0u8; pixel_count * 4];
        for (i, xyz) in accum_buffer.iter().enumerate() {
            let rgba = xyz_to_srgb_gamma(*xyz * inv_samples);
            expected_bytes[i * 4..i * 4 + 4].copy_from_slice(&rgba);
        }

        assert_eq!(
            denoised_bytes, expected_bytes,
            "at a converged (high) sample count, denoise_and_tonemap_frame's output must be bit-identical to tone-mapping the raw accumulation average with no filtering applied"
        );
    }
}
