//! Preparation of a pass of [`EventWavefrontRenderer`]: the transport parameters of a chunk, the
//! scene upload, the per-chunk buffers, the kernel builds and the timing-estimate key.

use crate::{
    diag::{self, Engine, PrepareStep},
    optics::raytracer::{environment::environment_white_balance, head_shadow_cosines},
    render_setup::hash_planes,
    renderer::{
        buffers::{GpuCameraParams, GpuGemMaterial, GpuTransportParams},
        frame_scene::FrameScene,
        gpu::{
            compute,
            event_wavefront::{
                EwError,
                chunk::{ChunkRayBuffers, SceneBuffers},
                kernels::EwKernel,
            },
            frame::{SceneBufferInputs, environment_params, material_class},
        },
    },
};

pub(super) struct PassSurface {
    material: GpuGemMaterial,
    finishes: Vec<u32>,
    pub(super) ideal: bool,
    pub(super) needs_ground_arm: bool,
}

use super::{EventWavefrontRenderer, PreparedPass, SceneKey, count_u32};

/// Transport parameters of the chunk of `pixels_this_chunk` pixels starting at `pixel_offset`,
/// for a stone with `tool_count` concave-tool records packed after its planes (`0`: planar).
pub(super) fn chunk_transport_params(
    scene: &FrameScene<'_>,
    tool_count: u32,
    bounce_budget: u32,
    sample_offset: u32,
    pixels_this_chunk: usize,
    pixel_offset: usize,
) -> GpuTransportParams {
    let (
        env_mode,
        temp_k,
        spot_mult,
        exposure,
        light_yaw,
        light_pitch,
        use_d65,
        studio_model,
        backdrop,
    ) = environment_params(scene.environment);
    let white_balance = environment_white_balance(scene.environment);
    GpuTransportParams::new(
        count_u32(pixels_this_chunk),
        bounce_budget,
        sample_offset,
        env_mode,
        0.0,
        crate::renderer::buffers::StudioLight::new(
            temp_k,
            spot_mult,
            exposure,
            light_yaw,
            light_pitch,
        ),
        white_balance.to_array(),
    )
    .with_pixel_offset(count_u32(pixel_offset))
    .with_debug_buffers_disabled()
    .with_studio_use_d65(use_d65)
    .with_studio_model(studio_model)
    .with_tent_of(scene.environment)
    .with_sky_axis_of(scene.environment)
    .with_hdr_of(scene.environment)
    .with_backdrop(backdrop)
    .with_surface_glare(scene.environment.surface_glare())
    .with_head_shadow(head_shadow_cosines(scene.environment.head_shadow_deg()))
    .with_tool_count(tool_count)
}

impl EventWavefrontRenderer {
    /// Prepares every missing kernel variant and reports which one the device refused.
    pub(super) async fn compile_kernels(
        &mut self,
        kernels: &[EwKernel],
        material_class: u32,
    ) -> Result<(), EwError> {
        #[cfg(test)]
        super::super::diagnostics::probe::compiled();
        // A failure already recorded (by the scene upload, say) is no kernel's.
        self.check_uncaptured_error()?;
        let total = count_u32(kernels.len());
        let mut done = count_u32(
            kernels
                .iter()
                .filter(|&&kernel| self.pipelines.contains(kernel, material_class))
                .count(),
        );
        // Nothing to build leaves the preparation step alone.
        if done < total {
            diag::set_prepare(
                Engine::PathTraced,
                PrepareStep::BuildingShaders,
                done,
                total,
            );
        }
        for &kernel in kernels {
            if self.pipelines.contains(kernel, material_class) {
                continue;
            }
            let ctx = &self.ctx;
            #[cfg(test)]
            let injected = self.test_build_failure.take();
            let before_publish = || {
                #[cfg(test)]
                if let Some(detail) = injected {
                    ctx.record_test_failure(detail);
                }
            };
            if let Err(error) = self
                .pipelines
                .ensure_transport(ctx, kernel, material_class, before_publish)
                .await
            {
                tracing::error!(
                    target: diag::TRACER_TARGET,
                    kernel = kernel.entry_point(),
                    class = compute::class_kind_name(material_class & material_class::KIND_MASK),
                    class_value = material_class,
                    detail = %error,
                    "kernel build failed"
                );
                return Err(error);
            }
            done += 1;
            diag::set_prepare(
                Engine::PathTraced,
                PrepareStep::BuildingShaders,
                done,
                total,
            );
        }
        Ok(())
    }

