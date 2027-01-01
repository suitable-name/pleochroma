//! The interior segment of one bounce: the fluorescence free-path sampler, the scattering step
//! and the fluorescence vertex.

use super::{
    Flow, HERO_IDX, LightMis, PathState, build_ray_context, depolarize_and_scale,
    record_termination,
};
use crate::{
    optics::{
        fluorescence::sample_vertex,
        polarization::StokesVector,
        raytracer::{
            NUM_CHANNELS,
            absorption::apply_absorption_solved,
            sampling::{
                FLUORESCENCE_DIR_U_STREAM, FLUORESCENCE_DIR_V_STREAM, FLUORESCENCE_DISTANCE_STREAM,
                FLUORESCENCE_EMITTER_STREAM, FLUORESCENCE_EXCITATION_STREAM,
                FLUORESCENCE_MODE_STREAM, unit_draw,
            },
            scattering::{ScatterRayState, ScatterStep, ScatterStepOutcome, try_scatter_step},
            transport::PathTermination,
        },
    },
    renderer::env_map::SpectralBasis,
};
use glam::Vec3;

/// Upper bound on the expected number of fluorescence vertices the free-path sampler
/// of one segment aims for (`mu_s * segment <= CAP`): the sampling rate is
/// `min(mu_f, CAP / segment)`, and the estimator weights absorb the difference
/// (`mu_f / mu_s` at a vertex, `exp(mu_s * ell)` for a path that goes on). The plain
/// exponential at `mu_s = mu_f` is unbiased too, but a strongly emitting line
/// (`mu_f * segment` in the tens) would give the surviving paths weights of
/// `exp(mu_f * segment)`, an unusable variance; capped at 2 the largest such weight is 7.4.
const FLUORESCENCE_SAMPLING_CAP: f32 = 2.0;

/// Scales every channel's Stokes vector (polarization state kept).
fn scale_stokes(stokes: &mut [StokesVector; NUM_CHANNELS], weight: f32) {
    for s in &mut *stokes {
        *s = s.scale(weight);
    }
}

/// Where the fluorescence free-path sampler stopped one interior segment.
///
/// `segment_t` is where the scatter sampler must stop: the vertex if one fires first, else
/// the boundary. Without fluorescence `segment_t == hit_t` and nothing was drawn.
#[derive(Clone, Copy)]
pub(super) struct FluorescenceSegment {
    segment_t: f32,
    /// The vertex distance in scaled (absorption) units, when one fired before the boundary.
    vertex_t: Option<f32>,
    sampling_rate: f32,
}

