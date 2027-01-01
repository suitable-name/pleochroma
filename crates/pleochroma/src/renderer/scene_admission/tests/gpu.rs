use glam::Vec3;

use crate::{
    geometry::{
        GpuFacetPlane,
        tool::{GPU_MAX_TOOL_PRIMITIVES, ToolPrimitive},
    },
    optics::{
        materials::GemMaterial,
        raytracer::{LightingPreset, surface::SurfaceScene},
    },
    renderer::{
        adaptive::LiveTiles,
        buffers::{GpuZoneDecline, MAX_ABSORPTION_BANDS},
        frame_scene::{FrameScene, SceneError},
        gpu::{
            event_wavefront::{EventWavefrontRenderer, EwError, LivePassRequest},
            frame::{GpuFrameError, GpuFrameRenderer, PreparedPicture},
            test_support::context_or_skip,
        },
        gpu_backend::{GpuBackend, GpuSceneDecline, GpuSceneRef, admission},
    },
};

use super::Stone;

/// The scene matrix at the routed entry points covers the UV lamp
/// preset, a stone with more tools than the GPU holds, and an invalid tool, besides the frame,
/// plane, material and Bragg rows: each is the typed decline of the live entry and of the resident
/// pass, with the sums untouched.
#[test]
fn the_scene_matrix_reaches_resident_and_backend_live_admission() {
    use crate::renderer::gpu_backend::{GpuAccumulate, GpuPass};
    use std::sync::atomic::AtomicBool;

    let Some(ctx) = context_or_skip("the_scene_matrix_reaches_resident_and_backend_live_admission")
    else {
        return;
    };
    let backend = GpuBackend::from_renderer(GpuFrameRenderer::with_context(ctx).expect("renderer"));
    let stone = Stone::new();
    let bad_plane = [GpuFacetPlane {
        normal: [2.0, 0.0, 0.0],
        d: -1.0,
    }];
    let (excessive, dense) = (too_many_bands(), dense_bragg());
    let too_many_tools = vec![ToolPrimitive::ball(Vec3::ZERO, 0.1); GPU_MAX_TOOL_PRIMITIVES + 1];
    let invalid_tool = [ToolPrimitive::ball(Vec3::ZERO, -1.0)];
    let sentinel = Vec3::new(1.0, 2.0, 3.0);
    let cancel = AtomicBool::new(false);
    let surface = SurfaceScene::IDEAL;
    let rows = scenes(
        &stone,
        &bad_plane,
        &excessive,
        &dense,
        [&too_many_tools, &invalid_tool],
    );
    for (scene, tools, expected) in rows {
        let scene = route(&scene);
        let live = LiveTiles::from_indices(scene.width, scene.height, 8, vec![0]);
        let resident = backend.try_adaptive_resident(&scene, tools, &surface, 2);
        let (mut sum, mut odd) = ([sentinel; 4], [sentinel; 4]);
        let pass = GpuPass {
            scene: &scene,
            surface: &surface,
            tools,
            sample_offset: 3,
            spp: 2,
        };
        let outcome = backend.try_accumulate_geom_surface_live_cancellable(
            pass,
            &live,
            &mut sum,
            &mut odd,
            &cancel,
            &mut crate::optics::raytracer::FrameSolveReport::default(),
        );
        if let Some(reason) = expected {
            assert!(resident.is_none());
            assert_eq!(outcome.decline_reason(), Some(reason.message()));
            assert_eq!(sum, [sentinel; 4]);
            assert_eq!(odd, [sentinel; 4]);
        } else {
            assert_eq!(outcome, GpuAccumulate::Done);
            let mut resident = resident.expect("the plain scene is resident");
            let pass = crate::renderer::adaptive::Pass {
                first_sample: 3,
                spp: 2,
                live,
            };
            assert_eq!(resident.pass(&pass, &cancel), GpuAccumulate::Done);
            let (resident_sum, resident_odd, _) = resident.finish().expect("resident results");
            for (sample, traced) in sum
                .into_iter()
                .zip(resident_sum)
                .chain(odd.into_iter().zip(resident_odd))
            {
                assert_eq!(sample, sentinel + traced);
            }
        }
    }
}

