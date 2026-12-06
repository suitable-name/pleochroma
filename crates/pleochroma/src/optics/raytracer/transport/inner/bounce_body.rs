//! The bounce loop's body.
//!
//! [`trace_spectral_ray_core`] builds a [`PathState`] holding the loop's locals and runs
//! [`PathState::run_bounce`] per iteration. Each helper below is one block of an iteration. The
//! floating-point expressions keep their evaluation order, which the WGSL twin follows. A
//! `continue` or `break` of the loop is the [`Flow`] return value.

#[cfg(debug_assertions)]
use super::debug_assert_inside_gem_matches_geometry;
use super::{
    TraceScene, TraceSwitches, apply_interior_segment, build_ray_context, cached_studio_rig,
    capture_primary_hit, facet_finish_for, record_termination, shading_normal_for_hit,
};
use crate::{
    geometry::tool::StoneGeometry,
    optics::{
        fluorescence::sample_vertex,
        materials::GemMaterial,
        polarization::StokesVector,
        raytracer::{
            MAX_TRACER_BOUNCES, NUM_CHANNELS,
            absorption::{apply_absorption, rotate_stokes_to_plane_of_incidence},
            camera::{FacetFinish, HitRecord, Ray},
            color::{
                apply_von_kries_white_balance, integrate_channels_to_xyz,
                integrate_channels_to_xyz_families, integrate_collected_to_xyz,
            },
            environment::{EnvironmentSource, environment_white_balance},
            estimator::Estimator,
            intersect_stone::intersect_stone_soa_side,
            refraction::{
                ExitSplitCtx, RayMaterialContext, RayWavelengthCache,
                compute_bounce_refraction_geometry, context::ExitCollect,
            },
            sampling::{
                FLUORESCENCE_DIR_U_STREAM, FLUORESCENCE_DIR_V_STREAM, FLUORESCENCE_DISTANCE_STREAM,
                FLUORESCENCE_EMITTER_STREAM, FLUORESCENCE_EXCITATION_STREAM, unit_draw,
            },
            scattering::{NeeContext, ScatterStepOutcome, try_scatter_step},
            surface::EdgeBand,
            transport::{
                PathTermination,
                bounce::{apply_collect_roulette, apply_russian_roulette, dispatch_bounce},
                path_events::{PathEvents, event_kind},
                reference::{KeptFn, ReferenceSample},
                wrapped_hero_wavelengths,
            },
        },
    },
    renderer::{
        env_map::SpectralBasis,
        path_cache::signature::{BRANCH_SIG_SEED, branch_step, pack_sig},
    },
};
use glam::Vec3;

mod events_hooks;
mod miss;
mod surface_hooks;

#[cfg(test)]
mod flush_tests;

/// Upper bound on the expected number of fluorescence vertices the free-path sampler
/// of one segment aims for (`mu_s * segment <= CAP`): the sampling rate is
/// `min(mu_f, CAP / segment)`, and the estimator weights absorb the difference
/// (`mu_f / mu_s` at a vertex, `exp(mu_s * ell)` for a path that goes on). The plain
/// exponential at `mu_s = mu_f` is unbiased too, but a strongly emitting line
/// (`mu_f * segment` in the tens) would give the surviving paths weights of
/// `exp(mu_f * segment)`, an unusable variance; capped at 2 the largest such weight is 7.4.
const FLUORESCENCE_SAMPLING_CAP: f32 = 2.0;

/// Which slot of `lambdas` (and every other per-channel array) holds the wavelength driving
/// the shared geometric path. Provably 0 for every invocation under this construction
/// (`lambdas[0] == lambda_hero` identically), but named so the code documents which channel
/// plays the hero role.
const HERO_IDX: usize = 0;

/// Sets every channel's Stokes vector to unpolarized light of `weight` times its
/// current intensity: the fluorescence emission is isotropic and unpolarized, and so is the
/// light reflected by the glossy tray (with the Fresnel reflectance as the weight).
fn depolarize_and_scale(stokes: &mut [StokesVector; NUM_CHANNELS], weight: f32) {
    for s in &mut *stokes {
        *s = StokesVector::unpolarized(s.intensity() * weight);
    }
}

/// Scales every channel's Stokes vector (polarization state kept).
fn scale_stokes(stokes: &mut [StokesVector; NUM_CHANNELS], weight: f32) {
    for s in &mut *stokes {
        *s = s.scale(weight);
    }
}

/// Applies the surface-glare scale to every channel's Stokes vector. Called only for a
/// camera path whose first event is the polished specular reflection off the stone's
/// surface (it never entered), and only when the scale is below one.
fn apply_surface_glare(stokes: &mut [StokesVector; NUM_CHANNELS], surface_glare: f32) {
    for s in &mut *stokes {
        *s = s.scale(surface_glare);
    }
}

