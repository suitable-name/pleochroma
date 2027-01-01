//! The borrowed views and accessors of an [`OwnedScene`].

use pleochroma::{
    geometry::GpuFacetPlane,
    optics::{
        fluorescence::Fluorescence,
        materials::GemMaterial,
        raytracer::{Camera, EnvironmentSource, FacetFinish},
    },
    renderer::frame_scene::FrameScene,
    simd::PlanesSoA32,
};

use super::{OwnedEnvironment, OwnedScene};

impl OwnedScene {
    /// The material's fluorescent emitters; empty for a non-fluorescent material. A fluorescent
    /// scene is traced on the CPU alone (`scene_routes_to_gpu`), which is all the browser has.
    #[must_use]
    pub const fn fluorescence(&self) -> &Fluorescence {
        &self.fluorescence
    }

    /// The borrowed `FrameScene` the tracer takes, lit about the scene's camera (the
    /// description [`OwnedScene::build`] turned).
    #[must_use]
    pub fn frame_scene(&self) -> FrameScene<'_> {
        FrameScene {
            camera: &self.camera,
            width: self.width,
            height: self.height,
            planes: &self.planes,
            facet_finishes: &self.finishes,
            material: &self.material,
            max_bounces: self.max_bounces,
            environment: match &self.environment {
                OwnedEnvironment::Studio(source) => *source,
                OwnedEnvironment::Hdr(map, exposure, rotation) => {
                    EnvironmentSource::hdr_at(map, *exposure).with_hdr_rotation(*rotation)
                }
            },
        }
    }

    /// [`Self::frame_scene`] for the Ray-Traced engine: the finishes include the ground facet
    /// words of the effects (`whitted::merged_finishes`), so a ground facet renders frosted.
    #[must_use]
    pub fn ray_frame_scene(&self) -> FrameScene<'_> {
        FrameScene {
            facet_finishes: &self.ray_finishes,
            ..self.frame_scene()
        }
    }

    /// The plane `SoA` arena for [`crate::render::handle_trace_chunk`].
    #[must_use]
    pub const fn plane_soa(&self) -> &PlanesSoA32 {
        &self.plane_soa
    }

    /// The resolved material.
    #[must_use]
    pub const fn material(&self) -> &GemMaterial {
        &self.material
    }

    /// The camera.
    #[must_use]
    pub const fn camera(&self) -> &Camera {
        &self.camera
    }

    /// The planes.
    #[must_use]
    pub fn planes(&self) -> &[GpuFacetPlane] {
        &self.planes
    }

    /// The resolved per-plane finishes (empty = all polished).
    #[must_use]
    pub fn finishes(&self) -> &[FacetFinish] {
        &self.finishes
    }

    /// Frame width.
    #[must_use]
    pub const fn width(&self) -> u32 {
        self.width
    }

    /// Frame height.
    #[must_use]
    pub const fn height(&self) -> u32 {
        self.height
    }

    /// Maximum bounces.
    #[must_use]
    pub const fn max_bounces(&self) -> u32 {
        self.max_bounces
    }

    /// The environment the analytical optical diagnostics pass is scored under for a camera
    /// at `camera_yaw`: the scene's HDR map at unit exposure, turned as the scene's orientation
    /// turns it at that yaw, or the studio rig at unit exposure with the head-shadow cone.
    ///
    /// Backdrop and surface glare are left out: the metrics ignore both. The description is
    /// not turned for the viewer either: its sky axis stays over the table, because the
    /// optical image takes the axis from its own camera.
    #[must_use]
    pub fn optical_environment(&self, camera_yaw: f32) -> EnvironmentSource<'_> {
        match &self.environment {
            OwnedEnvironment::Hdr(map, _, _) => EnvironmentSource::hdr(map)
                .with_hdr_rotation(self.hdr_orientation.rotation_for(camera_yaw)),
            OwnedEnvironment::Studio(_) => self
                .lighting
                .preset()
                .studio(1.0, self.lighting.light_yaw, self.lighting.light_pitch)
                .with_head_shadow(self.lighting.head_shadow_deg),
        }
    }
}
