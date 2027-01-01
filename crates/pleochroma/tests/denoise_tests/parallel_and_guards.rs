//! Parallelisation (bit-exact and thread-count invariant) and the guards against non-finite
//! texels, background pixels and frames with no samples. The shared helpers are in the
//! parent module.

use glam::Vec3;
use pleochroma::renderer::{
    denoise::{AtrousDenoiser, AtrousParams, GBuffers},
    frame_denoise::{DenoiseScratch, FirstHitSnapshot, denoise_and_tonemap_frame},
    tonemap::tonemap_to_rgba,
};

use super::{Xorshift32, all_finite};

// ---------------------------------------------------------------------------------
// 7. Parallelisation: bit-exact and thread-count invariant.
// ---------------------------------------------------------------------------------

/// Pins the property `atrous_pass`'s row-chunked parallelisation depends on: within a
/// single À-Trous pass, each output pixel is a pure function of the previous pass's
/// full input buffer, with no accumulation across pixels and no ordering dependency.
/// That means splitting the image into row chunks and running them on different
/// threads must produce output that is bit-identical (not merely close) to running the
/// whole image on one thread -- and identical again for any other thread count.
///
/// Exercised through `AtrousDenoiser::denoise_into_with_threads` (the full 5-pass
/// default pipeline, ping-ponging scratch buffers exactly as the real render loop
/// does), on a deliberately non-trivial, non-square, non-power-of-two-sized image with
/// several facet regions, jittered normals, varying depth and noisy color, so every
/// edge-stopping term actually does work and row-chunk boundaries fall unevenly across
/// most of the tested thread counts.
#[test]
fn parallel_denoise_is_bit_identical_across_thread_counts() {
    let width = 173;
    let height = 101;
    let len = width * height;

    let mut rng = Xorshift32::new(0x5eed_c0de);
    let mut color = vec![Vec3::ZERO; len];
    let mut depth = vec![0.0f32; len];
    let mut normal = vec![Vec3::Z; len];
    let mut facet_id = vec![0i32; len];
    for y in 0..height {
        for x in 0..width {
            let idx = y * width + x;
            facet_id[idx] = i32::try_from((x / 6 + y / 4) % 7).expect("a remainder below 7");
            depth[idx] = rng.next_f32() * 3.0;
            normal[idx] =
                Vec3::new(rng.next_signed() * 0.4, rng.next_signed() * 0.4, 1.0).normalize();
            color[idx] = Vec3::new(rng.next_f32(), rng.next_f32(), rng.next_f32());
        }
    }

    let inputs = GBuffers {
        color: &color,
        depth: &depth,
        normal: &normal,
        facet_id: &facet_id,
        width,
        height,
        spp: 1,
        path_sig: None,
    };
    let params = AtrousParams::default();

    let mut reference_denoiser = AtrousDenoiser::new();
    let mut reference = Vec::new();
    reference_denoiser.denoise_into_with_threads(&inputs, &params, &mut reference, 1);

    for threads in [2usize, 8, 16] {
        let mut denoiser = AtrousDenoiser::new();
        let mut out = Vec::new();
        denoiser.denoise_into_with_threads(&inputs, &params, &mut out, threads);

        assert_eq!(out.len(), reference.len());
        for (i, (a, b)) in reference.iter().zip(out.iter()).enumerate() {
            assert_eq!(
                a.x.to_bits(),
                b.x.to_bits(),
                "threads={threads}: pixel {i} x component differs"
            );
            assert_eq!(
                a.y.to_bits(),
                b.y.to_bits(),
                "threads={threads}: pixel {i} y component differs"
            );
            assert_eq!(
                a.z.to_bits(),
                b.z.to_bits(),
                "threads={threads}: pixel {i} z component differs"
            );
        }
    }

    // The public, auto-thread-count entry point (what the real render loop calls) must
    // agree with the pinned single-threaded reference too.
    let mut auto_denoiser = AtrousDenoiser::new();
    let mut auto_out = Vec::new();
    auto_denoiser.denoise_into(&inputs, &params, &mut auto_out);
    for (a, b) in reference.iter().zip(auto_out.iter()) {
        assert_eq!(a.x.to_bits(), b.x.to_bits());
        assert_eq!(a.y.to_bits(), b.y.to_bits());
        assert_eq!(a.z.to_bits(), b.z.to_bits());
    }
}

#[test]
fn zero_passes_param_does_not_panic() {
    let width = 4;
    let height = 4;
    let len = width * height;
    let color = vec![Vec3::new(0.2, 0.4, 0.6); len];
    let depth = vec![1.0f32; len];
    let normal = vec![Vec3::Z; len];
    let facet_id = vec![0i32; len];

    let inputs = GBuffers {
        color: &color,
        depth: &depth,
        normal: &normal,
        facet_id: &facet_id,
        width,
        height,
        spp: 1,
        path_sig: None,
    };
    let params = AtrousParams {
        num_passes: 0,
        ..AtrousParams::default()
    };

    let mut denoiser = AtrousDenoiser::new();
    let filtered = denoiser.denoise(&inputs, &params);

    assert_eq!(filtered.len(), len);
    assert!(all_finite(&filtered));
}

// ---------------------------------------------------------------------------------
// 8. Non-finite texels, background pixels, and frames with no samples.
// ---------------------------------------------------------------------------------