/// The stall window of the receives must not include the first-compile time of the
/// staged megakernel (about 40 s on a driver without a disk cache), so the pipeline is warmed first.
#[test]
fn stream_declines_an_excessive_sample_count_and_finishes_the_next_picture() {
    use crate::renderer::gpu_backend::{StreamConfig, StreamItem, StreamOutcome};
    use std::time::Duration;

    let Some(ctx) =
        context_or_skip("stream_declines_an_excessive_sample_count_and_finishes_the_next_picture")
    else {
        return;
    };
    let backend = std::sync::Arc::new(GpuBackend::from_renderer(
        GpuFrameRenderer::with_context(ctx).expect("renderer"),
    ));
    let stone = Stone::new();
    let scene = route(&stone.scene());
    // The first plain picture compiles the staged megakernel, about 40 s on RADV/ACO without a
    // disk cache. That cost is warmed here, through the production preparation path, so it stays
    // out of the stall window of the receives below.
    let cancel = std::sync::atomic::AtomicBool::new(false);
    assert_eq!(
        backend.prepare_geom_surface_cancellable(&scene, &[], &SurfaceScene::IDEAL, &cancel),
        crate::renderer::gpu_backend::GpuWarmUp::Built,
    );
    let picture =
        || PreparedPicture::build(&scene, &[], SurfaceScene::IDEAL).expect("plain picture");
    let stream = backend
        .open_stream(StreamConfig::default())
        .expect("stream");
    stream
        .submit(StreamItem::new(1, picture(), 3, u32::MAX))
        .expect("submit oversized pass");
    stream
        .submit(StreamItem::new(2, picture(), 3, 2))
        .expect("submit valid pass");
    for id in [1, 2] {
        let outcome = stream
            .outcomes()
            .recv_timeout(Duration::from_secs(30))
            .expect("stream result");
        assert_eq!(outcome.id(), id);
        match outcome {
            // The first pass starts at sample 3, so `3 + u32::MAX` wraps the
            // absolute sample index; the stream's range check (`check_sample_range`) names it.
            StreamOutcome::Declined { id: 1, reason } => {
                assert_eq!(reason, GpuSceneDecline::SampleRange.message());
            }
            StreamOutcome::Done { id: 2, accum, .. } => {
                assert_eq!(accum.len(), 4);
                assert!(accum.iter().all(|value| value.is_finite()));
                assert!(accum.iter().any(|value| *value != Vec3::ZERO));
            }
            other => panic!("unexpected stream outcome {other:?}"),
        }
    }
    drop(stream);
}

fn too_many_bands() -> GemMaterial {
    use crate::optics::absorption::{AbsorptionBand, AbsorptionTensor};
    let mut stone = GemMaterial::diamond();
    stone.absorption = AbsorptionTensor::isotropic(
        (0..=MAX_ABSORPTION_BANDS)
            .map(|band| AbsorptionBand::new(10.0_f32.mul_add(band as f32, 450.0), 20.0, 0.1))
            .collect(),
    );
    stone
}

fn dense_bragg() -> GemMaterial {
    use crate::optics::inclusions::bragg::{BraggParams, BraggStructure};
    GemMaterial::diamond().with_structure(BraggStructure::new(BraggParams {
        seed: 1,
        cell_size: 0.01,
        lambda_range_nm: (450.0, 900.0),
        purity: 0.05,
        coverage: 0.8,
        peak_reflectance: 0.95,
        mosaic: 0.03,
        normal: Vec3::ZERO,
    }))
}