/// Debug-only checks that a fluorescent scene is one the vertex sampler supports.
///
/// Emitters are `PerMm`-only: the pseudo-extinction is in 1/mm and the vertex sampling scales
/// the segment by `absorption_path_scale`. A `ModelUnit` material's scale is
/// `(W / 7) / MODEL_UNIT_FACE_UP_PATH`, which would make its emitters fluoresce about 2.5x
/// (1 / K) too weakly. Only `PerMm` physics recipes carry emitters.
fn debug_assert_fluorescence_supported(material: &GemMaterial, fluorescent: bool) {
    debug_assert!(
        !fluorescent
            || material.absorption_unit == crate::optics::materials::AbsorptionUnit::PerMm
            || material.absorption_path_scale.to_bits() == 1.0_f32.to_bits(),
        "fluorescent emitters need a PerMm material (or an unscaled bare one)"
    );
}

/// What the bounce loop does after one of the body's blocks.
enum Flow {
    /// Fall through to the next block of the same iteration.
    Facet,
    /// A `continue` of the loop: go straight to the next bounce.
    Next,
    /// A `break` of the loop: the path is finished.
    Stop,
}

/// Where the fluorescence free-path sampler stopped one interior segment.
///
/// `segment_t` is where the scatter sampler must stop: the vertex if one fires first, else
/// the boundary. Without fluorescence `segment_t == hit_t` and nothing was drawn.
#[derive(Clone, Copy)]
struct FluorescenceSegment {
    segment_t: f32,
    /// The vertex distance in scaled (absorption) units, when one fired before the boundary.
    vertex_t: Option<f32>,
    sampling_rate: f32,
}

/// Every local the bounce loop carried, gathered so each block of it can be its own method.
#[expect(
    clippy::struct_excessive_bools,
    reason = "the former locals of the bounce loop; the flags are independent per-path switches"
)]
struct PathState<'a> {
    scene: TraceScene<'a>,
    rng_seed: u32,
    /// The surface-glare scale clamped to `[0, 1]` at the boundary; a NaN fails the
    /// `< 1.0` test in the facet block and so behaves as off.
    surface_glare: f32,
    enable_internal_mode_coupling: bool,
    /// Exit-event splitting after the fluorescence override (its companions would all be
    /// the same wavelength, so a fluorescent scene turns it off).
    exit_splitting: bool,
    /// The exit-collection estimator is on for this trace: it was asked for and nothing rules
    /// it out (no NEE, no fluorescence, an ideal surface, exit splitting on, and no Tray
    /// Reflection: `environment.tray_mirror()` is `None`, and a stone without tools).
    collect_active: bool,
    /// The collected exit leaves with their spectral-MIS weight applied, integrated by the
    /// plain comb sum in [`Self::finish_with_mask`]; all zero without exit collection.
    collected: [f32; NUM_CHANNELS],
    fluorescent: bool,
    /// Corrects the importance-sampled camera wavelength; 1 and unused without fluorescence.
    camera_weight: f32,
    /// The wavelengths the camera integrates the result at; `lambdas` itself moves to the
    /// excitation wavelength at a fluorescence vertex.
    camera_lambdas: [f32; NUM_CHANNELS],
    fluorescence_rate: f32,
    /// Whether this path may still take its (single) fluorescence vertex.
    fluorescence_armed: bool,
    lambdas: [f32; NUM_CHANNELS],
    stokes: [StokesVector; NUM_CHANNELS],
    radiance: [f32; NUM_CHANNELS],
    /// Integrated XYZ of NEE deposits, summed into the result however the path terminates. A
    /// Henyey-Greenstein scattering-point deposit is integrated at once with that moment's
    /// `path_pdf`/`compat`, so the final post-loop weights must not apply to it (see
    /// `scattering::hg`'s "NEE spectral weighting" note).
    ///
    /// A Tray Reflection's floor deposits go here too (`flush_radiance_to_nee`), for the same
    /// reason: the reflected continuation changes the weight of what follows the floor, never of
    /// what came before it.
    nee_xyz: Vec3,
    /// Per-channel running density of "technique k (channel k as hero) would have generated
    /// this exact realized path". Starts at 1.0 for every channel.
    path_pdf: [f32; NUM_CHANNELS],
    current_ray: Ray,
    /// The wave normal `k`, tracked alongside `current_ray.dir` (the Poynting/energy
    /// direction `S`); starts equal to the initial ray direction (k == S in isotropic air).
    current_k: Vec3,
    inside_gem: bool,
    /// `None` until the first plane of incidence is recorded, so no spurious frame rotation
    /// applies at the very first surface.
    prev_plane_normal: Option<Vec3>,
    /// Which eigenmode the ray inside the crystal was stochastically assigned at its most
    /// recent air->crystal entry; carried across internal bounces until it exits. For a
    /// UNIAXIAL material this is the ordinary/extraordinary split; for a BIAXIAL one it is
    /// a plain two-valued selector (`false` = mode A, the lower-index root).
    is_extraordinary: bool,
    mat_ctx: RayMaterialContext<'a>,
    wavelength_cache: RayWavelengthCache,
    /// Per-trace context for exit-event spectral splitting, with the staging accumulator
    /// `split_radiance` it borrows.
    exit_split_ctx: ExitSplitCtx<'a>,
    /// Set when the path escapes to the environment, which commits `split_radiance` at the end
    /// of the path. A bounce off the glossy tray commits it through
    /// [`Self::flush_radiance_to_nee`] instead.
    path_escaped: bool,
    nee_ctx: NeeContext<'a>,
    /// The one piece of state that carries from a scatter event to its VERY NEXT loop
    /// iteration -- see `ScatterStepOutcome::ScatteredAndSurvived`'s doc comment.
    pending_light_mis: Option<(f32, Vec3)>,
    /// The attribution recorder, written by the `record_*` hooks and never read here.
    events: Option<&'a mut PathEvents>,
    /// The reference tracer's signature accumulator and `kept` callback; `None` (every
    /// production trace) leaves the whole loop as it was without the field.
    reference: Option<ReferenceState<'a>>,
}

