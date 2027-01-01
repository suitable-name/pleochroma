//! One image row of a CPU batch: the per-pixel sample loop of `render_prepared_batch`.

use super::super::scene_snapshot::SceneSnapshot;
use crate::bridge::StopCheck;
use glam::Vec3;
use pleochroma::{
    geometry::tool::{PreparedTools, StoneGeometry},
    optics::raytracer::{
        Camera, EnvironmentSource, FacetFinish, FrameSolveReport, StudioLights, add_finite_sample,
        pixel_rotations, sample_draws,
        surface::SurfaceScene,
        transport::{
            PreparedMaterial, TraceRay, TraceRequest, trace_spectral_ray_prepared_reported,
        },
    },
    simd::PlanesSoA32,
};

/// What every row of one batch shares, built once per batch.
pub(super) struct BatchTrace<'a> {
    /// The camera the rays start from.
    pub(super) camera: &'a Camera,
    /// The scene: bounce limit and the lighting data of the trace.
    pub(super) scene: &'a SceneSnapshot,
    /// The image's width and height in pixels.
    pub(super) size: (u32, u32),
    /// Samples per pixel of this batch, and how many samples earlier batches took.
    pub(super) samples: (u32, u32),
    /// The environment the rays leave the stone into.
    pub(super) environment: EnvironmentSource<'a>,
    /// The stone's planes and tools.
    pub(super) geom: StoneGeometry<'a>,
    /// The plane arena (depends on the active planes alone).
    pub(super) plane_soa: &'a PlanesSoA32,
    /// Each tool's pieces.
    pub(super) prepared_tools: &'a PreparedTools,
    /// The material with its render physics.
    pub(super) prepared: &'a PreparedMaterial<'a>,
    /// The facet finishes (empty when the girdle toggle is off).
    pub(super) finishes: &'a [FacetFinish],
    /// The studio lights of the environment, if it has any.
    pub(super) lights: Option<&'a StudioLights>,
    /// The facet surfaces of the design.
    pub(super) surface: SurfaceScene<'a>,
    /// Asked before every sample; `true` ends the batch.
    pub(super) stop: StopCheck<'a>,
}

impl BatchTrace<'_> {
    /// Traces image row `y` into `row`: every sample of the batch for every pixel, added to
    /// what the pixel holds, and records the samples that lost light to a failed field solve.
    /// `false` when the row was stopped: the pixels from the stopped one on are untouched.
    pub(super) fn trace_row(
        &self,
        y: usize,
        row: &mut [Vec3],
        report: &mut FrameSolveReport,
    ) -> bool {
        let (width, height) = self.size;
        let (batch_spp, samples_already_done) = self.samples;
        let width_usize = width as usize;
        for (x, pixel) in row.iter_mut().enumerate() {
            let global_pixel_idx = u32::try_from(y * width_usize + x)
                .expect("pixel index fits u32: export dimensions are capped");
            let mut sample_sum = Vec3::ZERO;

            // Per-pixel rotations for the jitter and hero-wavelength draws. Must match
            // `trace_into` in `apps/pleochroma-worker/src/render_core/mod.rs`; both use the
            // shared `sampling` functions.
            let rot = pixel_rotations(global_pixel_idx);

            for s_idx in 0..batch_spp {
                if (self.stop)() {
                    return false;
                }
                let global_sample = samples_already_done + s_idx;
                let draws = sample_draws(global_pixel_idx, global_sample, &rot);

                let ray = self.camera.generate_ray(
                    x as f32,
                    y as f32,
                    width as f32,
                    height as f32,
                    draws.jitter_x,
                    draws.jitter_y,
                );

                // Empty `facet_finishes` (girdle toggle off) makes this equal to
                // `trace_spectral_ray`.
                let (sample, failed) = trace_spectral_ray_prepared_reported(
                    TraceRequest {
                        ray: TraceRay {
                            initial_ray: ray,
                            max_bounces: self.scene.max_bounces,
                            environment: self.environment,
                            rng_seed: draws.seed,
                            hero_rand: draws.hero_rand,
                        },
                        geom: self.geom,
                        plane_soa: self.plane_soa,
                        prepared_tools: self.prepared_tools,
                        facet_finishes: self.finishes,
                        fluorescence: &self.scene.fluorescence,
                        studio_lights: self.lights,
                    },
                    self.prepared,
                    None,
                    self.surface,
                );
                report.record(global_pixel_idx, failed);
                // Non-finite samples are dropped but still counted.
                add_finite_sample(&mut sample_sum, sample);
            }

            *pixel += sample_sum;
        }
        true
    }
}