fn scenes<'a>(
    stone: &'a Stone,
    bad_plane: &'a [GpuFacetPlane],
    excessive: &'a GemMaterial,
    dense: &'a GemMaterial,
    [too_many_tools, invalid_tool]: [&'a [ToolPrimitive]; 2],
) -> [(FrameScene<'a>, &'a [ToolPrimitive], Option<GpuSceneDecline>); 9] {
    let uv_lamp = LightingPreset::UvLamp365.studio(1.0, 0.4, 0.35);
    [
        (stone.scene(), &[], None),
        (
            FrameScene {
                planes: &[],
                ..stone.scene()
            },
            &[],
            Some(GpuSceneDecline::EmptyGeometry),
        ),
        (
            FrameScene {
                width: u32::MAX,
                ..stone.scene()
            },
            &[],
            Some(GpuSceneDecline::Invalid(SceneError::FrameSize)),
        ),
        (
            FrameScene {
                planes: bad_plane,
                ..stone.scene()
            },
            &[],
            Some(GpuSceneDecline::Invalid(SceneError::Plane(0))),
        ),
        (
            FrameScene {
                material: excessive,
                ..stone.scene()
            },
            &[],
            Some(GpuSceneDecline::Zone(GpuZoneDecline::TooManyBands)),
        ),
        (
            FrameScene {
                material: dense,
                ..stone.scene()
            },
            &[],
            Some(GpuSceneDecline::BraggDensity),
        ),
        (
            FrameScene {
                environment: uv_lamp,
                ..stone.scene()
            },
            &[],
            Some(GpuSceneDecline::UvLamp),
        ),
        (
            stone.scene(),
            too_many_tools,
            Some(GpuSceneDecline::TooManyTools(too_many_tools.len())),
        ),
        (
            stone.scene(),
            invalid_tool,
            Some(GpuSceneDecline::Invalid(SceneError::Tool(0))),
        ),
    ]
}

fn route<'a>(scene: &FrameScene<'a>) -> GpuSceneRef<'a> {
    GpuSceneRef {
        camera: scene.camera,
        width: scene.width,
        height: scene.height,
        planes: scene.planes,
        facet_finishes: scene.facet_finishes,
        material: scene.material,
        max_bounces: scene.max_bounces,
        environment: scene.environment,
        estimator: None,
        interior_extent: None,
    }
}

/// The regular megakernel renderer and the diagnostic event renderer on `ctx`, both pinned
/// to the exit-collection estimator.
fn exit_collection_renderers(
    ctx: crate::renderer::gpu::context::GpuContext,
) -> (GpuFrameRenderer, EventWavefrontRenderer) {
    use crate::{
        optics::raytracer::Estimator,
        renderer::gpu::frame::{GpuPipelineKind, SortedSwitch},
    };

    let mut regular = GpuFrameRenderer::with_context(ctx.clone()).expect("regular renderer");
    regular.set_pipeline_kind(GpuPipelineKind::Megakernel);
    regular.set_stage_ends(Some(Vec::new()));
    regular.set_sorted(SortedSwitch::Off);
    regular.set_estimator(Some(Estimator::ExitCollection));
    let mut event = EventWavefrontRenderer::new_diagnostic(ctx);
    event.set_estimator(Some(Estimator::ExitCollection));
    (regular, event)
}

