//! Owned scene snapshot for bounded background preparation and calibration.
use super::{
    BackendFrame, Camera, EnvironmentSource, FacetFinish, Fluorescence, GemMaterial, GpuFacetPlane,
    SurfaceScene, ToolPrimitive,
};
use pleochroma::{
    optics::raytracer::surface::{EdgeAbrasion, FacetSurface, FacetingMachine, ScratchBasis},
    renderer::env_map::{EnvRotation, EnvironmentMap},
};
use std::sync::Arc;

pub(in crate::bridge::render_thread) struct OwnedFrame {
    camera: Camera,
    planes: Vec<GpuFacetPlane>,
    tools: Vec<ToolPrimitive>,
    finishes: Vec<FacetFinish>,
    material: GemMaterial,
    fluorescence: Fluorescence,
    surfaces: Vec<FacetSurface>,
    ray_words: Vec<FacetSurface>,
    machine: FacetingMachine,
    edge: EdgeAbrasion,
    /// The directions the facet scratches run along: the stone's own, turned with its pose.
    scratch: ScratchBasis,
    environment: EnvironmentSource<'static>,
    /// The frame's HDR map, the exposure it is lit at and its rotation (`environment` is then a
    /// placeholder).
    hdr: Option<(Arc<EnvironmentMap>, f32, EnvRotation)>,
    tray_shadow: Option<pleochroma::optics::raytracer::environment::TrayShadowMap>,
    dimensions: (u32, u32),
    pose: (f32, f32, f32),
    max_bounces: u32,
    sample_offset: u32,
    spp: u32,
    scene_generation: Option<u64>,
}

impl OwnedFrame {
    pub(in crate::bridge::render_thread) fn new(
        frame: &BackendFrame<'_>,
        shared_hdr: Option<&Arc<EnvironmentMap>>,
    ) -> Self {
        let (environment, hdr) = match frame.environment {
            EnvironmentSource::HdrMap {
                map,
                exposure,
                rotation,
            } => (
                pleochroma::optics::raytracer::LightingPreset::Daylight.studio(1.0, 0.0, 0.0),
                Some((
                    shared_hdr
                        .filter(|shared| std::ptr::eq(shared.as_ref(), map))
                        .cloned()
                        .unwrap_or_else(|| Arc::new(map.clone())),
                    exposure,
                    rotation,
                )),
            ),
            EnvironmentSource::Studio {
                preset,
                exposure,
                light_yaw,
                light_pitch,
                backdrop,
                surface_glare,
                head_shadow_deg,
                sky_axis,
                tray_mirror,
                ..
            } => (
                // The tray mirror is a plain `Copy` plane, so it rides in the owned
                // environment itself; only the shadow map needs the owned copy below.
                EnvironmentSource::Studio {
                    preset,
                    exposure,
                    light_yaw,
                    light_pitch,
                    backdrop,
                    surface_glare,
                    head_shadow_deg,
                    sky_axis,
                    tray_shadow: None,
                    tray_mirror,
                },
                None,
            ),
        };
        Self {
            camera: Camera {
                origin: frame.camera.origin,
                forward: frame.camera.forward,
                right: frame.camera.right,
                up: frame.camera.up,
                fov_tan: frame.camera.fov_tan,
            },
            planes: frame.planes.to_vec(),
            tools: frame.tools.to_vec(),
            finishes: frame.facet_finishes.to_vec(),
            material: frame.material.clone(),
            fluorescence: frame.fluorescence.clone(),
            surfaces: frame.surface.facet_surfaces.to_vec(),
            ray_words: frame.ray_surface_words.to_vec(),
            machine: frame.surface.machine,
            edge: frame.surface.edge,
            scratch: frame.surface.scratch,
            environment,
            tray_shadow: frame.environment.tray_shadow().cloned(),
            hdr,
            dimensions: (frame.width, frame.height),
            pose: (frame.yaw, frame.pitch, frame.distance),
            max_bounces: frame.max_bounces,
            sample_offset: frame.sample_offset,
            spp: frame.spp,
            scene_generation: frame.scene_generation,
        }
    }

    pub(in crate::bridge::render_thread) fn as_frame(&self) -> BackendFrame<'_> {
        BackendFrame {
            width: self.dimensions.0,
            height: self.dimensions.1,
            yaw: self.pose.0,
            pitch: self.pose.1,
            distance: self.pose.2,
            camera: &self.camera,
            planes: &self.planes,
            tools: &self.tools,
            fluorescence: &self.fluorescence,
            facet_finishes: &self.finishes,
            surface: SurfaceScene {
                facet_surfaces: &self.surfaces,
                machine: self.machine,
                edge: self.edge,
                scratch: self.scratch,
            },
            ray_surface_words: &self.ray_words,
            material: &self.material,
            max_bounces: self.max_bounces,
            environment: self.hdr.as_ref().map_or_else(
                || self.environment.with_tray_shadow(self.tray_shadow.as_ref()),
                |(map, exposure, rotation)| {
                    EnvironmentSource::hdr_at(map, *exposure).with_hdr_rotation(*rotation)
                },
            ),
            spp: self.spp,
            sample_offset: self.sample_offset,
            scene_generation: self.scene_generation,
        }
    }
}
