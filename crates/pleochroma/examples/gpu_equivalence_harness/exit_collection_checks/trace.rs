//! The measured scene and the CPU tracing of it, one pixel at a time.

use std::ops::Range;

use glam::DVec3;
use pleochroma::{
    geometry::{
        GpuFacetPlane, StandardGemCuts,
        tool::{PreparedTools, StoneGeometry},
    },
    optics::{
        materials::GemMaterial,
        raytracer::{
            Camera, Estimator, LightingPreset, StudioLights, build_plane_soa, hash_u32,
            intersect_polyhedron, pixel_rotations, sample_draws,
            surface::SurfaceScene,
            transport::{PreparedMaterial, TraceRay, TraceRequest, trace_spectral_ray_prepared},
        },
    },
    renderer::gpu::GpuFrameScene,
    simd::PlanesSoA32,
};

use super::gates::{PIXELS, SIZE, SIZE_U32, SPP_PER_BATCH};

/// The fixed camera and stone of the comparison.
pub struct View {
    pub camera: Camera,
    pub planes: Vec<GpuFacetPlane>,
    /// The pixels whose central ray hits the stone, row-major.
    pub stone: Vec<bool>,
}

impl View {
    pub fn fixed() -> Self {
        let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("fixed valid camera");
        let planes = StandardGemCuts::standard_round_brilliant();
        let stone = (0..PIXELS)
            .map(|pixel| {
                let ray = camera.generate_ray(
                    (pixel % SIZE) as f32,
                    (pixel / SIZE) as f32,
                    SIZE as f32,
                    SIZE as f32,
                    0.0,
                    0.0,
                );
                intersect_polyhedron(ray, &planes).is_some()
            })
            .collect();
        Self {
            camera,
            planes,
            stone,
        }
    }
}

/// The catalogue material of a measured stone.
///
/// # Errors
///
/// The name is not in the catalogue.
pub fn catalogue_material(name: &str) -> Result<GemMaterial, String> {
    GemMaterial::by_name(name).ok_or_else(|| format!("{name} missing from catalogue"))
}

/// The scene both the production renderer and the CPU trace.
pub fn exit_scene<'a>(view: &'a View, material: &'a GemMaterial) -> GpuFrameScene<'a> {
    GpuFrameScene {
        camera: &view.camera,
        width: SIZE_U32,
        height: SIZE_U32,
        planes: &view.planes,
        facet_finishes: &[],
        material,
        max_bounces: 12,
        environment: LightingPreset::RingLights.studio(1.0, 0.85, 0.95),
    }
}

/// What the CPU prepares once to trace pixels of one scene with one estimator.
pub struct PixelTracer<'a> {
    scene: &'a GpuFrameScene<'a>,
    estimator: Estimator,
    /// `None` traces the production draws; a salt randomizes them per pixel.
    seed: Option<u32>,
    plane_soa: PlanesSoA32,
    prepared: PreparedMaterial<'a>,
    lights: Option<StudioLights>,
}

impl<'a> PixelTracer<'a> {
    /// # Errors
    ///
    /// The material cannot be prepared.
    pub fn new(
        scene: &'a GpuFrameScene<'a>,
        estimator: Estimator,
        seed: Option<u32>,
    ) -> Result<Self, String> {
        let prepared = PreparedMaterial::try_new(scene.material)
            .map_err(|error| {
                format!("CPU {estimator:?}: the material cannot be prepared: {error}")
            })?
            .with_estimator(estimator);
        Ok(Self {
            scene,
            estimator,
            seed,
            plane_soa: build_plane_soa(scene.planes),
            prepared,
            lights: scene.environment.studio_lights(),
        })
    }

    /// The mean XYZ of one row-major pixel over the absolute sample indices `samples`, which
    /// must not be empty. `each` receives every sample's index and XYZ, in order.
    ///
    /// # Errors
    ///
    /// A sample with a non-finite component.
    pub fn pixel(
        &self,
        pixel: u32,
        samples: Range<u32>,
        mut each: impl FnMut(u32, DVec3),
    ) -> Result<DVec3, String> {
        let Self {
            scene,
            estimator,
            seed,
            ..
        } = *self;
        let draw_pixel = seed.map_or(pixel, |salt| hash_u32(pixel ^ salt));
        let rot = pixel_rotations(draw_pixel);
        let count = samples.end - samples.start;
        let mut sum = DVec3::ZERO;
        for sample in samples {
            let draws = sample_draws(draw_pixel, sample, &rot);
            let ray = scene.camera.generate_ray(
                (pixel % scene.width) as f32,
                (pixel / scene.width) as f32,
                scene.width as f32,
                scene.height as f32,
                draws.jitter_x,
                draws.jitter_y,
            );
            let xyz = trace_spectral_ray_prepared(
                TraceRequest::new(
                    TraceRay {
                        initial_ray: ray,
                        max_bounces: scene.max_bounces,
                        environment: scene.environment,
                        rng_seed: draws.seed,
                        hero_rand: draws.hero_rand,
                    },
                    StoneGeometry::planes_only(scene.planes),
                    &self.plane_soa,
                    PreparedTools::none(),
                    &[],
                )
                .with_studio_lights(self.lights.as_ref()),
                &self.prepared,
                None,
                SurfaceScene::IDEAL,
            );
            if let Some(component) = xyz.to_array().iter().position(|v| !v.is_finite()) {
                return Err(format!(
                    "CPU {estimator:?}, seed {seed:?}, pixel {pixel}, sample {sample}: component {component} is non-finite"
                ));
            }
            let xyz = xyz.as_dvec3();
            sum += xyz;
            each(sample, xyz);
        }
        Ok(sum / f64::from(count))
    }
}