/// One NaN or infinite color texel stays a local problem: every other pixel of a uniform image
/// comes out as the uniform color, and the damaged texels are repaired from their neighbours
/// rather than left non-finite.
#[test]
fn a_non_finite_texel_does_not_contaminate_its_neighbours() {
    let width = 40;
    let height = 40;
    let len = width * height;
    let constant = Vec3::new(0.4, 0.5, 0.6);

    let mut color = vec![constant; len];
    color[20 * width + 20] = Vec3::new(f32::NAN, 0.5, 0.6);
    color[5 * width + 30] = Vec3::new(f32::INFINITY, f32::NEG_INFINITY, 0.1);
    color[35 * width + 2] = Vec3::splat(f32::NAN);
    let depth = vec![1.0f32; len];
    let normal = vec![Vec3::Z; len];
    let facet_id = vec![0i32; len];

    let inputs = GBuffers {
        color: &color,
        depth: &depth,
        normal: &normal,
        facet_id: &facet_id,
        width,
        height,
        spp: 1,
        path_sig: None,
    };
    let filtered = AtrousDenoiser::new().denoise(&inputs, &AtrousParams::default());

    // A NaN distance also fails the comparison, so this covers finiteness too.
    for (i, v) in filtered.iter().enumerate() {
        let d = (*v - constant).length();
        assert!(d < 1.0e-4, "pixel {i} is {v:?}, not the uniform color");
    }
}

/// A NaN or infinite depth, or a NaN normal, is neutral: the frame filters bit for bit like one
/// whose guides there equal every neighbour's.
#[test]
fn a_non_finite_guide_texel_is_neutral() {
    let width = 40;
    let height = 40;
    let len = width * height;
    let mut rng = Xorshift32::new(0x5eed);
    let color: Vec<Vec3> = (0..len)
        .map(|_| Vec3::new(rng.next_f32(), rng.next_f32(), rng.next_f32()))
        .collect();
    let facet_id = vec![0i32; len];
    let clean_depth = vec![1.0f32; len];
    let clean_normal = vec![Vec3::Z; len];

    let mut depth = clean_depth.clone();
    depth[20 * width + 20] = f32::NAN;
    depth[7 * width + 31] = f32::INFINITY;
    let mut normal = clean_normal.clone();
    normal[30 * width + 9] = Vec3::splat(f32::NAN);

    let run = |depth: &[f32], normal: &[Vec3]| {
        let inputs = GBuffers {
            color: &color,
            depth,
            normal,
            facet_id: &facet_id,
            width,
            height,
            spp: 1,
            path_sig: None,
        };
        AtrousDenoiser::new().denoise(&inputs, &AtrousParams::default())
    };
    let damaged = run(&depth, &normal);
    let reference = run(&clean_depth, &clean_normal);
    assert!(all_finite(&damaged));
    for (i, (a, b)) in damaged.iter().zip(&reference).enumerate() {
        let same = a.x.to_bits() == b.x.to_bits()
            && a.y.to_bits() == b.y.to_bits()
            && a.z.to_bits() == b.z.to_bits();
        assert!(same, "pixel {i}: {a:?} vs {b:?}");
    }
}

/// A pixel with a negative facet id is background: its value passes through every pass
/// bit for bit, while the foreground beside it is still filtered.
#[test]
fn background_pixels_are_copied_through_unfiltered() {
    let width = 24;
    let height = 24;
    let len = width * height;
    let split = 12;

    let mut rng = Xorshift32::new(77);
    let color: Vec<Vec3> = (0..len)
        .map(|_| Vec3::new(rng.next_f32(), rng.next_f32(), rng.next_f32()))
        .collect();
    let depth = vec![1.0f32; len];
    let normal = vec![Vec3::Z; len];
    let facet_id: Vec<i32> = (0..len)
        .map(|i| if i % width < split { -1 } else { 3 })
        .collect();

    let inputs = GBuffers {
        color: &color,
        depth: &depth,
        normal: &normal,
        facet_id: &facet_id,
        width,
        height,
        spp: 1,
        path_sig: None,
    };
    let filtered = AtrousDenoiser::new().denoise(&inputs, &AtrousParams::default());

    let mut foreground_changed = false;
    for i in 0..len {
        if facet_id[i] < 0 {
            assert_eq!(filtered[i], color[i], "background pixel {i} was altered");
        } else {
            foreground_changed |= filtered[i] != color[i];
        }
    }
    assert!(foreground_changed, "the foreground must still be filtered");
}

/// A frame with no samples accumulated yet (the first poll) is a finite black picture,
/// not `0 * inf = NaN` pushed through the denoiser and tone-mapper.
#[test]
fn a_frame_with_no_samples_is_a_finite_black_frame() {
    let (width, height) = (6u32, 5u32);
    let len = (width * height) as usize;
    let mut rng = Xorshift32::new(31);
    let accum: Vec<Vec3> = (0..len)
        .map(|_| Vec3::new(rng.next_f32(), rng.next_f32(), rng.next_f32()))
        .collect();
    let depth = vec![1.0f32; len];
    let normal = vec![Vec3::Z; len];
    let facet_id = vec![0i32; len];

    let mut denoiser = AtrousDenoiser::new();
    let (mut avg_color_buf, mut filtered_buf) = (Vec::new(), Vec::new());
    let rgba = denoise_and_tonemap_frame(
        FirstHitSnapshot {
            width,
            height,
            current_sample_count: 0,
            accum_buffer: &accum,
            first_hit_depth: &depth,
            first_hit_normal: &normal,
            first_hit_facet_id: &facet_id,
            first_hit_path_sig: &[],
        },
        &mut DenoiseScratch {
            denoiser: &mut denoiser,
            avg_color_buf: &mut avg_color_buf,
            filtered_buf: &mut filtered_buf,
        },
    );

    assert!(all_finite(&filtered_buf));
    let black = vec![Vec3::ZERO; len];
    assert_eq!(rgba, tonemap_to_rgba(&black, 1.0));
    assert!(
        rgba.as_chunks::<4>()
            .0
            .iter()
            .all(|px| px[..3] == [0, 0, 0]),
        "a frame with no samples must be black"
    );
}
