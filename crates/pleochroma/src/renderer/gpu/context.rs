//! Adapter/device acquisition for `pleochroma`'s `gpu`-feature compute infrastructure.

use crate::diag::{self, Engine, PrepareStep};
use std::{fmt, sync::Arc};

mod failure;

#[cfg(test)]
pub(crate) use failure::DECLINED_PREFIX;
pub(in crate::renderer) use failure::GpuFailure;
pub(crate) use failure::OUT_OF_MEMORY_TAG;
pub(in crate::renderer::gpu) use failure::{
    FailureTracker, classify_uncaptured, install_failure_handlers, note_call_done,
    request_adapter_logged, request_device_logged, start_failed,
};

/// The one `wgpu::InstanceDescriptor` every native acquisition path uses.
///
/// Desktop targets get `Backends::PRIMARY` (Vulkan, Metal) rather than `wgpu`'s default
/// `Backends::all()`. GL is excluded because wgpu-hal `unwrap`s inside the GL context
/// teardown, on whichever thread drops the last reference, so no probe can make it safe. GL
/// would add almost nothing: Windows has DX12 (and WARP), macOS has Metal, and on old Linux
/// hardware without a Vulkan driver or lavapipe the CPU tracer renders. Android keeps GLES and
/// wasm32 its browser backends. `WGPU_BACKEND=gl` is the explicit, at-your-own-risk opt-in.
pub(in crate::renderer::gpu) fn instance_descriptor() -> wgpu::InstanceDescriptor {
    // Backends are only narrowed on desktop targets.
    #[cfg(not(any(target_os = "android", target_arch = "wasm32")))]
    let descriptor = {
        let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
        descriptor.backends = wgpu::Backends::PRIMARY;
        descriptor
    };
    #[cfg(any(target_os = "android", target_arch = "wasm32"))]
    let descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
    descriptor.with_env()
}

/// Why [`GpuContext::acquire`] could not obtain a usable GPU.
///
/// Both variants carry the underlying `wgpu` error's `Debug` output as a `String`
/// (avoids exposing the raw error type in this crate's public API), so callers can
/// report a diagnostic and exit nonzero without panicking.
#[derive(Debug, Clone)]
pub enum GpuAcquireError {
    /// No backend/driver on this system produced an adapter at all.
    NoAdapter(String),
    /// An adapter was found but creating a logical device from it failed.
    RequestDevice(String),
}

impl fmt::Display for GpuAcquireError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoAdapter(msg) => write!(
                f,
                "no wgpu adapter is available on this system (the backends tried depend on the \
                 platform and on WGPU_BACKEND; desktop builds try Vulkan, DX12 and Metal, and \
                 WGPU_BACKEND=gl tries OpenGL at your own risk): {msg}"
            ),
            Self::RequestDevice(msg) => write!(f, "failed to acquire a wgpu device: {msg}"),
        }
    }
}

impl std::error::Error for GpuAcquireError {}

/// Storage buffers the transport megakernel (`transport_main`) binds in one stage.
///
/// Bindings 2-10 and 12-13 of `transport_bounce.wgsl`. Must track that binding list;
/// the layout check only sees per-binding shapes, not the count.
pub const MEGAKERNEL_STORAGE_BUFFERS: u32 = 11;

/// Storage buffers the wavefront `wavefront_bounce` kernel binds in one stage.
///
/// Counted in `wavefront_transport.wgsl`, `wf_params` among them: a storage buffer, because the
/// device advances it between the rounds of a chunk.
pub const WAVEFRONT_STORAGE_BUFFERS: u32 = 28;

/// Total uniform + storage buffer bindings `wavefront_bounce`'s auto-derived pipeline
/// layout reaches in one stage (`wavefront_transport.wgsl`).
///
/// The scene bindings 1-15 (`params` through `wf_params`; `camera`, binding 0, is read by ray
/// generation only, see `wavefront_bounce_bind_group` in `frame/bind_groups.rs`), the 14 per-ray
/// `SoA` arrays (16-29), `ray_pending_light_mis_dir` (34, the light-MIS interior-direction
/// hand-off), `ray_nee_xyz` (35, the running Henyey-Greenstein scattering-point NEE total) and
/// the CIE tables uniform buffer (220): 32 in all. This is not [`WAVEFRONT_STORAGE_BUFFERS`]: `wgpu` counts uniform and storage
/// bindings alike against `max_buffers_and_acceleration_structures_per_shader_stage`, and under
/// the WebGPU baseline the implicit layout derivation fails with "Too many bindings" instead of
/// declining. [`GpuContext::acquire_async`] requests this many (clamped), and
/// [`super::frame::GpuFrameRenderer::set_pipeline_kind`] checks the device granted them before
/// switching to [`super::frame::GpuPipelineKind::Wavefront`].
pub const WAVEFRONT_BOUNCE_TOTAL_BUFFERS: u32 = 32;

