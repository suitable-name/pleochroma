//! The one-workgroup test dispatch of a kernel, which the web worker's staged `GpuCompile` uses.

use crate::{
    geometry::GpuFacetPlane,
    renderer::{
        buffers::{EwParams, GpuCameraParams, GpuGemMaterial, GpuTransportParams},
        gpu::{
            compute,
            context::{GpuFailure, classify_uncaptured},
            event_wavefront::{
                EwError,
                chunk::{ChunkRayBuffers, SceneBuffers, bind_kernel, scene_binding_bytes},
                kernels::EwKernel,
            },
            frame::material_class,
        },
    },
};

use super::EventWavefrontRenderer;

/// The uniform of the test dispatch: zero but for the sky axis, which no uniform leaves zero.
fn dummy_transport_params() -> GpuTransportParams {
    let mut params: GpuTransportParams = bytemuck::Zeroable::zeroed();
    params.sky_axis = GpuTransportParams::TABLE_UP_SKY_AXIS;
    params
}

impl EventWavefrontRenderer {
    /// The bounce-round passes recorded over the current chunk buffers as `(direct, indirect)`:
    /// over every ray slot, and over the workgroup count of the kernel's flag record (tests
    /// only; `(0, 0)` while no chunk buffers exist).
    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(in crate::renderer::gpu::event_wavefront) fn round_passes(&self) -> (u32, u32) {
        use std::sync::atomic::Ordering::Relaxed;
        self.chunk_buffers.as_ref().map_or((0, 0), |buffers| {
            (
                buffers.passes.direct.load(Relaxed),
                buffers.passes.indirect.load(Relaxed),
            )
        })
    }

    /// The three workgroup counts of every dispatch slot of the current chunk buffers, in tag
    /// order, as the last bounce round left them (tests only).
    ///
    /// # Panics
    ///
    /// Panics when no chunk buffers exist.
    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(in crate::renderer::gpu::event_wavefront) fn dispatch_slots(&self) -> Vec<u32> {
        let buffers = self
            .chunk_buffers
            .as_ref()
            .expect("a pass leaves its chunk buffers");
        self.ctx
            .checked_readback(
                &buffers.dispatch_args,
                EwKernel::FLAG_RECORDS * 3,
                "dispatch_slots",
            )
            .expect("the dispatch slots read back")
    }

    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(in crate::renderer::gpu::event_wavefront) fn observed_round_schedule(
        &self,
    ) -> (u32, u32, u32) {
        use std::sync::atomic::Ordering::Relaxed;
        self.chunk_buffers.as_ref().map_or((0, 0, 0), |buffers| {
            (
                buffers.passes.rounds.load(Relaxed),
                buffers.passes.finalizers.load(Relaxed),
                buffers.passes.finalizer_bounce.load(Relaxed),
            )
        })
    }

    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(in crate::renderer::gpu::event_wavefront) fn census_survivors(&self) -> u32 {
        self.chunk_buffers.as_ref().map_or(0, |buffers| {
            buffers
                .passes
                .census_survivors
                .load(std::sync::atomic::Ordering::Relaxed)
        })
    }

    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(in crate::renderer::gpu::event_wavefront) fn poison_retired_facets(&self, live: usize) {
        let scene = self
            .scene_buffers
            .as_ref()
            .expect("a previous scene uploaded");
        assert!(
            live < scene.planes_capacity,
            "test requires retired capacity"
        );
        let poison = GpuFacetPlane {
            normal: [1.0, 0.0, 0.0],
            d: -10.0,
        };
        let planes = vec![poison; scene.planes_capacity - live];
        self.ctx.queue.write_buffer(
            &scene.planes,
            live as u64 * size_of::<GpuFacetPlane>() as u64,
            bytemuck::cast_slice(&planes),
        );
    }

    /// Prepares a validated kernel and submits its single-workgroup driver probe.
    ///
    /// # Errors
    ///
    /// Reports preparation, dispatch, or device failure.
    pub async fn test_dispatch_kernel(
        &mut self,
        kernel: EwKernel,
        class: u32,
    ) -> Result<(), EwError> {
        self.ensure_pipeline_async(kernel, class).await?;
        self.test_dispatch_prepared_kernel(kernel, class).await
    }

