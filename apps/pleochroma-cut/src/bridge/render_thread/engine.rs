//! Image-engine dispatch between the Path-Traced (spectral) and Ray-Traced (Whitted) frames.
use super::{
    gpu_backend::{BackendFrame, FrameOutputs, HybridPacing, ViewportGpu},
    pass_end::{PassDecline, PassEnd},
};
use crate::settings::model::LocalComputeTarget;
use pleochroma::{
    optics::{
        fluorescence::Fluorescence,
        materials::GemMaterial,
        raytracer::{FacetFinish, LightingPreset, surface::merged_facet_finishes},
    },
    renderer::{
        engine::EngineSpec,
        frame_scene::FrameScene,
        gpu_backend::{
            GpuAccumulate,
            whitted::{WhittedGpuBackend, WhittedGpuPrepared},
        },
        whitted::{WhittedDecline, WhittedPrep, approximation_notice, approximations},
    },
};
use pleochroma_net::scene::effects::SceneEffects;
use std::{
    borrow::Cow,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

mod ray_gpu_warmup;
mod ray_pacing;
use ray_pacing::RayPacing;

#[cfg(feature = "render-bench")]
pub(super) mod observation;
#[cfg(feature = "render-bench")]
use observation::{BenchmarkObservation, PhaseTimer};

/// Cached by content generation, effective dimensions, the active shadow map and the sky axis.
#[derive(Default)]
pub(super) struct EngineAccumulator {
    prep: Option<PreparedRay>,
    gpu: ray_gpu_warmup::RayGpu,
    pacing: RayPacing,
    #[cfg(feature = "ui-harness")]
    cpu_ray_completed: bool,
    #[cfg(feature = "render-bench")]
    observation: BenchmarkObservation,
}

impl EngineAccumulator {
    /// Whether the last accumulation call finished in the Whitted CPU renderer.
    #[cfg(feature = "ui-harness")]
    pub(super) const fn cpu_ray_completed(&self) -> bool {
        self.cpu_ray_completed
    }

    /// Whether the Ray-Traced engine has given the card up.
    pub(super) const fn gpu_retired(&self) -> bool {
        self.gpu.retired()
    }

    /// Gives the card up for the Ray-Traced engine.
    pub(super) const fn retire_gpu(&mut self) {
        self.gpu.retire();
    }
}

#[cfg(feature = "render-bench")]
impl EngineAccumulator {
    /// Joins preparation only at benchmark sequence boundaries, outside case timing.
    pub(super) fn drain_background_preparation(&mut self) {
        self.gpu.drain_background_preparation();
    }

    pub(super) const fn benchmark_observation(&self) -> &BenchmarkObservation {
        &self.observation
    }
}

type RayPrepKey = (
    u64,
    u32,
    u32,
    Option<pleochroma::optics::raytracer::environment::tray_shadow::TrayShadowKey>,
    // The bits of the lighting's sky axis, the rule of `WhittedPrep::is_for`: a preparation
    // and its GPU upload keep the axis they were built from.
    [u32; 3],
);

fn ray_prep_key(generation: u64, frame: &BackendFrame<'_>) -> RayPrepKey {
    ray_prep_key_for(
        generation,
        frame.width,
        frame.height,
        frame
            .environment
            .tray_shadow()
            .map(pleochroma::optics::raytracer::environment::TrayShadowMap::key),
        frame.environment.sky_axis(),
    )
}

const fn ray_prep_key_for(
    generation: u64,
    width: u32,
    height: u32,
    shadow: Option<pleochroma::optics::raytracer::environment::tray_shadow::TrayShadowKey>,
    sky_axis: glam::Vec3,
) -> RayPrepKey {
    let axis = [
        sky_axis.x.to_bits(),
        sky_axis.y.to_bits(),
        sky_axis.z.to_bits(),
    ];
    (generation, width, height, shadow, axis)
}

struct PreparedRay {
    key: RayPrepKey,
    prep: Arc<WhittedPrep<'static>>,
    planes: pleochroma::simd::PlanesSoA32,
    gpu: Option<WhittedGpuPrepared>,
    /// The upload was refused for this key; the CPU route serves it.
    gpu_declined: bool,
    /// Why the upload was refused, for the benchmark's fallback text.
    #[cfg(feature = "render-bench")]
    gpu_decline_reason: Option<&'static str>,
}

impl PreparedRay {
    /// The GPU does not serve this key; the CPU route draws it.
    ///
    /// A lost device is retried through `RayGpu::poll`'s deadline; any other decline or
    /// refusal is final for this key, or the next frame would upload the same scene again and
    /// flicker the pill. The answer is the upload the key held, for the caller to let go.
    const fn give_up_gpu(&mut self, lost: bool) -> Option<WhittedGpuPrepared> {
        self.gpu_declined = !lost;
        self.gpu.take()
    }
}

/// Remote workers and coordinators carry both image engines explicitly, so this is always `true`.
///
/// It is the single switch for allowing remote Ray-Traced. Its call sites consult it so that
/// changing it is a one-line edit.
#[must_use]
pub const fn remote_allowed(_engine: EngineSpec) -> bool {
    true
}

/// Refusals feed the existing banner before the frame claims a sample range.
pub(super) fn decline_message(
    engine: EngineSpec,
    preset: Option<LightingPreset>,
    fluorescence: Option<&Fluorescence>,
) -> Option<&'static str> {
    if !engine.is_ray() {
        None
    } else if fluorescence.is_some_and(|value| !value.is_empty()) {
        Some(WhittedDecline::Fluorescence.message())
    } else if preset.is_some_and(pleochroma::optics::LightingPreset::is_uv_lamp) {
        Some(WhittedDecline::UvLamp.message())
    } else {
        None
    }
}

