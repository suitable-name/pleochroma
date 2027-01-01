//! Acquisition for the small kernel. Never requests megakernel/wavefront limits.
use crate::{
    diag::{self, Engine, PrepareStep},
    renderer::gpu::{
        GpuAcquireError, GpuContext,
        context::{note_call_done, request_adapter_logged, request_device_logged, start_failed},
    },
};
use std::sync::Arc;

/// The largest storage binding and buffer the device asks for: 1 GiB holds an 8192 x 8192 HDR
/// map at 16 bytes a texel.
const REQUESTED_STORAGE_BYTES: u64 = 1 << 30;

/// The limits the kernel's device asks for, given what the adapter offers.
///
/// The environment map is one storage binding, so the downlevel 128 MiB would decline every HDR
/// map above 4096 x 2048. The binding and the buffer limits are the adapter's own, up to
/// [`REQUESTED_STORAGE_BYTES`] and never below the downlevel baseline; the binding never exceeds
/// the buffer behind it.
fn requested_limits(available: &wgpu::Limits) -> wgpu::Limits {
    let baseline = wgpu::Limits::downlevel_defaults().using_resolution(available.clone());
    let max_buffer_size = available
        .max_buffer_size
        .min(REQUESTED_STORAGE_BYTES)
        .max(baseline.max_buffer_size);
    let max_storage_buffer_binding_size = available
        .max_storage_buffer_binding_size
        .clamp(baseline.max_storage_buffer_binding_size, max_buffer_size);
    wgpu::Limits {
        max_storage_buffers_per_shader_stage: super::STORAGE_BUFFERS,
        max_buffers_and_acceleration_structures_per_shader_stage: super::TOTAL_BINDINGS,
        max_buffer_size,
        max_storage_buffer_binding_size,
        ..baseline
    }
}

/// Request an adapter and a device limited to the four-storage-buffer kernel.
///
/// # Errors
///
/// Returns [`GpuAcquireError`] when no adapter is available, the adapter lacks
/// four storage and seven total buffer bindings, or device creation fails.
pub(in crate::renderer::gpu) async fn acquire() -> Result<GpuContext, GpuAcquireError> {
    let engine = Engine::RayTraced;
    // One thread at a time creates an instance, an adapter and a device (`gpu::lifecycle`).
    #[cfg(not(target_arch = "wasm32"))]
    let turn = crate::renderer::gpu::lifecycle::enter();
    diag::set_prepare(engine, PrepareStep::StartingGpu, 0, 0);
    let began = diag::process_ms();
    let instance = wgpu::Instance::new(crate::renderer::gpu::instance_descriptor());
    note_call_done(engine, "Instance::new", began);
    let adapter = request_adapter_logged(&instance, engine).await?;
    let available = adapter.limits();
    if !super::limits_admit(&available) {
        return Err(start_failed(
            engine,
            "limits",
            GpuAcquireError::RequestDevice(
                "Ray-Traced requires four storage and seven total buffer bindings".into(),
            ),
        ));
    }
    let limits = requested_limits(&available);
    let (device, queue) = request_device_logged(
        &adapter,
        engine,
        &wgpu::DeviceDescriptor {
            label: Some("pleochroma Ray-Traced four-storage-buffer device"),
            required_limits: limits,
            required_features: adapter.features() & wgpu::Features::PIPELINE_CACHE,
            ..Default::default()
        },
    )
    .await?;
    let failures = crate::renderer::gpu::context::install_failure_handlers(&device);
    // The turn ends before the teardown fields exist: dropping them takes the turn again.
    #[cfg(not(target_arch = "wasm32"))]
    let (teardown_begin, teardown_end) = {
        drop(turn);
        crate::renderer::gpu::lifecycle::teardown_pair()
    };
    diag::clear_prepare(engine);
    let cie_tables = crate::renderer::gpu::cie_tables::upload_cie_tables(&device);
    Ok(GpuContext {
        #[cfg(not(target_arch = "wasm32"))]
        _teardown_begin: teardown_begin,
        instance,
        adapter,
        device,
        queue,
        failures,
        hdr_env_cache: Arc::default(),
        cie_tables,
        #[cfg(not(target_arch = "wasm32"))]
        _teardown_end: teardown_end,
    })
}

#[cfg(test)]
mod tests {
    use super::{REQUESTED_STORAGE_BYTES, requested_limits};

    fn adapter(binding: u64, buffer: u64) -> wgpu::Limits {
        wgpu::Limits {
            max_storage_buffer_binding_size: binding,
            max_buffer_size: buffer,
            ..wgpu::Limits::default()
        }
    }

    /// The device asks for the adapter's storage binding and buffer sizes, so an HDR map
    /// above 4096 x 2048 (128 MiB) is not declined on a device that can bind it.
    #[test]
    fn the_device_requests_the_adapters_storage_binding_beyond_the_downlevel_128_mib() {
        let downlevel = wgpu::Limits::downlevel_defaults();
        let limits = requested_limits(&adapter(2_147_483_644, 4_294_967_296));
        assert!(limits.max_storage_buffer_binding_size > downlevel.max_storage_buffer_binding_size);
        assert_eq!(limits.max_buffer_size, REQUESTED_STORAGE_BYTES);
        assert_eq!(
            limits.max_storage_buffer_binding_size,
            REQUESTED_STORAGE_BYTES
        );
        // An 8192 x 4096 map at 16 bytes a texel (512 MiB) fits the binding.
        assert!(limits.max_storage_buffer_binding_size >= 8192 * 4096 * 16);
    }

    /// Never below the downlevel baseline, the binding never above its buffer, and the
    /// kernel's own binding counts stay.
    #[test]
    fn the_requested_limits_stay_between_the_downlevel_baseline_and_the_adapter() {
        let downlevel = wgpu::Limits::downlevel_defaults();
        let small = requested_limits(&adapter(1024, 2048));
        assert_eq!(
            small.max_storage_buffer_binding_size,
            downlevel.max_storage_buffer_binding_size
        );
        assert_eq!(small.max_buffer_size, downlevel.max_buffer_size);
        let odd = requested_limits(&adapter(u64::MAX, 1 << 29));
        assert_eq!(odd.max_buffer_size, 1 << 29);
        assert_eq!(odd.max_storage_buffer_binding_size, 1 << 29);
        assert_eq!(
            odd.max_storage_buffers_per_shader_stage,
            super::super::STORAGE_BUFFERS
        );
    }
}
