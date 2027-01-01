//! The compiled `transport_main` pipelines of one estimator check, one per `MATERIAL_CLASS`.

use crate::renderer::gpu::GpuContext;

/// The `transport_main` pipelines one check compiled so far, by class value.
///
/// A check creates one at its top and passes it to every dispatch: a class is compiled on its
/// first use and reused after that.
pub(super) struct TransportPipelines<'c> {
    ctx: &'c GpuContext,
    by_class: Vec<(u32, wgpu::ComputePipeline)>,
}

impl<'c> TransportPipelines<'c> {
    /// An empty set on `ctx`; nothing is compiled yet.
    pub(super) const fn new(ctx: &'c GpuContext) -> Self {
        Self {
            ctx,
            by_class: Vec::new(),
        }
    }

    /// The context the pipelines are compiled on.
    pub(super) const fn ctx(&self) -> &'c GpuContext {
        self.ctx
    }

    /// The pipeline of `class`, compiled on the first request, with the class it was compiled
    /// with (the key a dispatch of it records).
    pub(super) fn get(&mut self, class: u32) -> (u32, &wgpu::ComputePipeline) {
        let known = self.by_class.iter().position(|(held, _)| *held == class);
        let index = known.unwrap_or_else(|| {
            self.by_class
                .push((class, super::transport_pipeline(self.ctx, class)));
            self.by_class.len() - 1
        });
        let (held, pipeline) = &self.by_class[index];
        (*held, pipeline)
    }

    /// How many pipelines this set compiled: one per class, a class is never compiled twice.
    #[cfg(test)]
    pub(super) const fn compiles(&self) -> usize {
        self.by_class.len()
    }
}