pub(super) const fn frame_scene<'a>(frame: &BackendFrame<'a>) -> FrameScene<'a> {
    FrameScene {
        camera: frame.camera,
        width: frame.width,
        height: frame.height,
        planes: frame.planes,
        facet_finishes: frame.facet_finishes,
        material: frame.material,
        max_bounces: frame.max_bounces,
        environment: frame.environment,
    }
}

/// The finishes the Ray-Traced engine reads for `frame`.
///
/// They are the frame's own with every ground surface word folded in as a frosted facet
/// (`whitted::merged_finishes`); borrowed, and free, unless a ground word is missing from the
/// list. The Path-Traced route folds them in the same way where it traces.
pub(super) fn ray_finishes<'a>(frame: &BackendFrame<'a>) -> Cow<'a, [FacetFinish]> {
    merged_facet_finishes(frame.facet_finishes, frame.ray_surface_words)
}

/// The one-sentence notice of what the Ray-Traced engine leaves out of the requested scene;
/// `None` for the Path-Traced engine or when nothing is left out.
///
/// It reads the material and the surface words as requested, independent of what any engine
/// traces.
pub(super) fn approximation_note(
    engine: EngineSpec,
    material: &GemMaterial,
    effects: &SceneEffects,
) -> Option<String> {
    if !engine.is_ray() {
        return None;
    }
    ray_approximation_note(material, effects)
}

/// The notice of what the Ray-Traced engine leaves out of `material` with `effects`, whichever
/// engine is selected; the render thread's status line and the render-job editor's material note
/// both read it, so the two sentences are one.
pub fn ray_approximation_note(material: &GemMaterial, effects: &SceneEffects) -> Option<String> {
    let words = effects.surfaces();
    let traced = effects.apply_to_material(material);
    approximation_notice(&approximations(&traced, &effects.surface_scene(&words)))
}

/// [`frame_scene`] with `finishes` (from [`ray_finishes`]) as its finish list.
///
/// Every Ray-Traced route is built from it: the preparation, the CPU frame and the GPU upload.
pub(super) const fn ray_scene<'s>(
    frame: &BackendFrame<'s>,
    finishes: &'s [FacetFinish],
) -> FrameScene<'s> {
    FrameScene {
        facet_finishes: finishes,
        ..frame_scene(frame)
    }
}

