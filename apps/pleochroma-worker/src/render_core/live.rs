//! One adaptive live pass over a set of live tiles.
//!
//! It traces the samples `[first_sample, first_sample + samples)` of
//! a scene for the pixels of the live tiles, returned as one `(pass total, odd-sample
//! total)` pair per live pixel -- the payload of `StreamEvent::LivePass`.
//!
//! # The same engines as a local pass
//!
//! A scene the GPU takes is offered to `GpuBackend::try_accumulate_geom_surface_live_cancellable`,
//! the entry point the desktop export's local adaptive pass uses. Everything else, and a GPU that
//! declines, is traced on the CPU by [`trace_live_pass_cpu_with`], which mirrors the desktop's
//! `export_thread::worker::core::adaptive::cpu_pass` (that one reads the desktop's `ExportCtx`
//! and cannot move here). The live tiles are claimed one at a time by scoped threads, the calling
//! one among them, each tile is traced into a buffer of its own, and the buffers come back in
//! live-tile order. A pixel's
//! pair is the pass total formed from zero in ascending sample order (`add_finite_sample`) and
//! the same for the odd absolute sample indices, the arithmetic of
//! `cpu_frame::trace_live_tiles_surface`, so the result is bit-equal to it and does not depend on
//! the thread count.
//!
//! The pass is an engine of its own and never splits between CPU and GPU, like the export's.

use super::{
    PermitGuard, THREAD_PERMITS, absolute_sample, effective_thread_count, resolve_facet_finishes,
};
use crate::assets::TrayRef;
use glam::Vec3;
use pleochroma::{
    optics::{
        fluorescence::Fluorescence,
        raytracer::{
            Camera, EnvironmentSource, FacetFinish, FrameSolveReport, StudioLights,
            add_finite_sample, build_plane_soa, pixel_rotations, sample_draws,
            surface::{SurfaceScene, merged_facet_finishes},
            transport::{
                PreparedMaterial, TraceRay, TraceRequest, trace_spectral_ray_prepared_reported,
            },
        },
    },
    renderer::{
        adaptive::LiveTiles,
        frame_scene::{FrameScene, StoneExtras},
        gpu_backend::{GpuAccumulate, GpuBackend},
        path_cache::{PathCacheFrame, Shader},
    },
    share_out::claim_parts,
    simd::PlanesSoA32,
};
use pleochroma_net::{SceneState, messages::gather_live};
use std::sync::atomic::{AtomicBool, Ordering};

mod frames;
pub use frames::ConnectionFrames;
#[cfg(test)]
use frames::FrameBuffers;

/// The finished tiles of a live pass: each tile's position in the live order with its pixel pairs.
type TileResults = Vec<(usize, Vec<(Vec3, Vec3)>)>;

/// Everything the tracer of one pass reads, built once per pass and shared by every thread.
struct TileTracer<'a, 'm> {
    camera: &'a Camera,
    width: u32,
    height: u32,
    stone: pleochroma::geometry::StoneGeometry<'a>,
    plane_soa: &'a PlanesSoA32,
    /// The tools of `stone` with their pieces built once for the pass.
    prepared_tools: &'a pleochroma::geometry::tool::PreparedTools,
    finishes: &'a [FacetFinish],
    prepared: &'a PreparedMaterial<'m>,
    fluorescence: &'a Fluorescence,
    max_bounces: u32,
    environment: EnvironmentSource<'a>,
    /// The studio lights of `environment`, built once for the pass (`None` for an HDR map).
    lights: Option<StudioLights>,
    surface: SurfaceScene<'a>,
    /// The worker's path cache for this scene: a pixel it has positions for is shaded from its
    /// records.
    cache: Option<&'a PathCacheFrame<'a, 'a>>,
    /// The cache's shader under THIS pass's lighting, built once per pass (`None` without a cache
    /// or when the cache does not serve this scene): the lighting the cache was built under is
    /// never used to shade.
    shader: Option<Shader<'a, 'a>>,
}

