//! Event wavefront GPU compute renderer.
//!
//! Provides [`EventWavefrontRenderer`], a discrete, per-event compute wavefront renderer
//! designed for WebGPU budget constraints and low-memory architectures.

pub mod accumulate;
pub mod chunk;
pub mod clock;
pub mod compare;
mod diagnostics;
pub mod kernels;
pub mod pipelines;
pub mod readback;

#[cfg(all(test, not(target_arch = "wasm32")))]
mod chunk_fault_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod decline_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod frame_size_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod hdr_rotation_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod kernel_set_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod live_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod map_probe_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod round_pass_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod sky_axis_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod small_scene_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod tool_tests;

pub use accumulate::{
    BYTES_PER_RAY, CHUNK_BUDGET_BYTES, EventExecution, EventWavefrontRenderer, LivePassRequest,
    MIN_CHUNK_TUPLES, TARGET_CHUNK_MS, chunk_pixels_for, next_chunk_pixels,
};
pub use kernels::{EwKernel, KERNEL_SET_HASH, kernel_mask, needed_arms, needed_kernels};
pub use pipelines::EwPipelines;

impl EventWavefrontRenderer {
    /// The device this renderer runs on, so that a caller can record or check where its
    /// passes really ran.
    #[must_use]
    pub const fn context(&self) -> &crate::renderer::gpu::GpuContext {
        &self.ctx
    }
}

// Browser builds exercise the same async entry points the worker uses. The futures can be
// handed to either executor without retaining a non-Send error scope or JS timer handle.
#[cfg(target_arch = "wasm32")]
const _: () = {
    fn browser_futures_are_send(
        renderer: &mut EventWavefrontRenderer,
        request: LivePassRequest<'_, '_>,
        sum: &mut [glam::Vec3],
        half_b: &mut [glam::Vec3],
        cancel: &std::sync::atomic::AtomicBool,
    ) {
        fn is_send<T: Send>(_: T) {}
        is_send(renderer.ensure_pipeline_async(EwKernel::Generate, 0));
        is_send(renderer.test_dispatch_kernel(EwKernel::Generate, 0));
        is_send(renderer.test_dispatch_prepared_kernel(EwKernel::Generate, 0));
        is_send(renderer.accumulate_with_tools(
            request.scene,
            request.tools,
            request.sample_offset,
            request.spp,
            sum,
        ));
        is_send(renderer.accumulate_live_cancellable(request, sum, half_b, cancel));
    }
    let _ = browser_futures_are_send;
};

// Re-export buffer twins and constants from `renderer::buffers`
pub use crate::renderer::buffers::{
    ARM_FROSTED, ARM_GENERIC, ARM_TIR, ARM_UNI_ENTRY, ARM_UNI_INTERNAL, EwHit, EwParams, EwRayChan,
    EwRayCore, FLAG_HAVE_PREV_PLANE_NORMAL, FLAG_INSIDE_GEM, FLAG_IS_EXTRAORDINARY,
    FLAG_PATH_ESCAPED, PHASE_END_STEP, PHASE_NEXT, PHASE_PARK, PHASE_TERMINATE, TAG_ARM_BASE,
    TAG_DONE, TAG_EXTEND, TAG_FINALIZE, TAG_NEE_HG, TAG_SCATTER, TAG_SCATTER_ORIENTED, TAG_SPLIT,
    TAG_SURFACE, TAG_TAIL, TAG_UNI_ENTRY_FINISH, TAG_UNI_ENTRY_TRANSMIT, TAG_UNI_INTERNAL_TRANSMIT,
    TAG_ZONE_ABSORB,
};

