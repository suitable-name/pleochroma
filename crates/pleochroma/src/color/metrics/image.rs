//! Deterministic perspective sampling using exactly the renderer camera convention.
use std::sync::{
    Mutex, PoisonError,
    atomic::{AtomicBool, Ordering},
};

use super::{
    image_scint::{CentreReading, TemporalSampler},
    image_types::{
        MAX_DIAGNOSTIC_PIXELS, OpticalImage, OpticalImageError, OpticalImageRequest, OpticalPixel,
    },
    ledger::{ImageLight, ImageSample, SampleBuffers, SampleClass, metric_sky},
    pose_batch::resolve_threads,
    prepared::PreparedEval,
};
use crate::{optics::raytracer::Camera, share_out::share_out};

/// Centre first, then a fixed low-discrepancy prefix, independent of scheduling.
///
/// The digit sum stays a plain product added to `y`, never a fused multiply-add: that would
/// re-round it and could move the jitter offsets the optical-image goldens were recorded with.
/// The product is its own binding so no clippy version suggests fusing it.
///
/// A sub-pixel offset in [0, 1) needs only f32 precision.
pub(super) fn offset(sample: u32) -> (f32, f32) {
    if sample == 0 {
        return (0.5, 0.5);
    }
    let radical = f64::from(sample.reverse_bits()) / 4_294_967_296.0;
    let mut n = sample;
    let mut scale = 1.0 / 3.0;
    let mut y = 0.0;
    while n > 0 {
        let digit = f64::from(n % 3) * scale;
        y += digit;
        n /= 3;
        scale /= 3.0;
    }
    (crate::cast::f64_to_f32(radical), crate::cast::f64_to_f32(y))
}

/// Rejects requests the sampler cannot honour, returning the number of pixels to allocate.
fn validate_request(r: &OpticalImageRequest<'_>) -> Result<usize, OpticalImageError> {
    let count = (r.width as usize)
        .checked_mul(r.height as usize)
        .ok_or(OpticalImageError::ResourceLimit)?;
    if count == 0 || count > MAX_DIAGNOSTIC_PIXELS || r.samples == 0 || r.samples > 64 {
        return Err(OpticalImageError::ResourceLimit);
    }
    let projection = r.projection_size.unwrap_or([r.width, r.height]);
    // The rock turns the request camera itself, but scintillation is still only asked for
    // with a valid orbit pose (a missing or degenerate pose is refused).
    if r.want_scintillation
        && !r
            .pose
            .is_some_and(|pose| pose.iter().all(|v| v.is_finite()) && pose[2] > 0.0)
    {
        return Err(OpticalImageError::InvalidInput);
    }
    if projection.contains(&0)
        || r.geometry.planes.iter().any(|p| {
            !p.d.is_finite()
                || p.normal.iter().any(|n| !n.is_finite())
                || (p.normal.iter().map(|n| n * n).sum::<f32>() - 1.0).abs() > 0.01
        })
        || r.geometry.tools.iter().any(|t| t.validate().is_err())
    {
        return Err(OpticalImageError::InvalidInput);
    }
    if let Some([left, top]) = r.tile_origin
        && (left.checked_add(r.width).is_none_or(|v| v > projection[0])
            || top.checked_add(r.height).is_none_or(|v| v > projection[1]))
    {
        return Err(OpticalImageError::InvalidInput);
    }
    let c = r.camera;
    if ![c.origin, c.forward, c.right, c.up]
        .iter()
        .all(|v| v.is_finite())
        || c.forward.dot(c.right).abs() > 0.001
        || c.forward.dot(c.up).abs() > 0.001
        || c.right.dot(c.up).abs() > 0.001
        || !crate::optics::raytracer::camera::is_projection_scale(c.fov_tan)
        || [c.forward, c.right, c.up]
            .iter()
            .any(|v| (v.length_squared() - 1.0).abs() > 0.01)
        || [486.1, 589.3, 656.3].iter().any(|w| {
            let n = r.material.dispersion.evaluate(*w);
            !n.is_finite() || n < 1.0
        })
    {
        return Err(OpticalImageError::InvalidInput);
    }
    Ok(count)
}