impl TileTracer<'_, '_> {
    /// The `(pass sum, odd-sample sum)` of every pixel of the rectangle `(x0, y0, x1, y1)`,
    /// row-major, for the samples `first_sample..first_sample + samples`; a sample that lost
    /// light to a failed field solve is recorded in `report`.
    fn trace_rect(
        &self,
        (x0, y0, x1, y1): (u32, u32, u32, u32),
        first_sample: u32,
        samples: u32,
        report: &mut FrameSolveReport,
    ) -> Vec<(Vec3, Vec3)> {
        let mut out = Vec::with_capacity((x1 - x0) as usize * (y1 - y0) as usize);
        for y in y0..y1 {
            for x in x0..x1 {
                let pixel = y * self.width + x;
                let rot = pixel_rotations(pixel);
                let mut pass_sum = Vec3::ZERO;
                let mut pass_odd = Vec3::ZERO;
                for local_sample in 0..samples {
                    let sample_num = absolute_sample(first_sample, local_sample);
                    let cached =
                        self.cache
                            .zip(self.shader.as_ref())
                            .and_then(|(cache, shader)| {
                                cache.shade_sample(shader, (x, y), sample_num, &rot)
                            });
                    let (sample, failed) = cached.map_or_else(
                        || {
                            let draws = sample_draws(pixel, sample_num, &rot);
                            let ray = self.camera.generate_ray(
                                x as f32,
                                y as f32,
                                self.width as f32,
                                self.height as f32,
                                draws.jitter_x,
                                draws.jitter_y,
                            );
                            trace_spectral_ray_prepared_reported(
                                TraceRequest {
                                    ray: TraceRay {
                                        initial_ray: ray,
                                        max_bounces: self.max_bounces,
                                        environment: self.environment,
                                        rng_seed: draws.seed,
                                        hero_rand: draws.hero_rand,
                                    },
                                    geom: self.stone,
                                    plane_soa: self.plane_soa,
                                    prepared_tools: self.prepared_tools,
                                    facet_finishes: self.finishes,
                                    fluorescence: self.fluorescence,
                                    studio_lights: self.lights.as_ref(),
                                },
                                self.prepared,
                                None,
                                self.surface,
                            )
                        },
                        |parts| (parts.total(), parts.lost),
                    );
                    report.record(pixel, failed);
                    // A non-finite sample is dropped but still counted, the rule of every
                    // other backend's sums.
                    add_finite_sample(&mut pass_sum, sample);
                    if !sample_num.is_multiple_of(2) {
                        add_finite_sample(&mut pass_odd, sample);
                    }
                }
                out.push((pass_sum, pass_odd));
            }
        }
        out
    }
}

/// Traces every live tile on up to `num_threads` threads, the calling one among them: the pairs
/// of each tile under its position in the live list, ascending, and what the pass lost to failed
/// field solves. A raised `cancel` stops the threads at their next tile.
fn trace_tiles(
    tracer: &TileTracer<'_, '_>,
    live: &LiveTiles,
    (first_sample, samples): (u32, u32),
    (num_threads, cancel): (usize, &AtomicBool),
) -> (TileResults, FrameSolveReport) {
    let tiles = live.indices();
    // A test's injected solve failure holds on the threads that trace for it.
    #[cfg(test)]
    let injected = pleochroma::optics::raytracer::InjectedFieldSolveFailure::current();
    let (reports, tile_results) = claim_parts(
        tiles.len(),
        num_threads,
        cancel,
        FrameSolveReport::default,
        |lost, position| {
            #[cfg(test)]
            let _injected =
                pleochroma::optics::raytracer::InjectedFieldSolveFailure::inherit(injected);
            let rect = live.tile_rect(tiles[position]);
            tracer.trace_rect(rect, first_sample, samples, lost)
        },
    );
    let mut pass_lost = FrameSolveReport::default();
    for lost in reports {
        pass_lost.merge(lost);
    }
    (tile_results, pass_lost)
}

