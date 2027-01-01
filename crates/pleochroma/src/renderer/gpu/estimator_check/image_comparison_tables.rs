//! Tier 3 for the optics lookup tables: the same uniaxial stone dispatched with the tables off
//! (the closed forms) and on (the `OPTICS_TABLES` variant of the megakernel fed by the packed
//! table words), each against a CPU reference traced with the same choice, over disjoint sample
//! ranges, through the criteria of [`ImageComparisonResult::passed`].

use glam::Vec3;

use crate::{
    geometry::tool::{PreparedTools, StoneGeometry},
    optics::{
        raytracer::{
            Estimator, LightingPreset, build_plane_soa,
            surface::SurfaceScene,
            transport::{PreparedMaterial, TraceRequest, trace_spectral_ray_prepared},
        },
        tables::OpticsTables,
    },
    renderer::{
        buffers::{GpuGemMaterial, encode_facet_finishes},
        gpu::{frame::classify_material_with_tables, self_check_error::SelfCheck},
    },
};

use super::{
    CpuScene, DispatchKey, MaterialForDispatch, SceneBuffersForDispatch, TransportDispatch,
    TransportPipelines, camera_params_for, cpu_sample_ray, cpu_samples,
    dispatch_transport_for_class, dispatch_transport_with_tables,
    image_comparison::{ImageComparisonResult, compute_image_comparison_result_channel},
    image_comparison_specialisation::environment_frame_params,
    quartz_material, round_brilliant_planes, test_camera,
};

/// Image side of both arms.
pub(super) const SIDE: u32 = 48;
/// Samples per pixel of the CPU reference and of each GPU arm.
pub(super) const SAMPLES: u32 = 500;
const MAX_BOUNCES: u32 = 10;

/// One table choice: what its GPU dispatch submitted, its image and its CPU reference.
pub(super) struct TableArm {
    pub(super) submitted: Vec<DispatchKey>,
    pub(super) gpu_xyz: Vec<f32>,
    cpu: Vec<Vec3>,
}

impl TableArm {
    /// The comparison of `gpu_xyz` with this arm's CPU reference on X, Y and Z.
    pub(super) fn verdicts(&self, gpu_xyz: &[f32]) -> [ImageComparisonResult; 3] {
        [0, 1, 2].map(|channel| {
            compute_image_comparison_result_channel(
                SIDE,
                SIDE,
                (SAMPLES, SAMPLES),
                (&self.cpu, gpu_xyz),
                channel,
            )
        })
    }
}

/// Both arms of the comparison.
pub(super) struct OpticsTableComparison {
    pub(super) off: TableArm,
    pub(super) on: TableArm,
}

/// Runs the uniaxial stone (quartz) under the Daylight rig with the optics tables off and on. The
/// CPU reference of each arm covers samples `[0, 500)` and is traced with that arm's choice; the
/// GPU samples are `[500, 1000)` for off and `[1000, 1500)` for on.
///
/// `None` when the device or the shipped shader cannot run the table variant (see
/// `dispatch_transport_with_tables`).
///
/// # Errors
///
/// The failure of a GPU dispatch or readback, or a device error recorded by either arm.
pub(super) fn run_image_comparison_optics_tables(
    ctx: &crate::renderer::gpu::GpuContext,
) -> SelfCheck<Option<OpticsTableComparison>> {
    let mut pipelines = TransportPipelines::new(ctx);
    let material = quartz_material();
    let camera = test_camera();
    let planes = round_brilliant_planes();
    let gpu_material = GpuGemMaterial::encode(&material);
    let gpu_finishes = encode_facet_finishes(&[], planes.len());
    let environment = LightingPreset::Daylight.studio(1.0, 0.4, 0.35);
    let params = |sample_offset: u32| {
        environment_frame_params(environment, SIDE * SIDE, MAX_BOUNCES, sample_offset)
    };
    let camera_params = camera_params_for(&camera, SIDE, SIDE, SAMPLES);
    let total = (SIDE * SIDE * SAMPLES) as usize;
    let scene = SceneBuffersForDispatch {
        planes: &planes,
        facet_finishes: &gpu_finishes,
        hdr_env: None,
        tray_shadow: None,
        tray_mirror: None,
    };
    // The class without the table bit; `dispatch_class` adds it for the table dispatch.
    let dispatched = MaterialForDispatch {
        encoded: &gpu_material,
        class: classify_material_with_tables(&material, OpticsTables::Off),
    };
    let cpu_scene = CpuScene {
        camera: &camera,
        width: SIDE,
        height: SIDE,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: MAX_BOUNCES,
    };
    let plane_soa = build_plane_soa(&planes);
    let geom = StoneGeometry::planes_only(&planes);
    let cpu_reference = |choice: OpticsTables| {
        let prepared = PreparedMaterial::new(&material)
            .with_optics_tables(choice)
            .with_estimator(Estimator::Branching);
        cpu_samples(SIDE, SIDE, SAMPLES, 0, |pixel, sample| {
            trace_spectral_ray_prepared(
                TraceRequest::new(
                    cpu_sample_ray(&cpu_scene, pixel, sample, environment),
                    geom,
                    &plane_soa,
                    PreparedTools::none(),
                    &[],
                ),
                &prepared,
                None,
                SurfaceScene::IDEAL,
            )
        })
    };
    let arm = |dispatch: TransportDispatch, choice: OpticsTables| TableArm {
        submitted: dispatch.submitted,
        gpu_xyz: dispatch.xyz,
        cpu: cpu_reference(choice),
    };

    let off = dispatch_transport_for_class(
        &mut pipelines,
        &camera_params,
        &params(SAMPLES),
        dispatched,
        scene,
        total,
    )?;
    ctx.check_no_failure("estimator_check::optics_tables, tables off")?;
    let Some(on) = dispatch_transport_with_tables(
        &mut pipelines,
        &camera_params,
        &params(2 * SAMPLES),
        (dispatched, &material),
        scene,
        total,
    )?
    else {
        return Ok(None);
    };
    ctx.check_no_failure("estimator_check::optics_tables, tables on")?;
    Ok(Some(OpticsTableComparison {
        off: arm(off, OpticsTables::Off),
        on: arm(on, OpticsTables::On),
    }))
}