#[test]
fn gpu_frame_live_and_event_paths_choose_the_same_estimator_for_equivalent_frost() {
    use crate::{
        optics::raytracer::{
            Estimator, FacetFinish,
            surface::{FacetSurface, finishes::take_finish_work},
        },
        renderer::gpu::frame::FrameExecution,
    };
    use std::io::Write;

    let Some(ctx) = context_or_skip(
        "gpu_frame_live_and_event_paths_choose_the_same_estimator_for_equivalent_frost",
    ) else {
        return;
    };
    let (mut regular, mut event) = exit_collection_renderers(ctx);

    let stone = Stone::new();
    let scene = stone.scene();
    let live = LiveTiles::all(scene.width, scene.height, 4);
    let count = scene.planes.len();
    let legacy = vec![FacetFinish::Frosted; count];
    let words = vec![FacetSurface::frosted(); count];
    let surface = SurfaceScene {
        facet_surfaces: &words,
        ..SurfaceScene::IDEAL
    };
    let mut first_frost = None;

    for (finishes, surface, estimator) in [
        (legacy.as_slice(), SurfaceScene::IDEAL, Estimator::Branching),
        (&[][..], surface, Estimator::Branching),
        (&legacy[..count / 2], surface, Estimator::Branching),
        (&[][..], SurfaceScene::IDEAL, Estimator::ExitCollection),
    ] {
        let scene = FrameScene {
            facet_finishes: finishes,
            ..scene
        };
        let (mut image, mut direct, mut sparse, mut odd) = (
            [Vec3::ZERO; 4],
            [Vec3::ZERO; 4],
            [Vec3::ZERO; 4],
            [Vec3::ZERO; 4],
        );
        let mut dispatch = FrameExecution::default();
        regular.set_surface_scene(&surface);
        event.set_surface_scene(&surface);
        let _ = take_finish_work();
        regular
            .accumulate_observed(&scene, &[], 3, 8, &mut image, &mut dispatch)
            .expect("GPU frame");
        let frame_work = take_finish_work();
        assert_eq!(frame_work.resolutions, 1);
        assert!(
            dispatch
                .chunks()
                .iter()
                .all(|chunk| chunk.estimator == estimator)
        );
        let frame_tuples = dispatch
            .chunks()
            .iter()
            .map(|chunk| chunk.tuples)
            .sum::<usize>();
        assert_eq!(frame_tuples, 32);

        let execution =
            pollster::block_on(event.accumulate_observed(&scene, &[], 3, 8, &mut direct))
                .expect("event frame");
        let event_work = take_finish_work();
        assert_eq!(event_work.resolutions, 1);
        assert_eq!(execution.estimator, Some(estimator));
        assert_eq!(execution.tuples, 32);

        pollster::block_on(event.accumulate_live_with_tools(
            LivePassRequest {
                scene: &scene,
                tools: &[],
                live: &live,
                sample_offset: 3,
                spp: 8,
            },
            &mut sparse,
            &mut odd,
        ))
        .expect("event live frame");
        let live_work = take_finish_work();
        assert_eq!(live_work.resolutions, 1);
        assert!(image.iter().chain(&sparse).all(|value| value.is_finite()));
        assert!(image.iter().any(|value| *value != Vec3::ZERO));
        assert_eq!(direct, sparse);
        if estimator == Estimator::Branching {
            let (expected_image, expected_events) = first_frost.get_or_insert((image, direct));
            assert_eq!(image, *expected_image);
            assert_eq!(direct, *expected_events);
        }
        writeln!(
            std::io::stdout().lock(),
            "GPU {estimator:?}: frame tuples={frame_tuples}, event tuples={}, frame finish work={frame_work:?}, event finish work={event_work:?}, live finish work={live_work:?}",
            execution.tuples,
        ).expect("emit GPU finish work");
    }
}

#[test]
fn kernel_class_and_binding_bytes_decline_only_the_incompatible_request() {
    use crate::renderer::gpu::frame::material_class;

    let stone = Stone::new();
    let scene = stone.scene();
    assert_eq!(
        admission::check_material_class(scene.material, material_class::GENERIC),
        Ok(())
    );
    assert_eq!(
        admission::check_material_class(scene.material, material_class::UNIAXIAL),
        Err(GpuSceneDecline::MaterialClass)
    );
    assert_eq!(
        admission::check_material_class(&dense_bragg(), material_class::NO_ORIENTED),
        Err(GpuSceneDecline::MaterialClass)
    );
    let bytes = size_of_val(scene.planes) as u64;
    let mut limits = wgpu::Limits {
        max_storage_buffer_binding_size: bytes,
        ..wgpu::Limits::default()
    };
    assert_eq!(
        admission::check_geometry_binding(&scene, &[], &limits),
        Ok(())
    );
    limits.max_storage_buffer_binding_size -= 1;
    assert_eq!(
        admission::check_geometry_binding(&scene, &[], &limits),
        Err(GpuSceneDecline::GeometryBytes)
    );
}

