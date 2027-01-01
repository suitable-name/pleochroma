//! Provisional pipeline creation for caches that publish only scoped successes.

use std::path::Path;

use super::{cache_step, create_compute_pipeline_cached, create_pipeline_cache_shard};
use crate::renderer::gpu::{
    GpuContext,
    context::{GpuFailure, classify_uncaptured},
    pipeline_cache::{self, Shard},
};

pub(in crate::renderer::gpu) struct PipelineSource<'a> {
    pub label: &'a str,
    pub source: &'a str,
    pub entry: &'a str,
    pub constants: &'a [(&'a str, f64)],
}

struct PendingShard {
    cache: wgpu::PipelineCache,
    key: String,
    file: Shard,
}

pub(in crate::renderer::gpu) struct ValidatedPipeline {
    pipeline: wgpu::ComputePipeline,
    shard: Option<PendingShard>,
}

impl ValidatedPipeline {
    pub(in crate::renderer::gpu) fn publish(self) -> wgpu::ComputePipeline {
        if let Some(shard) = self.shard {
            let _save = cache_step(crate::diag::StepKind::CacheSave, &shard.key);
            shard.file.persist(&shard.cache);
        }
        self.pipeline
    }
}

fn prepare_shard(
    folder: Option<&Path>,
    device: &wgpu::Device,
    adapter: &wgpu::AdapterInfo,
    source: &PipelineSource<'_>,
) -> Option<PendingShard> {
    let key = pipeline_cache::shard_key(source.source, source.entry, source.constants);
    let (cache, file) = create_pipeline_cache_shard(folder, device, adapter, &key)?;
    Some(PendingShard { cache, key, file })
}

pub(in crate::renderer::gpu) async fn validate_compute_pipeline(
    ctx: &GpuContext,
    persist_on: Option<&wgpu::AdapterInfo>,
    source: PipelineSource<'_>,
) -> Result<ValidatedPipeline, GpuFailure> {
    validate_compute_pipeline_in(pipeline_cache::folder(), ctx, persist_on, source).await
}

/// [`validate_compute_pipeline`] with the shard files below `folder`.
pub(in crate::renderer::gpu) async fn validate_compute_pipeline_in(
    folder: Option<&Path>,
    ctx: &GpuContext,
    persist_on: Option<&wgpu::AdapterInfo>,
    source: PipelineSource<'_>,
) -> Result<ValidatedPipeline, GpuFailure> {
    let device = &ctx.device;
    let internal = device.push_error_scope(wgpu::ErrorFilter::Internal);
    let memory = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
    let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let shard = persist_on.and_then(|adapter| prepare_shard(folder, device, adapter, &source));
    let pipeline = create_compute_pipeline_cached(
        device,
        shard.as_ref().map(|pending| &pending.cache),
        source.label,
        source.source,
        source.entry,
        source.constants,
    );
    // wgpu consumes the scope guards on pop before any await. The pipeline and disk
    // shard are provisional until every scope resolves, including in browser builds.
    let invalid = validation.pop();
    let exhausted = memory.pop();
    let driver_error = internal.pop();
    let invalid = invalid.await;
    let exhausted = exhausted.await;
    let driver_error = driver_error.await;
    if let Some(error) = driver_error {
        ctx.failures.record(classify_uncaptured(&error), false);
    }
    if let Some(failure) = ctx.take_declined_failure() {
        return Err(failure);
    }
    if let Some(error) = exhausted.or(invalid) {
        return Err(classify_uncaptured(&error));
    }
    Ok(ValidatedPipeline { pipeline, shard })
}