/// The owned Ray-Traced preparation of `frame`, built from [`ray_scene`].
fn prepare_ray(
    frame: &BackendFrame<'_>,
    engine: EngineSpec,
    shared_hdr: Option<&Arc<pleochroma::renderer::env_map::EnvironmentMap>>,
) -> Result<WhittedPrep<'static>, WhittedDecline> {
    let finishes = ray_finishes(frame);
    let scene = ray_scene(frame, &finishes);
    Ok(WhittedPrep::new(&scene, frame.fluorescence, engine.ray)?
        .into_owned_with_hdr(shared_hdr.cloned()))
}

/// Draws the whole re-lit `picture` of `frame` with the Ray-Traced CPU tracer: the stone's mean
/// times the `frame.spp` taps where the re-shade has one, the sum of the taps from
/// `frame.sample_offset` elsewhere (the background and any pixel the stored light paths do not
/// cover).
///
/// Prepares the engine's scene for its generation, frame size and effective shadow exactly as
/// [`accumulate_engine_samples`] does, so the next ordinary Ray-Traced frame of the same scene
/// reuses it. `Ok(false)` means the frame's cancellation fired.
///
/// # Errors
///
/// The reason the Ray-Traced engine declines the scene.
pub(super) fn accumulate_relit(
    cache: &mut EngineAccumulator,
    engine: EngineSpec,
    (generation, shared_hdr): (
        u64,
        Option<&Arc<pleochroma::renderer::env_map::EnvironmentMap>>,
    ),
    frame: &BackendFrame<'_>,
    picture: super::whitted_scanline::RelitPicture<'_>,
    cancel: &AtomicBool,
) -> Result<bool, WhittedDecline> {
    if cancel.load(Ordering::Relaxed) {
        return Ok(false);
    }
    let key = ray_prep_key(generation, frame);
    if cache.prep.as_ref().is_none_or(|cached| cached.key != key) {
        let prep = prepare_ray(frame, engine, shared_hdr)?;
        cache.prep = Some(PreparedRay {
            key,
            prep: Arc::new(prep),
            planes: pleochroma::optics::raytracer::build_plane_soa(frame.planes),
            gpu: None,
            gpu_declined: false,
            #[cfg(feature = "render-bench")]
            gpu_decline_reason: None,
        });
    }
    let Some(prepared) = cache.prep.as_ref() else {
        return Ok(false);
    };
    Ok(super::whitted_scanline::draw_relit(
        frame,
        &prepared.prep,
        &prepared.planes,
        picture,
        cancel,
    ))
}

/// What one frame's engine pass is asked for: the engine, the scene generation it is
/// prepared for, the shared HDR map, this computer's compute choice and the frame's
/// cancellation token.
#[derive(Clone, Copy)]
pub(super) struct EnginePass<'a> {
    pub(super) engine: EngineSpec,
    pub(super) generation: u64,
    pub(super) shared_hdr:
        Option<&'a std::sync::Arc<pleochroma::renderer::env_map::EnvironmentMap>>,
    pub(super) compute: LocalComputeTarget,
    pub(super) cancel: &'a AtomicBool,
}

