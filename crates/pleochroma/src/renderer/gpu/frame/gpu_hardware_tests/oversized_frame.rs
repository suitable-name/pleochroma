//! An oversized HDR map against the whole-frame entry and the browser preflight.

use glam::Vec3;

use super::{
    super::{
        GpuFrameError, GpuFrameRenderer, GpuFrameScene, GpuPipelineKind, TurnRequest,
        accumulate::preflight_browser_frame,
    },
    tiny_scene_material,
};
use crate::{
    geometry::cuts::StandardGemCuts,
    optics::{
        absorption::{AbsorptionBand, AbsorptionTensor},
        materials::GemMaterial,
        raytracer::{Camera, EnvironmentSource, surface::SurfaceScene},
        zoning::{Zone, ZoneAbsorption, ZoneFrame, ZoneShape, ZonedAbsorption},
    },
    renderer::{
        buffers::GpuZoneDecline,
        env_map::EnvironmentMap,
        gpu::test_support::{context_or_skip, low_limit_context},
        gpu_backend::GpuSceneDecline,
    },
};

/// A stone the GPU cannot encode: its zone is a mesh shell.
fn mesh_shell_stone() -> GemMaterial {
    GemMaterial::diamond().with_zoning(ZonedAbsorption {
        frame: ZoneFrame::IDENTITY,
        base: ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(Vec::new())),
        zones: vec![Zone {
            shape: ZoneShape::MeshShell {
                vertices: vec![
                    [-1.0, -1.0, -1.0],
                    [1.0, -1.0, -1.0],
                    [-1.0, 1.0, -1.0],
                    [-1.0, -1.0, 1.0],
                ],
                triangles: vec![[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]],
            },
            absorption: ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(vec![
                AbsorptionBand::new(560.0, 70.0, 0.15),
            ])),
        }],
        boundary_softness_mm: 0.0,
        follows_axis: false,
    })
}

/// An oversized HDR map is declined by a whole frame, not only by
/// the buffer builder, and the browser entry's preflight lets it through to that same builder,
/// so the decline is reachable on both entries. The frame buffer stays as it was and the
/// renderer renders a smaller map next.
#[test]
fn an_oversized_environment_declines_a_whole_frame_and_passes_the_browser_preflight() {
    let name = "an_oversized_environment_declines_a_whole_frame";
    let Some(ctx) = context_or_skip(name) else {
        return;
    };
    let low = low_limit_context(&ctx, 1 << 20);
    let limits = low.device.limits();
    let mut renderer = GpuFrameRenderer::with_context(low).expect("a frame renderer");
    renderer.set_pipeline_kind(GpuPipelineKind::Megakernel);
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = tiny_scene_material();
    let big = EnvironmentMap::uniform(512, 257, [1.0; 3]);
    let small = EnvironmentMap::uniform(64, 33, [1.0; 3]);
    let scene = |map| GpuFrameScene {
        camera: &camera,
        width: 8,
        height: 8,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 4,
        environment: EnvironmentSource::hdr(map),
    };

    let oversized = scene(&big);
    let request = TurnRequest::whole_run(&oversized, &[], 0, 0, 1, None);
    preflight_browser_frame(
        &request,
        SurfaceScene::IDEAL,
        0,
        64,
        &limits,
        renderer.chunk_budget_bytes,
    )
    .expect("the browser preflight does not decide about the map");
    let mut accum = vec![Vec3::splat(7.0); 64];
    let declined = renderer.accumulate(&oversized, 0, 1, &mut accum);
    assert!(
        matches!(declined, Err(GpuFrameError::UnsupportedEnvironment)),
        "{declined:?}"
    );
    assert_eq!(accum, [Vec3::splat(7.0); 64]);
    // The material is judged apart from the map: a map that fits does not admit this stone.
    let ineligible = mesh_shell_stone();
    let declined = renderer.accumulate(
        &GpuFrameScene {
            material: &ineligible,
            ..scene(&small)
        },
        0,
        1,
        &mut accum,
    );
    assert!(
        matches!(
            declined,
            Err(GpuFrameError::SceneDeclined(GpuSceneDecline::Zone(
                GpuZoneDecline::MeshShell
            )))
        ),
        "{declined:?}"
    );
    assert_eq!(accum, [Vec3::splat(7.0); 64]);
    renderer
        .accumulate(&scene(&small), 0, 1, &mut accum)
        .expect("a map under the limit renders on the same renderer");
}