/// One batch of the CPU: every pixel over the samples `0..SPP_PER_BATCH`.
///
/// # Errors
///
/// As [`PixelTracer::new`] and [`PixelTracer::pixel`].
pub fn cpu_frame(
    scene: &GpuFrameScene<'_>,
    estimator: Estimator,
    seed: Option<u32>,
) -> Result<Vec<DVec3>, String> {
    let tracer = PixelTracer::new(scene, estimator, seed)?;
    (0..scene.width * scene.height)
        .map(|pixel| tracer.pixel(pixel, 0..SPP_PER_BATCH, |_, _| {}))
        .collect()
}

/// Fixed production draws, with the original first block retained from the same trace.
pub fn fixed_cpu_frame(
    scene: &GpuFrameScene<'_>,
    estimator: Estimator,
) -> Result<(Vec<DVec3>, Vec<DVec3>), String> {
    let spp = super::gates::BATCHES_U32 * SPP_PER_BATCH;
    let pixel_count = scene.width.checked_mul(scene.height)
        .filter(|&pixels| pixels != 0)
        .ok_or_else(|| "invalid fixed CPU frame dimensions".to_owned())?;
    let parts = cpu_parts(pixel_count as usize);
    std::thread::scope(|scope| {
        let mut workers = Vec::with_capacity(parts);
        for worker in 0..parts {
            let range = cpu_work_range(pixel_count as usize, worker, parts);
            let start = u32::try_from(range.start).expect("start within the checked pixel count");
            let stop = u32::try_from(range.end).expect("end within the checked pixel count");
            workers.push(scope.spawn(move || {
                let tracer = PixelTracer::new(scene, estimator, None)?;
                (start..stop)
                    .map(|pixel| {
                        let mut first = DVec3::ZERO;
                        let mean = tracer.pixel(pixel, 0..spp, |sample, xyz| {
                            if sample < SPP_PER_BATCH {
                                first += xyz;
                            }
                        })?;
                        Ok((mean, first / f64::from(SPP_PER_BATCH)))
                    })
                    .collect::<Result<Vec<_>, String>>()
            }));
        }
        let mut means = Vec::with_capacity(pixel_count as usize);
        let mut paired = Vec::with_capacity(pixel_count as usize);
        for worker in workers {
            for (mean, first) in worker.join().map_err(|_| "a fixed CPU trace worker panicked")?? {
                means.push(mean);
                paired.push(first);
            }
        }
        Ok((means, paired))
    })
}

/// Runs the legacy per-salt CPU frame in parallel while retaining acquisition order.
pub fn independent_cpu_frames(
    scene: &GpuFrameScene<'_>,
    estimator: Estimator,
    salts: &[u32],
) -> Result<Vec<Vec<DVec3>>, String> {
    if salts.is_empty() || scene.width.checked_mul(scene.height).is_none_or(|pixels| pixels == 0) {
        return Err("invalid independent CPU frame dimensions or empty salt schedule".to_owned());
    }
    let parts = cpu_parts(salts.len());
    std::thread::scope(|scope| {
        let workers: Vec<_> = (0..parts)
            .map(|worker| {
                let part = &salts[cpu_work_range(salts.len(), worker, parts)];
                scope.spawn(move || {
                    part.iter()
                        .map(|&salt| cpu_frame(scene, estimator, Some(salt)))
                        .collect::<Result<Vec<_>, _>>()
                })
            })
            .collect();
        let mut frames = Vec::with_capacity(salts.len());
        for worker in workers {
            frames.extend(worker.join().map_err(|_| "an independent CPU trace worker panicked")??);
        }
        Ok(frames)
    })
}

/// Every row-major pixel of one absolute, unsalted draw block.
pub fn paired_cpu_block(
    tracer: &PixelTracer<'_>,
    samples: Range<u32>,
) -> Result<Vec<DVec3>, String> {
    if tracer.seed.is_some() || samples.end.checked_sub(samples.start) != Some(SPP_PER_BATCH) {
        return Err("paired CPU tracing requires an unsalted block of the prescribed length".to_owned());
    }
    let pixels = tracer.scene.width.checked_mul(tracer.scene.height)
        .filter(|&pixels| pixels != 0)
        .ok_or_else(|| "invalid paired CPU frame dimensions".to_owned())?;
    (0..pixels)
        .map(|pixel| tracer.pixel(pixel, samples.clone(), |_, _| {}))
        .collect()
}

pub fn cpu_parts(work: usize) -> usize {
    std::thread::available_parallelism().map_or(1, std::num::NonZero::get).min(work)
}

fn cpu_work_range(work: usize, worker: usize, workers: usize) -> Range<usize> {
    let (size, extra) = (work / workers, work % workers);
    let start = worker * size + worker.min(extra);
    let end = start + size + usize::from(worker < extra);
    start..end
}