/// Everything [`PixelSampler::sample_pixel`] reads that is the same for every pixel of one
/// evaluation.
///
/// Holds only plain data and shared references (not the whole request), so one sampler can be
/// read from every worker thread of [`evaluate_optical_image_threaded`].
struct PixelSampler<'a> {
    camera: &'a Camera,
    /// Samples per pixel.
    samples: u32,
    want_fire: bool,
    eval: &'a PreparedEval<'a>,
    /// The sky, head and dome axis every sample is scored under.
    light: ImageLight,
    /// Beauty dimensions the camera rays are generated against.
    projection: [u32; 2],
    /// Projection pixel of this image's top-left corner (the tile origin, or zero).
    origin: [u32; 2],
    /// Projection pixels per image pixel: 1 for a tile, the draft upscale otherwise.
    scale: [f32; 2],
}

/// Adds one sample that meets the stone to `pixel`.
fn add_sample(pixel: &mut OpticalPixel, sample: &ImageSample, want_fire: bool) {
    pixel.hits += 1;
    let class = match sample.class {
        SampleClass::Window => 0,
        SampleClass::Extinct(_) => 1,
        SampleClass::Lit => 2,
        SampleClass::Unclassified => 3,
    };
    pixel.classes[class] += 1;
    pixel.energy_brilliance += sample.energy_brilliance;
    pixel.energy_glare += sample.energy_glare;
    if want_fire {
        if let Some(spread) = sample.spread_deg {
            pixel.fire_sum_deg += spread;
            pixel.fire_qualified += 1;
        } else {
            pixel.fire_rejected += 1;
        }
    }
}

impl PixelSampler<'_> {
    /// Traces every sample of pixel `(x, y)`; `Err` on cancellation.
    ///
    /// Also returns the reading of the centre sample (`None` when the centre ray misses the
    /// stone or has no lightness): the image's own camera of the scintillation layer, which
    /// therefore does not trace that ray a second time.
    fn sample_pixel(
        &self,
        x: u32,
        y: u32,
        cancelled: &impl Fn() -> bool,
        buffers: &mut SampleBuffers,
    ) -> Result<(OpticalPixel, Option<CentreReading>), OpticalImageError> {
        let mut pixel = OpticalPixel::default();
        let mut centre = None;
        let mut first_facet = None;
        for sample in 0..self.samples {
            if cancelled() {
                return Err(OpticalImageError::Cancelled);
            }
            let (jx, jy) = offset(sample);
            // The renderer centres beauty pixel `x` at screen coordinate `x` (the guide pass
            // and the un-jittered sample generate their rays there), so this pixel's
            // `[x, x + 1)` extent, in edge coordinates, is shifted back by half a pixel.
            let screen_x = (x as f32 + jx) * self.scale[0];
            let screen_y = (y as f32 + jy) * self.scale[1];
            let ray = self.camera.generate_ray(
                screen_x + (self.origin[0] as f32 - 0.5),
                screen_y + (self.origin[1] as f32 - 0.5),
                self.projection[0] as f32,
                self.projection[1] as f32,
                0.0,
                0.0,
            );
            let Some(traced) = self.light.sample(self.eval, ray, self.want_fire, buffers) else {
                continue;
            };
            add_sample(&mut pixel, &traced, self.want_fire);
            if sample == 0 {
                pixel.centre = traced.detail;
                centre = traced.lightness.map(|lightness| CentreReading {
                    eye: -ray.dir,
                    lightness,
                });
            }
            if let Some(id) = first_facet {
                pixel.mixed_facets |= traced.detail.entry_facet != Some(id);
            } else {
                first_facet = traced.detail.entry_facet;
            }
        }
        Ok((pixel, centre))
    }
}

/// The samplers of one evaluation, able to trace any row of the image on its own.
///
/// Every pixel is a pure function of `(x, y)` and these read-only fields, so rows may be traced
/// in any order and on any thread; nothing is shared between rows.
struct RowTracer<'a> {
    sampler: PixelSampler<'a>,
    /// The scintillation layer, when requested.
    temporal: Option<TemporalSampler<'a>>,
    width: u32,
}