/// Why an event-wavefront GPU frame could not be produced.
///
/// `#[non_exhaustive]`: a later cause is a new variant, so a caller outside the
/// crate keeps a fallback arm.
#[derive(Debug)]
#[non_exhaustive]
pub enum EwError {
    /// The scene's material is not GPU-supported.
    UnsupportedMaterial(String),
    /// A shared frame or GPU kernel constraint declined this request.
    SceneDeclined(crate::renderer::gpu_backend::GpuSceneDecline),
    /// The scene's environment cannot be dispatched on the GPU.
    UnsupportedEnvironment,
    /// This GPU route cannot preserve the position-dependent stone shadow or trace the tray
    /// reflection.
    TrayVariant,
    /// A buffer mapping or readback operation failed.
    BufferMapping(String),
    /// The GPU device was lost or unresponsive.
    DeviceLost(String),
    /// A chunk execution timed out.
    ChunkTimeout,
    /// A caller cancelled before the sums were published.
    Cancelled,
    /// The device refused this request (a validation error or out of memory): the device is
    /// healthy and the pass was not rendered. The caller declines the request and keeps using
    /// the renderer.
    Declined(String),
    /// A diagnostic render found nonfinite XYZ before production reduction.
    NonFiniteSample {
        /// Global, row-major pixel index.
        pixel: usize,
        /// Global sample index, including the requested sample offset.
        sample: u32,
        /// XYZ component (0 = X, 1 = Y, 2 = Z).
        component: usize,
        /// The original binary32 bits, preserving the NaN payload or infinity sign.
        bits: u32,
    },
    /// Invalid accumulator buffer size, or a chunk with more rays than one dispatch addresses
    /// (samples per pixel above `accumulate::max_rays_per_chunk`).
    InvalidBufferSize {
        /// Expected size (pixels, or the most rays one chunk holds).
        expected: usize,
        /// Actual slice length (or the requested ray count).
        actual: usize,
    },
    /// The stone has more concave tools than the kernels trace
    /// ([`GPU_MAX_TOOL_PRIMITIVES`](crate::geometry::tool::GPU_MAX_TOOL_PRIMITIVES)); the CPU
    /// tracer renders it.
    TooManyTools {
        /// Tools in the stone.
        tools: usize,
        /// The most the kernels trace.
        limit: usize,
    },
    /// An adaptive (live-tile) pass cannot run: the live pixel list does not fit one storage
    /// binding of the device, or a shader unit lost the line the live variant patches.
    LivePassUnavailable(String),
    /// A scoped creation failure rejected one kernel before the pipeline was published.
    KernelCompile {
        /// The kernel the driver rejected.
        kernel: EwKernel,
        /// The class value the kernel was built for.
        class: u32,
        /// The failure the device recorded.
        detail: String,
    },
}

impl From<crate::renderer::gpu_backend::GpuSceneDecline> for EwError {
    fn from(reason: crate::renderer::gpu_backend::GpuSceneDecline) -> Self {
        match reason {
            crate::renderer::gpu_backend::GpuSceneDecline::TooManyTools(tools) => {
                Self::TooManyTools {
                    tools,
                    limit: crate::geometry::tool::GPU_MAX_TOOL_PRIMITIVES,
                }
            }
            other => Self::SceneDeclined(other),
        }
    }
}

impl std::fmt::Display for EwError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TrayVariant => write!(
                f,
                "the Stone Shadow and the Tray Reflection need the megakernel's tray variant; \
                 rendering on the CPU"
            ),
            Self::SceneDeclined(reason) => {
                write!(f, "event wavefront declined the scene ({reason})")
            }
            Self::UnsupportedMaterial(name) => {
                write!(f, "{name} is not GPU-supported for event wavefront")
            }
            Self::UnsupportedEnvironment => {
                write!(f, "unsupported environment for event wavefront")
            }
            Self::BufferMapping(msg) => write!(f, "buffer mapping failed: {msg}"),
            Self::DeviceLost(msg) => write!(f, "GPU device lost or unresponsive: {msg}"),
            Self::ChunkTimeout => write!(f, "event wavefront chunk timed out"),
            Self::Cancelled => f.write_str("event wavefront pass cancelled"),
            Self::Declined(why) => write!(
                f,
                "the GPU declined the event wavefront request (the device stays in use): {why}"
            ),
            Self::NonFiniteSample {
                pixel,
                sample,
                component,
                bits,
            } => write!(
                f,
                "nonfinite event-wavefront XYZ: pixel {pixel}, sample {sample}, \
                 component {component}, bits 0x{bits:08x}"
            ),
            Self::InvalidBufferSize { expected, actual } => {
                write!(
                    f,
                    "invalid buffer size: expected {expected}, actual {actual}"
                )
            }
            Self::TooManyTools { tools, limit } => write!(
                f,
                "the stone has {tools} concave tools; the event wavefront kernels trace at most \
                 {limit}"
            ),
            Self::LivePassUnavailable(why) => {
                write!(
                    f,
                    "an adaptive pass cannot run on the event wavefront: {why}"
                )
            }
            Self::KernelCompile {
                kernel,
                class,
                detail,
            } => write!(
                f,
                "the GPU driver could not build the event wavefront kernel {} (class {class}): \
                 {detail}",
                kernel.entry_point()
            ),
        }
    }
}

impl EwError {
    /// Whether the caller should retire the renderer after a loss, chunk timeout or failed
    /// readback mapping. Scoped kernel creation failures and request declines leave the
    /// renderer available for another request.
    ///
    /// The web worker (`entry/trace.rs`) and the mobile backend (`render/backend_ew.rs`) both
    /// classify with this, so they cannot disagree about a variant.
    #[must_use]
    pub const fn is_device_failure(&self) -> bool {
        matches!(
            self,
            Self::DeviceLost(_) | Self::ChunkTimeout | Self::BufferMapping(_)
        )
    }
}

impl std::error::Error for EwError {}

/// A submission that did not start loses the device for this renderer, as a failed wait does.
impl From<crate::renderer::gpu::compute::ComputeWaitError> for EwError {
    fn from(error: crate::renderer::gpu::compute::ComputeWaitError) -> Self {
        Self::DeviceLost(error.to_string())
    }
}

