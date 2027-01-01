//! The bounce loop's body.
//!
//! [`trace_spectral_ray_core`] builds a [`PathState`] holding the loop's locals and runs
//! [`PathState::run_bounce`] per iteration. Each helper below is one block of an iteration. The
//! floating-point expressions keep their evaluation order, which the WGSL twin follows. A
//! `continue` or `break` of the loop is the [`Flow`] return value.

#[cfg(debug_assertions)]
use super::debug_assert_inside_gem_matches_geometry;
use super::{
    TraceScene, TraceSwitches, apply_interior_segment, build_ray_context, capture_primary_hit,
    facet_finish_for, record_termination, restart_before_crossed_facet, shading_normal_for_hit,
};
use crate::{
    optics::{
        materials::GemMaterial,
        polarization::StokesVector,
        raytracer::{
            FieldSolveFailures, MAX_TRACER_BOUNCES, NUM_CHANNELS,
            absorption::rotate_stokes_to_plane_of_incidence,
            camera::{FacetFinish, HitRecord, Ray},
            color::normalise_path_densities,
            environment::{EnvironmentSource, StudioLights},
            estimator::Estimator,
            intersect_stone::intersect_stone_soa_side,
            refraction::{
                ExitSplitCtx, RayMaterialContext, RayWavelengthCache, SolvedHeroMode,
                compute_bounce_refraction_geometry, context::ExitCollect,
            },
            scattering::NeeContext,
            surface::EdgeBand,
            transport::{
                PathTermination,
                bounce::{
                    BounceEvent, BounceRayState, LightMis, apply_collect_roulette,
                    apply_russian_roulette, dispatch_bounce,
                },
                path_events::PathEvents,
                reference::{KeptFn, ReferenceSample},
                wrapped_hero_wavelengths,
            },
            zoned::zoning_applies,
        },
    },
    renderer::{env_map::SpectralBasis, path_cache::signature::BRANCH_SIG_SEED},
};
use glam::Vec3;

mod events_hooks;
mod finish;
mod floor;
mod interior;
mod miss;
// The CPU reference of the GPU interior-exit test (`renderer::gpu::tool_check`).
#[cfg(all(feature = "gpu", test))]
pub use miss::nearest_facing_plane_exit;
mod surface_hooks;

#[cfg(test)]
mod flush_tests;
#[cfg(test)]
mod path_density_tests;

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

/// Applies the surface-glare scale to every channel's Stokes vector. Called only for a
/// camera path whose first event is the polished specular reflection off the stone's
/// surface (it never entered), and only when the scale is below one.
fn apply_surface_glare(stokes: &mut [StokesVector; NUM_CHANNELS], surface_glare: f32) {
    for s in &mut *stokes {
        *s = s.scale(surface_glare);
    }
}