#[test]
fn preparation_and_routing_agree_on_exact_scene_constraints_before_adapter_use() {
    let stone = Stone::new();
    let bad_plane = [GpuFacetPlane {
        normal: [2.0, 0.0, 0.0],
        d: -1.0,
    }];
    let (excessive, dense) = (too_many_bands(), dense_bragg());
    let backend = GpuBackend::disabled();
    let too_many_tools = vec![ToolPrimitive::ball(Vec3::ZERO, 0.1); GPU_MAX_TOOL_PRIMITIVES + 1];
    let invalid_tool = [ToolPrimitive::ball(Vec3::ZERO, -1.0)];
    let rows = scenes(
        &stone,
        &bad_plane,
        &excessive,
        &dense,
        [&too_many_tools, &invalid_tool],
    );
    for (scene, tools, expected) in rows {
        let surface = SurfaceScene::IDEAL;
        let route = route(&scene);
        let prepared = PreparedPicture::build(&route, tools, surface);
        assert_eq!(
            admission::admit(&scene, tools, surface, None).err(),
            expected
        );
        if let Some(reason) = expected {
            assert_eq!(prepared.err().map(|error| error.0), Some(reason.message()));
            if !tools.is_empty() {
                continue;
            }
            let sentinel = Vec3::new(7.0, 8.0, 9.0);
            let mut accum = [sentinel; 4];
            let outcome = backend.try_accumulate_cancellable(
                &route,
                3,
                2,
                &mut accum,
                &std::sync::atomic::AtomicBool::new(false),
            );
            assert_eq!(outcome.decline_reason(), Some(reason.message()));
            assert_eq!(accum, [sentinel; 4]);
        } else {
            assert_eq!(prepared.expect("accepted picture").num_pixels(), 4);
        }
    }
}

#[test]
fn direct_regular_diagnostic_event_and_live_event_passes_agree_before_mutating_sums() {
    let Some(ctx) = context_or_skip(
        "direct_regular_diagnostic_event_and_live_event_passes_agree_before_mutating_sums",
    ) else {
        return;
    };
    let mut regular = GpuFrameRenderer::with_context(ctx.clone()).expect("regular renderer");
    let mut event = EventWavefrontRenderer::new_diagnostic(ctx);
    let stone = Stone::new();
    let bad_plane = [GpuFacetPlane {
        normal: [2.0, 0.0, 0.0],
        d: -1.0,
    }];
    let (excessive, dense) = (too_many_bands(), dense_bragg());
    let sentinel = Vec3::new(1.0, 2.0, 3.0);
    // The direct and diagnostic entries take no tools: the tool rows are the routed ones above.
    let (too_many_tools, invalid_tool) = (Vec::<ToolPrimitive>::new(), Vec::<ToolPrimitive>::new());
    let rows = scenes(
        &stone,
        &bad_plane,
        &excessive,
        &dense,
        [&too_many_tools, &invalid_tool],
    );
    for (scene, _, expected) in rows.into_iter().filter(|row| {
        !matches!(
            row.2,
            Some(GpuSceneDecline::TooManyTools(_) | GpuSceneDecline::Invalid(SceneError::Tool(_)))
        )
    }) {
        let (mut sum_regular, mut sum_event) = ([sentinel; 4], [sentinel; 4]);
        let (mut sum_live, mut sum_odd) = ([sentinel; 4], [sentinel; 4]);
        let live = LiveTiles::from_indices(scene.width, scene.height, 8, vec![0]);
        let direct = regular.accumulate(&scene, 3, 2, &mut sum_regular);
        let diagnostic = pollster::block_on(event.accumulate(&scene, 3, 2, &mut sum_event));
        let sparse = pollster::block_on(event.accumulate_live_with_tools(
            LivePassRequest {
                scene: &scene,
                tools: &[],
                live: &live,
                sample_offset: 3,
                spp: 2,
            },
            &mut sum_live,
            &mut sum_odd,
        ));
        if let Some(expected) = expected {
            assert!(
                matches!(direct, Err(GpuFrameError::SceneDeclined(reason)) if reason == expected),
                "{direct:?}"
            );
            for result in [diagnostic, sparse] {
                assert!(
                    matches!(result, Err(EwError::SceneDeclined(reason)) if reason == expected),
                    "{result:?}"
                );
            }
            for output in [sum_regular, sum_event, sum_live, sum_odd] {
                assert_eq!(output, [sentinel; 4]);
            }
        } else {
            direct.expect("the plain scene renders");
            diagnostic.expect("the plain scene renders in diagnostics");
            sparse.expect("the plain live scene renders");
            assert_eq!(sum_event, sum_live);
            assert!(
                sum_regular
                    .iter()
                    .chain(&sum_event)
                    .all(|value| value.is_finite())
            );
            assert_ne!(sum_event, [sentinel; 4]);
        }
    }
}
