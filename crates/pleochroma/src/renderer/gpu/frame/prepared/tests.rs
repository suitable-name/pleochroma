use bytemuck::Zeroable;

use super::{DECLINE_TOO_MANY_TOOLS, DeclineReason, PreparedPicture, ToolPrimitive};
use crate::{
    geometry::tool::GPU_MAX_TOOL_PRIMITIVES,
    optics::{
        materials::GemMaterial,
        raytracer::{Camera, LightingPreset, surface::SurfaceScene},
    },
    renderer::gpu_backend::GpuSceneRef,
};

const fn assert_send_static<T: Send + 'static>() {}

#[test]
fn a_prepared_picture_is_send_and_static() {
    assert_send_static::<PreparedPicture>();
}

fn scene<'a>(camera: &'a Camera, gem: &'a GemMaterial) -> GpuSceneRef<'a> {
    GpuSceneRef {
        interior_extent: None,
        camera,
        width: 4,
        height: 3,
        planes: &[],
        facet_finishes: &[],
        material: gem,
        max_bounces: 4,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
        estimator: None,
    }
}

#[test]
fn too_many_tool_primitives_decline_the_whole_picture() {
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let gem = GemMaterial::diamond();
    let tools = vec![ToolPrimitive::zeroed(); GPU_MAX_TOOL_PRIMITIVES + 1];
    let result = PreparedPicture::build(&scene(&camera, &gem), &tools, SurfaceScene::IDEAL);
    assert_eq!(
        result.err(),
        Some(DeclineReason(DECLINE_TOO_MANY_TOOLS)),
        "a picture over the tool limit declines at build time"
    );
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn prepared_gpu_surface_upload_ignores_entries_after_the_active_tool_facet() {
    use crate::{
        geometry::GpuFacetPlane,
        optics::raytracer::{
            FacetFinish,
            surface::{FacetSurface, ScratchBasis},
        },
        renderer::buffers::GpuGemMaterial,
    };
    use glam::Vec3;

    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a valid camera");
    let gem = GemMaterial::diamond();
    let plane = [GpuFacetPlane::new(Vec3::Y, -1.0)];
    let tools = [ToolPrimitive::cylinder(Vec3::ZERO, Vec3::Y, 0.12, 0.3)];
    let mut scene = scene(&camera, &gem);
    scene.planes = &plane;
    let active = [FacetSurface::IDEAL; 2];
    let inactive_noise = [active[0], active[1], FacetSurface::ground(0.3, 1.0)];
    let active_ground = [active[0], inactive_noise[2], active[1]];
    let finishes_a = [FacetFinish::Polished; 3];
    let finishes_b = [
        FacetFinish::Polished,
        FacetFinish::Polished,
        FacetFinish::Frosted,
    ];
    let make = |surfaces, finishes| {
        PreparedPicture::build(
            &GpuSceneRef {
                facet_finishes: finishes,
                interior_extent: None,
                ..scene
            },
            &tools,
            SurfaceScene {
                facet_surfaces: surfaces,
                scratch: ScratchBasis::new(Vec3::Z, Vec3::X),
                ..SurfaceScene::IDEAL
            },
        )
        .expect("a plane and a validated tool prepare")
    };
    let clean = make(&active, &finishes_a[..2]);
    let padded_surface = make(&inactive_noise, &finishes_a[..2]);
    let padded_finish = make(&active, &finishes_b);
    let padded = make(&inactive_noise, &finishes_b);
    let changed = make(&active_ground, &finishes_a);
    let padded_again = make(&inactive_noise, &finishes_b);
    assert!(
        padded.packed_len() > 2,
        "the tool has several packed records"
    );
    assert_eq!(padded.scene().facet_finishes, &finishes_a[..2]);
    assert_eq!(padded.surface().as_ref().facet_surfaces, &active);
    let ideal = GpuGemMaterial::try_encode(&gem).expect("encodes");
    for picture in [
        &clean,
        &padded_surface,
        &padded_finish,
        &padded,
        &padded_again,
    ] {
        assert_eq!(picture.data.gpu_finishes, clean.data.gpu_finishes);
        assert_eq!(
            bytemuck::bytes_of(&picture.data.gpu_material),
            bytemuck::bytes_of(&ideal)
        );
    }
    assert_ne!(changed.data.gpu_finishes[1], clean.data.gpu_finishes[1]);
    assert_ne!(
        bytemuck::bytes_of(&changed.data.gpu_material),
        bytemuck::bytes_of(&ideal)
    );
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn prepared_gpu_picture_uses_one_finish_policy_for_encoding_and_collection() {
    use crate::{
        geometry::StandardGemCuts,
        optics::raytracer::{
            FacetFinish,
            surface::{FacetSurface, finishes::take_finish_work},
        },
        renderer::buffers::facet_finish,
    };

    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a valid camera");
    let gem = GemMaterial::diamond();
    let planes = StandardGemCuts::standard_round_brilliant();
    let scene = GpuSceneRef {
        planes: &planes,
        ..scene(&camera, &gem)
    };
    let legacy = vec![FacetFinish::Frosted; planes.len()];
    let words = vec![FacetSurface::frosted(); planes.len()];
    let ideal = vec![FacetSurface::IDEAL; planes.len()];
    let surface = SurfaceScene {
        facet_surfaces: &words,
        ..SurfaceScene::IDEAL
    };
    for (finishes, surface, allocations) in [
        (legacy.as_slice(), SurfaceScene::IDEAL, 0),
        (&[][..], surface, 1),
        (&legacy[..legacy.len() / 2], surface, 1),
    ] {
        let _ = take_finish_work();
        let picture = PreparedPicture::build(
            &GpuSceneRef {
                facet_finishes: finishes,
                interior_extent: None,
                ..scene
            },
            &[],
            surface,
        )
        .expect("accepted frosted picture");
        let work = take_finish_work();
        assert_eq!(work.resolutions, 1);
        assert_eq!(work.allocations, allocations);
        assert!(!picture.data.ideal_surface());
        assert_eq!(picture.data.gpu_finishes().len(), planes.len());
        assert!(
            picture
                .data
                .gpu_finishes()
                .iter()
                .all(|word| *word == facet_finish::FROSTED)
        );
    }

    let ideal_surface = SurfaceScene {
        facet_surfaces: &ideal,
        ..SurfaceScene::IDEAL
    };
    let picture =
        PreparedPicture::build(&scene, &[], ideal_surface).expect("accepted ideal picture");
    assert!(picture.data.ideal_surface());
    assert!(
        picture
            .data
            .gpu_finishes()
            .iter()
            .all(|word| *word == facet_finish::POLISHED)
    );
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn gpu_prepared_picture_rebinds_and_dispatches_without_finish_work() {
    use crate::{
        geometry::StandardGemCuts,
        optics::raytracer::{
            Estimator,
            surface::{
                FacetSurface,
                finishes::{FinishWork, take_finish_work},
            },
        },
        renderer::gpu::{
            frame::{FramePath, GpuFrameRenderer, GpuPipelineKind, SortedSwitch},
            test_support::context_or_skip,
        },
    };
    use glam::Vec3;
    use std::io::Write;

    let Some(ctx) =
        context_or_skip("gpu_prepared_picture_rebinds_and_dispatches_without_finish_work")
    else {
        return;
    };
    let mut renderer = GpuFrameRenderer::with_context(ctx).expect("renderer");
    renderer.set_pipeline_kind(GpuPipelineKind::Megakernel);
    renderer.set_stage_ends(Some(Vec::new()));
    renderer.set_sorted(SortedSwitch::Off);
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a valid camera");
    let gem = GemMaterial::diamond();
    let planes = StandardGemCuts::standard_round_brilliant();
    let words = vec![FacetSurface::frosted(); planes.len()];
    let scene = GpuSceneRef {
        planes: &planes,
        estimator: Some(Estimator::ExitCollection),
        ..scene(&camera, &gem)
    };
    let surface = SurfaceScene {
        facet_surfaces: &words,
        ..SurfaceScene::IDEAL
    };
    let picture = PreparedPicture::build(&scene, &[], surface).expect("accepted picture");
    let pixels = picture.num_pixels();

    for spp in [1, 8] {
        let _ = take_finish_work();
        let setup = renderer
            .bind_prepared(&picture, 3, spp)
            .expect("bind prepared picture");
        assert!(pixels <= setup.byte_budget_pixels);
        let mut actual = vec![Vec3::ZERO; pixels];
        renderer.ensure_chunk_engine(&setup.state, pixels);
        let (pending, dispatch) = renderer
            .dispatch_chunk_with_observation::<true>(
                &setup.state,
                &setup.frame_buffers,
                0,
                pixels,
                0,
            )
            .expect("submit prepared picture");
        renderer
            .drain_pending_chunk(&pending, spp, Some(&mut actual))
            .expect("read GPU sums");
        renderer.scene_buffers = Some(setup.frame_buffers);
        let work = take_finish_work();
        let dispatch = dispatch.expect("an observed submission");
        assert_eq!(dispatch.path, FramePath::Megakernel);
        assert_eq!(dispatch.tuples, pixels * spp as usize);
        assert_eq!(dispatch.estimator, Estimator::Branching);
        assert_eq!(work, FinishWork::default());
        assert!(actual.iter().all(|value| value.is_finite()));
        assert!(actual.iter().any(|value| *value != Vec3::ZERO));
        writeln!(
            std::io::stdout().lock(),
            "prepared GPU bind: tuples={}, finish work={work:?}",
            dispatch.tuples
        )
        .expect("emit bound GPU work");
    }
}

/// A prepared picture owns its lighting description and lends it again with the same
/// sky axis. Fails if either conversion of `OwnedEnvironment` puts another axis there.
#[test]
fn a_prepared_picture_keeps_the_sky_axis() {
    use crate::geometry::GpuFacetPlane;
    use glam::Vec3;

    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let gem = GemMaterial::diamond();
    let plane = [GpuFacetPlane::new(Vec3::Y, -1.0)];
    let mut route = scene(&camera, &gem);
    route.planes = &plane;
    // A unit direction with three different components, `(2, 3, 6) / 7`.
    route.environment = LightingPreset::IsoHemisphere
        .studio(1.0, 0.4, 0.35)
        .for_viewer(Vec3::new(2.0 / 7.0, 3.0 / 7.0, 6.0 / 7.0));
    let picture = PreparedPicture::build(&route, &[], SurfaceScene::IDEAL).expect("a valid scene");
    assert_eq!(
        picture.scene().environment.sky_axis(),
        Vec3::new(-2.0 / 7.0, -3.0 / 7.0, -6.0 / 7.0)
    );
}

/// A prepared picture lends no shadow map and no mirror under a light that stays with
/// the viewer, whatever was attached, and keeps the paper. Fails if the copy of the lighting
/// is read past the scope. The light tent is the control.
#[test]
fn a_prepared_picture_has_no_tray_under_a_viewer_lighting() {
    use crate::{
        geometry::GpuFacetPlane,
        optics::raytracer::{
            EnvironmentSource,
            environment::{TrayMirror, TrayShadowKey, TrayShadowMap},
        },
    };
    use glam::Vec3;

    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let gem = GemMaterial::diamond();
    let plane = [GpuFacetPlane::new(Vec3::Y, -1.0)];
    let map = TrayShadowMap::from_parts(
        -1.0,
        [0.0; 2],
        3.0,
        1,
        vec![0.5; 20],
        vec![[0.5; 3]],
        TrayShadowKey(3),
    );
    let mirror = TrayMirror::new(-1.0, 0.5);
    for (preset, tray) in [
        (LightingPreset::IsoHemisphere, false),
        (LightingPreset::Aset, false),
        (LightingPreset::LightTent, true),
    ] {
        let mut route = scene(&camera, &gem);
        route.planes = &plane;
        route.environment = preset
            .studio(1.0, 0.4, 0.35)
            .with_tray_shadow(Some(&map))
            .with_tray_mirror(mirror)
            .with_backdrop(0.5);
        let picture =
            PreparedPicture::build(&route, &[], SurfaceScene::IDEAL).expect("a valid scene");
        let lighting = picture.scene().environment;
        assert_eq!(lighting.tray_shadow().is_some(), tray, "{preset:?}");
        assert_eq!(lighting.tray_mirror().is_some(), tray, "{preset:?}");
        assert!(
            matches!(
                lighting,
                EnvironmentSource::Studio { backdrop, .. } if backdrop.to_bits() == 0.5_f32.to_bits()
            ),
            "{preset:?}: the paper is kept"
        );
    }
}

#[test]
fn a_scene_without_planes_or_tools_declines_as_invalid() {
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let gem = GemMaterial::diamond();
    let result = PreparedPicture::build(&scene(&camera, &gem), &[], SurfaceScene::IDEAL);
    assert_eq!(
        result.err(),
        Some(DeclineReason(
            crate::renderer::gpu_backend::GpuSceneDecline::EmptyGeometry.message()
        ))
    );
}
