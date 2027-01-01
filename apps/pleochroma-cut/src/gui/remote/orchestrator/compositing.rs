//! Turning a remote accumulator's running sum into a denoised RGBA byte buffer:
//! [`render_merged_frame`] and the sum it takes. See this group's own `mod.rs` doc comment.

use crate::bridge::{
    frame_cache::guide_pass::GuideBuffers,
    render_thread::{DenoiseScratch, FirstHitSnapshot},
};
use glam::Vec3;
use pleochroma::renderer::{
    denoise::AtrousParams, frame_denoise::denoise_and_tonemap_frame_with_params_into_cancellable,
};
use std::sync::atomic::AtomicBool;

/// The remote accumulator's current running sum, as [`render_merged_frame`] receives it:
/// dimensions, sample count, and the merged radiance itself. `Copy` -- every field is a
/// shared reference or a scalar, matching `render_thread::gpu_backend::BackendFrame`'s
/// identical rationale.
#[derive(Clone, Copy)]
pub(super) struct AccumSnapshot<'a> {
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) samples_done: u32,
    pub(super) buffer: &'a [Vec3],
}

/// Turns a remote accumulator's running sum into a denoised RGBA byte buffer.
///
/// The denoise is the same single À-Trous pass the local path runs on its readback. It
/// runs once on the whole merged buffer, never per contribution, because denoising is
/// nonlinear and `buffer` already holds the sum of every `FRAME` received so far.
///
/// The depth, normal and facet-id guides are the finished ones of this picture. A remote
/// payload does not carry them, so they are built locally by a primary-ray prepass (see
/// `bridge::frame_cache::guide_pass`).
///
/// No Slint types, so the unit tests run without a window, socket or worker. The full
/// denoise takes seconds at 4K, so only `super::denoise_worker` calls this, never the UI
/// thread.
///
/// `None` means `cancel` was raised.
pub(super) fn render_merged_frame(
    accum: AccumSnapshot<'_>,
    guides: &GuideBuffers,
    scratch: &mut DenoiseScratch<'_>,
    cancel: &AtomicBool,
) -> Option<Vec<u8>> {
    let len = (accum.width as usize)
        .checked_mul(accum.height as usize)
        .and_then(|pixels| pixels.checked_mul(4))
        .unwrap_or(0);
    let mut rgba = vec![0_u8; len];
    denoise_and_tonemap_frame_with_params_into_cancellable(
        FirstHitSnapshot {
            width: accum.width,
            height: accum.height,
            current_sample_count: accum.samples_done,
            accum_buffer: accum.buffer,
            first_hit_depth: &guides.depth,
            first_hit_normal: &guides.normal,
            first_hit_facet_id: &guides.facet_id,
            first_hit_path_sig: &guides.path_sig,
        },
        scratch,
        &AtrousParams::default(),
        &mut rgba,
        cancel,
    )
    .then_some(rgba)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bridge::{
        frame_cache::guide_pass::generate_guide_buffers, render_thread::tonemap_running_average,
    };
    use pleochroma::{
        geometry::cuts::StandardGemCuts,
        optics::raytracer::{Camera, DEFAULT_FOV_DEG},
        renderer::{denoise::AtrousDenoiser, frame_denoise::denoise_and_tonemap_frame},
    };

    /// A deliberately non-uniform synthetic accumulation buffer (mirrors
    /// `render_thread`'s own `denoise_and_tonemap_frame` tests) so a bug that skips
    /// filtering, or filters the wrong data, would visibly change the output.
    fn synthetic_noisy_buffer(width: u32, height: u32) -> Vec<Vec3> {
        (0..(width * height) as usize)
            .map(|i| {
                let x = (i % width as usize) as f32;
                Vec3::new(1.0 + x, 0.5 * x, 0.1f32.mul_add(-x, 2.0))
            })
            .collect()
    }

    #[test]
    fn a_cancelled_merged_frame_is_none_and_an_unset_flag_changes_no_byte() {
        let planes = StandardGemCuts::standard_round_brilliant();
        let (width, height) = (6u32, 5u32);
        let buffer = synthetic_noisy_buffer(width, height);
        let camera = Camera::new(0.60, 0.45, 2.4, DEFAULT_FOV_DEG).expect("a valid camera");
        let guides = generate_guide_buffers(width, height, &camera, &planes);
        let render = |cancelled: bool| {
            let mut denoiser = AtrousDenoiser::new();
            let (mut avg, mut filtered) = (Vec::new(), Vec::new());
            render_merged_frame(
                AccumSnapshot {
                    width,
                    height,
                    samples_done: 1,
                    buffer: &buffer,
                },
                &guides,
                &mut DenoiseScratch {
                    denoiser: &mut denoiser,
                    avg_color_buf: &mut avg,
                    filtered_buf: &mut filtered,
                },
                &AtomicBool::new(cancelled),
            )
        };
        let mut denoiser = AtrousDenoiser::new();
        let (mut avg, mut filtered) = (Vec::new(), Vec::new());
        let expected = denoise_and_tonemap_frame(
            FirstHitSnapshot {
                width,
                height,
                current_sample_count: 1,
                accum_buffer: &buffer,
                first_hit_depth: &guides.depth,
                first_hit_normal: &guides.normal,
                first_hit_facet_id: &guides.facet_id,
                first_hit_path_sig: &guides.path_sig,
            },
            &mut DenoiseScratch {
                denoiser: &mut denoiser,
                avg_color_buf: &mut avg,
                filtered_buf: &mut filtered,
            },
        );

        assert_eq!(render(true), None);
        assert_eq!(render(false), Some(expected));
    }

    /// `render_merged_frame` takes one buffer and its true merged `samples_done`, which
    /// drives the denoiser's convergence taper (see `renderer::denoise`). At a converged
    /// count the output must be bit-identical to a plain tonemap, as on the local path. A
    /// denoise of a small per-contribution slice could never reach that identity.
    #[test]
    fn render_merged_frame_at_a_converged_sample_count_matches_a_plain_tonemap() {
        const HIGH_SAMPLE_COUNT: u32 = 50_000; // taper(50000) << taper_identity_epsilon

        let planes = StandardGemCuts::standard_round_brilliant();
        let (width, height) = (6u32, 5u32);
        let buffer = synthetic_noisy_buffer(width, height);
        let camera = Camera::new(0.60, 0.45, 2.4, DEFAULT_FOV_DEG).expect("a valid camera");
        let guides = generate_guide_buffers(width, height, &camera, &planes);

        let mut denoiser = AtrousDenoiser::new();
        let mut avg = Vec::new();
        let mut filtered = Vec::new();
        let high_total_bytes = render_merged_frame(
            AccumSnapshot {
                width,
                height,
                samples_done: HIGH_SAMPLE_COUNT,
                buffer: &buffer,
            },
            &guides,
            &mut DenoiseScratch {
                denoiser: &mut denoiser,
                avg_color_buf: &mut avg,
                filtered_buf: &mut filtered,
            },
            &AtomicBool::new(false),
        )
        .expect("an unset flag");

        assert_eq!(
            high_total_bytes,
            tonemap_running_average(width, height, HIGH_SAMPLE_COUNT, &buffer),
            "at a converged TRUE total, denoising the merged buffer must be an exact \
             no-op, just like the local path's readback"
        );
    }

    /// At a low (unconverged) sample count, `render_merged_frame` must match a direct
    /// `denoise_and_tonemap_frame` fed the guides from `generate_guide_buffers` for the same
    /// pose and geometry. The check compares output, not that the image "looks filtered":
    /// on a tiny crop the per-facet edge stop can leave every pixel unchanged (see
    /// `renderer::denoise`).
    #[test]
    fn render_merged_frame_at_a_low_sample_count_matches_denoise_and_tonemap_frame_directly() {
        let planes = StandardGemCuts::standard_round_brilliant();
        let (width, height) = (6u32, 5u32);
        let buffer = synthetic_noisy_buffer(width, height);
        let (yaw, pitch, distance) = (0.60, 0.45, 2.4);
        let samples_done = 1;
        let camera = Camera::new(yaw, pitch, distance, DEFAULT_FOV_DEG)
            .expect("the test pose is a valid camera");
        let guides = generate_guide_buffers(width, height, &camera, &planes);
        let mut denoiser = AtrousDenoiser::new();
        let mut avg = Vec::new();
        let mut filtered = Vec::new();
        let actual = render_merged_frame(
            AccumSnapshot {
                width,
                height,
                samples_done,
                buffer: &buffer,
            },
            &guides,
            &mut DenoiseScratch {
                denoiser: &mut denoiser,
                avg_color_buf: &mut avg,
                filtered_buf: &mut filtered,
            },
            &AtomicBool::new(false),
        )
        .expect("an unset flag");

        // Independently reproduce what `render_merged_frame` should have done: generate
        // the guides for the same pose/geometry and denoise directly, with fresh
        // scratch state so nothing is shared with the call above.
        let mut expected_denoiser = AtrousDenoiser::new();
        let mut expected_avg = Vec::new();
        let mut expected_filtered = Vec::new();
        let expected = denoise_and_tonemap_frame(
            FirstHitSnapshot {
                width,
                height,
                current_sample_count: samples_done,
                accum_buffer: &buffer,
                first_hit_depth: &guides.depth,
                first_hit_normal: &guides.normal,
                first_hit_facet_id: &guides.facet_id,
                first_hit_path_sig: &guides.path_sig,
            },
            &mut DenoiseScratch {
                denoiser: &mut expected_denoiser,
                avg_color_buf: &mut expected_avg,
                filtered_buf: &mut expected_filtered,
            },
        );

        assert_eq!(
            actual, expected,
            "render_merged_frame must denoise via the exact same guides/mechanism a \
             direct generate_guide_buffers + denoise_and_tonemap_frame call would \
             produce for the identical pose and geometry"
        );
    }
}
