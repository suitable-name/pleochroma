//! Standalone four-storage-buffer renderer. Materials of every optical class use
//! the same scalar-index kernel; only UV and fluorescence are refused by prep.
mod buffers;
pub(crate) mod context;
use super::context::GpuFailure;
mod dispatch;
mod env_cache;
#[cfg(not(target_arch = "wasm32"))]
mod native_dispatch;
#[cfg(not(target_arch = "wasm32"))]
mod scheduling;
#[cfg(not(target_arch = "wasm32"))]
pub use native_dispatch::{WhittedGpuRange, WhittedGpuTurnLimits};
mod pipeline;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod studio_text_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests_hdr;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests_probes;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests_sky_axis;
// Also built for the tests, which drive its slot on the native device.
#[cfg(any(target_arch = "wasm32", test))]
mod web_dispatch;

pub use buffers::WhittedGpuScene;
pub use pipeline::WhittedGpuRenderer;

pub const SHADER_SOURCE: &str = include_str!(concat!(env!("OUT_DIR"), "/whitted.generated.wgsl"));
pub const STORAGE_BUFFERS: u32 = 4;
/// Buffer bindings (storage and uniform) of the kernel in all.
pub const TOTAL_BINDINGS: u32 = 7;

/// Whether a device with `limits` can bind the kernel: [`STORAGE_BUFFERS`] storage buffers and
/// [`TOTAL_BINDINGS`] buffers in all.
pub(super) const fn limits_admit(limits: &wgpu::Limits) -> bool {
    limits.max_storage_buffers_per_shader_stage >= STORAGE_BUFFERS
        && limits.max_buffers_and_acceleration_structures_per_shader_stage >= TOTAL_BINDINGS
}

/// Refuses a readback that holds a NaN or an infinity: the scene produced it, so the renderer
/// stays in use.
///
/// # Errors
///
/// [`WhittedGpuError::NonFinite`] when a value is not finite.
pub(super) fn check_finite(floats: &[f32]) -> Result<(), WhittedGpuError> {
    if floats.iter().all(|value| value.is_finite()) {
        Ok(())
    } else {
        Err(WhittedGpuError::NonFinite(
            "Ray-Traced GPU returned non-finite output".into(),
        ))
    }
}

/// The Ray-Traced error of a classified device failure.
pub(super) fn whitted_error(failure: GpuFailure) -> WhittedGpuError {
    match failure {
        GpuFailure::Declined(detail) => WhittedGpuError::Declined(detail),
        GpuFailure::Lost(detail) => WhittedGpuError::DeviceLost(detail),
    }
}

/// The error of a submission, wait or map that failed with `symptom`: what the device recorded
/// decides (a refused request stays recoverable); with nothing recorded the device is treated
/// as lost, with `symptom` as the text.
pub(super) fn operation_failed(ctx: &super::GpuContext, symptom: &str) -> WhittedGpuError {
    whitted_error(ctx.classify_failed_operation(symptom))
}

/// The decline of a dispatch that raised a validation error: recoverable, never a lost device.
/// The native and the browser chunk paths share this sentence.
pub(super) fn dispatch_declined(error: &wgpu::Error) -> WhittedGpuError {
    WhittedGpuError::Declined(format!("Ray-Traced dispatch: {error}"))
}

/// Hard native slot capacity (768 KiB per output or staging buffer).
#[cfg(not(target_arch = "wasm32"))]
pub const CHUNK_PIXELS: u32 = 65_536;
#[cfg(target_arch = "wasm32")]
pub const CHUNK_PIXELS: u32 = web_dispatch::WEB_CHUNK_PIXELS;
pub use crate::renderer::buffers::whitted::WHITTED_KERNEL_HASH;

/// Acquire only the four-storage-buffer limits, without compiling either image
/// kernel. Browser admission can select this when the spectral device is declined.
///
/// # Errors
///
/// Returns an error when no adapter is available or it cannot provide the
/// four-storage-buffer limits.
pub async fn acquire_whitted_context() -> Result<super::GpuContext, super::GpuAcquireError> {
    context::acquire().await
}

/// Why a GPU Ray-Traced pass gave no picture. `#[non_exhaustive]`: a later cause is
/// a new variant, so a caller outside the crate keeps a fallback arm.
#[derive(Debug)]
#[non_exhaustive]
pub enum WhittedGpuError {
    Declined(String),
    DeviceLost(String),
    /// The kernel ran and read back, but a value is NaN or infinite: the scene produced it (a
    /// non-finite camera or HDR texel), not a lost device, so the renderer stays in use.
    NonFinite(String),
}
impl std::fmt::Display for WhittedGpuError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Declined(text) | Self::DeviceLost(text) | Self::NonFinite(text) => {
                f.write_str(text)
            }
        }
    }
}
impl std::error::Error for WhittedGpuError {}

impl WhittedGpuError {
    /// The message a front end posts for a pass that gave no picture and did not lose the
    /// device: the cause in words, then the error's own text. A device loss is reported by its
    /// raw reason (the front end's lost-device message), so it reads as the reason alone.
    ///
    /// Pure and total: every cause, a later one included, gives a non-empty message, so a front
    /// end's catch-all arm never posts an empty line.
    #[must_use]
    pub fn pass_message(&self) -> String {
        match self {
            Self::DeviceLost(reason) if !reason.is_empty() => reason.clone(),
            Self::DeviceLost(_) => "Ray-Traced GPU device lost".to_owned(),
            Self::Declined(reason) => format!("Ray-Traced GPU pass refused: {reason}"),
            Self::NonFinite(reason) => {
                format!("Ray-Traced GPU pass returned invalid values: {reason}")
            }
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod error_tests;