impl PathState<'_> {
    /// Fluorescence: samples a vertex along the interior segment, competing with the
    /// scattering sample and the boundary (see `FLUORESCENCE_SAMPLING_CAP`). Without
    /// fluorescence (or once the single vertex was taken) nothing here draws.
    #[inline]
    pub(super) fn sample_fluorescence_segment(
        &self,
        bounce: u32,
        hit_t: f32,
    ) -> FluorescenceSegment {
        let mut segment_t = hit_t;
        let mut vertex_t = None;
        let mut sampling_rate = 0.0f32;
        let path_scale = self.scene.material.absorption_path_scale;
        if self.fluorescence_flags.armed && hit_t > 0.0 && path_scale > 0.0 {
            let segment_scaled = hit_t * path_scale;
            sampling_rate = self
                .fluorescence_rate
                .min(FLUORESCENCE_SAMPLING_CAP / segment_scaled);
            let u = unit_draw(self.rng_seed, bounce, FLUORESCENCE_DISTANCE_STREAM);
            let t_scaled = -(-u).ln_1p() / sampling_rate;
            if t_scaled < segment_scaled {
                segment_t = t_scaled / path_scale;
                vertex_t = Some(t_scaled);
            }
        }
        FluorescenceSegment {
            segment_t,
            vertex_t,
            sampling_rate,
        }
    }

    /// Attempts a Henyey-Greenstein scattering event along the interior segment before the
    /// facet is processed -- see `try_scatter_step`'s doc comment -- and takes the
    /// fluorescence vertex when it fired before the boundary.
    #[inline]
    pub(super) fn scatter_step(
        &mut self,
        bounce: u32,
        hit_t: f32,
        segment: FluorescenceSegment,
        termination_out: &mut Option<&mut (u32, PathTermination)>,
    ) -> Flow {
        let FluorescenceSegment {
            segment_t,
            vertex_t,
            sampling_rate,
        } = segment;
        let path_scale = self.scene.material.absorption_path_scale;
        let outcome = try_scatter_step(
            &ScatterStep {
                ctx: &self.mat_ctx,
                cache: &self.wavelength_cache,
                material: self.scene.material,
                is_extraordinary: self.is_extraordinary,
                solved: self.hero_mode.as_ref(),
                hit_t: segment_t,
                rng_seed: self.rng_seed,
                bounce,
                nee: self.nee_ctx,
                lambdas: &self.lambdas,
                camera_lambdas: &self.camera_lambdas,
                fluorescence_sampling_rate: sampling_rate,
                enable_exit_splitting: self.modes.exit_splitting,
                compat: self.exit_split_ctx.compat,
                facet_finishes: self.scene.facet_finishes,
                facet_surfaces: self.scene.surface.facet_surfaces,
                planes: self.scene.planes,
                remaining_bounces: self.bounce_limit().saturating_sub(bounce + 1),
                direction_match: self.exit_split_ctx.direction_match,
                #[cfg(test)]
                roulette_override: self.scatter_roulette_override,
            },
            ScatterRayState {
                current_ray: &mut self.current_ray,
                current_k: &mut self.current_k,
                stokes: &mut self.stokes,
                path_pdf: &mut self.path_pdf,
                split_radiance: self.exit_split_ctx.split_radiance,
                nee_xyz: &mut self.nee_xyz,
            },
        );
        self.record_scatter(&outcome);
        match outcome {
            ScatterStepOutcome::NotApplicable | ScatterStepOutcome::ReachedBoundary => {
                if let Some(t_scaled) = vertex_t {
                    return self.fluorescence_vertex(
                        bounce,
                        segment_t,
                        t_scaled,
                        sampling_rate,
                        termination_out,
                    );
                }
                // No vertex before the boundary: the path goes on, reweighted by the inverse
                // of that probability (1 / exp(-mu_s * ell)).
                if sampling_rate > 0.0 {
                    let g = (sampling_rate * hit_t * path_scale).exp();
                    scale_stokes(&mut self.stokes, g);
                }
                Flow::Facet
            }
            ScatterStepOutcome::ScatteredAndSurvived(phase_pdf_for_mis) => {
                // Scattered Stokes vectors are already depolarized, so the previous plane of
                // incidence does not apply: reset it, so the next facet hit applies no spurious
                // frame rotation.
                self.prev_plane_normal = None;
                self.hero_mode = None;
                // Carry the competing phase density until an escape or a new direction draw.
                self.pending_light_mis =
                    phase_pdf_for_mis.map(|(pdf, dir)| LightMis::Scatter { pdf, dir });
                Flow::Next
            }
            ScatterStepOutcome::ScatteredAndTerminated => {
                record_termination(termination_out, bounce, PathTermination::ScatterAbsorbed);
                Flow::Stop
            }
        }
    }

    /// The fluorescence vertex fired before the boundary: the medium's extinction up to it is
    /// already applied for a scattering material (`try_scatter_step`), else the Beer-Lambert
    /// absorption of the stretch to the vertex is applied here. The path then continues from
    /// the vertex in an isotropic direction at the excitation wavelength, with no further
    /// vertex.
    #[inline]
    fn fluorescence_vertex(
        &mut self,
        bounce: u32,
        segment_t: f32,
        t_scaled: f32,
        sampling_rate: f32,
        termination_out: &mut Option<&mut (u32, PathTermination)>,
    ) -> Flow {
        let material = self.scene.material;
        if !material.scatters() {
            apply_absorption_solved(
                &self.mat_ctx,
                &self.wavelength_cache,
                (
                    self.current_k,
                    self.is_extraordinary,
                    self.hero_mode.as_ref(),
                ),
                segment_t,
                &mut self.stokes,
            );
        }
        let rng_seed = self.rng_seed;
        let Some(vertex) = sample_vertex(
            self.scene.fluorescence,
            self.camera_lambdas[0],
            unit_draw(rng_seed, bounce, FLUORESCENCE_EMITTER_STREAM),
            unit_draw(rng_seed, bounce, FLUORESCENCE_EXCITATION_STREAM),
        ) else {
            record_termination(termination_out, bounce, PathTermination::RussianRoulette);
            return Flow::Stop;
        };
        // Estimator weight: the rate ratio of the capped sampler, the reweighting of its
        // truncated exponential (`exp(mu_s * t)`), and the photon-energy ratio of the Stokes
        // shift.
        let weight = (self.fluorescence_rate / sampling_rate)
            * (sampling_rate * t_scaled).exp()
            * vertex.energy_ratio;
        depolarize_and_scale(&mut self.stokes, weight);
        let z = (-2.0f32).mul_add(unit_draw(rng_seed, bounce, FLUORESCENCE_DIR_U_STREAM), 1.0);
        let phi = std::f32::consts::TAU * unit_draw(rng_seed, bounce, FLUORESCENCE_DIR_V_STREAM);
        // The product is named so no fused multiply-add is formed: transport results are pinned
        // bit for bit (goldens, twins).
        let z_sq = z * z;
        let r = (1.0 - z_sq).max(0.0).sqrt();
        let new_dir = Vec3::new(r * phi.cos(), r * phi.sin(), z);
        self.current_ray.origin += segment_t * self.current_ray.dir;
        self.current_ray.dir = new_dir;
        self.current_k = new_dir;
        self.prev_plane_normal = None;
        self.lambdas = [vertex.lambda_ex; NUM_CHANNELS];
        // The solved hero mode belongs to the old wavelengths and direction.
        self.hero_mode = None;
        self.exit_split_ctx.spectral_bases = self.lambdas.map(SpectralBasis::at);
        self.nee_ctx.spectral_bases = self.exit_split_ctx.spectral_bases;
        self.record_fluoresce();
        (self.mat_ctx, self.wavelength_cache) = build_ray_context(
            material,
            self.lambdas,
            HERO_IDX,
            self.modes.internal_mode_coupling,
            self.scene.zone_kernels,
            self.scene.tables,
        );
        // The emission is unpolarized and its direction new, so the mode of the old direction
        // means nothing: each of the two modes of the new wave normal carries half the energy,
        // and drawing one with probability 1/2 leaves the weight unchanged.
        if self.mat_ctx.is_anisotropic {
            self.is_extraordinary = unit_draw(rng_seed, bounce, FLUORESCENCE_MODE_STREAM) < 0.5;
        }
        self.fluorescence_flags.armed = false;
        Flow::Next
    }
}

#[cfg(test)]
mod contribution_tests;
#[cfg(test)]
mod tests;
