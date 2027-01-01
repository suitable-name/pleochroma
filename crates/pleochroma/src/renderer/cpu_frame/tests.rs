//! Tests of the partition tracer in `cpu_frame`.

use super::trace_pixels_interleaved;
use crate::{
    geometry::cuts::StandardGemCuts,
    optics::{
        materials::GemMaterial,
        raytracer::{Camera, LightingPreset, build_plane_soa},
    },
    renderer::frame_scene::{FrameScene, SampleRange},
};

/// Builds a 4x4 frame of a plain stone and its plane arena, and hands both to `check`.
fn with_partition(check: impl FnOnce(&FrameScene<'_>, &crate::simd::PlanesSoA32)) {
    let planes = StandardGemCuts::standard_round_brilliant();
    let plane_soa = build_plane_soa(&planes);
    let camera = Camera::new(0.0, std::f32::consts::FRAC_PI_2 - 0.01, 3.2, 42.0)
        .expect("a fixed pose is a valid camera");
    let material = GemMaterial::new_custom("plain probe", 1.76, 0.0, 0.0, [0.0, 0.0, 0.0]);
    let scene = FrameScene {
        camera: &camera,
        width: 4,
        height: 4,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 12,
        environment: LightingPreset::RingLights.studio(1.0, 0.85, 0.95),
    };
    check(&scene, &plane_soa);
}

/// The Path-Traced CPU frame: under both viewer lightings a camera tilted 40 degrees
/// sees the turned stone table up (`renderer::tilt_fixture`). Both pictures draw the same
/// samples. Fails if a lookup of the frame tracer keeps `+Y`.
#[test]
fn a_tilted_frame_is_the_turned_stone_table_up() {
    crate::renderer::tilt_fixture::assert_a_tilted_frame_is_the_turned_stone(|scene| {
        let soa = build_plane_soa(scene.planes);
        trace_pixels_interleaved(scene, &soa, 0, 1, 0, 16)
            .expect("a valid frame")
            .into_iter()
            .map(|sum| sum / 16.0)
            .collect()
    });
}

/// Strides 3 and 7 traced apart and scattered back equal the stride-1 trace, bit for bit.
#[test]
fn interleaved_partitions_recombine_to_the_unpartitioned_frame() {
    use super::scatter_interleaved;
    use glam::Vec3;

    let planes = StandardGemCuts::standard_round_brilliant();
    let plane_soa = build_plane_soa(&planes);
    let camera = Camera::new(0.0, std::f32::consts::FRAC_PI_2 - 0.01, 3.2, 42.0)
        .expect("a fixed pose is a valid camera");
    let material = GemMaterial::diamond();
    let scene = FrameScene {
        camera: &camera,
        width: 24,
        height: 16,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 12,
        environment: LightingPreset::RingLights.studio(1.0, 0.85, 0.95),
    };
    let recombine = |stride: u32| {
        let mut frame = vec![Vec3::ZERO; 24 * 16];
        for first in 0..stride {
            let sums = trace_pixels_interleaved(&scene, &plane_soa, first, stride, 0, 2)
                .expect("a valid frame");
            scatter_interleaved(&mut frame, first, stride, &sums);
        }
        frame
    };
    let reference = recombine(1);
    for stride in [3, 7] {
        let frame = recombine(stride);
        for (pixel, (a, b)) in reference.iter().zip(&frame).enumerate() {
            assert_eq!(
                a.to_array().map(f32::to_bits),
                b.to_array().map(f32::to_bits),
                "stride {stride}, pixel {pixel}"
            );
        }
    }
}

/// `LAST_HEAD_SHADOW` and `STUDIO_RIG_CACHE`: a CPU frame builds the studio lights
/// of its environment once and carries them to every trace: 16 pixels at 2 samples are 32
/// traces and raise the thread's build count by exactly one.
#[test]
fn a_cpu_frame_builds_its_studio_lights_once() {
    use crate::optics::raytracer::StudioLights;

    with_partition(|scene, plane_soa| {
        let before = StudioLights::builds();
        let sums = trace_pixels_interleaved(scene, plane_soa, 0, 1, 0, 2).expect("a valid frame");
        assert_eq!(sums.len(), 16, "every pixel of the 4x4 frame");
        assert_eq!(StudioLights::builds() - before, 1);
    });
}

/// The frame setup of both CPU entry points that trace samples asks for the ground arm's
/// compensation table before the first sample (a frame of zero samples traces none, so the
/// request can only come from the setup), for a frame with a frosted facet, and not for a
/// polished one. The probe counts `prepare_table` calls on this thread, so the answer does not
/// depend on whether another test already built the process-wide table.
#[test]
fn the_cpu_frame_setup_builds_the_compensation_table_for_a_ground_frame() {
    use super::{trace_live_tiles_surface, trace_pixels_interleaved_surface};
    use crate::{
        optics::raytracer::{FacetFinish, surface::compensation::PREPARE_CALLS},
        renderer::{adaptive::LiveTiles, frame_scene::StoneExtras},
    };
    use glam::Vec3;

    let calls = || PREPARE_CALLS.with(std::cell::Cell::get);
    let planes = StandardGemCuts::standard_round_brilliant();
    let plane_soa = build_plane_soa(&planes);
    let camera = Camera::new(0.0, std::f32::consts::FRAC_PI_2 - 0.01, 3.2, 42.0)
        .expect("a fixed pose is a valid camera");
    let material = GemMaterial::new_custom("plain probe", 1.76, 0.0, 0.0, [0.0, 0.0, 0.0]);
    let live = LiveTiles::all(4, 4, 4);
    let frosted = [FacetFinish::Frosted];
    let polished = [FacetFinish::Polished];
    for (finishes, expected) in [(&polished[..], 0), (&frosted[..], 1)] {
        let scene = FrameScene {
            camera: &camera,
            width: 4,
            height: 4,
            planes: &planes,
            facet_finishes: finishes,
            material: &material,
            max_bounces: 12,
            environment: LightingPreset::RingLights.studio(1.0, 0.85, 0.95),
        };
        let extras = StoneExtras::plain;

        let before = calls();
        let sums = trace_pixels_interleaved_surface(&scene, extras(), &plane_soa, 0, 1, 0, 0)
            .expect("a valid frame");
        assert_eq!(calls() - before, expected, "partition setup, {finishes:?}");
        assert!(sums.iter().all(|sum| *sum == Vec3::ZERO));

        let (mut sum, mut half_b) = (vec![Vec3::ZERO; 16], vec![Vec3::ZERO; 16]);
        let before = calls();
        trace_live_tiles_surface(
            &scene,
            extras(),
            &plane_soa,
            &live,
            SampleRange {
                offset: 0,
                count: 0,
            },
            &mut sum,
            &mut half_b,
        )
        .expect("a valid frame");
        assert_eq!(calls() - before, expected, "live tile setup, {finishes:?}");
    }
}

mod finish_policy {
    use std::{
        io::Write,
        time::{Duration, Instant},
    };

    use glam::Vec3;

    use super::{FrameScene, SampleRange, with_partition};
    use crate::{
        geometry::tool::{PreparedTools, StoneGeometry, ToolPrimitive},
        optics::{
            fluorescence::Fluorescence,
            raytracer::{
                Estimator, FacetFinish, LightingPreset, PixelRotations, add_finite_sample,
                pixel_rotations, sample_draws,
                surface::{
                    FacetSurface, PreparedSurface, SurfaceScene,
                    compensation::prepare_table,
                    finishes::{FinishWork, take_finish_work},
                },
                transport::{
                    PreparedMaterial, PreparedTrace, PreparedTraceError, TraceRay, TraceRequest,
                    trace_spectral_ray_prepared,
                },
            },
        },
        renderer::{
            adaptive::LiveTiles,
            cpu_frame::{trace_live_tiles_surface, trace_pixels_interleaved_surface},
            frame_scene::StoneExtras,
            path_cache::eligibility::{PathCacheOff, check_frame},
        },
        simd::PlanesSoA32,
    };

    const FIRST_SAMPLE: u32 = 3;

    fn sample_ray<'a>(scene: &FrameScene<'a>, pixel: u32, sample: u32) -> TraceRay<'a> {
        sample_ray_rotated(scene, pixel, sample, &pixel_rotations(pixel))
    }

    fn sample_ray_rotated<'a>(
        scene: &FrameScene<'a>,
        pixel: u32,
        sample: u32,
        rot: &PixelRotations,
    ) -> TraceRay<'a> {
        let draws = sample_draws(pixel, sample, rot);
        TraceRay {
            initial_ray: scene.camera.generate_ray(
                (pixel % scene.width) as f32,
                (pixel / scene.width) as f32,
                scene.width as f32,
                scene.height as f32,
                draws.jitter_x,
                draws.jitter_y,
            ),
            max_bounces: scene.max_bounces,
            environment: scene.environment,
            rng_seed: draws.seed,
            hero_rand: draws.hero_rand,
        }
    }

    fn scalar_control(
        scene: &FrameScene<'_>,
        surface: SurfaceScene<'_>,
        arena: &PlanesSoA32,
        spp: u32,
    ) -> Vec<Vec3> {
        let prepared = PreparedMaterial::new(scene.material).with_estimator(Estimator::Branching);
        let geom = StoneGeometry::planes_only(scene.planes);
        let lights = scene.environment.studio_lights();
        (0..scene.width * scene.height)
            .map(|pixel| {
                let mut sum = Vec3::ZERO;
                let rot = pixel_rotations(pixel);
                for sample in FIRST_SAMPLE..FIRST_SAMPLE + spp {
                    let ray = sample_ray_rotated(scene, pixel, sample, &rot);
                    let request = TraceRequest::new(
                        ray,
                        geom,
                        arena,
                        PreparedTools::none(),
                        scene.facet_finishes,
                    )
                    .with_studio_lights(lights.as_ref());
                    add_finite_sample(
                        &mut sum,
                        trace_spectral_ray_prepared(request, &prepared, None, surface),
                    );
                }
                sum
            })
            .collect()
    }

    fn frame(
        scene: &FrameScene<'_>,
        surface: SurfaceScene<'_>,
        arena: &PlanesSoA32,
        spp: u32,
    ) -> Vec<Vec3> {
        let extras = StoneExtras {
            surface,
            ..StoneExtras::plain()
        };
        trace_pixels_interleaved_surface(scene, extras, arena, 0, 1, FIRST_SAMPLE, spp)
            .expect("a valid frame")
    }

    #[test]
    fn equivalent_frost_rejects_collection_and_the_cache_without_changing_traces() {
        with_partition(|scene, arena| {
            let count = scene.planes.len();
            let legacy = vec![FacetFinish::Frosted; count];
            let structured = vec![FacetSurface::frosted(); count];
            let listed_ideal = vec![FacetSurface::IDEAL; count];
            let from_words = SurfaceScene {
                facet_surfaces: &structured,
                ..SurfaceScene::IDEAL
            };
            let plain_words = SurfaceScene {
                facet_surfaces: &listed_ideal,
                ..SurfaceScene::IDEAL
            };
            let material = PreparedMaterial::new(scene.material);
            let branch = material.clone().with_estimator(Estimator::Branching);
            let collect = material.with_estimator(Estimator::ExitCollection);
            let lights = scene.environment.studio_lights();
            let trace = |finishes, surface| {
                PreparedTrace::new(
                    StoneGeometry::planes_only(scene.planes),
                    (arena, PreparedTools::none()),
                    finishes,
                    surface,
                    Fluorescence::none(),
                    lights.as_ref(),
                )
            };
            let ideal = trace(&[], SurfaceScene::IDEAL);
            let ideal_listed = trace(&[], plain_words);
            let legacy_only = trace(&legacy, SurfaceScene::IDEAL);
            let words_only = trace(&[], from_words);
            let mixed = trace(&legacy[..count / 2], from_words);
            let mut collected = false;
            let mut frosting_changes_a_trace = false;
            for pixel in 0..scene.width * scene.height {
                for sample in FIRST_SAMPLE..FIRST_SAMPLE + 8 {
                    let ray = sample_ray(scene, pixel, sample);
                    let base = legacy_only.trace(ray, &branch, None);
                    assert!(base.is_finite());
                    assert_eq!(legacy_only.trace(ray, &collect, None), base);
                    assert_eq!(words_only.trace(ray, &collect, None), base);
                    assert_eq!(mixed.trace(ray, &collect, None), base);
                    let ideal_collect = ideal.trace(ray, &collect, None);
                    let ideal_branch = ideal.trace(ray, &branch, None);
                    assert_eq!(ideal_listed.trace(ray, &collect, None), ideal_collect);
                    collected |= ideal_collect != ideal_branch;
                    frosting_changes_a_trace |= base != ideal_branch;
                }
            }
            assert!(collected, "the ideal control must actually collect");
            assert!(
                frosting_changes_a_trace,
                "the fixture must exercise the ground lobe"
            );

            for (finishes, surface) in [
                (legacy.as_slice(), SurfaceScene::IDEAL),
                (&[][..], from_words),
                (&legacy[..count / 2], from_words),
            ] {
                let candidate = FrameScene {
                    facet_finishes: finishes,
                    ..*scene
                };
                let extras = StoneExtras {
                    surface,
                    ..StoneExtras::plain()
                };
                assert_eq!(
                    check_frame(&candidate, extras),
                    Err(PathCacheOff::FrostedFacets)
                );
                assert_eq!(
                    frame(&candidate, surface, arena, 4),
                    scalar_control(&candidate, surface, arena, 4)
                );
            }
            assert_eq!(check_frame(scene, StoneExtras::plain()), Ok(()));
        });
    }

    #[test]
    fn prepared_trace_detects_changed_bindings_and_ignores_stale_lights() {
        with_partition(|scene, arena| {
            let mut changed_planes = scene.planes.to_vec();
            changed_planes[0].d -= 0.1;
            let changed_tool = [ToolPrimitive::ball(Vec3::ZERO, 0.05)];
            let bind = |geom| {
                PreparedTrace::try_new(
                    geom,
                    (arena, PreparedTools::none()),
                    &[],
                    SurfaceScene::IDEAL,
                    Fluorescence::none(),
                    None,
                )
                .err()
            };
            assert_eq!(
                bind(StoneGeometry::planes_only(&changed_planes)),
                Some(PreparedTraceError::PlaneArena)
            );
            assert_eq!(
                bind(StoneGeometry {
                    planes: scene.planes,
                    tools: &changed_tool
                }),
                Some(PreparedTraceError::ToolArena),
            );
            let lights = scene.environment.studio_lights();
            let trace = PreparedTrace::new(
                StoneGeometry::planes_only(scene.planes),
                (arena, PreparedTools::none()),
                &[],
                SurfaceScene::IDEAL,
                Fluorescence::none(),
                lights.as_ref(),
            );
            let moved = FrameScene {
                environment: LightingPreset::RingLights.studio(1.0, 1.15, 0.72),
                ..*scene
            };
            let ray = sample_ray(&moved, 5, FIRST_SAMPLE);
            assert!(!lights.as_ref().unwrap().is_for(&ray.environment));
            let prepared = PreparedMaterial::new(scene.material);
            let before = crate::optics::raytracer::StudioLights::builds();
            let traced = trace.trace(ray, &prepared, None);
            assert_eq!(crate::optics::raytracer::StudioLights::builds() - before, 1);
            let matching = moved.environment.studio_lights();
            let request = TraceRequest::new(
                ray,
                StoneGeometry::planes_only(scene.planes),
                arena,
                PreparedTools::none(),
                &[],
            )
            .with_studio_lights(matching.as_ref());
            assert_eq!(
                traced,
                trace_spectral_ray_prepared(request, &prepared, None, SurfaceScene::IDEAL)
            );
        });
    }

    fn timed<T>(run: impl FnOnce() -> T) -> (T, Duration, FinishWork) {
        let _ = take_finish_work();
        let start = Instant::now();
        let result = run();
        (result, start.elapsed(), take_finish_work())
    }

    fn report(name: &str, values: &mut [Duration; 7]) {
        values.sort_unstable();
        let median = values[3];
        let mut deviations = values.map(|value| value.abs_diff(median));
        deviations.sort_unstable();
        writeln!(
            std::io::stdout().lock(),
            "{name}: median={median:?}, min={:?}, max={:?}, MAD={:?}",
            values[0],
            values[6],
            deviations[3],
        )
        .expect("emit the finish timing summary");
    }

    fn compare_work(
        scene: &FrameScene<'_>,
        surface: SurfaceScene<'_>,
        arena: &PlanesSoA32,
        spp: u32,
    ) {
        let pair = |prepared_first| {
            let production = || timed(|| frame(scene, surface, arena, spp));
            let control = || timed(|| scalar_control(scene, surface, arena, spp));
            let ((actual, prepared_time, prepared_work), (reference, scalar_time, scalar_work)) =
                if prepared_first {
                    (production(), control())
                } else {
                    let scalar = control();
                    (production(), scalar)
                };
            assert_eq!(actual, reference);
            let facets = scene.planes.len();
            let rays = (scene.width * scene.height * spp) as usize;
            let bytes = facets * size_of::<FacetFinish>();
            assert_eq!(
                prepared_work,
                FinishWork {
                    resolutions: 1,
                    scanned_entries: facets,
                    allocations: 1,
                    peak_bytes: bytes,
                }
            );
            assert_eq!(
                scalar_work,
                FinishWork {
                    resolutions: rays,
                    scanned_entries: rays * facets,
                    allocations: rays,
                    peak_bytes: bytes,
                }
            );
            (prepared_time, scalar_time, prepared_work, scalar_work)
        };
        let (cold_prepared, cold_scalar, frame_work, scalar_work) = pair(true);
        writeln!(
            std::io::stdout().lock(),
            "spp={spp}: first paired frame={cold_prepared:?}, first paired scalar={cold_scalar:?}, finish work frame={frame_work:?}, scalar={scalar_work:?}"
        ).expect("emit the finish work counts");
        let mut frame_times = [Duration::ZERO; 7];
        let mut scalar_times = [Duration::ZERO; 7];
        for repeat in 0..7 {
            let (elapsed_frame, elapsed_scalar, _, _) = pair(repeat % 2 != 0);
            frame_times[repeat] = elapsed_frame;
            scalar_times[repeat] = elapsed_scalar;
        }
        report("prepared CPU frame", &mut frame_times);
        report("per-ray reconciliation control", &mut scalar_times);
    }

    #[test]
    fn prepared_cpu_frame_finish_work_is_constant_as_ray_count_grows() {
        // Keep the process-wide ground compensation table outside both timed variants.
        // Each timed frame still includes its normal admission and preparation.
        prepare_table();
        with_partition(|scene, arena| {
            let words = vec![FacetSurface::frosted(); scene.planes.len()];
            let surface = SurfaceScene {
                facet_surfaces: &words,
                ..SurfaceScene::IDEAL
            };
            for spp in [1, 16] {
                compare_work(scene, surface, arena, spp);
            }

            let extras = StoneExtras {
                surface,
                ..StoneExtras::plain()
            };
            let live = LiveTiles::all(scene.width, scene.height, 4);
            let mut sum = vec![Vec3::ZERO; (scene.width * scene.height) as usize];
            let mut odd = sum.clone();
            let ((), _, counts) = timed(|| {
                trace_live_tiles_surface(
                    scene,
                    extras,
                    arena,
                    &live,
                    SampleRange {
                        offset: FIRST_SAMPLE,
                        count: 16,
                    },
                    &mut sum,
                    &mut odd,
                )
                .expect("a valid frame");
            });
            assert_eq!(sum, scalar_control(scene, surface, arena, 16));
            assert_eq!(counts.resolutions, 1);
            assert_eq!(counts.scanned_entries, scene.planes.len());
            assert_eq!(counts.allocations, 1);
        });
    }

    #[test]
    fn adaptive_frame_reuses_its_finish_policy_after_rejecting_a_stale_cache() {
        use crate::renderer::{
            adaptive::AdaptiveSettings,
            cpu_frame::{render_adaptive_surface, render_adaptive_surface_cached},
            path_cache::{CacheOptions, PathCacheFrame},
        };

        with_partition(|scene, arena| {
            let ideal_cache =
                PathCacheFrame::new(scene, arena, StoneExtras::plain(), CacheOptions::default())
                    .expect("an eligible ideal cache");
            let words = vec![FacetSurface::frosted(); scene.planes.len()];
            let extras = StoneExtras {
                surface: SurfaceScene {
                    facet_surfaces: &words,
                    ..SurfaceScene::IDEAL
                },
                ..StoneExtras::plain()
            };
            let settings = AdaptiveSettings {
                min_spp: 8,
                max_spp: 8,
                pass_spp: 2,
                ..AdaptiveSettings::provisional(8)
            };
            let (regular, _, regular_work) = timed(|| {
                render_adaptive_surface(scene, extras, arena, &settings, FIRST_SAMPLE, 1.0)
                    .expect("adaptive frame")
            });
            let (cached, _, cache_work) = timed(|| {
                render_adaptive_surface_cached(
                    scene,
                    extras,
                    arena,
                    &settings,
                    FIRST_SAMPLE,
                    1.0,
                    Some(&ideal_cache),
                )
                .expect("adaptive frame after declining cache")
            });
            assert_eq!(regular.samples_traced, 128);
            assert_eq!(regular, cached);
            assert_eq!(regular_work.resolutions, 1);
            assert_eq!(cache_work, regular_work);
        });
    }

    #[test]
    fn finish_policy_clips_unreachable_frost_and_keeps_ground_precedence() {
        let rough = FacetSurface::polished(80.0, 2.0);
        let ground = FacetSurface::ground(0.3, 2.0);
        let words = [FacetSurface::IDEAL, ground];
        let finishes = [FacetFinish::Polished, FacetFinish::Frosted];
        let surface = SurfaceScene {
            facet_surfaces: &words,
            ..SurfaceScene::IDEAL
        };
        assert!(PreparedSurface::new(&finishes, surface, 1).is_ideal());
        let words = [rough, ground];
        let surface = SurfaceScene {
            facet_surfaces: &words,
            ..SurfaceScene::IDEAL
        };
        let prepared = PreparedSurface::new(&[FacetFinish::Frosted], surface, 2);
        assert!(prepared.has_frosted());
        assert!(!prepared.has_rough_polish());
        assert_eq!(prepared.finishes(), [FacetFinish::Frosted; 2]);
        assert_eq!(prepared.surface().facet_surfaces[1], ground);
        let material = crate::optics::materials::GemMaterial::diamond();
        assert_eq!(
            crate::renderer::whitted::approximations_for_surface(&material, &prepared),
            [] as [crate::renderer::whitted::WhittedApproximation; 0]
        );
    }

    #[test]
    fn prepared_reference_uses_bound_finishes_without_resolving_each_ray() {
        use crate::optics::raytracer::transport::reference::{
            trace_spectral_ray_reference_frame, trace_spectral_ray_reference_prepared,
        };

        with_partition(|scene, arena| {
            let legacy = vec![FacetFinish::Frosted; scene.planes.len()];
            let words = vec![FacetSurface::frosted(); scene.planes.len()];
            let surface = SurfaceScene {
                facet_surfaces: &words,
                ..SurfaceScene::IDEAL
            };
            let policy = PreparedSurface::new(&[], surface, scene.planes.len());
            let prepared = PreparedMaterial::new(scene.material);
            let lights = scene.environment.studio_lights();
            let geom = StoneGeometry::planes_only(scene.planes);
            let keep = |signature, _| signature & 1 == 0;
            let controls = (FIRST_SAMPLE..FIRST_SAMPLE + 16)
                .map(|sample| {
                    let ray = sample_ray(scene, 5, sample);
                    let request =
                        TraceRequest::new(ray, geom, arena, PreparedTools::none(), &legacy)
                            .with_studio_lights(lights.as_ref());
                    trace_spectral_ray_reference_prepared(
                        request,
                        &prepared,
                        None,
                        SurfaceScene::IDEAL,
                        Some(&keep),
                    )
                })
                .collect::<Vec<_>>();
            let _ = take_finish_work();
            for (index, expected) in controls.into_iter().enumerate() {
                let ray = sample_ray(
                    scene,
                    5,
                    FIRST_SAMPLE + u32::try_from(index).expect("16 samples"),
                );
                let request = TraceRequest::new(ray, geom, arena, PreparedTools::none(), &[])
                    .with_studio_lights(lights.as_ref());
                assert_eq!(
                    trace_spectral_ray_reference_frame(
                        request,
                        &prepared,
                        None,
                        &policy,
                        Some(&keep)
                    ),
                    expected,
                );
            }
            assert_eq!(take_finish_work(), FinishWork::default());
        });
    }
}