pub(super) fn accumulate_engine_samples(
    cache: &mut EngineAccumulator,
    pass: EnginePass<'_>,
    backend: &mut ViewportGpu,
    frame: &BackendFrame<'_>,
    outputs: &mut FrameOutputs<'_>,
    hybrid: &mut HybridPacing,
) -> PassEnd {
    let EnginePass {
        engine,
        generation,
        shared_hdr,
        compute,
        cancel,
    } = pass;
    #[cfg(feature = "ui-harness")]
    {
        cache.cpu_ray_completed = false;
    }
    #[cfg(feature = "render-bench")]
    {
        cache.observation = BenchmarkObservation::default();
    }
    if cancel.load(Ordering::Relaxed) {
        #[cfg(feature = "render-bench")]
        {
            cache.observation.cancelled = true;
        }
        return PassEnd::Cancelled;
    }
    if !engine.is_ray() {
        cache.prep = None;
        // Back from Ray-Traced: its pill text does not describe the Path-Traced route.
        backend.clear_ray_status();
        backend.set_shared_hdr(shared_hdr.cloned());
        let completed = super::gpu_backend::accumulate_frame_samples_cancellable(
            backend, frame, outputs, hybrid, compute, cancel,
        );
        #[cfg(feature = "render-bench")]
        {
            cache.observation = backend.benchmark_observation().clone();
            cache.observation.cancelled = matches!(completed, PassEnd::Cancelled);
            if let PassEnd::Declined(reason) = completed {
                cache.observation.reason =
                    Some(reason.sentence(&frame.material.name).into_owned());
            }
        }
        return completed;
    }
    // Ray leaves guide scratch unused; force the next spectral pass to refresh it.
    backend.invalidate_guide_cache();
    // A camera-only change moves `generation`, which re-prepares the scene and the GPU
    // upload. The HDR environment buffer is not part of that cost: the prep owns its map
    // as `shared_hdr`, and the GPU renderer keeps the uploaded buffer for that same `Arc`
    // (`WhittedGpuRenderer::prepare`), so an orbit step re-uploads only the small tables.
    let key = ray_prep_key(generation, frame);
    if cache.prep.as_ref().is_none_or(|cached| cached.key != key) {
        #[cfg(feature = "render-bench")]
        let timer = PhaseTimer::start("whitted_prep", false);
        let prep = prepare_ray(frame, engine, shared_hdr);
        #[cfg(feature = "render-bench")]
        {
            timer.finish(&mut cache.observation);
            if let Err(reason) = &prep {
                cache.observation.reason = Some(reason.message().to_owned());
            }
        }
        let prep = match prep {
            Ok(prep) => prep,
            Err(reason) => return PassEnd::Declined(PassDecline::Engine(reason)),
        };
        cache.prep = Some(PreparedRay {
            key,
            prep: Arc::new(prep),
            planes: pleochroma::optics::raytracer::build_plane_soa(frame.planes),
            gpu: None,
            gpu_declined: false,
            #[cfg(feature = "render-bench")]
            gpu_decline_reason: None,
        });
    }
    let completed =
        accumulate_ray_frame(cache, backend, frame, outputs, compute, shared_hdr, cancel);
    #[cfg(feature = "render-bench")]
    {
        cache.observation.cancelled = !completed;
    }
    if completed {
        PassEnd::Done(())
    } else {
        PassEnd::Cancelled
    }
}

fn accumulate_ray_frame(
    cache: &mut EngineAccumulator,
    backend: &mut ViewportGpu,
    frame: &BackendFrame<'_>,
    outputs: &mut FrameOutputs<'_>,
    compute: LocalComputeTarget,
    shared_hdr: Option<&Arc<pleochroma::renderer::env_map::EnvironmentMap>>,
    cancel: &AtomicBool,
) -> bool {
    if let Some(prepared) = cache.prep.as_mut() {
        cache.pacing.prepare(frame, &prepared.prep);
        let wake = Arc::clone(backend.wake());
        if compute == LocalComputeTarget::Gpu
            && !cache.gpu.wait(prepared, frame, shared_hdr, &wake, cancel)
        {
            return false;
        }
        let ready = match compute {
            LocalComputeTarget::Cpu | LocalComputeTarget::Gpu => true,
            LocalComputeTarget::CpuGpu => cache.gpu.poll(prepared, frame, shared_hdr, &wake),
        };
        let route = if compute == LocalComputeTarget::Cpu
            || !ready
            || (compute == LocalComputeTarget::CpuGpu && cache.pacing.cpu_wanted())
        {
            LocalComputeTarget::Cpu
        } else {
            LocalComputeTarget::Gpu
        };
        backend.set_ray_status(if compute == LocalComputeTarget::Cpu {
            // Nothing prepares or fails on a GPU this frame never asked for.
            None
        } else if !ready {
            Some(super::gpu_backend::PREPARING_STATUS)
        } else if cache.gpu.retired() {
            Some("CPU fallback (GPU preparation panicked)")
        } else if cache.gpu.backend().is_some_and(WhittedGpuBackend::is_lost) {
            Some("CPU fallback (GPU lost)")
        } else {
            None
        });
        accumulate_prepared_ray(
            prepared,
            frame,
            outputs,
            RayPass {
                gpu: cache.gpu.backend(),
                compute: route,
                pacing: &mut cache.pacing,
                cancel,
                #[cfg(feature = "ui-harness")]
                cpu_ray_completed: &mut cache.cpu_ray_completed,
                #[cfg(feature = "render-bench")]
                observation: &mut cache.observation,
            },
        )
    } else {
        false
    }
}