/// The reference tracer's per-sample state: the running branch signature of the hero's path, the
/// number of facet events folded into it and the `kept` callback.
struct ReferenceState<'a> {
    sig: [u32; 2],
    /// Facet events accumulated so far; a path with none (a camera ray that missed the stone)
    /// is never offered to `kept`.
    events: u32,
    kept: Option<&'a KeptFn<'a>>,
}

/// The optional out-parameters of [`trace_spectral_ray_core`]: primary hit, termination
/// `(bounces, reason)` and the attribution recorder.
type TraceOutputs<'a> = (
    Option<&'a mut Option<HitRecord>>,
    Option<&'a mut (u32, PathTermination)>,
    Option<&'a mut PathEvents>,
);

/// The shared bounce loop's body: see `inner::trace_spectral_ray_inner` for the contract.
pub(super) fn trace_spectral_ray_core(
    scene: &TraceScene<'_>,
    initial_ray: Ray,
    rng_seed: u32,
    hero_rand: f32,
    switches: TraceSwitches,
    outputs: TraceOutputs<'_>,
) -> Vec3 {
    let (mut primary_hit_out, mut termination_out, events) = outputs;
    // Staging accumulator of exit-event splitting. A split channel's contribution waits here and
    // joins `radiance` only if the hero path escapes (see `ExitSplitCtx::split_radiance`). A
    // bounce off the glossy tray flushes it into `nee_xyz` instead.
    let mut split_radiance = [0.0f32; NUM_CHANNELS];
    let mut path = PathState::new(
        *scene,
        initial_ray,
        rng_seed,
        hero_rand,
        switches,
        &mut split_radiance,
    );
    path.events = events;
    for bounce in 0..path.bounce_limit() {
        let flow = path.run_bounce(bounce, &mut primary_hit_out, &mut termination_out);
        if matches!(flow, Flow::Stop) {
            break;
        }
    }
    path.finish()
}

