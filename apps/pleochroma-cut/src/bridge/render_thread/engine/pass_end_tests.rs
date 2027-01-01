//! No layer between a tracer and the loop turns one end of a pass into another.

use super::{
    BackendFrame, EngineAccumulator, EnginePass, FrameOutputs, HybridPacing, ViewportGpu,
    accumulate_engine_samples,
};
use crate::{
    bridge::render_thread::{
        pass_end::{PassDecline, PassEnd},
        test_materials::broken,
    },
    settings::model::LocalComputeTarget,
};
use glam::Vec3;
use pleochroma::{
    geometry::cuts::StandardGemCuts,
    optics::{
        fluorescence::Fluorescence,
        materials::{GemMaterial, MaterialProblem},
        raytracer::{
            Camera, DEFAULT_FOV_DEG, LightingPreset, surface::SurfaceScene,
            transport::PreparedMaterialError,
        },
    },
    renderer::{
        engine::{EngineSpec, RenderEngine},
        whitted::WhittedDecline,
    },
};
use std::sync::{Arc, atomic::AtomicBool};

/// The picture edge in pixels.
const EDGE: u32 = 4;

/// One pass of the round brilliant through new caches.
fn pass(
    engine: RenderEngine,
    material: &GemMaterial,
    fluorescence: &Fluorescence,
    preset: LightingPreset,
    compute: LocalComputeTarget,
    cancel: bool,
) -> PassEnd {
    let planes = StandardGemCuts::standard_round_brilliant();
    let camera = Camera::new(0.3, 0.4, 5.0, DEFAULT_FOV_DEG).expect("a valid pose");
    let frame = BackendFrame {
        width: EDGE,
        height: EDGE,
        yaw: 0.3,
        pitch: 0.4,
        distance: 5.0,
        camera: &camera,
        planes: &planes,
        tools: &[],
        fluorescence,
        facet_finishes: &[],
        surface: SurfaceScene::IDEAL,
        ray_surface_words: &[],
        material,
        max_bounces: 4,
        environment: preset.studio(1.0, 0.85, 0.95),
        spp: 1,
        sample_offset: 0,
        scene_generation: None,
    };
    let pixels = (EDGE * EDGE) as usize;
    let mut accum = vec![Vec3::ZERO; pixels];
    let mut depth = vec![0.0; pixels];
    let mut normal = vec![Vec3::ZERO; pixels];
    let mut facet_id = vec![0; pixels];
    accumulate_engine_samples(
        &mut EngineAccumulator::default(),
        EnginePass {
            engine: EngineSpec {
                engine,
                ..EngineSpec::default()
            },
            generation: 1,
            shared_hdr: None,
            compute,
            cancel: &AtomicBool::new(cancel),
        },
        &mut ViewportGpu::acquire(Arc::default()),
        &frame,
        &mut FrameOutputs {
            accum: &mut accum,
            depth: &mut depth,
            normal: &mut normal,
            facet_id: &mut facet_id,
        },
        &mut HybridPacing::new(),
    )
}

#[test]
fn a_declined_pass_keeps_its_reason_through_the_dispatch_and_the_engine() {
    let diamond = GemMaterial::diamond();
    let none = Fluorescence::none();
    let path = |material: &GemMaterial, compute, cancel| {
        pass(
            RenderEngine::PathTraced,
            material,
            none,
            LightingPreset::RingLights,
            compute,
            cancel,
        )
    };
    let ray = |preset, cancel| {
        pass(
            RenderEngine::RayTraced,
            &diamond,
            none,
            preset,
            LocalComputeTarget::Cpu,
            cancel,
        )
    };
    let refused = PassEnd::Declined(PassDecline::Material(PreparedMaterialError::Material(
        MaterialProblem::Birefringence,
    )));
    for compute in [
        LocalComputeTarget::Cpu,
        LocalComputeTarget::CpuGpu,
        LocalComputeTarget::Gpu,
    ] {
        assert_eq!(path(&broken(), compute, false), refused, "{compute:?}");
    }
    assert_eq!(
        path(&diamond, LocalComputeTarget::Cpu, true),
        PassEnd::Cancelled
    );
    assert_eq!(
        path(&diamond, LocalComputeTarget::Cpu, false),
        PassEnd::Done(())
    );
    assert_eq!(
        ray(LightingPreset::UvLamp365, false),
        PassEnd::Declined(PassDecline::Engine(WhittedDecline::UvLamp))
    );
    assert_eq!(ray(LightingPreset::RingLights, true), PassEnd::Cancelled);
    assert_eq!(ray(LightingPreset::RingLights, false), PassEnd::Done(()));
}
