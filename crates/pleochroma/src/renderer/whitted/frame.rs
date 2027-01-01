//! Thread-free XYZ tap tracing with the shared interleaved-pixel contract.

use glam::Vec3;

use crate::{
    geometry::tool::{PreparedTools, ToolPrimitive},
    optics::raytracer::{HitRecord, Ray, add_finite_sample, color::apply_von_kries_white_balance},
    renderer::frame_scene::{FrameScene, SampleRange},
    simd::PlanesSoA32,
};

use super::{
    WhittedPrep, aa_offset,
    chain::{ChainStart, first_hit, trace_chain_shared_primary},
};

/// First geometric hit for picking/guide buffers, reusing the scene's plane arena.
/// Empty image geometry is an unobstructed environment.
#[must_use]
pub fn whitted_primary_hit(
    scene: &FrameScene<'_>,
    tools: &PreparedTools,
    plane_soa: &PlanesSoA32,
    ray: Ray,
) -> Option<HitRecord> {
    if scene.planes.is_empty() {
        None
    } else {
        crate::optics::raytracer::intersect_stone::intersect_stone_soa(
            ray,
            plane_soa,
            scene.planes.len(),
            tools,
        )
    }
}

/// One absolute tap of one pixel.
///
/// Tap 0 is the pixel centre. The camera ray is intersected once per tap and the hit is
/// shared by all chains (Fire's three indices); each chain then traces its own later branches.
#[must_use]
pub fn whitted_tap_xyz(
    scene: &FrameScene<'_>,
    tools: &PreparedTools,
    plane_soa: &PlanesSoA32,
    prep: &WhittedPrep<'_>,
    pixel: u32,
    tap: u32,
    primary_hit_out: Option<&mut Option<HitRecord>>,
) -> Vec3 {
    debug_assert!(
        prep.is_for(&scene.environment),
        "the preparation belongs to another sky axis"
    );
    if scene.width == 0
        || scene.height == 0
        || u64::from(pixel) >= u64::from(scene.width) * u64::from(scene.height)
    {
        if let Some(out) = primary_hit_out {
            *out = None;
        }
        return Vec3::ZERO;
    }
    let (jx, jy) = aa_offset(prep.taps, tap);
    let ray = scene.camera.generate_ray(
        (pixel % scene.width) as f32,
        (pixel / scene.width) as f32,
        scene.width as f32,
        scene.height as f32,
        jx,
        jy,
    );
    let observer = -ray.dir;
    let mut rgb = Vec3::ZERO;
    let mut primary_hit_out = primary_hit_out;
    // The camera ray's intersection does not depend on the chain's index, so it is
    // computed once, by the first chain that runs, and handed to the rest.
    let mut shared_primary = None;
    for chain in prep
        .chains
        .iter()
        .take(usize::from(prep.chain_count.min(3)))
    {
        let primary =
            *shared_primary.get_or_insert_with(|| first_hit(scene, tools, plane_soa, ray));
        rgb += chain.mask
            * trace_chain_shared_primary(
                scene,
                tools,
                plane_soa,
                prep,
                ChainStart {
                    camera_ray: ray,
                    n: chain.n,
                    observer,
                },
                primary_hit_out.take(),
                primary,
            );
    }
    if let Some(out) = primary_hit_out {
        *out = None;
    }
    let mut xyz = prep.rgb_to_xyz * rgb;
    if let Some(scale) = prep.white_balance {
        xyz = apply_von_kries_white_balance(xyz, scale);
    }
    xyz.max(Vec3::ZERO)
}

/// Where the pixel sums of one partition go.
///
/// The partition asks for its buffer once, at its full length, before the first pixel; a test
/// sink records that request and each visit.
pub(super) trait PartitionSink {
    /// An empty buffer with room for `pixels` sums.
    fn reserved(pixels: usize) -> Self;
    /// Appends the sum of `pixel`, the next pixel of the partition.
    fn add(&mut self, pixel: u32, sum: Vec3);
}

impl PartitionSink for Vec<Vec3> {
    fn reserved(pixels: usize) -> Self {
        Self::with_capacity(pixels)
    }

    fn add(&mut self, _pixel: u32, sum: Vec3) {
        self.push(sum);
    }
}

/// Sum absolute taps `[sample_offset, sample_offset+spp)` for ascending pixels
/// `first_pixel + k*stride`.
///
/// Disjoint partitions reconstruct the same per-pixel sums bit for bit,
/// independent of thread/worker count. As in the path tracer, a non-finite
/// sample is discarded while still counting towards the target.
///
/// `samples` is the range of absolute taps (`offset` the first tap, `count` how many).
#[must_use]
pub fn whitted_pixels_interleaved_geom(
    scene: &FrameScene<'_>,
    tools: &[ToolPrimitive],
    plane_soa: &PlanesSoA32,
    prep: &WhittedPrep<'_>,
    first_pixel: u32,
    stride: u32,
    samples: SampleRange,
) -> Vec<Vec3> {
    whitted_pixels_interleaved_prepared(
        scene,
        &PreparedTools::new(tools),
        plane_soa,
        prep,
        first_pixel,
        stride,
        samples,
    )
}

/// [`whitted_pixels_interleaved_geom`] with the tools prepared by the caller, once for all
/// partitions of a picture.
#[must_use]
pub fn whitted_pixels_interleaved_prepared(
    scene: &FrameScene<'_>,
    tools: &PreparedTools,
    plane_soa: &PlanesSoA32,
    prep: &WhittedPrep<'_>,
    first_pixel: u32,
    stride: u32,
    samples: SampleRange,
) -> Vec<Vec3> {
    debug_assert!(
        prep.is_for(&scene.environment),
        "the preparation belongs to another sky axis"
    );
    partition_sums(scene, tools, plane_soa, prep, first_pixel, stride, samples)
}

/// [`whitted_pixels_interleaved_geom`] into any [`PartitionSink`].
pub(super) fn partition_sums<S: PartitionSink>(
    scene: &FrameScene<'_>,
    tools: &PreparedTools,
    plane_soa: &PlanesSoA32,
    prep: &WhittedPrep<'_>,
    first_pixel: u32,
    stride: u32,
    samples: SampleRange,
) -> S {
    let SampleRange {
        offset: sample_offset,
        count: spp,
    } = samples;
    let pixels = u64::from(scene.width) * u64::from(scene.height);
    if stride == 0 || pixels == 0 {
        return S::reserved(0);
    }
    // The partition length is known: `first_pixel, first_pixel + stride, ...` below `pixels`.
    let owned = pixels
        .saturating_sub(u64::from(first_pixel))
        .div_ceil(u64::from(stride));
    let mut out = S::reserved(usize::try_from(owned).unwrap_or(0));
    let mut pixel = u64::from(first_pixel);
    while pixel < pixels
        && let Ok(index) = u32::try_from(pixel)
    {
        let mut sum = Vec3::ZERO;
        for sample in 0..spp {
            add_finite_sample(
                &mut sum,
                whitted_tap_xyz(
                    scene,
                    tools,
                    plane_soa,
                    prep,
                    index,
                    sample_offset.wrapping_add(sample),
                    None,
                ),
            );
        }
        out.add(index, sum);
        pixel += u64::from(stride);
    }
    out
}
