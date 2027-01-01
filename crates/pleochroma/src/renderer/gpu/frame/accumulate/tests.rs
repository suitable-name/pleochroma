//! Tests of the request checks of `GpuFrameRenderer::accumulate_turn` (`super::validate_turn_request`).

use super::{
    GpuFrameError, MAX_WORKGROUPS_PER_DIMENSION, TurnRequest, WORKGROUP_SIZE, validate_turn_request,
};
use crate::{
    optics::{
        materials::GemMaterial,
        raytracer::{Camera, LightingPreset},
    },
    renderer::{gpu::frame::GpuFrameScene, gpu_backend::GpuSceneDecline},
};

fn invalid(result: &Result<(), GpuFrameError>) -> bool {
    matches!(result, Err(GpuFrameError::InvalidRequest(_)))
}

/// A plane list that is not empty, which `validate_turn_request` requires.
fn one_plane() -> crate::geometry::GpuFacetPlane {
    crate::geometry::GpuFacetPlane::new(glam::Vec3::X, -1.0)
}

/// A request with neither a plane nor a tool is declined by `validate_turn_request`, the
/// check the browser frame path shares with the native one.
#[test]
fn a_request_with_no_plane_and_no_tool_is_declined() {
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let gem = GemMaterial::diamond();
    let scene = GpuFrameScene {
        camera: &camera,
        width: 1,
        height: 1,
        planes: &[],
        facet_finishes: &[],
        material: &gem,
        max_bounces: 4,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
    };
    let request = TurnRequest::whole_run(&scene, &[], 1, 0, 1, None);
    assert!(matches!(
        validate_turn_request(&request, 1),
        Err(GpuFrameError::SceneDeclined(GpuSceneDecline::EmptyGeometry))
    ));
}

/// The material check of the frame paths passes a zoned stone the GPU zone kernels
/// can render, and declines one with a mesh-shell zone or more absorption bands than the GPU
/// encoding holds. It fails if the check declines every zoned stone.
#[test]
fn a_supported_zoned_stone_passes_the_frame_material_check() {
    use crate::{
        optics::{
            absorption::{AbsorptionBand, AbsorptionTensor},
            zoning::{Zone, ZoneAbsorption, ZoneFrame, ZoneShape, ZonedAbsorption},
        },
        renderer::{
            buffers::{GpuZoneDecline, MAX_ABSORPTION_BANDS},
            gpu::zoned_cases::{ZONED_PATH_SCALE, ZonedImageCase},
        },
    };

    let supported = ZonedImageCase::Bicolor.material();
    assert!(supported.zoning.is_some(), "the stone is zoned");
    assert!(supported.gpu_supported());
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("fixed camera");
    let planes = [one_plane()];
    let validate = |material: &GemMaterial| {
        let scene = GpuFrameScene {
            camera: &camera,
            width: 1,
            height: 1,
            planes: &planes,
            facet_finishes: &[],
            material,
            max_bounces: 4,
            environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
        };
        validate_turn_request(&TurnRequest::whole_run(&scene, &[], 1, 0, 1, None), 1)
    };
    assert!(validate(&supported).is_ok());

    let zoned_with = |zone: Zone| {
        GemMaterial::diamond()
            .with_zoning(ZonedAbsorption {
                frame: ZoneFrame::IDENTITY,
                base: ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(Vec::new())),
                zones: vec![zone],
                boundary_softness_mm: 0.0,
                follows_axis: false,
            })
            .with_absorption_path_scale(ZONED_PATH_SCALE)
    };
    let band = || AbsorptionBand::new(560.0, 70.0, 0.15);
    let mesh = zoned_with(Zone {
        shape: ZoneShape::MeshShell {
            vertices: vec![
                [-1.0, -1.0, -1.0],
                [1.0, -1.0, -1.0],
                [-1.0, 1.0, -1.0],
                [-1.0, -1.0, 1.0],
            ],
            triangles: vec![[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]],
        },
        absorption: ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(vec![band()])),
    });
    let many_bands = zoned_with(Zone {
        shape: ZoneShape::HalfSpace {
            normal: glam::DVec3::X,
            offset: 0.0,
        },
        absorption: ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(
            (0..=MAX_ABSORPTION_BANDS).map(|_| band()).collect(),
        )),
    });
    assert!(matches!(
        validate(&mesh),
        Err(GpuFrameError::SceneDeclined(GpuSceneDecline::Zone(
            GpuZoneDecline::MeshShell
        )))
    ));
    assert!(matches!(
        validate(&many_bands),
        Err(GpuFrameError::SceneDeclined(GpuSceneDecline::Zone(
            GpuZoneDecline::TooManyBands
        )))
    ));
}

/// The documented material restriction follows the same validator as a frame request.
#[test]
fn the_frame_comments_state_the_real_material_rule() {
    let source = include_str!("../../../gpu_backend/admission.rs");
    assert!(source.contains("gpu_material_decline(scene.material)"));
    let module = include_str!("../mod.rs");
    let doc = module
        .split("SceneDeclined(crate::renderer::gpu_backend::GpuSceneDecline)")
        .next()
        .and_then(|before| before.lines().rev().find(|line| !line.trim().is_empty()))
        .expect("scene decline has documentation");
    assert!(
        doc.contains("shared frame or GPU kernel constraint"),
        "{doc}"
    );
    let zoning = include_str!("../../../buffers/zoning.rs");
    assert!(zoning.contains("a mesh-shell zone is CPU only"));
}