/// Upper bound on the per-stage storage-buffer limit requested from an adapter.
const MAX_REQUESTED_STORAGE_BUFFERS_PER_STAGE: u32 = 32;

/// Upper bound on the per-stage combined buffer limit requested from an adapter (see
/// [`WAVEFRONT_BOUNCE_TOTAL_BUFFERS`]), with a little headroom over that count.
const MAX_REQUESTED_BUFFERS_AND_ACCEL_PER_STAGE: u32 = 40;

/// Whether [`GpuContext::acquire_async`] asks for the adapter's own storage-binding and buffer
/// size limits instead of the WebGPU baseline (128 MiB binding, 256 MiB buffer).
///
/// The baseline would move any HDR map above about 8.4 M texels (16 bytes each) to the CPU. The renderer's chunk sizing reads the device's real
/// limit (`cap_byte_budget_for_wavefront`, `chunk_pixels_for`), so a larger binding only widens
/// chunks that the byte budget still bounds.
const LIFT_STORAGE_BINDING_LIMIT: bool = true;

/// The `max_storage_buffer_binding_size` and `max_buffer_size` to request from an adapter.
///
/// With `lift` off these are the baseline defaults. With it on they are the adapter's own
/// limits, never below the baseline, and the binding limit never above the buffer limit (a
/// binding cannot be larger than the buffer behind it). The buffer limit is raised with it
/// because a storage binding that large needs a buffer that large.
fn requested_buffer_sizes(adapter: &wgpu::Limits, lift: bool) -> (u64, u64) {
    let baseline = wgpu::Limits::default();
    if !lift {
        return (
            baseline.max_storage_buffer_binding_size,
            baseline.max_buffer_size,
        );
    }
    let buffer = adapter.max_buffer_size.max(baseline.max_buffer_size);
    let binding = adapter
        .max_storage_buffer_binding_size
        .clamp(baseline.max_storage_buffer_binding_size, buffer);
    (binding, buffer)
}

/// A live `wgpu` adapter/device/queue, acquired once and reused by every self-test.
#[derive(Clone)]
pub struct GpuContext {
    /// Declared first, so it drops first: the last clone takes the lifecycle turn here and
    /// holds it while the handles below drop (`gpu::lifecycle`).
    #[cfg(not(target_arch = "wasm32"))]
    pub(in crate::renderer::gpu) _teardown_begin: super::lifecycle::TeardownBegin,
    /// wgpu instance.
    pub instance: wgpu::Instance,
    /// Selected adapter.
    pub adapter: wgpu::Adapter,
    /// Logical device.
    pub device: wgpu::Device,
    /// Submission queue.
    pub queue: wgpu::Queue,
    /// Failure state shared by this context's clones and device callbacks.
    pub(in crate::renderer::gpu) failures: Arc<FailureTracker>,
    /// The HDR environment uploaded for this device, shared by the megakernel passes and by
    /// every clone of the context (see `gpu::hdr_env_cache`).
    pub(crate) hdr_env_cache: Arc<super::hdr_env_cache::HdrEnvCache>,
    /// The CIE observer and D65 tables of this device, the uniform buffer every pipeline that
    /// reaches `cie_1931_cmf` or `d65_relative_spectral_power` binds at
    /// [`super::cie_tables::CIE_TABLES_BINDING`].
    pub(crate) cie_tables: wgpu::Buffer,
    /// Declared last, so it drops last: gives back the turn `_teardown_begin` took.
    #[cfg(not(target_arch = "wasm32"))]
    pub(in crate::renderer::gpu) _teardown_end: super::lifecycle::TeardownEnd,
}

impl GpuContext {
    /// The first recorded GPU failure and any subsequent device-loss diagnostic.
    #[must_use]
    pub fn failure(&self) -> Option<String> {
        self.failures.failure().map(GpuFailure::into_text)
    }

    /// Registers a one-time application notification for this device's loss, alongside the
    /// context's own diagnostic. If the device is already lost, invokes it immediately.
    pub fn on_device_lost(
        &self,
        listener: impl FnOnce(&wgpu::DeviceLostReason, &str) + Send + 'static,
    ) {
        self.failures.on_device_lost(listener);
    }

    /// Observes the recorded failure and acknowledges that generation if it is recoverable.
    pub(in crate::renderer) fn take_declined_failure(&self) -> Option<GpuFailure> {
        self.failures.take_decline()
    }