/// The pass on the CPU: one `(pass sum, odd-sample sum)` pair per live pixel.
///
/// The pairs are in the order of [`pleochroma_net::messages::gather_live`] (tiles ascending,
/// row-major inside a tile).
///
/// `threads` is the tracer thread count (`0` for all cores), taken from the process-wide permit
/// pool. Returns `None` when `cancel` was raised before the pass finished, and for an invalid
/// camera or material.
///
/// With a path `cache`, every pixel it has positions for is shaded from its records (the cache
/// must have been built for `scene`); the others, and every pixel without one, are traced.
///
/// `tray` is the request's resolved Stone Shadow and Tray Reflection (`shadow` `Some` exactly when
/// `scene.stone_shadow` is set, `mirror` exactly when `scene.tray_reflection > 0.0`): a live pass
/// belongs to the desktop's adaptive export, so the caller resolved the `Final` map
/// (`crate::assets::resolve_tray` with no intent) and refused the request if it could not.
/// What a finished pass lost to failed field solves is added to `lost`.
#[must_use]
pub fn trace_live_pass_cpu_with(
    scene: &SceneState,
    live: &LiveTiles,
    (first_sample, samples): (u32, u32),
    threads: usize,
    cancel: &AtomicBool,
    cache: Option<&PathCacheFrame<'_, '_>>,
    (tray, lost): (TrayRef<'_>, &mut FrameSolveReport),
) -> Option<Vec<(Vec3, Vec3)>> {
    let cache = cache.filter(|cache| cache.matches(scene.width, scene.height));
    let tiles = live.indices();
    if tiles.is_empty() || samples == 0 {
        return Some(Vec::new());
    }
    let requested = effective_thread_count(threads).max(1).min(tiles.len());
    let num_threads = THREAD_PERMITS.acquire(requested, cancel, &|| {})?;
    let _permits = PermitGuard(num_threads);

    let camera = super::scene_camera(scene).ok()?;
    let hdr_map = crate::assets::resolved_hdr_map(scene);
    let environment = crate::assets::environment_for(scene, hdr_map.as_deref(), tray, &camera);
    let stone = super::stone_geometry(scene);
    let surfaces = scene.effects.surfaces();
    let resolved = resolve_facet_finishes(scene);
    let finishes = merged_facet_finishes(&resolved, &surfaces);
    let traced_material = scene.traced_material();
    let prepared = match PreparedMaterial::try_new(&traced_material) {
        Ok(prepared) => prepared.with_estimator(scene.estimator),
        Err(error) => {
            tracing::debug!(%error, "Worker CPU live pass declined the material");
            return None;
        }
    };
    let plane_soa = build_plane_soa(stone.planes);
    let prepared_tools = pleochroma::geometry::tool::PreparedTools::new(stone.tools);
    let surface = scene.effects.surface_scene(&surfaces);
    let frame_scene = FrameScene {
        camera: &camera,
        width: scene.width,
        height: scene.height,
        planes: stone.planes,
        facet_finishes: &resolved,
        material: &traced_material,
        max_bounces: scene.max_bounces,
        environment,
    };
    let extras = StoneExtras {
        tools: stone.tools,
        fluorescence: &scene.fluorescence,
        surface,
    };
    let shader = cache.and_then(|cache| {
        cache
            .current_shader(&frame_scene, &plane_soa, extras, &prepared)
            .map_err(|reason| {
                tracing::debug!(%reason, "Tracing the whole worker pass without the path cache");
            })
            .ok()
    });
    let tracer = TileTracer {
        camera: &camera,
        width: scene.width,
        height: scene.height,
        stone,
        plane_soa: &plane_soa,
        prepared_tools: &prepared_tools,
        finishes: &finishes,
        prepared: &prepared,
        fluorescence: &scene.fluorescence,
        max_bounces: scene.max_bounces,
        environment,
        lights: environment.studio_lights(),
        surface,
        cache,
        shader,
    };

    let (tile_results, pass_lost) = trace_tiles(
        &tracer,
        live,
        (first_sample, samples),
        (num_threads, cancel),
    );
    if cancel.load(Ordering::Relaxed) {
        return None;
    }
    super::warn_solve_failures(&pass_lost);
    lost.merge(pass_lost);

    // The tiles come back in live-tile order, whatever thread traced them.
    Some(
        tile_results
            .into_iter()
            .flat_map(|(_, pixels)| pixels)
            .collect(),
    )
}

/// The pass on the GPU when `scene` goes there and the backend takes it, else on the CPU.
///
/// The result is the pair of every live pixel, as [`trace_live_pass_cpu_with`] returns. `None` means
/// `cancel` was raised first. `tray` is the request's resolved Stone Shadow and Tray Reflection as
/// there, and what a finished pass lost to failed field solves is added to `lost`.
///
/// `lane` is the GPU and the connection's frame buffers (see [`ConnectionFrames`]).
#[must_use]
pub fn trace_live_pass_on(
    lane: (&GpuBackend, &ConnectionFrames),
    scene: &SceneState,
    live: &LiveTiles,
    range: (u32, u32),
    threads: usize,
    cancel: &AtomicBool,
    (tray, lost): (TrayRef<'_>, &mut FrameSolveReport),
) -> Option<Vec<(Vec3, Vec3)>> {
    let (gpu, connection_frames) = lane;
    super::note_tray_route(scene, gpu);
    if super::scene_uses_gpu(scene, gpu) {
        let camera = super::scene_camera(scene).ok()?;
        let hdr_map = crate::assets::resolved_hdr_map(scene);
        let environment = crate::assets::environment_for(scene, hdr_map.as_deref(), tray, &camera);
        let facet_finishes = resolve_facet_finishes(scene);
        let traced_material = scene.traced_material();
        let gpu_scene = super::prepared::gpu_scene_ref(
            scene,
            &camera,
            environment,
            (&facet_finishes, &traced_material),
            connection_frames.interior_extent(&scene.planes, &traced_material),
        );
        let surfaces = scene.effects.surfaces();
        let mut frames = connection_frames.lease(scene.width as usize * scene.height as usize);
        let mut gpu_lost = FrameSolveReport::default();
        let outcome = gpu.try_accumulate_geom_surface_live_cancellable(
            pleochroma::renderer::gpu_backend::GpuPass {
                scene: &gpu_scene,
                tools: &scene.tools,
                surface: &scene.effects.surface_scene(&surfaces),
                sample_offset: range.0,
                spp: range.1,
            },
            live,
            &mut frames.sum,
            &mut frames.half_b,
            cancel,
            &mut gpu_lost,
        );
        let gathered = matches!(outcome, GpuAccumulate::Done)
            .then(|| gather_live(live, &frames.sum, &frames.half_b));
        connection_frames.give_back(frames, live, scene.width);
        match outcome {
            GpuAccumulate::Done => {
                super::warn_solve_failures(&gpu_lost);
                lost.merge(gpu_lost);
                return gathered;
            }
            GpuAccumulate::Cancelled => return None,
            GpuAccumulate::Declined(reason) => {
                tracing::debug!(reason, "GPU declined, the CPU renders this request");
            }
            GpuAccumulate::Refused(error) => {
                tracing::warn!(%error, "GPU refused the request, the CPU renders it");
            }
        }
    }
    trace_live_pass_cpu_with(scene, live, range, threads, cancel, None, (tray, lost))
}

/// [`trace_live_pass_on`] with frame buffers of its own (the tests that look at no connection).
#[cfg(test)]
#[must_use]
pub fn trace_live_pass(
    gpu: &GpuBackend,
    scene: &SceneState,
    live: &LiveTiles,
    range: (u32, u32),
    threads: usize,
    cancel: &AtomicBool,
    tray: TrayRef<'_>,
) -> Option<Vec<(Vec3, Vec3)>> {
    trace_live_pass_on(
        (gpu, &ConnectionFrames::default()),
        scene,
        live,
        range,
        threads,
        cancel,
        (tray, &mut FrameSolveReport::default()),
    )
}

/// The reference for the tests: the `pleochroma` crate's own single-threaded live pass
/// (`cpu_frame::trace_live_tiles_surface`) over `scene`, as one pair per live pixel in payload
/// order. Independent of everything above, so an equality with [`trace_live_pass_cpu_with`]
/// checks it.
#[cfg(test)]
pub fn reference_live_pass(
    scene: &SceneState,
    live: &LiveTiles,
    (first_sample, samples): (u32, u32),
) -> Vec<(Vec3, Vec3)> {
    use pleochroma::renderer::{
        cpu_frame::trace_live_tiles_surface,
        frame_scene::{FrameScene, SampleRange, StoneExtras},
    };
    let camera = super::scene_camera(scene).expect("the test scene's camera is valid");
    let hdr_map = crate::assets::resolved_hdr_map(scene);
    // The reference states the turn on its own, not through `environment_for`.
    let environment =
        crate::assets::environment_source(scene, hdr_map.as_deref()).for_viewer(camera.forward);
    let finishes = resolve_facet_finishes(scene);
    let material = scene.traced_material();
    let frame = FrameScene {
        camera: &camera,
        width: scene.width,
        height: scene.height,
        planes: &scene.planes,
        facet_finishes: &finishes,
        material: &material,
        max_bounces: scene.max_bounces,
        environment,
    };
    let surfaces = scene.effects.surfaces();
    let plane_soa = build_plane_soa(&scene.planes);
    let pixels = (scene.width * scene.height) as usize;
    let (mut sum, mut half_b) = (vec![Vec3::ZERO; pixels], vec![Vec3::ZERO; pixels]);
    trace_live_tiles_surface(
        &frame,
        StoneExtras {
            tools: &scene.tools,
            fluorescence: &scene.fluorescence,
            surface: scene.effects.surface_scene(&surfaces),
        },
        &plane_soa,
        live,
        SampleRange {
            offset: first_sample,
            count: samples,
        },
        &mut sum,
        &mut half_b,
    )
    .expect("the test scene is a valid frame");
    gather_live(live, &sum, &half_b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::scene;

    /// The CPU pass without a path cache, for a test that looks at no solve report.
    fn trace_live_pass_cpu(
        scene: &SceneState,
        live: &LiveTiles,
        range: (u32, u32),
        threads: usize,
        cancel: &AtomicBool,
        tray: TrayRef<'_>,
    ) -> Option<Vec<(Vec3, Vec3)>> {
        let lost = &mut FrameSolveReport::default();
        trace_live_pass_cpu_with(scene, live, range, threads, cancel, None, (tray, lost))
    }

    fn reference(
        scene: &SceneState,
        live: &LiveTiles,
        first_sample: u32,
        samples: u32,
    ) -> Vec<(Vec3, Vec3)> {
        reference_live_pass(scene, live, (first_sample, samples))
    }

    #[test]
    fn the_threaded_cpu_pass_equals_the_reference_live_pass_bit_for_bit() {
        let scene = scene(24, 16);
        // Tiles 0, 2 and 5 of a 3 x 2 grid, an odd first sample so the half buffer takes the
        // first sample of the pass.
        let live = LiveTiles::from_indices(24, 16, 8, vec![0, 2, 5]);
        let never = AtomicBool::new(false);
        let got = trace_live_pass_cpu(&scene, &live, (5, 6), 3, &never, TrayRef::default())
            .expect("not cancelled");
        assert_eq!(got.len(), 3 * 64);
        assert_eq!(got, reference(&scene, &live, 5, 6), "bit for bit");
        assert!(
            got.iter().any(|(sum, _)| *sum != Vec3::ZERO),
            "something was traced"
        );
        // One thread agrees with three.
        let single = trace_live_pass_cpu(&scene, &live, (5, 6), 1, &never, TrayRef::default())
            .expect("not cancelled");
        assert_eq!(single, got);
        // So do three threads of which every helper is refused.
        let refused = pleochroma::share_out::refuse_helpers(0);
        let alone = trace_live_pass_cpu(&scene, &live, (5, 6), 3, &never, TrayRef::default())
            .expect("not cancelled");
        assert_eq!(alone, got);
        assert_eq!(refused.refused(), 1);
    }

    /// Fails if the tile tracer of a live pass drops the failed field solves.
    #[test]
    fn a_failed_solve_is_reported_by_the_live_tile_tracer() {
        use pleochroma::{
            geometry::{StoneGeometry, cuts::StandardGemCuts, tool::PreparedTools},
            optics::{
                materials::GemMaterial,
                raytracer::{InjectedFieldSolveFailure, LightingPreset},
            },
        };
        let planes = StandardGemCuts::standard_round_brilliant();
        let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
        let material = GemMaterial::by_name("Zircon").expect("built-in material");
        let prepared = PreparedMaterial::try_new(&material).expect("the material prepares");
        let plane_soa = build_plane_soa(&planes);
        let prepared_tools = PreparedTools::new(&[]);
        let environment = LightingPreset::Daylight.studio(1.0, 0.4, 0.35);
        let fluorescence = Fluorescence::none();
        // One bounce, so a sample that hits the stone solves exactly once.
        let tracer = TileTracer {
            camera: &camera,
            width: 48,
            height: 48,
            stone: StoneGeometry {
                planes: &planes,
                tools: &[],
            },
            plane_soa: &plane_soa,
            prepared_tools: &prepared_tools,
            finishes: &[],
            prepared: &prepared,
            fluorescence,
            max_bounces: 1,
            environment,
            lights: environment.studio_lights(),
            surface: SurfaceScene::IDEAL,
            cache: None,
            shader: None,
        };
        let run = |x: u32, y: u32| {
            let mut report = FrameSolveReport::default();
            let pairs = tracer.trace_rect((x, y, x + 1, y + 1), 0, 2, &mut report);
            (pairs, report)
        };
        let (_, report) = run(24, 24);
        assert!(report.is_clean(), "control: no solve fails");
        let (corner, _) = run(0, 0);

        let _injected = InjectedFieldSolveFailure::channel(3);
        let (_, report) = run(24, 24);
        assert_eq!((report.pixel_count(), report.solve_count()), (1, 2));
        assert!(report.pixel(24 * 48 + 24).is_some(), "the stone pixel");
        let (corner_again, report) = run(0, 0);
        assert!(report.is_clean(), "a miss solves nothing");
        assert_eq!(corner_again, corner);

        // The tile tracer keeps the failure on in its helpers and in the calling thread.
        let tiles = LiveTiles::from_indices(48, 48, 8, vec![0, 14, 21]);
        let all_tiles =
            || trace_tiles(&tracer, &tiles, (0, 2), (3, &AtomicBool::new(false)));
        let (helped, helped_lost) = all_tiles();
        let refused = pleochroma::share_out::refuse_helpers(0);
        let (alone, alone_lost) = all_tiles();
        assert_eq!(refused.refused(), 1);
        assert_eq!(helped, alone);
        assert_eq!(
            helped.iter().map(|(position, _)| *position).collect::<Vec<_>>(),
            [0, 1, 2]
        );
        assert_eq!(helped_lost.pixel_count(), alone_lost.pixel_count());
        assert_eq!(helped_lost.solve_count(), alone_lost.solve_count());
        assert!(alone_lost.pixel_count() > 0 && alone_lost.solve_count() > 0);
        assert!(alone_lost.pixel(24 * 48 + 24).is_some(), "the stone pixel");
        assert!(helped_lost.pixel(24 * 48 + 24).is_some(), "the stone pixel");
    }

    #[test]
    fn the_half_buffer_holds_exactly_the_odd_absolute_samples() {
        let scene = scene(16, 8);
        let live = LiveTiles::from_indices(16, 8, 8, vec![0, 1]);
        let never = AtomicBool::new(false);
        // Samples 4 and 5: only 5 is odd.
        let none = TrayRef::default();
        let two = trace_live_pass_cpu(&scene, &live, (4, 2), 2, &never, none).unwrap();
        let five = trace_live_pass_cpu(&scene, &live, (5, 1), 2, &never, none).unwrap();
        for ((_, odd), (single, _)) in two.iter().zip(&five) {
            assert_eq!(odd, single, "B is sample 5 alone");
        }
        // An even-only pass has an empty half buffer.
        let even = trace_live_pass_cpu(&scene, &live, (4, 1), 2, &never, none).unwrap();
        assert!(even.iter().all(|(_, odd)| *odd == Vec3::ZERO));
    }

    #[test]
    fn an_invalid_material_does_not_commit_a_worker_cpu_pass() {
        let mut scene = scene(8, 8);
        let live = LiveTiles::all(8, 8, 8);
        let go = AtomicBool::new(false);
        let render = |source: &SceneState| {
            trace_live_pass_cpu(source, &live, (0, 1), 1, &go, TrayRef::default())
        };
        let valid = render(&scene).expect("valid material");
        assert_eq!(valid.len(), 64);
        assert!(valid.iter().any(|(sum, _)| *sum != Vec3::ZERO));
        scene.material.scattering_g = -1.0;
        assert!(render(&scene).is_none());
    }

    #[test]
    fn a_cancelled_pass_returns_nothing() {
        let scene = scene(16, 8);
        let live = LiveTiles::all(16, 8, 8);
        let cancelled = AtomicBool::new(true);
        let none = TrayRef::default();
        assert_eq!(
            trace_live_pass_cpu(&scene, &live, (0, 4), 2, &cancelled, none),
            None
        );
        let gpu = GpuBackend::disabled();
        assert_eq!(
            trace_live_pass(&gpu, &scene, &live, (0, 4), 2, &cancelled, none),
            None
        );
    }

    #[test]
    fn a_disabled_gpu_falls_back_to_the_cpu_pass() {
        let scene = scene(16, 8);
        let live = LiveTiles::from_indices(16, 8, 8, vec![1]);
        let never = AtomicBool::new(false);
        let gpu = GpuBackend::disabled();
        let got =
            trace_live_pass(&gpu, &scene, &live, (0, 4), 2, &never, TrayRef::default()).unwrap();
        assert_eq!(got, reference(&scene, &live, 0, 4));
    }

    /// The row tracer and the live CPU pass draw the same numbers for the same absolute sample,
    /// also across the wrap at the end of `u32` (the first sample two before it): a tracer that
    /// added the sample index without wrapping would stall on the last index and sum other
    /// samples than the other one.
    #[test]
    fn the_row_tracer_and_the_live_pass_draw_the_same_samples_across_the_u32_wrap() {
        let scene = scene(8, 8);
        let first = u32::MAX - 1;
        let live = LiveTiles::all(8, 8, 8);
        let never = AtomicBool::new(false);
        let pass = trace_live_pass_cpu(&scene, &live, (first, 4), 1, &never, TrayRef::default())
            .expect("not cancelled");
        let rows = crate::render_core::trace_samples(&scene, first, 4, 1);
        assert_eq!(pass.len(), rows.len(), "one tile is the whole frame");
        assert!(rows.iter().any(|sum| *sum != Vec3::ZERO));
        for (index, ((sum, _), row)) in pass.iter().zip(&rows).enumerate() {
            assert_eq!(sum, row, "pixel {index}");
        }
    }
}

#[cfg(test)]
mod frames_tests;