struct RayPass<'a> {
    gpu: Option<&'a pleochroma::renderer::gpu_backend::whitted::WhittedGpuBackend>,
    compute: LocalComputeTarget,
    pacing: &'a mut RayPacing,
    cancel: &'a AtomicBool,
    #[cfg(feature = "ui-harness")]
    cpu_ray_completed: &'a mut bool,
    #[cfg(feature = "render-bench")]
    observation: &'a mut BenchmarkObservation,
}

fn accumulate_prepared_ray(
    prepared: &mut PreparedRay,
    frame: &BackendFrame<'_>,
    outputs: &mut FrameOutputs<'_>,
    pass: RayPass<'_>,
) -> bool {
    let RayPass {
        gpu: cached_gpu,
        compute,
        pacing,
        cancel,
        #[cfg(feature = "ui-harness")]
        cpu_ray_completed,
        #[cfg(feature = "render-bench")]
        observation,
    } = pass;
    if cancel.load(Ordering::Relaxed) {
        return false;
    }
    #[cfg(feature = "render-bench")]
    {
        observation.adapter_label = cached_gpu.and_then(WhittedGpuBackend::adapter_label);
    }
    #[cfg(feature = "render-bench")]
    let mut declined_reason: Option<&'static str> = prepared.gpu_decline_reason;
    if matches!(
        compute,
        LocalComputeTarget::Gpu | LocalComputeTarget::CpuGpu
    ) && let Some(gpu) = cached_gpu
    {
        if let Some(upload) = prepared.gpu.as_ref() {
            #[cfg(feature = "render-bench")]
            let timer = PhaseTimer::start("whitted_gpu_radiance_inclusive", false);
            #[cfg(feature = "render-bench")]
            {
                observation.route = "gpu";
            }
            let started = std::time::Instant::now();
            let result = gpu.try_accumulate_prepared_cancellable(
                upload,
                frame.sample_offset,
                frame.spp,
                outputs.accum,
                &|| cancel.load(Ordering::Relaxed),
            );
            #[cfg(feature = "render-bench")]
            timer.finish(observation);
            match result {
                GpuAccumulate::Cancelled => return false,
                GpuAccumulate::Done => {
                    pacing.observe_gpu(frame.spp, started.elapsed());
                    // Ray output has no display guide consumer. Picking intersects
                    // geometry directly; benchmark hit counts use diagnostic_hit_pixels.
                    return !cancel.load(Ordering::Relaxed);
                }
                outcome @ (GpuAccumulate::Refused(_) | GpuAccumulate::Declined(_)) => {
                    if let Some(error) = outcome.refusal() {
                        tracing::warn!(%error, "GPU refused the frame, the CPU renders it");
                    } else {
                        let reason = outcome.decline_reason();
                        tracing::debug!(reason, "GPU declined, the CPU renders this frame");
                    }
                    #[cfg(feature = "render-bench")]
                    {
                        declined_reason = outcome.decline_reason();
                    }
                    prepared.give_up_gpu(gpu.is_lost());
                }
            }
        }
        #[cfg(feature = "render-bench")]
        observation.fallback(if gpu.is_lost() {
            "Whitted GPU device lost".to_owned()
        } else if gpu.adapter_label().is_none() {
            "Whitted GPU unavailable or disabled".to_owned()
        } else if let Some(reason) = declined_reason {
            format!("Whitted GPU declined: {reason}")
        } else {
            "Whitted GPU declined preparation or radiance".to_owned()
        });
    }
    #[cfg(feature = "render-bench")]
    let timer = PhaseTimer::start("whitted_cpu_radiance", false);
    #[cfg(feature = "render-bench")]
    {
        observation.route = "cpu";
    }
    let started = std::time::Instant::now();
    let completed = super::whitted_scanline::render_frame(
        frame,
        &prepared.prep,
        &prepared.planes,
        outputs,
        cancel,
    );
    if completed {
        #[cfg(feature = "ui-harness")]
        {
            *cpu_ray_completed = true;
        }
        pacing.observe_cpu(frame.spp, started.elapsed());
    }
    #[cfg(feature = "render-bench")]
    timer.finish(observation);
    completed
}