/// Whether the vertex sampler supports the emitters of this material.
///
/// Emitters are `PerMm`-only: the pseudo-extinction is in 1/mm and the vertex sampling scales
/// the segment by `absorption_path_scale`. A `ModelUnit` material's scale is
/// `(W / 7) / MODEL_UNIT_FACE_UP_PATH`, which would make its emitters fluoresce about 2.5x
/// (1 / K) too weakly, so such a material traces without fluorescence in every profile.
fn fluorescence_supported(material: &GemMaterial) -> bool {
    material.absorption_unit == crate::optics::materials::AbsorptionUnit::PerMm
        || material.absorption_path_scale.to_bits() == 1.0_f32.to_bits()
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

/// The per-trace switches of a path, fixed when the trace starts.
struct PathModes {
    internal_mode_coupling: bool,
    /// Exit-event splitting after the fluorescence override (its companions would all be
    /// the same wavelength, so a fluorescent scene turns it off).
    exit_splitting: bool,
    /// The exit-collection estimator is on for this trace: it was asked for and nothing rules
    /// it out (no NEE, no fluorescence, an ideal surface, exit splitting on, and no Tray
    /// Reflection: `environment.tray_mirror()` is `None`, and a stone without tools).
    collect_active: bool,
}

/// Whether the trace has a fluorescence vertex and whether this path may still take it.
struct FluorescenceFlags {
    on: bool,
    /// Whether this path may still take its (single) fluorescence vertex.
    armed: bool,
}

/// Every local the bounce loop carried, gathered so each block of it can be its own method.
struct PathState<'a> {
    scene: TraceScene<'a>,
    rng_seed: u32,
    /// The surface-glare scale clamped to `[0, 1]` at the boundary; a NaN fails the
    /// `< 1.0` test in the facet block and so behaves as off.
    surface_glare: f32,
    modes: PathModes,
    /// The collected exit leaves with their spectral-MIS weight applied, integrated by the
    /// plain comb sum in [`Self::finish_with_mask`]; all zero without exit collection.
    collected: [f32; NUM_CHANNELS],
    fluorescence_flags: FluorescenceFlags,
    /// Corrects the importance-sampled camera wavelength; 1 and unused without fluorescence.
    camera_weight: f32,
    /// The wavelengths the camera integrates the result at; `lambdas` itself moves to the
    /// excitation wavelength at a fluorescence vertex.
    camera_lambdas: [f32; NUM_CHANNELS],
    fluorescence_rate: f32,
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
    /// this exact realized path". Starts at 1.0 for every channel and is relative to the hero's:
    /// rescaled at the start of every bounce so the hero's entry is 1
    /// (`color::normalise_path_densities`).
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
    /// The hero channel's biaxial mode at the current wave normal and mode, when an event has
    /// solved it. The next segment's absorption and scattering read it instead of
    /// solving it again; it answers only for the wave normal and mode it was solved for, and
    /// is cleared where the wavelengths change (the fluorescence vertex).
    hero_mode: Option<SolvedHeroMode>,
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
    /// The angular MIS partner of an immediate ground escape or a validated scattering
    /// transmission chain.
    pending_light_mis: Option<LightMis>,
    #[cfg(test)]
    scatter_roulette_override: Option<f32>,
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
///
/// Beside the radiance it returns the path's failed field solves.
pub(super) fn trace_spectral_ray_core(
    scene: &TraceScene<'_>,
    initial_ray: Ray,
    rng_seed: u32,
    hero_rand: f32,
    switches: TraceSwitches,
    outputs: TraceOutputs<'_>,
) -> (Vec3, FieldSolveFailures) {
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
        path.record_carry(bounce);
    }
    let failures = path.exit_split_ctx.field_solve_failures;
    (path.finish(), failures)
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
        && scene.ideal_surface
        && scene.fluorescence.is_empty()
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

    /// The next-event-estimation context of one trace: the scene's environment, planes and tools,
    /// the NEE switch and the edge band of its surface.
    fn nee_context(
        scene: &TraceScene<'a>,
        enable_nee: bool,
        studio: Option<&StudioLights>,
        spectral_bases: [SpectralBasis; NUM_CHANNELS],
    ) -> NeeContext<'a> {
        NeeContext {
            environment: scene.environment,
            plane_soa: scene.plane_soa,
            tools: scene.tools,
            enabled: enable_nee,
            edge_band: EdgeBand::of(&scene.surface.edge, scene.planes, !scene.tools.is_empty()),
            sun_key_dir: studio.map(|lights| lights.rig().key_dir),
            spectral_bases,
        }
    }

    /// The studio lights of one trace: the frame's lights when the request carries them for this
    /// environment, else built here once for this trace (the same bits); `None` for an HDR map.
    /// The exit-split probes read them through `exit_split_ctx.studio`, the escape lookup in
    /// `accumulate_miss_radiance` borrows that same instance and the sun NEE takes its key
    /// direction from it.
    fn trace_studio_lights(scene: &TraceScene<'a>) -> Option<StudioLights> {
        let environment = scene.environment;
        match environment {
            EnvironmentSource::Studio {
                light_yaw,
                light_pitch,
                head_shadow_deg,
                ..
            } => Some(
                scene
                    .studio_lights
                    .filter(|lights| lights.is_for(&environment))
                    .copied()
                    .unwrap_or_else(|| StudioLights::new(light_yaw, light_pitch, head_shadow_deg)),
            ),
            EnvironmentSource::HdrMap { .. } => None,
        }
    }

    /// The camera spectrum of one trace for a path that is `fluorescent` or not: the camera weight,
    /// the wavelength of every channel and the fluorescence pseudo-extinction rate at the first one.
    fn camera_comb(
        scene: &TraceScene<'a>,
        fluorescent: bool,
        hero_rand: f32,
    ) -> (f32, [f32; NUM_CHANNELS], f32) {
        if !fluorescent {
            return (1.0, wrapped_hero_wavelengths(hero_rand), 0.0);
        }
        let (camera_wavelength, camera_weight) = scene.fluorescence.camera_wavelength(hero_rand);
        let lambdas = [camera_wavelength; NUM_CHANNELS];
        (
            camera_weight,
            lambdas,
            scene.fluorescence.pseudo_extinction(lambdas[0]),
        )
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
        // A zoned medium in effect is not homogeneous: the vertex sampler (a single exponential
        // clock at one rate) does not apply to it, so it traces without fluorescence. Zoning
        // that the absorption cache drops (`zoning_applies` is false) leaves a homogeneous stone,
        // which fluoresces. A material the sampler does not support traces without fluorescence.
        let fluorescent = !fluorescence.is_empty()
            && fluorescence_supported(material)
            && !zoning_applies(material, scene.zone_kernels);
        let enable_exit_splitting = enable_exit_splitting && !fluorescent;
        let collect_active =
            collect_estimator_active(&scene, estimator, enable_nee, enable_exit_splitting);
        let (camera_weight, lambdas, fluorescence_rate) =
            Self::camera_comb(&scene, fluorescent, hero_rand);
        let camera_lambdas = lambdas;
        let (mat_ctx, wavelength_cache) = build_ray_context(
            material,
            lambdas,
            HERO_IDX,
            enable_internal_mode_coupling,
            scene.zone_kernels,
            scene.tables,
        );
        debug_assert_eq!(
            wavelength_cache.zoned.is_some(),
            zoning_applies(material, scene.zone_kernels),
            "the zoning gate and the absorption cache disagree"
        );
        let studio = Self::trace_studio_lights(&scene);
        let spectral_bases = lambdas.map(SpectralBasis::at);
        let exit_split_ctx = ExitSplitCtx {
            plane_soa: scene.plane_soa,
            tools: scene.tools,
            environment,
            studio,
            // Unit direction from the stone back towards the eye: the lit lighting models
            // darken exit directions inside the head-shadow cone around it. Per pixel
            // rather than the camera axis, so the cone is centred where this pixel's eye is.
            observer: -initial_ray.dir,
            split_radiance,
            enabled: enable_exit_splitting,
            compat: [u8::MAX; NUM_CHANNELS],
            field_solve_failures: FieldSolveFailures::NONE,
            split_mis_weight: 1.0,
            rounded_edges: material.edge_rounding_radius > 0.0,
            direction_match,
            spectral_bases,
        };
        let nee_ctx = Self::nee_context(&scene, enable_nee, studio.as_ref(), spectral_bases);
        Self {
            scene,
            rng_seed,
            surface_glare: scene.surface_glare.clamp(0.0, 1.0),
            modes: PathModes {
                internal_mode_coupling: enable_internal_mode_coupling,
                exit_splitting: enable_exit_splitting,
                collect_active,
            },
            collected: [0.0f32; NUM_CHANNELS],
            fluorescence_flags: FluorescenceFlags {
                on: fluorescent,
                armed: fluorescence_rate > 0.0,
            },
            camera_weight,
            camera_lambdas,
            fluorescence_rate,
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
            hero_mode: None,
            mat_ctx,
            wavelength_cache,
            exit_split_ctx,
            path_escaped: false,
            nee_ctx,
            pending_light_mis: None,
            #[cfg(test)]
            scatter_roulette_override: None,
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
        // The densities are relative to the hero's (`normalise_path_densities`).
        normalise_path_densities(&mut self.path_pdf, HERO_IDX);
        let scene = self.scene;
        // A ground carry is valid only on an immediate miss. A scatter carry follows
        // the prevalidated polished transmission path until escape or another direction draw.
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
        let Some(mut hit_rec) = hit else {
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
            if self.inside_gem && !entering && self.prev_plane_normal.is_some() {
                // In a cavity path the interface restart is for the geometric query only.
                // Include that distance in the medium free flight.
                const INTERFACE_RESTART: f32 = 1e-4;
                self.current_ray.origin -= INTERFACE_RESTART * self.current_ray.dir;
                hit_rec.t += INTERFACE_RESTART;
            }
            self.inside_gem = !entering;
        }
        #[cfg(debug_assertions)]
        debug_assert_inside_gem_matches_geometry(
            (scene.planes, scene.tools),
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

    /// The facet event of one bounce: edge-rounded shading normal, Stokes frame rotation,
    /// interior absorption, refraction geometry, the TIR/reflect/refract (or frosted)
    /// dispatch, surface glare and Russian roulette.
    ///
    /// The Stokes plane-of-incidence frame is defined by the wave normal `k`, not `S`;
    /// assigned-mode absorption's E-field direction uses `k` too, while `hit_rec.t` stays
    /// geometric/`S`-based, and so do the index lookups, angles and every downstream
    /// Snell/Fresnel evaluation. `dispatch_bounce`'s return is `Some` for an NEE-eligible
    /// frosted-facet outcome or a polished transmission that follows the active shadow path.
    #[inline]
    fn facet_event(
        &mut self,
        bounce: u32,
        hit_rec: HitRecord,
        phase_pdf_for_mis_this_check: Option<LightMis>,
        termination_out: &mut Option<&mut (u32, PathTermination)>,
    ) -> Flow {
        let scene = self.scene;
        let hit_point = self.current_ray.origin + hit_rec.t * self.current_ray.dir;
        let macro_normal = shading_normal_for_hit(
            (scene.planes, scene.tools),
            hit_point,
            hit_rec.facet_idx,
            hit_rec.normal,
            scene.material.edge_rounding_radius,
            self.current_ray.dir,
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
            (
                self.current_k,
                self.is_extraordinary,
                self.hero_mode.as_ref(),
            ),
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
        let entry_leaf_scale = if bounce == 0 && self.glares_at(surface.finish) {
            self.surface_glare
        } else {
            1.0
        };
        let mut collect = ExitCollect {
            active: self.modes.collect_active,
            credit: bounce + 1 < self.bounce_limit(),
            entry_leaf_scale,
            collected: &mut self.collected,
        };
        self.pending_light_mis = dispatch_bounce(
            &BounceEvent {
                ctx: &self.mat_ctx,
                cache: &self.wavelength_cache,
                geo: &geo,
                hit_point,
                normal,
                current_plane_normal,
                finish: surface.finish,
                ground: surface.ground,
                rng_seed: self.rng_seed,
                bounce,
                nee: self.nee_ctx,
                lambdas: &self.lambdas,
                incoming_light_mis: phase_pdf_for_mis_this_check,
            },
            BounceRayState {
                stokes: &mut self.stokes,
                path_pdf: &mut self.path_pdf,
                exit: &mut self.exit_split_ctx,
                current_ray: &mut self.current_ray,
                current_k: &mut self.current_k,
                inside_gem: &mut self.inside_gem,
                is_extraordinary: &mut self.is_extraordinary,
                hero_mode: &mut self.hero_mode,
                radiance: &mut self.radiance,
                collect: &mut collect,
            },
        );
        // Edge rounding only: a bent normal can send the ray through the facet it left.
        self.current_ray = restart_before_crossed_facet(
            self.current_ray,
            self.inside_gem,
            scene.plane_soa,
            scene.material.edge_rounding_radius,
            hit_rec.facet_idx,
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
        if bounce == 0 && !self.inside_gem && self.glares_at(surface.finish) {
            apply_surface_glare(&mut self.stokes, self.surface_glare);
        }
        let survives = self.survives_roulette(bounce);
        if !survives {
            record_termination(termination_out, bounce, PathTermination::RussianRoulette);
            return Flow::Stop;
        }
        Flow::Next
    }

    /// Whether the surface glare scales a first event at a facet of `finish`: only below `1.0`,
    /// and never at a frosted facet, whose diffuse scatter is not a mirror image.
    fn glares_at(&self, finish: FacetFinish) -> bool {
        self.surface_glare < 1.0 && finish != FacetFinish::Frosted
    }

    /// The Russian roulette that ends a facet event; false ends the path.
    ///
    /// Exit collection: the chain's weights are physical, so the roulette only starts below a
    /// floor ([`apply_collect_roulette`]). Branching: none for the first five bounces, then
    /// [`apply_russian_roulette`]. `split_radiance` is reborrowed through `exit_split_ctx`,
    /// which holds it mutably for the whole loop.
    #[inline]
    fn survives_roulette(&mut self, bounce: u32) -> bool {
        if self.modes.collect_active {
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
}
