//! Ray-Traced's independent GPU admission and transactional CPU-fallback facade.
use super::{GpuAccumulate, GpuWorkLimits};
use crate::{
    geometry::tool::ToolPrimitive,
    renderer::{
        frame_scene::{FrameScene, SampleRange},
        whitted::WhittedPrep,
    },
};
use glam::Vec3;

#[cfg(all(feature = "gpu", not(target_arch = "wasm32")))]
mod native;
#[cfg(all(feature = "gpu", not(target_arch = "wasm32")))]
pub use native::WhittedGpuBackend;

/// Frozen GPU uploads for exactly the scene passed to preparation.
///
/// Later changes to a public CPU preparation cannot alter this snapshot. A
/// recovered/replaced device declines old snapshots, so consumers discard them
/// and prepare the new scene again.
pub struct WhittedGpuPrepared {
    #[cfg(all(feature = "gpu", not(target_arch = "wasm32")))]
    inner: crate::renderer::gpu::whitted::WhittedGpuScene,
    /// The frame size the scene was prepared for, for the accumulator length contract.
    #[cfg(all(feature = "gpu", not(target_arch = "wasm32")))]
    size: (u32, u32),
}

/// Stand-in with the native facade's signatures, for builds without GPU support and for
/// wasm32 (where the browser calls the low-level renderer). Calls decline or report cancel.
#[cfg(any(not(feature = "gpu"), target_arch = "wasm32"))]
pub struct WhittedGpuBackend;

#[cfg(any(not(feature = "gpu"), target_arch = "wasm32"))]
impl WhittedGpuBackend {
    #[must_use]
    pub const fn disabled() -> Self {
        Self
    }
    #[must_use]
    pub const fn acquire() -> Self {
        Self
    }
    #[must_use]
    pub fn acquire_with_diagnostics() -> (Self, Option<String>) {
        (
            Self,
            Some("Ray-Traced device GPU is unavailable in this build".into()),
        )
    }
    #[must_use]
    pub const fn adapter_label(&self) -> Option<String> {
        None
    }
    #[must_use]
    pub const fn is_lost(&self) -> bool {
        false
    }
    /// Always `false`: the stand-in owns no renderer state that a panic could poison.
    #[must_use]
    pub const fn is_poisoned(&self) -> bool {
        false
    }
    /// Always `true` ("not lost, nothing to recover"), like the native facade of a healthy backend.
    #[must_use]
    pub const fn try_recover(&self) -> bool {
        true
    }
    pub const fn set_work_limits(&self, _limits: GpuWorkLimits) {}
    /// A build without GPU support prepares nothing.
    ///
    /// # Errors
    ///
    /// Always: [`GpuAccumulate::Cancelled`] when `cancel` reports it, else
    /// [`GpuAccumulate::Declined`].
    pub fn prepare_cancellable(
        &self,
        _scene: &FrameScene<'_>,
        _tools: &[ToolPrimitive],
        _prep: &WhittedPrep<'_>,
        cancel: &dyn Fn() -> bool,
    ) -> Result<WhittedGpuPrepared, GpuAccumulate> {
        Err(if cancel() {
            GpuAccumulate::Cancelled
        } else {
            GpuAccumulate::Declined(super::stub::DECLINE_NO_GPU_BUILD)
        })
    }
    /// The wrong-length refusal (`SceneError::Buffer`) of the native entry exists only in the
    /// `gpu` build: the stand-in declines first and never looks at `accum`.
    pub fn try_accumulate_prepared_cancellable(
        &self,
        _prepared: &WhittedGpuPrepared,
        _offset: u32,
        _spp: u32,
        _accum: &mut [Vec3],
        cancel: &dyn Fn() -> bool,
    ) -> GpuAccumulate {
        if cancel() {
            GpuAccumulate::Cancelled
        } else {
            GpuAccumulate::Declined(super::stub::DECLINE_NO_GPU_BUILD)
        }
    }
    /// A declined pass leaves the sum untouched and never invokes the filter.
    pub fn try_accumulate_prepared_filtered(
        &self,
        prepared: &WhittedGpuPrepared,
        offset: u32,
        spp: u32,
        accum: &mut [Vec3],
        cancel: &dyn Fn() -> bool,
        _filter: impl FnOnce(&mut [Vec3]),
    ) -> GpuAccumulate {
        self.try_accumulate_prepared_cancellable(prepared, offset, spp, accum, cancel)
    }

    /// The wrong-length refusal (`SceneError::Buffer`) of the native entry exists only in the
    /// `gpu` build: the stand-in declines first and never looks at `accum`.
    pub fn try_accumulate_cancellable(
        &self,
        _scene: &FrameScene<'_>,
        _tools: &[ToolPrimitive],
        _prep: &WhittedPrep<'_>,
        _samples: SampleRange,
        _accum: &mut [Vec3],
        cancel: &dyn Fn() -> bool,
    ) -> GpuAccumulate {
        if cancel() {
            GpuAccumulate::Cancelled
        } else {
            GpuAccumulate::Declined(super::stub::DECLINE_NO_GPU_BUILD)
        }
    }
}

impl WhittedGpuBackend {
    pub fn try_accumulate(
        &self,
        scene: &FrameScene<'_>,
        tools: &[ToolPrimitive],
        prep: &WhittedPrep<'_>,
        offset: u32,
        spp: u32,
        accum: &mut [Vec3],
    ) -> bool {
        self.try_accumulate_cancellable(
            scene,
            tools,
            prep,
            SampleRange::new(offset, spp),
            accum,
            &|| false,
        ) == GpuAccumulate::Done
    }
}