    /// Drops the timing estimate when the scene is not the one it was measured on. The estimate
    /// is a per-scene cost; a different design, resolution, material class, scattering switch,
    /// bounce count or kernel set (`kernel_mask`) makes the old one size the first chunk
    /// wrongly.
    ///
    /// Called once per pass, before the chunk loop: it hashes every packed plane, so it must not
    /// be called per chunk.
    pub(super) fn reset_timing_for(&mut self, scene: &FrameScene<'_>, pass: PreparedPass<'_>) {
        #[cfg(test)]
        {
            self.scene_key_builds += 1;
        }
        let kernel_mask = pass
            .kernels
            .iter()
            .fold(0u32, |mask, kernel| mask | 1u32 << (*kernel as u32));
        let key = SceneKey {
            width: scene.width,
            height: scene.height,
            planes_hash: hash_planes(pass.packed),
            material_class: pass.material_class,
            scatters: scene.material.scatters(),
            max_bounces: pass.bounce_budget,
            kernel_mask,
        };
        if self.last_scene_key != Some(key) {
            self.ns_per_tuple_ema = None;
            self.last_scene_key = Some(key);
        }
    }

    pub(super) fn prepare_surface(
        &self,
        scene: &FrameScene<'_>,
        tool_count: usize,
        packed_len: usize,
    ) -> Result<PassSurface, EwError> {
        use crate::{
            optics::raytracer::surface::PreparedSurface,
            renderer::buffers::{GpuSurfaceScene, encode_facet_surfaces},
        };

        let surface = PreparedSurface::new(
            scene.facet_finishes,
            self.surface.as_scene(),
            scene.planes.len().saturating_add(tool_count),
        );
        let material = GpuGemMaterial::try_encode(scene.material)
            .map_err(crate::renderer::gpu_backend::GpuSceneDecline::Zone)?;
        Ok(PassSurface {
            material: GpuSurfaceScene::apply_prepared_to_material(&surface, material),
            finishes: encode_facet_surfaces(
                surface.surface().facet_surfaces,
                surface.finishes(),
                packed_len,
            ),
            ideal: surface.is_ideal(),
            needs_ground_arm: surface.needs_ground_arm(),
        })
    }

    /// Encodes the camera, material, planes and environment of `scene` into the scene
    /// buffers, creating them on first use. `packed` is the planes binding: `scene.planes`
    /// followed by the packed tool records (`pack_planes_and_tools`). When `material_class`
    /// carries `material_class::OPTICS_TABLES` it also builds the material's optics table buffer.
    pub(super) fn upload_scene(
        &mut self,
        scene: &FrameScene<'_>,
        pass: PreparedPass<'_>,
        spp: u32,
    ) -> Result<(), EwError> {
        let PreparedPass {
            packed,
            material_class,
            surface,
            ..
        } = pass;
        let camera_params = GpuCameraParams {
            origin: scene.camera.origin.to_array(),
            fov_tan: scene.camera.fov_tan,
            forward: scene.camera.forward.to_array(),
            width: scene.width as f32,
            right: scene.camera.right.to_array(),
            height: scene.height as f32,
            up: scene.camera.up.to_array(),
            num_samples: spp,
        };
        let material_params = &surface.material;
        let facet_finishes = surface.finishes.as_slice();
        let dummy_transport_params = GpuTransportParams::new(
            0,
            0,
            0,
            0,
            0.0,
            crate::renderer::buffers::StudioLight::NONE,
            [0.0; 3],
        );

        if let Some(ref mut sb) = self.scene_buffers {
            sb.update(
                &self.ctx,
                &SceneBufferInputs {
                    camera_params: &camera_params,
                    material: material_params,
                    planes: packed,
                    facet_finishes,
                    environment: scene.environment,
                },
            )?;
        } else {
            self.scene_buffers = Some(SceneBuffers::new(
                &self.ctx,
                &camera_params,
                &dummy_transport_params,
                material_params,
                packed,
                facet_finishes,
                scene.environment,
            )?);
        }
        if material_class::uses_optics_tables(material_class)
            && let Some(ref mut sb) = self.scene_buffers
        {
            sb.optics_tables
                .ensure(&self.ctx.device, scene.material)
                .map_err(|error| {
                    error.classify(&self.ctx, EwError::Declined, EwError::DeviceLost)
                })?;
        }
        Ok(())
    }