    #[cfg(test)]
    pub(crate) fn record_test_failure(&self, detail: String) {
        self.failures.record_test(detail);
    }

    /// [`FailureTracker::root_cause`] of this device.
    pub(in crate::renderer::gpu) fn root_cause(&self, symptom: Option<&str>) -> Option<GpuFailure> {
        self.failures.root_cause(symptom)
    }

    /// [`FailureTracker::classify_failed_operation`] of this device.
    pub(in crate::renderer::gpu) fn classify_failed_operation(&self, symptom: &str) -> GpuFailure {
        self.failures.classify_failed_operation(symptom)
    }

    /// Fails, naming `check`, when the device has recorded a failure.
    ///
    /// [`Self::acquire_async`] replaces wgpu's panic on a rejected dispatch with a sticky flag, so
    /// a self-test whose pass rule compares two GPU outputs sees zeros on both sides after a
    /// validation error or an out-of-memory. Each such check ends with this call.
    ///
    /// # Errors
    ///
    /// The text names `check` and the failure when [`Self::failure`] is `Some`.
    #[cfg(any(test, feature = "gpu-self-test"))]
    pub(crate) fn check_no_failure(&self, check: &str) -> super::self_check_error::SelfCheck<()> {
        self.failure().map_or(Ok(()), |failure| {
            Err(super::self_check_error::SelfCheckError::new(format!(
                "{check}: the GPU recorded a failure, so its output is not a measurement: {failure}"
            )))
        })
    }

    /// Records an out-of-memory error with the text `detail` the way the device's uncaptured-error
    /// handler records one: the same failure text and the same flag, and only the first failure
    /// keeps its text. Test seam of the frame engines' out-of-memory decline.
    #[cfg(test)]
    pub(crate) fn record_out_of_memory(&self, detail: &str) {
        self.record_test_failure(format!("{DECLINED_PREFIX}{OUT_OF_MEMORY_TAG}{detail}"));
    }

    /// [`super::compute::readback`] of `count` `T`s from `source`, then a check of
    /// [`Self::failure`] for `check`: the readback of a self-test that compares an output with a
    /// CPU value or another run, so a rejected dispatch (an untouched, zeroed buffer) never reads
    /// as a result.
    ///
    /// # Errors
    ///
    /// The text names `check` and the cause: a readback that did not finish, or a failure the
    /// device recorded.
    #[cfg(all(any(test, feature = "gpu-self-test"), not(target_arch = "wasm32")))]
    pub(crate) fn checked_readback<T: bytemuck::Pod>(
        &self,
        source: &wgpu::Buffer,
        count: usize,
        check: &str,
    ) -> Result<Vec<T>, super::self_check_error::SelfCheckError> {
        use super::self_check_error::SelfCheckError;
        let out = super::compute::readback(&self.device, &self.queue, source, count).map_err(
            |error| {
                SelfCheckError::new(format!(
                    "{check}: the readback of {count} values failed: {error}"
                ))
            },
        )?;
        if let Some(failure) = self.failure() {
            return Err(SelfCheckError::new(format!(
                "{check}: the GPU recorded a failure, so its output is not a measurement: {failure}"
            )));
        }
        Ok(out)
    }

    /// Synchronously acquires a `wgpu` adapter/device/queue via [`pollster::block_on`].
    ///
    /// Prefers a high-performance adapter but accepts whatever the system offers (no
    /// discrete-GPU requirement).
    ///
    /// # Errors
    ///
    /// [`GpuAcquireError::NoAdapter`] if no backend/driver can produce an adapter, or
    /// [`GpuAcquireError::RequestDevice`] if device creation failed. Callers MUST treat
    /// either as a clean, diagnosable condition to report and exit on -- never panic or
    /// `unwrap`, since "no GPU here" is expected on some machines, not a bug.
    ///
    /// Every acquisition, and the teardown of a context's last clone, takes the process-wide
    /// lifecycle turn (`gpu::lifecycle`): no two threads are inside instance or device creation
    /// or destruction at once, since concurrent calls deadlock in the driver. A test build adds
    /// the watchdog through `gpu::test_support::acquire_serialised`.
    pub fn acquire() -> Result<Self, GpuAcquireError> {
        #[cfg(all(test, not(target_arch = "wasm32")))]
        {
            super::test_support::acquire_serialised()
        }
        #[cfg(not(all(test, not(target_arch = "wasm32"))))]
        {
            pollster::block_on(Self::acquire_async())
        }
    }