/// More tools than the packed record layout supports is a decline of the request
/// itself, before any renderer state is touched.
#[test]
fn a_request_with_too_many_tools_is_declined() {
    use crate::geometry::tool::{GPU_MAX_TOOL_PRIMITIVES, ToolPrimitive};

    fn request<'a>(scene: &'a GpuFrameScene<'a>, tools: &'a [ToolPrimitive]) -> TurnRequest<'a> {
        TurnRequest {
            interior_extent: None,
            scene,
            tools,
            pipeline_class: 1,
            sample_offset: 0,
            spp: 1,
            cancel: None,
            max_chunks: 1,
            surface: None,
            estimator: None,
        }
    }

    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let gem = GemMaterial::diamond();
    let planes = [one_plane()];
    let scene = GpuFrameScene {
        camera: &camera,
        width: 1,
        height: 1,
        planes: &planes,
        facet_finishes: &[],
        material: &gem,
        max_bounces: 4,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
    };
    let tools = vec![ToolPrimitive::ball(glam::Vec3::ZERO, 0.1); GPU_MAX_TOOL_PRIMITIVES + 1];
    let within = request(&scene, &tools[..GPU_MAX_TOOL_PRIMITIVES]);
    assert!(validate_turn_request(&within, 1).is_ok());
    assert!(
        matches!(validate_turn_request(&request(&scene, &tools), 1), Err(GpuFrameError::SceneDeclined(GpuSceneDecline::TooManyTools(count))) if count == GPU_MAX_TOOL_PRIMITIVES + 1)
    );
}

/// A wrong accumulation length and too many samples per pixel for one dispatch are
/// declined by `validate_turn_request`, which `accumulate_turn` runs before it sets
/// `turn_in_progress`.
#[test]
fn a_request_wrong_on_its_face_is_declined_instead_of_asserting() {
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let gem = GemMaterial::diamond();
    let planes = [one_plane()];
    let scene = GpuFrameScene {
        camera: &camera,
        width: 4,
        height: 3,
        planes: &planes,
        facet_finishes: &[],
        material: &gem,
        max_bounces: 4,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
    };
    let request = |spp| TurnRequest {
        interior_extent: None,
        scene: &scene,
        tools: &[],
        pipeline_class: 1,
        sample_offset: 0,
        spp,
        cancel: None,
        max_chunks: 1,
        surface: None,
        estimator: None,
    };
    assert!(validate_turn_request(&request(1), 12).is_ok());
    assert!(invalid(&validate_turn_request(&request(1), 11)));
    assert!(invalid(&validate_turn_request(&request(1), 13)));
    let max_spp = u32::try_from(MAX_WORKGROUPS_PER_DIMENSION * WORKGROUP_SIZE)
        .expect("one dispatch's tuples fit u32");
    assert!(validate_turn_request(&request(max_spp), 12).is_ok());
    assert!(matches!(
        validate_turn_request(&request(max_spp + 1), 12),
        Err(GpuFrameError::SceneDeclined(GpuSceneDecline::SampleCount))
    ));
}

/// A request straight to `GpuFrameRenderer` (no `GpuBackend` in front) for a stone
/// whose play-of-color structure is too dense for the GPU's collision cap is refused with the
/// reason the backend declines with; the same stone with the default structure passes.
#[test]
fn a_too_dense_play_of_color_structure_is_refused_on_the_direct_path() {
    use crate::{
        geometry::cuts::StandardGemCuts,
        optics::inclusions::bragg::{BraggParams, BraggStructure},
    };
    use glam::Vec3;

    let planes = StandardGemCuts::standard_round_brilliant();
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let structure = |cell: f32, reflectance: f32, high: f32| {
        BraggStructure::new(BraggParams {
            seed: 1,
            cell_size: cell,
            lambda_range_nm: (450.0, high),
            purity: 0.05,
            coverage: 0.8,
            peak_reflectance: reflectance,
            mosaic: 0.03,
            normal: Vec3::ZERO,
        })
    };
    let check = |gem: &GemMaterial| {
        let scene = GpuFrameScene {
            camera: &camera,
            width: 1,
            height: 1,
            planes: &planes,
            facet_finishes: &[],
            material: gem,
            max_bounces: 4,
            environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
        };
        validate_turn_request(
            &TurnRequest {
                scene: &scene,
                tools: &[],
                pipeline_class: 1,
                sample_offset: 0,
                spp: 1,
                cancel: None,
                max_chunks: 1,
                surface: None,
                estimator: None,
                interior_extent: None,
            },
            1,
        )
    };
    assert!(check(&GemMaterial::diamond()).is_ok());
    let dense = GemMaterial::diamond().with_structure(structure(0.01, 0.95, 900.0));
    match check(&dense) {
        Err(GpuFrameError::SceneDeclined(GpuSceneDecline::BraggDensity)) => {}
        other => panic!("a too dense structure must be refused, got {other:?}"),
    }
}