impl RowTracer<'_> {
    /// Writes the pixels of row `y`, left to right, into `out` (one slot per pixel of the row);
    /// `Err` on cancellation.
    fn trace_row(
        &self,
        y: u32,
        cancelled: &impl Fn() -> bool,
        buffers: &mut SampleBuffers,
        out: &mut [OpticalPixel],
    ) -> Result<(), OpticalImageError> {
        for (x, slot) in (0..self.width).zip(out.iter_mut()) {
            let (mut pixel, centre) = self.sampler.sample_pixel(x, y, cancelled, buffers)?;
            if let (Some(temporal), Some(centre)) = (&self.temporal, centre) {
                let light = &self.sampler.light;
                temporal.apply([x, y], &mut pixel, centre, light, buffers, cancelled)?;
            }
            *slot = pixel;
        }
        Ok(())
    }
}

/// Validates `r`, prepares the stone, lets `fill` push every pixel of the image in row-major
/// order, then sums the image total over the finished pixels in that same order.
///
/// The total is folded here, serially, whoever traced the pixels: its float Fire sum is
/// therefore added pixel by pixel in the fixed row-major order whatever the thread count.
fn evaluate_with(
    r: &OpticalImageRequest<'_>,
    cancelled: &impl Fn() -> bool,
    fill: impl FnOnce(&RowTracer<'_>, &mut [OpticalPixel]) -> Result<(), OpticalImageError>,
) -> Result<OpticalImage, OpticalImageError> {
    let count = validate_request(r)?;
    let projection = r.projection_size.unwrap_or([r.width, r.height]);
    let c = r.camera;
    if cancelled() {
        return Err(OpticalImageError::Cancelled);
    }
    let stone = super::FinishedStone::new(r.geometry, r.finishes);
    let prepared =
        PreparedEval::new_finished(stone, r.material).ok_or(OpticalImageError::EmptyGeometry)?;
    let mut image = OpticalImage {
        width: r.width,
        height: r.height,
        samples: r.samples,
        fire_computed: r.want_fire,
        scint_computed: r.want_scintillation,
        energy_computed: true,
        origin: r.tile_origin.unwrap_or([0, 0]),
        pixels: vec![OpticalPixel::default(); count],
        total: OpticalPixel::default(),
    };
    let scale = if r.tile_origin.is_some() {
        [1.0, 1.0]
    } else {
        [
            projection[0] as f32 / r.width as f32,
            projection[1] as f32 / r.height as f32,
        ]
    };
    let tracer = RowTracer {
        sampler: PixelSampler {
            camera: c,
            samples: r.samples,
            want_fire: r.want_fire,
            eval: &prepared,
            light: ImageLight::new(metric_sky(&r.environment), -c.forward),
            projection,
            origin: image.origin,
            scale,
        },
        temporal: r
            .want_scintillation
            .then(|| TemporalSampler::new(c, &prepared, projection, image.origin, scale)),
        width: r.width,
    };
    fill(&tracer, &mut image.pixels)?;
    for pixel in &image.pixels {
        image.total.hits += pixel.hits;
        for (sum, n) in image.total.classes.iter_mut().zip(pixel.classes) {
            *sum += n;
        }
        image.total.fire_sum_deg += pixel.fire_sum_deg;
        image.total.fire_qualified += pixel.fire_qualified;
        image.total.fire_rejected += pixel.fire_rejected;
        image.total.energy_brilliance += pixel.energy_brilliance;
        image.total.energy_glare += pixel.energy_glare;
    }
    Ok(image)
}

/// Computes all base classes together; the dispersion of the main leaf only where Fire is
/// asked for.
///
/// Cancellation is checked per pixel and per sample. A sample follows its light until a share
/// is below [`CHAIN_CUTOFF`](super::CHAIN_CUTOFF) or a chain has
/// [`CHAIN_MAX_SEGMENTS`](super::CHAIN_MAX_SEGMENTS) internal segments.
/// The caller chooses a sampling resolution and must label it when exporting an upscale.
/// Runs on the calling thread; [`evaluate_optical_image_threaded`] spreads the same work
/// over a thread team and returns the identical image.
///
/// # Errors
///
/// Returns an [`OpticalImageError`] when the request is invalid or exceeds the resource
/// limits, when the geometry is empty, or when `cancelled` reports cancellation.
pub fn evaluate_optical_image(
    request: &OpticalImageRequest<'_>,
    cancelled: impl Fn() -> bool,
) -> Result<OpticalImage, OpticalImageError> {
    image_on_this_thread(request, &cancelled)
}

/// The image, traced on the calling thread.
fn image_on_this_thread(
    request: &OpticalImageRequest<'_>,
    cancelled: &impl Fn() -> bool,
) -> Result<OpticalImage, OpticalImageError> {
    evaluate_with(request, cancelled, |tracer, pixels| {
        let mut buffers = SampleBuffers::new();
        for (y, row) in (0..request.height).zip(pixels.chunks_mut(request.width as usize)) {
            tracer.trace_row(y, cancelled, &mut buffers, row)?;
        }
        Ok(())
    })
}

/// [`evaluate_optical_image`] on up to `threads` scoped worker threads, with a result that is
/// bit-identical to the serial one for every thread count.
///
/// Rows are handed out from a shared counter (a row's cost varies with how much of the stone
/// it crosses), but each finished row lands in the slot its index owns, so the pixel order, and
/// with it the image total (summed afterwards, serially, in row-major order, see
/// [`evaluate_with`]), does not depend on scheduling. `threads` is clamped to `1..=16` and to
/// the row count; `1` (and `wasm32`, which cannot spawn) runs the serial loop. The caller owns
/// the CPU budget.
///
/// Cancellation is checked per sample on every worker, exactly as in the serial pass, and the
/// first worker to see it stops the others at their next row.
///
/// # Errors
///
/// The errors of [`evaluate_optical_image`].
pub fn evaluate_optical_image_threaded(
    request: &OpticalImageRequest<'_>,
    threads: usize,
    cancelled: impl Fn() -> bool + Sync,
) -> Result<OpticalImage, OpticalImageError> {
    let threads = resolve_threads(Some(threads)).min(request.height.max(1) as usize);
    if threads == 1 {
        return image_on_this_thread(request, &cancelled);
    }
    evaluate_with(request, &cancelled, |tracer, pixels| {
        trace_rows_parallel(tracer, threads, &cancelled, pixels)
    })
}

/// Traces every row of `pixels` (`tracer.width` pixels each) on `threads` workers, the calling thread among them. A
/// worker claims the next unclaimed row, a disjoint `chunks_mut` slice of the image's own
/// preallocated pixels, until none is left or a worker has failed; no row is buffered or sorted.
/// On `Err` (cancellation) the image is dropped by the caller, so no partial image escapes.
fn trace_rows_parallel(
    tracer: &RowTracer<'_>,
    threads: usize,
    cancelled: &(impl Fn() -> bool + Sync),
    pixels: &mut [OpticalPixel],
) -> Result<(), OpticalImageError> {
    let rows = Mutex::new((0_u32..).zip(pixels.chunks_mut(tracer.width as usize)));
    let failed = AtomicBool::new(false);
    let (rows, failed) = (&rows, &failed);
    share_out((0..threads).collect(), |_: usize| {
        // One set of buffers per worker, made before it claims a row.
        let mut buffers = SampleBuffers::new();
        while !failed.load(Ordering::Relaxed) {
            let claimed = rows.lock().unwrap_or_else(PoisonError::into_inner).next();
            let Some((y, row)) = claimed else {
                break;
            };
            if let Err(error) = tracer.trace_row(y, cancelled, &mut buffers, row) {
                failed.store(true, Ordering::Relaxed);
                return Err(error);
            }
        }
        Ok(())
    })
    .into_iter()
    .collect()
}

#[cfg(test)]
mod tests;