    /// Asynchronously acquires a `wgpu` adapter/device/queue.
    ///
    /// # Errors
    ///
    /// [`GpuAcquireError::NoAdapter`] if no backend/driver can produce an adapter, or
    /// [`GpuAcquireError::RequestDevice`] if device creation failed.
    ///
    /// On native targets the lifecycle turn (a blocking gate) is held across the awaited
    /// `request_adapter` and `request_device` futures, so those wgpu futures must stay ready at
    /// the first poll there; one that yields on a single-threaded executor would block a second
    /// acquisition in the gate and never resume. The native futures are ready (pinned by the
    /// test `the_native_adapter_and_device_requests_are_ready_at_the_first_poll`).
    //
    // `pub`: the web GPU app (`pleochroma-web-gpu`) and the wasm32-only
    // `GpuFrameRenderer::new_async` await this directly instead of `pollster::block_on` (which
    // parks the OS thread, unavailable on wasm32).
    pub async fn acquire_async() -> Result<Self, GpuAcquireError> {
        let engine = Engine::PathTraced;
        // One thread at a time creates an instance, an adapter and a device; the handles of a
        // failed attempt drop inside the same turn (`lifecycle`).
        #[cfg(not(target_arch = "wasm32"))]
        let turn = super::lifecycle::enter();
        diag::set_prepare(engine, PrepareStep::StartingGpu, 0, 0);
        let began = diag::process_ms();
        let instance = wgpu::Instance::new(instance_descriptor());
        note_call_done(engine, "Instance::new", began);

        let adapter = request_adapter_logged(&instance, engine).await?;
        let (device, queue) = request_device_logged(
            &adapter,
            engine,
            &wgpu::DeviceDescriptor {
                label: Some("pleochroma gpu-feature compute device"),
                // Requested only where the adapter offers it (an empty set elsewhere), so
                // `compute::create_pipeline_cache` returns a cache on Vulkan and `None`
                // on every other backend.
                required_features: adapter.features() & wgpu::Features::PIPELINE_CACHE,
                required_limits: requested_limits(&adapter.limits()),
                ..Default::default()
            },
        )
        .await?;
        let failures = install_failure_handlers(&device);

        // The turn ends before the teardown fields exist: dropping them takes the turn again.
        #[cfg(not(target_arch = "wasm32"))]
        let (teardown_begin, teardown_end) = {
            drop(turn);
            super::lifecycle::teardown_pair()
        };
        diag::clear_prepare(engine);
        let cie_tables = super::cie_tables::upload_cie_tables(&device);
        Ok(Self {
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
}

/// The device limits [`GpuContext::acquire_async`] requests from an adapter.
///
/// wgpu's default limits are the WebGPU baseline, where a compute stage may bind only 8 storage
/// buffers. The transport megakernel binds `MEGAKERNEL_STORAGE_BUFFERS` and the wavefront
/// kernels more, so ask for whatever the adapter really offers (bounded, so a huge Vulkan
/// figure does not become a device requirement) and let `GpuFrameRenderer::new` decline cleanly
/// when even that is not enough.
fn requested_limits(adapter_limits: &wgpu::Limits) -> wgpu::Limits {
    let (max_storage_buffer_binding_size, max_buffer_size) =
        requested_buffer_sizes(adapter_limits, LIFT_STORAGE_BINDING_LIMIT);
    wgpu::Limits {
        max_storage_buffer_binding_size,
        max_buffer_size,
        max_storage_buffers_per_shader_stage: adapter_limits
            .max_storage_buffers_per_shader_stage
            .clamp(
                wgpu::Limits::default().max_storage_buffers_per_shader_stage,
                MAX_REQUESTED_STORAGE_BUFFERS_PER_STAGE,
            ),
        // Separate from `max_storage_buffers_per_shader_stage`: the wavefront pipeline's
        // implicit layout needs this one raised too (see `WAVEFRONT_BOUNCE_TOTAL_BUFFERS`).
        max_buffers_and_acceleration_structures_per_shader_stage: adapter_limits
            .max_buffers_and_acceleration_structures_per_shader_stage
            .clamp(
                wgpu::Limits::default().max_buffers_and_acceleration_structures_per_shader_stage,
                MAX_REQUESTED_BUFFERS_AND_ACCEL_PER_STAGE,
            ),
        ..Default::default()
    }
}

/// Whether the lifecycle turn stayed taken for the whole `wait`.
///
/// A hung acquisition holds the turn, so a later start that waits this long reports it instead of
/// hanging too. It does not take the turn.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn lifecycle_busy_for(wait: std::time::Duration) -> bool {
    super::lifecycle::busy_for(wait)
}

#[cfg(test)]
mod tests {
    use super::{GpuAcquireError, requested_buffer_sizes};

    fn adapter_with(binding: u64, buffer: u64) -> wgpu::Limits {
        wgpu::Limits {
            max_storage_buffer_binding_size: binding,
            max_buffer_size: buffer,
            ..wgpu::Limits::default()
        }
    }

    /// `acquire_async` holds the lifecycle turn across the adapter and device requests,
    /// so on native they must be ready at the first poll: polled once with a no-op waker, each
    /// returns `Ready` (an error result counts, a missing adapter skips the device half).
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn the_native_adapter_and_device_requests_are_ready_at_the_first_poll() {
        use super::{request_adapter_logged, request_device_logged};
        use crate::diag::Engine;
        use std::task::{Context, Poll, Waker};

        let _turn = crate::renderer::gpu::lifecycle::enter();
        let instance = wgpu::Instance::new(super::instance_descriptor());
        let mut cx = Context::from_waker(Waker::noop());
        let mut adapter_request =
            std::pin::pin!(request_adapter_logged(&instance, Engine::PathTraced));
        let Poll::Ready(adapter) = adapter_request.as_mut().poll(&mut cx) else {
            panic!("request_adapter was pending at the first poll");
        };
        let Some(adapter) = crate::renderer::gpu::test_support::or_skip(
            "the_native_adapter_and_device_requests_are_ready_at_the_first_poll",
            adapter,
        ) else {
            return;
        };
        let descriptor = wgpu::DeviceDescriptor::default();
        let mut device_request = std::pin::pin!(request_device_logged(
            &adapter,
            Engine::PathTraced,
            &descriptor
        ));
        assert!(
            matches!(device_request.as_mut().poll(&mut cx), Poll::Ready(_)),
            "request_device was pending at the first poll"
        );
    }

    /// The `NoAdapter` text does not claim one fixed backend list: the backends depend on
    /// the platform and on `WGPU_BACKEND`.
    #[test]
    fn the_no_adapter_text_does_not_claim_a_fixed_backend_list() {
        let text = GpuAcquireError::NoAdapter("none".to_owned()).to_string();
        assert!(text.contains("WGPU_BACKEND"), "{text}");
        assert!(text.contains("depend on the platform"), "{text}");
        assert!(!text.contains("backends tried: Vulkan"), "{text}");
    }

    /// A Chrome-like adapter (2 GiB binding, 4 GiB buffer) gets both lifted; with the lift off
    /// the baseline is requested whatever the adapter offers.
    #[test]
    fn the_adapters_own_binding_and_buffer_limits_are_requested_when_lifted() {
        let baseline = wgpu::Limits::default();
        let chrome = adapter_with(2_147_483_644, 4_294_967_296);
        assert_eq!(
            requested_buffer_sizes(&chrome, true),
            (2_147_483_644, 4_294_967_296)
        );
        assert_eq!(
            requested_buffer_sizes(&chrome, false),
            (
                baseline.max_storage_buffer_binding_size,
                baseline.max_buffer_size
            )
        );
    }

    /// Never below the baseline, and the binding never above the buffer behind it.
    #[test]
    fn the_lifted_request_stays_between_the_baseline_and_the_buffer_limit() {
        let baseline = wgpu::Limits::default();
        let small = adapter_with(1024, 2048);
        assert_eq!(
            requested_buffer_sizes(&small, true),
            (
                baseline.max_storage_buffer_binding_size,
                baseline.max_buffer_size
            )
        );
        let odd = adapter_with(u64::MAX, 1 << 30);
        assert_eq!(requested_buffer_sizes(&odd, true), (1 << 30, 1 << 30));
    }

    /// Desktop targets never create a GL instance unless `WGPU_BACKEND` asks for one: the GL
    /// teardown in the wgpu-hal this build locks can abort the process (see
    /// [`instance_descriptor`]).
    #[cfg(not(any(target_os = "android", target_arch = "wasm32")))]
    #[test]
    fn instance_descriptor_excludes_gl_on_desktop() {
        if std::env::var_os("WGPU_BACKEND").is_some() {
            return;
        }
        let descriptor = super::instance_descriptor();
        assert!(!descriptor.backends.contains(wgpu::Backends::GL));
        assert!(descriptor.backends.contains(wgpu::Backends::PRIMARY));
    }

    /// The no-adapter message names the backends tried and the GL opt-in.
    #[test]
    fn the_no_adapter_message_names_the_backends_and_the_opt_in() {
        let text = GpuAcquireError::NoAdapter("none".to_owned()).to_string();
        assert!(text.contains("Vulkan, DX12"), "{text}");
        assert!(text.contains("WGPU_BACKEND=gl"), "{text}");
    }
}
