//! Validated pipeline ownership for the event wavefront kernels and reductions.

use std::{collections::HashMap, sync::Arc};

use super::{EwError, kernels::EwKernel};
use crate::renderer::gpu::{
    GpuContext,
    compute::{PipelineSource, ValidatedPipeline, validate_compute_pipeline},
    context::{FailureTracker, GpuFailure},
    frame::{
        LIVE_REDUCE_ENTRY, LIVE_REDUCE_SHADER_SRC, event_wavefront_live_generate_source_for,
        event_wavefront_source_for, material_class::pipeline_constants,
    },
};

const REDUCE_SHADER_SRC: &str = include_str!("../../shaders/reduce_xyz.wgsl");
const REDUCE_ENTRY: &str = "reduce_xyz_main";

#[cfg(test)]
thread_local! {
    static RECOMPUTE_ABSORPTION: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}

/// Compiles the scalar absorption reference in a fresh renderer on this test thread.
#[cfg(test)]
pub(crate) fn with_scalar_absorption<T>(render: impl FnOnce() -> T) -> (T, usize) {
    struct Restore(Option<usize>);
    impl Drop for Restore {
        fn drop(&mut self) {
            RECOMPUTE_ABSORPTION.set(self.0);
        }
    }
    let _restore = Restore(RECOMPUTE_ABSORPTION.replace(Some(0)));
    let output = render();
    (
        output,
        RECOMPUTE_ABSORPTION.get().expect("active absorption probe"),
    )
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Key {
    Transport(EwKernel, u32),
    LiveGenerate(u32),
    Reduce,
    LiveReduce,
}

/// Holds only the published results. Pending validation is owned by the requesting future.
struct PublishedPipelines<D, V> {
    device: D,
    entries: HashMap<Key, V>,
}

impl<D: PartialEq, V> PublishedPipelines<D, V> {
    fn new(device: D) -> Self {
        Self {
            device,
            entries: HashMap::new(),
        }
    }

    fn set_device(&mut self, device: D) {
        if self.device != device {
            self.entries.clear();
            self.device = device;
        }
    }

    fn publish<Ready, E>(
        &mut self,
        device: &D,
        key: Key,
        validated: Result<Ready, E>,
        commit: impl FnOnce(Ready) -> V,
    ) -> Result<bool, E> {
        let value = validated?;
        if self.device != *device {
            return Ok(false);
        }
        self.entries.entry(key).or_insert_with(|| commit(value));
        Ok(true)
    }
}

/// Identifies the wgpu device and its acquisition's shared callbacks.
#[derive(Clone)]
struct DeviceGeneration {
    device: wgpu::Device,
    failures: Arc<FailureTracker>,
}

impl DeviceGeneration {
    fn new(ctx: &GpuContext) -> Self {
        Self {
            device: ctx.device.clone(),
            failures: Arc::clone(&ctx.failures),
        }
    }

    fn belongs_to(&self, ctx: &GpuContext) -> bool {
        self.device == ctx.device && Arc::ptr_eq(&self.failures, &ctx.failures)
    }
}

impl PartialEq for DeviceGeneration {
    fn eq(&self, other: &Self) -> bool {
        self.device == other.device && Arc::ptr_eq(&self.failures, &other.failures)
    }
}

/// The event wavefront pipelines compiled for one device generation. A different effective
/// material class changes both the source variant and its override constants.
pub struct EwPipelines {
    cache: PublishedPipelines<DeviceGeneration, wgpu::ComputePipeline>,
    adapter_info: wgpu::AdapterInfo,
    indirect_dispatch: bool,
    /// Test seam: `(line, replacement)` applied to every transport unit built from now on.
    #[cfg(test)]
    source_patch: Option<(&'static str, &'static str)>,
}

impl EwPipelines {
    /// Starts an empty cache on the context's device. Each variant is built on demand.
    #[must_use]
    pub fn new(ctx: &GpuContext, indirect_dispatch: bool) -> Self {
        Self {
            cache: PublishedPipelines::new(DeviceGeneration::new(ctx)),
            adapter_info: ctx.adapter.get_info(),
            indirect_dispatch,
            #[cfg(test)]
            source_patch: None,
        }
    }

    /// Replaces `line` in every transport unit built after this call (tests only: a fault
    /// injected into a fresh renderer's shaders).
    #[cfg(test)]
    pub(super) const fn patch_sources(&mut self, line: &'static str, replacement: &'static str) {
        self.source_patch = Some((line, replacement));
    }

    /// Whether bounce rounds dispatch only the active ray slots.
    #[must_use]
    pub const fn indirect_dispatch(&self) -> bool {
        self.indirect_dispatch
    }

    #[cfg(test)]
    pub(super) const fn force_direct_dispatch(&mut self) {
        self.indirect_dispatch = false;
    }

    /// Builds a valid pipeline before installing it for this device and exact effective class.
    ///
    /// # Errors
    ///
    /// Returns a diagnostic for a rejected pipeline or a lost device.
    pub async fn ensure(
        &mut self,
        ctx: &GpuContext,
        kernel: EwKernel,
        class: u32,
    ) -> Result<(), EwError> {
        self.ensure_transport(ctx, kernel, class, || {}).await
    }

    pub(super) async fn ensure_transport(
        &mut self,
        ctx: &GpuContext,
        kernel: EwKernel,
        class: u32,
        before_publish: impl FnOnce(),
    ) -> Result<(), EwError> {
        let entry = kernel.entry_point();
        let constants = pipeline_constants(class);
        let source = event_wavefront_source_for(kernel, class);
        #[cfg(test)]
        let reference;
        #[cfg(test)]
        let source = if let Some(compiles) = RECOMPUTE_ABSORPTION.get()
            && (!self.cache.device.belongs_to(ctx)
                || !self
                    .cache
                    .entries
                    .contains_key(&Key::Transport(kernel, class)))
        {
            RECOMPUTE_ABSORPTION.set(Some(compiles + 1));
            reference = crate::renderer::gpu::frame::absorption_hoist_tests::scalar_source(source);
            reference.as_str()
        } else {
            source
        };
        #[cfg(test)]
        let patched;
        #[cfg(test)]
        let source = if let Some((line, replacement)) = self.source_patch {
            patched = source.replace(line, replacement);
            patched.as_str()
        } else {
            source
        };
        self.ensure_variant(
            ctx,
            Key::Transport(kernel, class),
            PipelineSource {
                label: entry,
                source,
                entry,
                constants: &constants,
            },
            before_publish,
        )
        .await
    }

    pub(super) async fn ensure_reduce(&mut self, ctx: &GpuContext) -> Result<(), EwError> {
        self.ensure_variant(
            ctx,
            Key::Reduce,
            PipelineSource {
                label: REDUCE_ENTRY,
                source: REDUCE_SHADER_SRC,
                entry: REDUCE_ENTRY,
                constants: &[],
            },
            || {},
        )
        .await
    }

    pub(super) async fn ensure_live(
        &mut self,
        ctx: &GpuContext,
        class: u32,
    ) -> Result<(), EwError> {
        self.ensure_variant(
            ctx,
            Key::LiveReduce,
            PipelineSource {
                label: LIVE_REDUCE_ENTRY,
                source: LIVE_REDUCE_SHADER_SRC,
                entry: LIVE_REDUCE_ENTRY,
                constants: &[],
            },
            || {},
        )
        .await?;
        let source = event_wavefront_live_generate_source_for(class).ok_or_else(|| {
            EwError::LivePassUnavailable(
                "the ew_generate unit no longer holds the pixel lookup line".to_owned(),
            )
        })?;
        let constants = pipeline_constants(class);
        self.ensure_variant(
            ctx,
            Key::LiveGenerate(class),
            PipelineSource {
                label: "ew_generate live",
                source,
                entry: "ew_generate",
                constants: &constants,
            },
            || {},
        )
        .await
    }

    async fn ensure_variant(
        &mut self,
        ctx: &GpuContext,
        key: Key,
        source: PipelineSource<'_>,
        before_publish: impl FnOnce(),
    ) -> Result<(), EwError> {
        if !self.cache.device.belongs_to(ctx) {
            self.cache.set_device(DeviceGeneration::new(ctx));
            self.adapter_info = ctx.adapter.get_info();
        }
        let label = source.label;
        let failure = |failure| pipeline_error(key, label, failure);
        if let Some(error) = ctx.take_declined_failure() {
            return Err(failure(error));
        }
        if self.cache.entries.contains_key(&key) {
            return Ok(());
        }
        let generation = self.cache.device.clone();
        let persistent = matches!(key, Key::Transport(..) | Key::Reduce);
        let provisional =
            validate_compute_pipeline(ctx, persistent.then_some(&self.adapter_info), source)
                .await
                .map_err(failure);
        before_publish();
        let validated = ctx
            .take_declined_failure()
            .map_or(provisional, |error| Err(failure(error)));
        if !self
            .cache
            .publish(&generation, key, validated, ValidatedPipeline::publish)?
        {
            return Err(EwError::DeviceLost(
                "GPU device changed during pipeline creation".to_owned(),
            ));
        }
        Ok(())
    }

    /// Retrieves a pipeline after successful preparation.
    ///
    /// # Errors
    ///
    /// [`EwError::Declined`] if the variant was never prepared successfully.
    pub fn get(&self, kernel: EwKernel, class: u32) -> Result<&wgpu::ComputePipeline, EwError> {
        self.cache
            .entries
            .get(&Key::Transport(kernel, class))
            .ok_or_else(|| {
                EwError::Declined(format!(
                    "pipeline {kernel:?} (class {class}) was not prepared"
                ))
            })
    }

    /// Whether this exact kernel and effective material class was published.
    #[must_use]
    pub fn contains(&self, kernel: EwKernel, class: u32) -> bool {
        self.cache
            .entries
            .contains_key(&Key::Transport(kernel, class))
    }

    /// Retrieves the reduction pipeline prepared with the pass.
    ///
    /// # Errors
    ///
    /// [`EwError::Declined`] if the reduction was never prepared successfully.
    pub fn reduce_pipeline(&self) -> Result<&wgpu::ComputePipeline, EwError> {
        self.cache
            .entries
            .get(&Key::Reduce)
            .ok_or_else(|| EwError::Declined("the EW reduce pipeline was not prepared".to_owned()))
    }

    pub(super) fn live_generate(&self, class: u32) -> Option<&wgpu::ComputePipeline> {
        self.cache.entries.get(&Key::LiveGenerate(class))
    }

    pub(super) fn live_reduce(&self) -> Option<&wgpu::ComputePipeline> {
        self.cache.entries.get(&Key::LiveReduce)
    }

    /// The published transport variants.
    pub fn compiled(&self) -> impl Iterator<Item = (EwKernel, u32)> + '_ {
        self.cache.entries.keys().filter_map(|&key| match key {
            Key::Transport(kernel, class) => Some((kernel, class)),
            _ => None,
        })
    }
}

fn pipeline_error(key: Key, label: &str, failure: GpuFailure) -> EwError {
    let detail = match failure {
        GpuFailure::Lost(detail) => return EwError::DeviceLost(detail),
        GpuFailure::Declined(detail) => detail,
    };
    match key {
        Key::Transport(kernel, class) => EwError::KernelCompile {
            kernel,
            class,
            detail,
        },
        Key::LiveGenerate(class) => EwError::KernelCompile {
            kernel: EwKernel::Generate,
            class,
            detail,
        },
        Key::Reduce | Key::LiveReduce => EwError::Declined(format!("kernel {label}: {detail}")),
    }
}

#[cfg(test)]
mod tests;
