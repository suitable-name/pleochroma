//! Immutable GPU configuration selected by an in-progress native picture.

use std::sync::Arc;

use crate::optics::raytracer::Estimator;

use super::{
    GpuFrameError, GpuFrameRenderer, GpuPipelineKind, SortedSwitch, failure::GrowingEngine,
};

#[derive(Clone)]
pub struct PictureGeneration {
    device: Arc<()>,
    pipeline: GpuPipelineKind,
    chunk_budget_bytes: usize,
    estimator: Estimator,
    sorted: SortedSwitch,
    stage_ends: Option<Arc<[u32]>>,
    sorted_allowed: bool,
    staged_allowed: bool,
}

impl GpuFrameRenderer {
    pub(crate) fn picture_generation(&self, estimator: Option<Estimator>) -> PictureGeneration {
        PictureGeneration {
            device: Arc::clone(&self.picture_device),
            pipeline: self.pipeline_kind,
            chunk_budget_bytes: self.chunk_budget_bytes,
            estimator: self.frame_estimator_for(estimator),
            sorted: self.sorted.switch,
            stage_ends: self.staged.ends_override.clone(),
            sorted_allowed: self.sorted_settings().is_some()
                && self.engine_memory.allows(GrowingEngine::Sorted),
            staged_allowed: !self.ends_in_force().is_empty()
                && self.engine_memory.allows(GrowingEngine::Staged),
        }
    }

    /// Re-enter with the same effective configuration and pipeline caches on the same device.
    /// The caller holds the renderer lock for the entire operation.
    pub(crate) fn with_picture_generation<T>(
        &mut self,
        generation: &PictureGeneration,
        call: impl FnOnce(&mut Self) -> Result<T, GpuFrameError>,
    ) -> Result<T, GpuFrameError> {
        if !Arc::ptr_eq(&self.picture_device, &generation.device) {
            return Err(GpuFrameError::InvalidRequest(
                "the picture belongs to an earlier GPU device".to_owned(),
            ));
        }
        if generation.pipeline == GpuPipelineKind::Megakernel
            && ((generation.sorted_allowed && !self.engine_memory.allows(GrowingEngine::Sorted))
                || (generation.staged_allowed && !self.engine_memory.allows(GrowingEngine::Staged)))
        {
            return Err(GpuFrameError::InvalidRequest(
                "an engine eligible for this picture was retired after binding".to_owned(),
            ));
        }
        let mut swapped = SwappedConfiguration::swap_in(self, generation);
        // Device identity and the pinned family fix capability-derived class and table usage.
        // Rebinding resolves those against the same immutable scene.
        call(&mut swapped)
    }
}

/// The renderer with a picture's configuration swapped in. Dropping it, on a normal return or an
/// unwind out of the call, puts the configuration the renderer had back.
struct SwappedConfiguration<'a> {
    renderer: &'a mut GpuFrameRenderer,
    sorted: SortedSwitch,
    stage_ends: Option<Arc<[u32]>>,
    pipeline: GpuPipelineKind,
    chunk_budget_bytes: usize,
    estimator: Option<Estimator>,
}

impl<'a> SwappedConfiguration<'a> {
    fn swap_in(renderer: &'a mut GpuFrameRenderer, generation: &PictureGeneration) -> Self {
        let sorted = std::mem::replace(&mut renderer.sorted.switch, generation.sorted);
        let stage_ends = std::mem::replace(
            &mut renderer.staged.ends_override,
            generation.stage_ends.clone(),
        );
        let pipeline = std::mem::replace(&mut renderer.pipeline_kind, generation.pipeline);
        let chunk_budget_bytes = std::mem::replace(
            &mut renderer.chunk_budget_bytes,
            generation.chunk_budget_bytes,
        );
        let estimator = renderer.estimator.replace(generation.estimator);
        Self {
            renderer,
            sorted,
            stage_ends,
            pipeline,
            chunk_budget_bytes,
            estimator,
        }
    }
}

impl std::ops::Deref for SwappedConfiguration<'_> {
    type Target = GpuFrameRenderer;

    fn deref(&self) -> &GpuFrameRenderer {
        self.renderer
    }
}

impl std::ops::DerefMut for SwappedConfiguration<'_> {
    fn deref_mut(&mut self) -> &mut GpuFrameRenderer {
        self.renderer
    }
}

impl Drop for SwappedConfiguration<'_> {
    fn drop(&mut self) {
        self.renderer.sorted.switch = self.sorted;
        self.renderer.staged.ends_override = self.stage_ends.take();
        self.renderer.estimator = self.estimator;
        self.renderer.chunk_budget_bytes = self.chunk_budget_bytes;
        self.renderer.pipeline_kind = self.pipeline;
    }
}

#[cfg(test)]
mod tests;
