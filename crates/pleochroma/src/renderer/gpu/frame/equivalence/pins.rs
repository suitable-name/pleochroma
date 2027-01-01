//! The engine pins of the equivalence checks as a guard that restores what the caller had.

use std::ops::{Deref, DerefMut};

use crate::optics::raytracer::Estimator;

use super::{super::SortedSwitch, GpuFrameRenderer, GpuPipelineKind};

/// The engine switches a check pins and gives back, as the caller had set them.
struct EngineSnapshot {
    estimator: Option<Estimator>,
    #[cfg(not(target_arch = "wasm32"))]
    stage_ends: Option<Vec<u32>>,
    #[cfg(not(target_arch = "wasm32"))]
    sorted: SortedSwitch,
    pipeline: GpuPipelineKind,
    chunk_budget_bytes: usize,
}

/// A renderer whose engine switches are pinned to the plain megakernel for the life of the guard.
///
/// Dropping the guard (a normal end, an early `?` or an unwind) puts back the estimator, the stage
/// ends, the sorted switch, the pipeline kind and the chunk budget the caller had, through their
/// setters, so the scene key and the chunk timing start over. The guard derefs to the renderer.
pub(in crate::renderer::gpu::frame) struct EnginePins<'a> {
    renderer: &'a mut GpuFrameRenderer,
    saved: EngineSnapshot,
}

impl<'a> EnginePins<'a> {
    /// Snapshots `renderer`'s switches and pins the plain production megakernel: no staged ends,
    /// no sorted wavefront and the branching estimator, whatever the process switches say.
    ///
    /// The staged kernel and the sorted wavefront would ignore the pipelines a check swaps in, and
    /// the exit-collection estimator would make the megakernel and the bounce wavefront render
    /// different things.
    pub(in crate::renderer::gpu::frame) fn plain_megakernel(
        renderer: &'a mut GpuFrameRenderer,
    ) -> Self {
        let saved = EngineSnapshot {
            estimator: renderer.estimator,
            #[cfg(not(target_arch = "wasm32"))]
            stage_ends: renderer
                .staged
                .ends_override
                .as_ref()
                .map(|ends| ends.to_vec()),
            #[cfg(not(target_arch = "wasm32"))]
            sorted: renderer.sorted.switch,
            pipeline: renderer.pipeline_kind(),
            chunk_budget_bytes: renderer.chunk_budget_bytes,
        };
        renderer.set_stage_ends(Some(Vec::new()));
        renderer.set_sorted(SortedSwitch::Off);
        renderer.set_estimator(Some(Estimator::Branching));
        Self { renderer, saved }
    }
}

impl Deref for EnginePins<'_> {
    type Target = GpuFrameRenderer;

    fn deref(&self) -> &GpuFrameRenderer {
        self.renderer
    }
}

impl DerefMut for EnginePins<'_> {
    fn deref_mut(&mut self) -> &mut GpuFrameRenderer {
        self.renderer
    }
}

impl Drop for EnginePins<'_> {
    fn drop(&mut self) {
        let renderer = &mut *self.renderer;
        renderer.set_estimator(self.saved.estimator);
        #[cfg(not(target_arch = "wasm32"))]
        {
            renderer.set_stage_ends(self.saved.stage_ends.take());
            renderer.set_sorted(self.saved.sorted);
        }
        renderer.set_pipeline_kind(self.saved.pipeline);
        renderer.set_chunk_budget_bytes(self.saved.chunk_budget_bytes);
    }
}

#[cfg(test)]
pub(super) mod tests;
