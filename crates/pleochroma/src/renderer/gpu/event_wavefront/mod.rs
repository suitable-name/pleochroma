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

#[cfg(test)]
mod hdr_rotation_tests;
#[cfg(test)]
mod live_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tool_tests;

pub use accumulate::{
    BYTES_PER_RAY, CHUNK_BUDGET_BYTES, EventWavefrontRenderer, MIN_CHUNK_TUPLES, TARGET_CHUNK_MS,
    chunk_pixels_for, next_chunk_pixels,
};
pub use kernels::{EwKernel, KERNEL_SET_HASH, needed_arms, needed_kernels};
pub use pipelines::EwPipelines;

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
#[derive(Debug)]
pub enum EwError {
    /// The scene's material is not GPU-supported.
    UnsupportedMaterial(String),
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
    /// The driver could not build one of the kernels. wgpu treats that as fatal, so the device
    /// is lost with it; a fresh device still runs every class whose kernels it builds.
    KernelCompile {
        /// The kernel the driver rejected.
        kernel: EwKernel,
        /// The class value the kernel was built for.
        class: u32,
        /// The failure the device recorded.
        detail: String,
    },
}

impl std::fmt::Display for EwError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TrayVariant => write!(
                f,
                "the Stone Shadow and the Tray Reflection need the megakernel's tray variant; \
                 rendering on the CPU"
            ),
            Self::UnsupportedMaterial(name) => {
                write!(f, "{name} is not GPU-supported for event wavefront")
            }
            Self::UnsupportedEnvironment => {
                write!(f, "unsupported environment for event wavefront")
            }
            Self::BufferMapping(msg) => write!(f, "buffer mapping failed: {msg}"),
            Self::DeviceLost(msg) => write!(f, "GPU device lost or unresponsive: {msg}"),
            Self::ChunkTimeout => write!(f, "event wavefront chunk timed out"),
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

impl std::error::Error for EwError {}

#[cfg(test)]
mod error_text_tests {
    use super::{EwError, EwKernel};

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
}