    /// Makes sure the per-chunk ray buffers can hold `pixels` pixels and `rays` ray tuples.
    pub(super) fn ensure_chunk_buffers(&mut self, pixels: usize, rays: usize) {
        if let Some(ref mut cb) = self.chunk_buffers {
            cb.ensure_capacity(&self.ctx.device, pixels, rays);
        } else {
            self.chunk_buffers = Some(ChunkRayBuffers::new(&self.ctx.device, pixels, rays));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::chunk_transport_params;
    use crate::{
        geometry::cuts::StandardGemCuts,
        optics::{
            materials::GemMaterial,
            raytracer::{Camera, LightingPreset, MAX_TRACER_BOUNCES},
        },
        renderer::frame_scene::FrameScene,
    };

    /// The event wavefront's uniform carries the sky axis of the description it is
    /// handed, at offset 128, for the turned and for the unturned lighting. Fails if the
    /// production fill leaves the default or turns the description itself.
    #[test]
    fn event_wavefront_chunk_params_carry_the_sky_axis() {
        let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
        let planes = StandardGemCuts::standard_round_brilliant();
        let material = GemMaterial::diamond();
        // The axis of a camera looking along -(2, 3, 6)/7 is (2, 3, 6)/7: 4 + 9 + 36 = 49.
        let forward = -glam::Vec3::new(2.0, 3.0, 6.0) / 7.0;
        let tray = LightingPreset::IsoHemisphere.studio(1.0, 0.85, 0.95);
        for (environment, expected) in [
            (
                tray.for_viewer(forward),
                [2.0_f32 / 7.0, 3.0 / 7.0, 6.0 / 7.0, 0.0],
            ),
            (tray, [0.0, 1.0, 0.0, 0.0]),
        ] {
            let scene = FrameScene {
                camera: &camera,
                width: 8,
                height: 8,
                planes: &planes,
                facet_finishes: &[],
                material: &material,
                max_bounces: 4,
                environment,
            };
            let params = chunk_transport_params(&scene, 0, 4, 0, 64, 0);
            let bytes = bytemuck::bytes_of(&params);
            for (lane, want) in expected.into_iter().enumerate() {
                let at = 128 + 4 * lane;
                let got = f32::from_le_bytes(bytes[at..at + 4].try_into().expect("four bytes"));
                assert!(
                    (got - want).abs() < 1e-6,
                    "lane {lane}: {got} against {want}"
                );
            }
        }
    }

    /// The transport parameters the event wavefront uploads limit the bounce
    /// count to the tracer maximum, whatever the scene asks for; a count under the limit is kept.
    /// The builder is the production one, so a literal fill of the struct or a write of the field
    /// after `GpuTransportParams::new` fails here.
    #[test]
    fn event_wavefront_chunk_params_limit_the_bounce_count() {
        let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
        let planes = StandardGemCuts::standard_round_brilliant();
        let material = GemMaterial::diamond();
        const { assert!(MAX_TRACER_BOUNCES > 7, "7 bounces are under the limit") };
        for (asked, expected) in [
            (u32::MAX, MAX_TRACER_BOUNCES),
            (MAX_TRACER_BOUNCES + 1, MAX_TRACER_BOUNCES),
            (MAX_TRACER_BOUNCES, MAX_TRACER_BOUNCES),
            (7, 7),
        ] {
            let scene = FrameScene {
                camera: &camera,
                width: 8,
                height: 8,
                planes: &planes,
                facet_finishes: &[],
                material: &material,
                max_bounces: asked,
                environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
            };
            let admitted = crate::renderer::gpu_backend::admission::admit(
                &scene,
                &[],
                crate::optics::raytracer::surface::SurfaceScene::IDEAL,
                None,
            )
            .expect("valid scene");
            let params = chunk_transport_params(&scene, 0, admitted.bounce_budget, 0, 64, 0);
            assert_eq!(params.max_bounces, expected, "asked for {asked}");
        }
    }
}