#[cfg(test)]
mod error_text_tests {
    use super::{EwError, EwKernel};
    use crate::renderer::gpu::compute::ComputeWaitError;

    /// A submission the queue did not start loses the device for the event
    /// wavefront, with the error's text; any other wait error keeps its own text.
    #[test]
    fn a_submission_that_did_not_start_is_a_lost_event_wavefront_device() {
        match EwError::from(ComputeWaitError::NotSubmitted) {
            EwError::DeviceLost(text) => {
                assert_eq!(text, "the GPU did not accept the submission");
            }
            other => panic!("expected DeviceLost, got {other:?}"),
        }
        match EwError::from(ComputeWaitError::MapTimeout) {
            EwError::DeviceLost(text) => {
                assert_eq!(text, ComputeWaitError::MapTimeout.to_string());
                assert_ne!(text, "the GPU did not accept the submission");
            }
            other => panic!("expected DeviceLost, got {other:?}"),
        }
    }

    /// The message names the rejected kernel, its class and the device's failure.
    #[test]
    fn a_kernel_compile_error_names_the_kernel_and_the_class() {
        let text = EwError::KernelCompile {
            kernel: EwKernel::ArmUniEntryTransmit,
            class: 14,
            detail: "device lost".to_owned(),
        }
        .to_string();
        assert!(text.contains("ew_arm_uni_entry_transmit"), "{text}");
        assert!(text.contains("class 14"), "{text}");
        assert!(text.contains("device lost"), "{text}");
    }

    /// One value of every `EwError` variant (the match below fails to compile when a variant is
    /// added without a row here), with whether the device is lost for it.
    fn every_variant() -> Vec<(EwError, bool)> {
        let rows = vec![
            (EwError::UnsupportedMaterial("Zoned".to_owned()), false),
            (
                EwError::SceneDeclined(
                    crate::renderer::gpu_backend::GpuSceneDecline::EmptyGeometry,
                ),
                false,
            ),
            (EwError::UnsupportedEnvironment, false),
            (EwError::TrayVariant, false),
            (EwError::BufferMapping("map failed".to_owned()), true),
            (EwError::DeviceLost("lost".to_owned()), true),
            (EwError::ChunkTimeout, true),
            (EwError::Cancelled, false),
            (EwError::Declined("bind group".to_owned()), false),
            (
                EwError::NonFiniteSample {
                    pixel: 3,
                    sample: 4,
                    component: 1,
                    bits: 0x7fc0_0000,
                },
                false,
            ),
            (
                EwError::InvalidBufferSize {
                    expected: 8,
                    actual: 7,
                },
                false,
            ),
            (EwError::TooManyTools { tools: 9, limit: 8 }, false),
            (EwError::LivePassUnavailable("no list".to_owned()), false),
            (
                EwError::KernelCompile {
                    kernel: EwKernel::ArmUniEntryTransmit,
                    class: 14,
                    detail: "rejected".to_owned(),
                },
                false,
            ),
        ];
        for (error, _) in &rows {
            match error {
                EwError::Cancelled
                | EwError::UnsupportedMaterial(_)
                | EwError::SceneDeclined(_)
                | EwError::UnsupportedEnvironment
                | EwError::TrayVariant
                | EwError::BufferMapping(_)
                | EwError::DeviceLost(_)
                | EwError::ChunkTimeout
                | EwError::Declined(_)
                | EwError::NonFiniteSample { .. }
                | EwError::InvalidBufferSize { .. }
                | EwError::TooManyTools { .. }
                | EwError::LivePassUnavailable(_)
                | EwError::KernelCompile { .. } => {}
            }
        }
        rows
    }

    /// The browser worker and mobile backend retire the renderer for loss, timeout or failed
    /// buffer mapping. Scoped creation refusals leave the device available for another request.
    #[test]
    fn only_device_failures_count_as_a_lost_device() {
        for (error, lost) in every_variant() {
            assert_eq!(error.is_device_failure(), lost, "{error:?}");
        }
    }

    /// A declined request says so in its text and carries the device's reason.
    #[test]
    fn a_declined_error_names_the_decline_and_the_reason() {
        let text = EwError::Declined("bind group".to_owned()).to_string();
        assert!(text.contains("declined"), "{text}");
        assert!(text.contains("bind group"), "{text}");
        assert!(!text.contains("lost"), "{text}");
    }

    /// Every `EwError` variant has a non-empty text, and no two share one.
    #[test]
    fn every_event_wavefront_error_has_its_own_non_empty_text() {
        let texts: Vec<String> = every_variant()
            .iter()
            .map(|(error, _)| error.to_string())
            .collect();
        assert!(
            texts.iter().all(|text| !text.trim().is_empty()),
            "{texts:?}"
        );
        let mut distinct = texts.clone();
        distinct.sort();
        distinct.dedup();
        assert_eq!(distinct.len(), texts.len(), "{texts:?}");
    }
}