/// [`trace_spectral_ray_core`] as the reference tracer: the same loop with the branch signature
/// accumulated beside each facet event, and the `kept` zeroing before the spectral integration.
/// The caller sets `exit_splitting = false` and `DirectionMatch::Exact` in `switches`.
pub(super) fn trace_spectral_ray_core_reference(
    scene: &TraceScene<'_>,
    initial_ray: Ray,
    rng_seed: u32,
    hero_rand: f32,
    switches: TraceSwitches,
    (mut primary_hit_out, kept): (Option<&mut Option<HitRecord>>, Option<&KeptFn<'_>>),
) -> ReferenceSample {
    let mut split_radiance = [0.0f32; NUM_CHANNELS];
    let mut path = PathState::new(
        *scene,
        initial_ray,
        rng_seed,
        hero_rand,
        switches,
        &mut split_radiance,
    );
    path.reference = Some(ReferenceState {
        sig: BRANCH_SIG_SEED,
        events: 0,
        kept,
    });
    let mut termination_out = None;
    for bounce in 0..path.bounce_limit() {
        let flow = path.run_bounce(bounce, &mut primary_hit_out, &mut termination_out);
        if matches!(flow, Flow::Stop) {
            break;
        }
    }
    path.finish_reference()
}

/// Whether a trace runs the collected (exit-collection) estimator: `estimator` asks for it and
/// every condition it needs holds.
fn collect_estimator_active(
    scene: &TraceScene<'_>,
    estimator: Estimator,
    enable_nee: bool,
    enable_exit_splitting: bool,
) -> bool {
    // The collected leaves are weighted over the exit-splitting families, and their
    // throughput corrections (a rough polish) are not modelled: both must hold.
    estimator == Estimator::ExitCollection
        && !enable_nee
        && enable_exit_splitting
        && scene.surface.is_ideal()
        // A leaf of the collected estimator cannot follow a bounce off the glossy tray (it
        // is a single environment lookup), so a Tray Reflection switches the estimator off.
        && scene.environment.tray_mirror().is_none()
        // A stone with tools (concave cuts) runs the branching estimator on every engine: a
        // collected leaf could re-enter it, and the GPU declines it too, so a hybrid frame
        // never mixes the two estimators.
        && scene.tools.is_empty()
}

impl<'a> PathState<'a> {
    /// The number of iterations of the bounce loop: the scene's `max_bounces`, at most
    /// [`MAX_TRACER_BOUNCES`].
    #[inline]
    fn bounce_limit(&self) -> u32 {
        self.scene.max_bounces.min(MAX_TRACER_BOUNCES)
    }

    /// The per-trace setup: camera spectrum (the hero comb, or the single fluorescence
    /// wavelength), the material/wavelength caches, and the exit-split and NEE contexts.
    ///
    /// Hero is drawn over the full visible range [380, 780) with wraparound, so a hero draw
    /// `h` and `h + channel_width` generate the same 8-member comb, cyclically rotated --
    /// each member is equally likely to be drawn as hero, the premise spectral MIS requires.
    /// A scene with fluorescence traces SINGLE-wavelength paths instead: all channels carry
    /// the one camera wavelength `lambda_em` (see `Fluorescence::camera_wavelength`), so the
    /// in-medium vertex can switch the whole path to the excitation wavelength and the image
    /// still converges unbiased.
    fn new(
        scene: TraceScene<'a>,
        initial_ray: Ray,
        rng_seed: u32,
        hero_rand: f32,
        switches: TraceSwitches,
        split_radiance: &'a mut [f32; NUM_CHANNELS],
    ) -> Self {
        let TraceSwitches {
            internal_mode_coupling: enable_internal_mode_coupling,
            exit_splitting: enable_exit_splitting,
            nee: enable_nee,
            direction_match,
            estimator,
        } = switches;
        let material = scene.material;
        let fluorescence = scene.fluorescence;
        let environment = scene.environment;
        // A zoned medium is not homogeneous: the vertex sampler (a single exponential clock at one
        // rate) does not apply to it, so a zoned material traces without fluorescence.
        let fluorescent = !fluorescence.is_empty() && material.zoning.is_none();
        let enable_exit_splitting = enable_exit_splitting && !fluorescent;
        let collect_active =
            collect_estimator_active(&scene, estimator, enable_nee, enable_exit_splitting);
        let (camera_wavelength, camera_weight) = if fluorescent {
            fluorescence.camera_wavelength(hero_rand)
        } else {
            (0.0, 1.0)
        };
        let lambdas: [f32; NUM_CHANNELS] = if fluorescent {
            [camera_wavelength; NUM_CHANNELS]
        } else {
            wrapped_hero_wavelengths(hero_rand)
        };
        let camera_lambdas = lambdas;
        debug_assert_fluorescence_supported(material, fluorescent);
        let fluorescence_rate = if fluorescent {
            fluorescence.pseudo_extinction(camera_lambdas[0])
        } else {
            0.0
        };
        let (mat_ctx, wavelength_cache) = build_ray_context(
            material,
            lambdas,
            HERO_IDX,
            enable_internal_mode_coupling,
            scene.zone_kernels,
            scene.tables,
        );
        // Built once per trace and shared: the exit-split probes read it through
        // `exit_split_ctx.studio_rig`, and the escape lookup in `accumulate_miss_radiance`
        // borrows that same instance. It depends only on `(light_yaw, light_pitch)`, so the
        // single build is value-identical to rebuilding it at each use.
        let studio_rig = match environment {
            EnvironmentSource::Studio {
                light_yaw,
                light_pitch,
                ..
            } => Some(cached_studio_rig(light_yaw, light_pitch)),
            EnvironmentSource::HdrMap { .. } => None,
        };
        let exit_split_ctx = ExitSplitCtx {
            plane_soa: scene.plane_soa,
            tools: scene.tools,
            environment,
            studio_rig,
            // Unit direction from the stone back towards the eye: the lit lighting models
            // darken exit directions inside the head-shadow cone around it. Per pixel
            // rather than the camera axis, so the cone is centred where this pixel's eye is.
            observer: -initial_ray.dir,
            split_radiance,
            enabled: enable_exit_splitting,
            compat: [u8::MAX; NUM_CHANNELS],
            split_mis_weight: 1.0,
            direction_match,
            spectral_bases: lambdas.map(SpectralBasis::at),
        };
        let nee_ctx = NeeContext {
            environment,
            plane_soa: scene.plane_soa,
            tools: scene.tools,
            enabled: enable_nee,
            edge_band: EdgeBand::of(&scene.surface.edge, scene.planes, !scene.tools.is_empty()),
        };
        Self {
            scene,
            rng_seed,
            surface_glare: scene.surface_glare.clamp(0.0, 1.0),
            enable_internal_mode_coupling,
            exit_splitting: enable_exit_splitting,
            collect_active,
            collected: [0.0f32; NUM_CHANNELS],
            fluorescent,
            camera_weight,
            camera_lambdas,
            fluorescence_rate,
            fluorescence_armed: fluorescence_rate > 0.0,
            lambdas,
            stokes: [StokesVector::unpolarized(1.0); NUM_CHANNELS],
            radiance: [0.0f32; NUM_CHANNELS],
            nee_xyz: Vec3::ZERO,
            path_pdf: [1.0f32; NUM_CHANNELS],
            current_ray: initial_ray,
            current_k: initial_ray.dir,
            inside_gem: false,
            prev_plane_normal: None,
            is_extraordinary: false,
            mat_ctx,
            wavelength_cache,
            exit_split_ctx,
            path_escaped: false,
            nee_ctx,
            pending_light_mis: None,
            events: None,
            reference: None,
        }
    }

    /// One iteration of the bounce loop: intersect, miss/escape handling, the interior
    /// segment (fluorescence + scattering), then the facet event.
    #[inline]
    fn run_bounce(
        &mut self,
        bounce: u32,
        primary_hit_out: &mut Option<&mut Option<HitRecord>>,
        termination_out: &mut Option<&mut (u32, PathTermination)>,
    ) -> Flow {
        let scene = self.scene;
        // Consumed unconditionally every iteration: meaningful only if THIS iteration's ray
        // turns out to have escaped directly; otherwise silently dropped, which is correct
        // -- a phase-sampled continuation that instead hits more geometry has no competing
        // NEE sample to weigh itself against.
        let phase_pdf_for_mis_this_check = self.pending_light_mis.take();
        // With no tools this is `intersect_polyhedron_soa` exactly. On a concave stone a
        // hit after an exit is a legitimate re-entry across the cavity, not an error.
        let (hit, entering) = intersect_stone_soa_side(
            self.current_ray,
            scene.plane_soa,
            scene.planes.len(),
            scene.tools,
        )
        .map_or((None, None), |(hit, entering)| (Some(hit), entering));
        // Denoiser wiring: the primary ray's first-hit depth/normal/facet index feed the
        // A-Trous denoiser's guide buffers. Captured only at bounce 0, which is
        // unambiguously the hero channel's own first hit.
        capture_primary_hit(primary_hit_out, bounce, hit);
        // A ray inside a convex stone that the intersection loses (its exit facet lies within
        // the restart offset) leaves through the nearest facet it faces.
        let hit = hit.or_else(|| self.interior_exit_hit());
        let Some(hit_rec) = hit else {
            let flow = self.handle_miss(bounce, phase_pdf_for_mis_this_check, termination_out);
            // A bounce off the glossy tray is not the end of the path: nothing is recorded.
            if matches!(flow, Flow::Stop) {
                self.record_miss(bounce);
            }
            return flow;
        };
        // Concave stones only: the stretch of ray ending at this hit is in the material exactly
        // when the hit is an exit. The toggle in `dispatch_bounce` agrees with that, unless a
        // `1e-4` restart stepped over a second surface within `1e-4` of the one it crossed (a
        // tool's rim on a facet, the crease of two tools). The intersection's own state is then
        // the one to trace by.
        if let Some(entering) = entering {
            self.inside_gem = !entering;
        }
        #[cfg(debug_assertions)]
        debug_assert_inside_gem_matches_geometry(
            StoneGeometry {
                planes: scene.planes,
                tools: scene.tools,
            },
            self.current_ray,
            hit_rec.t,
            self.inside_gem,
        );
        if self.inside_gem {
            let segment = self.sample_fluorescence_segment(bounce, hit_rec.t);
            match self.scatter_step(bounce, hit_rec.t, segment, termination_out) {
                Flow::Facet => {}
                flow => return flow,
            }
        }
        self.facet_event(
            bounce,
            hit_rec,
            phase_pdf_for_mis_this_check,
            termination_out,
        )
    }

    /// Fluorescence: samples a vertex along the interior segment, competing with the
    /// scattering sample and the boundary (see `FLUORESCENCE_SAMPLING_CAP`). Without
    /// fluorescence (or once the single vertex was taken) nothing here draws.
    #[inline]
    fn sample_fluorescence_segment(&self, bounce: u32, hit_t: f32) -> FluorescenceSegment {
        let mut segment_t = hit_t;
        let mut vertex_t = None;
        let mut sampling_rate = 0.0f32;
        let path_scale = self.scene.material.absorption_path_scale;
        if self.fluorescence_armed && hit_t > 0.0 {
            let segment_scaled = hit_t * path_scale;
            sampling_rate = self
                .fluorescence_rate
                .min(FLUORESCENCE_SAMPLING_CAP / segment_scaled);
            let u = unit_draw(self.rng_seed, bounce, FLUORESCENCE_DISTANCE_STREAM);
            let t_scaled = -((1.0 - u).max(1e-7).ln()) / sampling_rate;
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
    fn scatter_step(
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
        let origin_before = self.current_ray.origin;
        let outcome = try_scatter_step(
            &self.mat_ctx,
            &self.wavelength_cache,
            self.scene.material,
            self.is_extraordinary,
            &mut self.current_ray,
            &mut self.current_k,
            segment_t,
            self.rng_seed,
            bounce,
            &mut self.stokes,
            &mut self.path_pdf,
            self.exit_split_ctx.split_radiance,
            self.nee_ctx,
            &self.lambdas,
            &mut self.nee_xyz,
            self.exit_splitting,
            self.exit_split_ctx.compat,
            self.scene.facet_finishes,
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
                if sampling_rate > 0.0 {
                    // Scattered at distance `s` with the vertex clock not having fired:
                    // weight `exp(mu_s * s)`.
                    let s = (self.current_ray.origin - origin_before).length() * path_scale;
                    scale_stokes(&mut self.stokes, (sampling_rate * s).exp());
                }
                // Scattered Stokes vectors are already depolarized, so the previous plane of
                // incidence does not apply: reset it, so the next facet hit applies no spurious
                // frame rotation.
                self.prev_plane_normal = None;
                // Consumed by the VERY NEXT iteration's escape check, and only there.
                self.pending_light_mis = phase_pdf_for_mis;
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
            apply_absorption(
                &self.mat_ctx,
                &self.wavelength_cache,
                self.current_k,
                self.is_extraordinary,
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
        #[expect(
            clippy::suboptimal_flops,
            reason = "transport results are pinned bit for bit (goldens, twins); a fused `1 - z*z` rounds once and moves the last bit"
        )]
        let r = (1.0 - z * z).max(0.0).sqrt();
        let new_dir = Vec3::new(r * phi.cos(), r * phi.sin(), z);
        self.current_ray.origin += segment_t * self.current_ray.dir;
        self.current_ray.dir = new_dir;
        self.current_k = new_dir;
        self.prev_plane_normal = None;
        self.lambdas = [vertex.lambda_ex; NUM_CHANNELS];
        self.exit_split_ctx.spectral_bases = self.lambdas.map(SpectralBasis::at);
        self.record_fluoresce();
        (self.mat_ctx, self.wavelength_cache) = build_ray_context(
            material,
            self.lambdas,
            HERO_IDX,
            self.enable_internal_mode_coupling,
            self.scene.zone_kernels,
            self.scene.tables,
        );
        self.fluorescence_armed = false;
        Flow::Next
    }

    /// The facet event of one bounce: edge-rounded shading normal, Stokes frame rotation,
    /// interior absorption, refraction geometry, the TIR/reflect/refract (or frosted)
    /// dispatch, surface glare and Russian roulette.
    ///
    /// The Stokes plane-of-incidence frame is defined by the wave normal `k`, not `S`;
    /// assigned-mode absorption's E-field direction uses `k` too, while `hit_rec.t` stays
    /// geometric/`S`-based, and so do the index lookups, angles and every downstream
    /// Snell/Fresnel evaluation. `dispatch_bounce`'s return is `Some` for an NEE-eligible
    /// frosted-facet outcome, OR for a polished transmit-out event that had a live incoming
    /// carry (`phase_pdf_for_mis_this_check`) to pass through -- `None` for every other
    /// dispatch.
    #[inline]
    fn facet_event(
        &mut self,
        bounce: u32,
        hit_rec: HitRecord,
        phase_pdf_for_mis_this_check: Option<(f32, Vec3)>,
        termination_out: &mut Option<&mut (u32, PathTermination)>,
    ) -> Flow {
        let scene = self.scene;
        let hit_point = self.current_ray.origin + hit_rec.t * self.current_ray.dir;
        let macro_normal = shading_normal_for_hit(
            StoneGeometry {
                planes: scene.planes,
                tools: scene.tools,
            },
            hit_point,
            hit_rec.facet_idx,
            hit_rec.normal,
            scene.material.edge_rounding_radius,
        );
        // Surface finish: the facet's ground lobe, or the micro-normal of a polish's halo draw;
        // the macroscopic normal itself for an ideal scene.
        let finish = facet_finish_for(scene.facet_finishes, hit_rec.facet_idx);
        let surface = self.begin_surface(hit_rec, hit_point, macro_normal, bounce, finish);
        let mut normal = surface.normal_out;
        let current_plane_normal = rotate_stokes_to_plane_of_incidence(
            self.current_k,
            normal,
            self.prev_plane_normal,
            &mut self.stokes,
        );
        self.prev_plane_normal = Some(current_plane_normal);
        apply_interior_segment(
            (&self.mat_ctx, &self.wavelength_cache),
            self.current_k,
            self.is_extraordinary,
            (self.current_ray, hit_rec.t),
            self.inside_gem,
            &mut normal,
            &mut self.stokes,
        );
        let geo = compute_bounce_refraction_geometry(
            &self.mat_ctx,
            &self.wavelength_cache,
            normal,
            self.current_k,
            self.inside_gem,
            self.is_extraordinary,
        );
        // A `Frosted` facet takes `apply_ground_bounce` inside `dispatch_bounce`; a polished one
        // takes the Fresnel dispatch.
        let inside_before = self.inside_gem;
        // The camera path's first event at a polished facet: the mirror reflection it collects
        // carries the surface glare (the throughput scaling below never reaches a leaf).
        let entry_leaf_scale =
            if bounce == 0 && self.surface_glare < 1.0 && surface.finish != FacetFinish::Frosted {
                self.surface_glare
            } else {
                1.0
            };
        let mut collect = ExitCollect {
            active: self.collect_active,
            credit: bounce + 1 < self.bounce_limit(),
            entry_leaf_scale,
            collected: &mut self.collected,
        };
        self.pending_light_mis = dispatch_bounce(
            &self.mat_ctx,
            &self.wavelength_cache,
            &geo,
            hit_point,
            normal,
            current_plane_normal,
            (surface.finish, surface.ground),
            self.rng_seed,
            bounce,
            &mut self.stokes,
            &mut self.path_pdf,
            &mut self.exit_split_ctx,
            &mut self.current_ray,
            &mut self.current_k,
            &mut self.inside_gem,
            &mut self.is_extraordinary,
            self.nee_ctx,
            &self.lambdas,
            &mut self.radiance,
            phase_pdf_for_mis_this_check,
            &mut collect,
        );
        self.finish_surface(&surface, inside_before);
        self.record_facet(bounce, hit_rec, inside_before);
        // Fold the event into the reference tracer's branch signature (a no-op otherwise).
        self.accumulate_signature(hit_rec.facet_idx, inside_before);
        // Surface glare: the camera path's first event at a polished facet left the ray
        // outside the stone, so it was the specular (Fresnel) reflection and the light never
        // entered. Scaling the throughput here scales everything this path later deposits.
        // Skipped entirely at `1.0` (and for a frosted facet, whose diffuse scatter is not a
        // mirror image), so that case is bit-identical.
        if bounce == 0
            && !self.inside_gem
            && self.surface_glare < 1.0
            && surface.finish != FacetFinish::Frosted
        {
            apply_surface_glare(&mut self.stokes, self.surface_glare);
        }
        let survives = self.survives_roulette(bounce);
        if !survives {
            record_termination(termination_out, bounce, PathTermination::RussianRoulette);
            return Flow::Stop;
        }
        Flow::Next
    }

    /// The Russian roulette that ends a facet event; false ends the path.
    ///
    /// Exit collection: the chain's weights are physical, so the roulette only starts below a
    /// floor ([`apply_collect_roulette`]). Branching: none for the first five bounces, then
    /// [`apply_russian_roulette`]. `split_radiance` is reborrowed through `exit_split_ctx`,
    /// which holds it mutably for the whole loop.
    #[inline]
    fn survives_roulette(&mut self, bounce: u32) -> bool {
        if self.collect_active {
            apply_collect_roulette(
                bounce,
                self.rng_seed,
                &mut self.stokes,
                self.exit_split_ctx.split_radiance,
            )
        } else {
            bounce <= 4
                || apply_russian_roulette(
                    bounce,
                    self.rng_seed,
                    &mut self.stokes,
                    self.exit_split_ctx.split_radiance,
                )
        }
    }

    /// Folds the staged exit-split contributions in, integrates the channels to XYZ and applies
    /// the Von Kries white balance (see [`Self::finish_with_mask`]).
    ///
    /// The split contributions count only if the hero path reached its own environment lookup
    /// (`ExitSplitCtx::split_radiance`). `nee_xyz` is already XYZ and is added directly.
    ///
    /// The white balance is skipped for `HdrMap`. The round trip is not exact in f32 (the two
    /// Bradford matrices are not exact inverses, `max|B*A - I| ~= 5.2e-7`), and the WGSL twin
    /// applies the transform only for the studio rig, so skipping it keeps hybrid CPU/GPU HDR
    /// frames exact. The final floor at zero keeps `xyz` non-negative, since the Bradford LMS
    /// matrices have negative off-diagonal entries; it leaves a NaN component as it is.
    #[inline]
    fn finish(self) -> Vec3 {
        self.finish_with_mask().0
    }

    /// Integrates the current `radiance` to XYZ with the current `path_pdf` and `compat`: the
    /// one spectral integration of the bounce loop, shared by [`Self::finish_with_mask`] (the
    /// end of the path) and [`Self::flush_radiance_to_nee`] (a bounce off the glossy tray).
    ///
    /// Each channel's MIS family is final after the last interior dispersive event, so the
    /// `compat` read here is the one in force at the moment of the call. With splitting
    /// enabled every channel is weighted over its own family instead of the hero's.
    #[inline]
    fn integrate_radiance(&self) -> Vec3 {
        let compat = self.exit_split_ctx.compat;
        let hero_idx = HERO_IDX;
        if self.exit_splitting {
            integrate_channels_to_xyz_families(
                &self.radiance,
                &self.camera_lambdas,
                &self.path_pdf,
                hero_idx,
                compat,
            )
        } else {
            integrate_channels_to_xyz(
                &self.radiance,
                &self.camera_lambdas,
                &self.path_pdf,
                hero_idx,
            )
        }
    }

    /// Commits everything gathered so far into `nee_xyz` at a bounce off the glossy tray (a
    /// Tray Reflection). The staged split contributions join `radiance` as in
    /// [`Self::finish_with_mask`]. The sum is integrated with this moment's `path_pdf`/`compat`
    /// and both accumulators restart at zero for the reflected continuation. A deposit made
    /// before the floor must not be weighted by the densities acquired after it. `path_escaped`
    /// stays false, since the path has not escaped.
    #[inline]
    fn flush_radiance_to_nee(&mut self) {
        self.commit_split_radiance();
        let xyz = self.integrate_radiance();
        self.nee_xyz += xyz;
        self.radiance = [0.0f32; NUM_CHANNELS];
        *self.exit_split_ctx.split_radiance = [0.0f32; NUM_CHANNELS];
    }

    /// Adds the staged exit-split contributions to `radiance`: the hero path reached an
    /// environment lookup (an escape, or the tray), so what its companions gathered counts.
    #[inline]
    fn commit_split_radiance(&mut self) {
        for k in 0..NUM_CHANNELS {
            self.radiance[k] += self.exit_split_ctx.split_radiance[k];
        }
    }

    /// Folds one facet event into the reference tracer's branch signature. A no-op for a
    /// production trace.
    ///
    /// `facet` is the original facet index and `is_ext` the mode after the event (the outgoing
    /// mode, as the path cache reads it). No variable holds the event kind, so it is derived: a
    /// transmission toggled the inside flag, anything else is the merged reflect code.
    #[inline]
    fn accumulate_signature(&mut self, facet: usize, inside_before: bool) {
        let (inside_after, is_ext) = (self.inside_gem, self.is_extraordinary);
        let Some(reference) = self.reference.as_mut() else {
            return;
        };
        let kind = event_kind(inside_before, inside_after);
        let facet = u32::try_from(facet).unwrap_or(u32::MAX);
        reference.sig = branch_step(reference.sig, facet, kind, is_ext);
        reference.events += 1;
    }

    /// [`Self::finish_with_mask`] packaged as the reference tracer's sample.
    fn finish_reference(self) -> ReferenceSample {
        let signature = self
            .reference
            .as_ref()
            .map_or(BRANCH_SIG_SEED, |reference| reference.sig);
        let (xyz, live_mask) = self.finish_with_mask();
        ReferenceSample {
            xyz,
            signature,
            live_mask,
        }
    }

    /// The reference tracer's `kept` zeroing: returns the live mask (bit `k` set when channel
    /// `k`'s `path_pdf` is positive) and zeroes the radiance of every live channel `kept`
    /// claims at this path's signature. Returns 0 and touches nothing for a production trace.
    fn zero_kept_channels(&mut self) -> u8 {
        let Some(reference) = self.reference.as_ref() else {
            return 0;
        };
        let packed = pack_sig(reference.sig);
        let offered = reference.events > 0;
        let kept = reference.kept;
        let mut live_mask = 0u8;
        for k in 0..NUM_CHANNELS {
            if self.path_pdf[k] > 0.0 {
                live_mask |= 1u8 << k;
                if offered
                    && let Some(kept) = kept
                    && kept(packed, self.camera_lambdas[k])
                {
                    self.radiance[k] = 0.0;
                }
            }
        }
        live_mask
    }

    /// [`Self::finish`] and the live mask of a reference trace (0 for a production trace).
    #[inline]
    fn finish_with_mask(mut self) -> (Vec3, u8) {
        if self.path_escaped {
            self.commit_split_radiance();
        }
        let live_mask = self.zero_kept_channels();
        let environment = self.scene.environment;
        let xyz = self.integrate_radiance();
        let xyz = xyz + self.nee_xyz;
        // The collected exit leaves are already weighted: they join as a plain comb sum.
        let xyz = if self.collect_active {
            xyz + integrate_collected_to_xyz(&self.collected, &self.camera_lambdas)
        } else {
            xyz
        };
        let xyz = if self.fluorescent {
            xyz * self.camera_weight
        } else {
            xyz
        };
        let xyz = match environment {
            EnvironmentSource::Studio { .. } => {
                apply_von_kries_white_balance(xyz, environment_white_balance(environment))
            }
            EnvironmentSource::HdrMap { .. } => xyz,
        };
        // The floor keeps a NaN component (`f32::max` would turn it into 0), so the sample is
        // rejected downstream instead of becoming a silently dark component.
        let xyz = Vec3::from_array(xyz.to_array().map(|c| if c <= 0.0 { 0.0 } else { c }));
        (xyz, live_mask)
    }
}