/// Explicit diagnostic pass, deliberately separate from timed production radiance.
#[cfg(feature = "render-bench")]
pub(super) fn diagnostic_hit_pixels(frame: &BackendFrame<'_>, cancel: &AtomicBool) -> usize {
    use pleochroma::renderer::whitted::whitted_primary_hit;
    let scene = frame_scene(frame);
    let planes = pleochroma::optics::raytracer::build_plane_soa(frame.planes);
    let tools = pleochroma::geometry::tool::PreparedTools::new(frame.tools);
    (0..frame.height)
        .flat_map(|y| (0..frame.width).map(move |x| (x, y)))
        .take_while(|_| !cancel.load(Ordering::Relaxed))
        .filter(|&(x, y)| {
            let ray = frame.camera.generate_ray(
                x as f32,
                y as f32,
                frame.width as f32,
                frame.height as f32,
                0.0,
                0.0,
            );
            whitted_primary_hit(&scene, &tools, &planes, ray).is_some()
        })
        .count()
}

#[cfg(test)]
mod ray_finishes_tests {
    use super::{
        BackendFrame, EngineSpec, SceneEffects, approximation_note, ray_finishes, ray_scene,
    };
    use pleochroma::{
        geometry::cuts::StandardGemCuts,
        optics::{
            fluorescence::Fluorescence,
            inclusions::spec::InclusionSpec,
            materials::GemMaterial,
            raytracer::{
                Camera, DEFAULT_FOV_DEG, FacetFinish, LightingPreset,
                surface::{FacetSurface, SurfaceScene},
            },
        },
        renderer::engine::RenderEngine,
    };

    /// `ray_finishes` folds a ground surface word into the finish list as a frosted facet, though
    /// the frame's own finish list is empty. It covers the merge function on a hand-built frame;
    /// that the live loop and the re-light frame carry the words is pinned by the tests about the
    /// ground word in `worker/ground_tests.rs` and `reshade_view/tests.rs`.
    #[test]
    fn a_ground_surface_word_is_a_frosted_facet_of_the_ray_scene() {
        let camera =
            Camera::new(0.3, 0.4, 5.0, DEFAULT_FOV_DEG).expect("a fixed pose is a valid camera");
        let planes = StandardGemCuts::standard_round_brilliant();
        let material = GemMaterial::diamond();
        let words = [FacetSurface::IDEAL, FacetSurface::ground(0.3, 1.0)];
        let frame = BackendFrame {
            width: 4,
            height: 4,
            yaw: 0.3,
            pitch: 0.4,
            distance: 5.0,
            camera: &camera,
            planes: &planes,
            tools: &[],
            fluorescence: Fluorescence::none(),
            facet_finishes: &[],
            surface: SurfaceScene::IDEAL,
            ray_surface_words: &words,
            material: &material,
            max_bounces: 2,
            environment: LightingPreset::RingLights.studio(1.0, 0.85, 0.95),
            spp: 1,
            sample_offset: 0,
            scene_generation: None,
        };
        let finishes = ray_finishes(&frame);
        assert_eq!(&*finishes, &[FacetFinish::Polished, FacetFinish::Frosted]);
        let scene = ray_scene(&frame, &finishes);
        assert_eq!(scene.facet_finishes, &*finishes);
    }