    /// Submits one workgroup with no rays, then returns an owned future for the error scopes.
    /// The caller can await queue completion and bound scope resolution independently.
    ///
    /// # Errors
    ///
    /// The returned future resolves to [`EwError::Declined`] when the kernel was not prepared, and
    /// to the submission or device failure the error scopes report.
    pub fn test_dispatch_prepared_kernel(
        &mut self,
        kernel: EwKernel,
        class: u32,
    ) -> impl Future<Output = Result<(), EwError>> + use<> {
        let class = self.supported_class(class);
        let failures = std::sync::Arc::clone(&self.ctx.failures);
        let internal = self
            .ctx
            .device
            .push_error_scope(wgpu::ErrorFilter::Internal);
        let memory = self
            .ctx
            .device
            .push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let validation = self
            .ctx
            .device
            .push_error_scope(wgpu::ErrorFilter::Validation);
        let submitted = if self.pipelines.contains(kernel, class) {
            self.submit_test_dispatch(kernel, class)
        } else {
            Err(EwError::Declined(format!(
                "kernel {kernel:?} class {class} was not prepared"
            )))
        };
        let invalid = validation.pop();
        let exhausted = memory.pop();
        let driver_error = internal.pop();
        async move {
            let invalid = invalid.await;
            let exhausted = exhausted.await;
            if let Some(error) = driver_error.await {
                failures.record(classify_uncaptured(&error), false);
            }
            if let Some(failure) = failures
                .take_decline()
                .or_else(|| exhausted.or(invalid).as_ref().map(classify_uncaptured))
            {
                return Err(match failure {
                    GpuFailure::Declined(detail) => EwError::Declined(detail),
                    GpuFailure::Lost(detail) => EwError::DeviceLost(detail),
                });
            }
            submitted
        }
    }

    fn submit_test_dispatch(&mut self, kernel: EwKernel, class: u32) -> Result<(), EwError> {
        let dummy_camera: GpuCameraParams = bytemuck::Zeroable::zeroed();
        let dummy_params = dummy_transport_params();
        let dummy_material: GpuGemMaterial = bytemuck::Zeroable::zeroed();
        let dummy_planes: [GpuFacetPlane; 1] = [bytemuck::Zeroable::zeroed()];
        let dummy_finishes = [0u32];

        if self.scene_buffers.is_none() {
            self.scene_buffers = Some(SceneBuffers::new(
                &self.ctx,
                &dummy_camera,
                &dummy_params,
                &dummy_material,
                &dummy_planes,
                &dummy_finishes,
                crate::optics::raytracer::LightingPreset::LightTent.studio(1.0, 0.0, 0.0),
            )?);
        }

        // A table kernel reaches the table binding: the dummy scene holds a disabled buffer.
        if material_class::uses_optics_tables(class)
            && let Some(ref mut sb) = self.scene_buffers
        {
            sb.optics_tables.ensure_disabled(&self.ctx.device);
        }

        if self.chunk_buffers.is_none() {
            self.chunk_buffers = Some(ChunkRayBuffers::new(&self.ctx.device, 1, 64));
        }

        let chunk_buffers = self
            .chunk_buffers
            .as_mut()
            .expect("chunk buffers initialized");
        let ew_params = EwParams {
            chunk_rays: 0,
            bounce: 0,
            finalize_all: 1,
            has_scatter: 0,
            pad0: 0,
            pad1: 0,
            pad2: 0,
            pad3: 0,
        };
        self.ctx
            .queue
            .write_buffer(&chunk_buffers.ew_params, 0, bytemuck::bytes_of(&ew_params));

        let pipeline = self.pipelines.get(kernel, class)?;

        let scene_buffers = self
            .scene_buffers
            .as_ref()
            .expect("scene buffers initialized");
        let sizes = scene_binding_bytes(scene_buffers.planes_len);

        let bg = bind_kernel(
            &self.ctx.device,
            pipeline,
            kernel,
            scene_buffers,
            chunk_buffers,
            sizes,
            class,
        );

        let mut encoder = self
            .ctx
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("ew test dispatch"),
            });
        {
            let mut compute_pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("ew test compute pass"),
                timestamp_writes: None,
            });
            compute_pass.set_pipeline(pipeline);
            compute_pass.set_bind_group(0, &bg, &[]);
            compute_pass.dispatch_workgroups(1, 1, 1);
        }
        compute::submit_detached(&self.ctx.queue, Some(encoder.finish()))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::dummy_transport_params;

    /// The test dispatch's uniform holds the table's zenith at offset 128 and nothing
    /// else. Fails if the zeroed uniform is uploaded with a zero axis.
    #[test]
    fn the_test_dispatch_uniform_holds_the_table_zenith() {
        let params = dummy_transport_params();
        let bytes = bytemuck::bytes_of(&params);
        assert!(bytes[..128].iter().all(|&byte| byte == 0));
        assert_eq!(
            &bytes[128..144],
            bytemuck::bytes_of(&[0.0_f32, 1.0, 0.0, 0.0])
        );
    }
}