    fn engine(engine: RenderEngine) -> EngineSpec {
        EngineSpec {
            engine,
            ..EngineSpec::default()
        }
    }

    fn silk_effects() -> SceneEffects {
        SceneEffects {
            inclusions: Some(InclusionSpec {
                preset: "Fine Silk".to_owned(),
                density: 0.35,
                turn_deg: None,
                sheen: None,
                color: None,
            }),
            facet_surfaces: vec![FacetSurface::polished(50.0, 1.0).packed()],
            ..SceneEffects::default()
        }
    }

    /// The Ray-Traced engine never reads `edge_rounding_radius`, so the notice lists edge
    /// rounding; the value survives `apply_to_material` in the production caller.
    #[test]
    fn the_cut_notice_names_edge_rounding() {
        let rounded = GemMaterial::new_custom("clear cubic", 1.57, 0.0, 0.0, [0.0; 3])
            .with_edge_rounding(0.01);
        let note = approximation_note(
            engine(RenderEngine::RayTraced),
            &rounded,
            &SceneEffects::default(),
        )
        .expect("rounded edges are left out");
        assert!(note.contains("edge rounding"), "{note}");
        assert_eq!(
            approximation_note(
                engine(RenderEngine::PathTraced),
                &rounded,
                &SceneEffects::default()
            ),
            None
        );
    }

    /// The Ray-Traced note reports what the requested scene has, and only under the
    /// Ray-Traced engine.
    #[test]
    fn the_ray_note_reports_what_the_requested_scene_has() {
        let sapphire = GemMaterial::sapphire();
        let ray = engine(RenderEngine::RayTraced);
        let note = approximation_note(ray, &sapphire, &silk_effects())
            .expect("a silky sapphire with a rough polish loses features");
        assert!(note.starts_with("Ray-Traced leaves out "), "{note}");
        assert!(note.ends_with(" Path-Traced shows them."), "{note}");
        assert!(note.contains("polish roughness"), "{note}");
        assert!(note.contains("inclusions"), "{note}");
        assert!(note.contains("double refraction"), "{note}");
        assert_eq!(
            approximation_note(engine(RenderEngine::PathTraced), &sapphire, &silk_effects()),
            None
        );
        let clear = GemMaterial::new_custom("clear cubic", 1.57, 0.0, 0.0, [0.0; 3]);
        assert_eq!(
            approximation_note(ray, &clear, &SceneEffects::default()),
            None
        );
    }
}

#[cfg(test)]
mod shadow_key_tests {
    use super::ray_prep_key_for;
    use pleochroma::optics::raytracer::environment::tray_shadow::TrayShadowKey;

    /// A stone shadow map arriving, or being replaced by another, changes the ray-preparation key,
    /// so the Ray-Traced engine rebuilds its prepared scene; the same map keeps the key.
    #[test]
    fn shadow_arrival_and_replacement_invalidate_ray_preparation() {
        let key = |shadow| ray_prep_key_for(7, 24, 16, shadow, glam::Vec3::Y);
        let before = key(None);
        let arrival = key(Some(TrayShadowKey(1)));
        let replacement = key(Some(TrayShadowKey(2)));
        assert_ne!(before, arrival);
        assert_ne!(arrival, replacement);
        assert_eq!(arrival, key(Some(TrayShadowKey(1))));
    }
}

#[cfg(test)]
mod pass_end_tests;
#[cfg(test)]
mod sky_axis_tests;
