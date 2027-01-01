//! Minimal compute-pipeline harness shared by every `gpu`-feature self-test.
//!
//! Shader-module/pipeline creation, POD buffer upload, and blocking storage-buffer
//! readback, used across `renderer::gpu`. Generic `wgpu` plumbing, not specific to
//! `pleochroma`'s physics -- no render passes, no textures, no async scheduling beyond
//! a single blocking [`wgpu::Device::poll`] per readback.

use std::{path::Path, time::Duration};

use wgpu::util::DeviceExt;

use super::pipeline_cache::Shard;

mod pipelined;
mod submission;

#[cfg(not(target_arch = "wasm32"))]
pub(crate) use pipelined::dispatch_with;
pub(crate) use pipelined::dispatch_with_detached;
pub use pipelined::{
    begin_map_read, copy_to_staging, copy_to_staging_detached, dispatch, dispatch_detached,
};
#[cfg(not(target_arch = "wasm32"))]
pub use pipelined::{
    finish_map_read, finish_map_read_into, finish_map_read_into_within, finish_map_read_within,
};
pub use submission::{submit, submit_detached};
#[cfg(not(target_arch = "wasm32"))]
pub use submission::{wait_for_all_submissions, wait_for_submission};

/// Bound on every production-path GPU wait.
///
/// It covers the device poll and the map callback of [`finish_map_read`] and
/// [`finish_map_read_into`], and the device poll of the frame renderer's own waits. The
/// self-test helpers `dispatch_and_wait` (this bound) and `readback`
/// (`SELF_TEST_WAIT_TIMEOUT`) are for the self-checks, so no production path calls them; they
/// exist only with the feature `gpu-self-test` and in unit tests.
///
/// Without a bound a hung driver blocks forever. 4 s sits well above the ~50 ms per-chunk target
/// (`TARGET_CHUNK_MS`) even on a slow integrated GPU, and the production readers surface a
/// wedged driver as `GpuFrameError::DeviceLost`.
pub const GPU_WAIT_TIMEOUT: Duration = Duration::from_secs(4);

/// The bound on a self-test's one-shot dispatch and readback.
///
/// A Tier 3 comparison runs 48 x 48 pixels x 500 samples in one dispatch, far beyond a
/// production chunk. On an integrated GPU a stone with oriented inclusions can exceed
/// [`GPU_WAIT_TIMEOUT`]. Present in the unit tests and with the `gpu-self-test` feature.
#[cfg(any(test, feature = "gpu-self-test"))]
pub const SELF_TEST_WAIT_TIMEOUT: Duration = Duration::from_secs(120);

/// Why a bounded, non-panicking production-path GPU wait ([`finish_map_read`]) failed to
/// produce a result.
///
/// Every variant means the device/driver can't be trusted to make forward progress; the
/// right response (see `GpuBackend`'s `lost` flag) is to stop using this
/// `GpuFrameRenderer`, never `.expect()`/panic.
#[derive(Debug)]
pub enum ComputeWaitError {
    /// `Device::poll` reported an error -- usually [`wgpu::PollError::Timeout`] but also
    /// a stale submission index.
    Poll(wgpu::PollError),
    /// The mapping callback did not resolve within [`GPU_WAIT_TIMEOUT`].
    MapTimeout,
    /// The buffer-mapping callback itself reported failure.
    Map(wgpu::BufferAsyncError),
    /// Mapping succeeded, but the staging buffer held fewer elements than the chunk's live count.
    ShortStaging {
        /// Elements the staging buffer held.
        copied: usize,
        /// Elements the caller asked for.
        expected: usize,
    },
    /// Mapping succeeded, but the mapped range could not be read.
    MapRange(wgpu::MapRangeError),
    /// The queue returned no submission index: the work did not start, so nothing can be waited
    /// on and nothing was run.
    NotSubmitted,
    /// A read of zero elements was requested: no staging buffer exists for it (a zero-size
    /// buffer is never created or mapped), so the caller skips an empty read.
    EmptyRead,
}

impl std::fmt::Display for ComputeWaitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Poll(e) => write!(f, "device poll failed or timed out: {e}"),
            Self::MapTimeout => write!(
                f,
                "buffer-mapping callback did not fire within {GPU_WAIT_TIMEOUT:?}"
            ),
            Self::Map(e) => write!(f, "buffer mapping failed: {e}"),
            Self::ShortStaging { copied, expected } => write!(
                f,
                "staging buffer held {copied} elements, fewer than the {expected} expected"
            ),
            Self::MapRange(e) => write!(f, "mapped buffer range could not be read: {e}"),
            Self::NotSubmitted => write!(f, "the GPU did not accept the submission"),
            Self::EmptyRead => write!(f, "a read of zero elements was requested"),
        }
    }
}

impl std::error::Error for ComputeWaitError {}

/// Creates a compute pipeline from inline WGSL source with a single entry point.
///
/// Lets `wgpu` infer the bind group layout from the shader (`layout: None`) -- every
/// self-test kernel binds a small, fixed set of buffers, so hand-declaring a
/// [`wgpu::BindGroupLayout`] has no benefit. Uses default compilation options, so any
/// `override` declarations keep their defaults -- see
/// [`create_compute_pipeline_with_constants`] to set them.
///
/// # Panics
///
/// On a device without failure handlers, panics if `wgsl_source` fails to parse/validate, or
/// `entry_point` doesn't name a `@compute` entry point -- a bad shader here is a bug in this
/// crate, not runtime input. A device from `GpuContext::acquire` installs handlers that record
/// the error instead (`GpuContext::failure`) and hand back an invalid pipeline, so a caller that
/// must not run on one checks `failure()` afterwards.
#[must_use]
pub fn create_compute_pipeline(
    device: &wgpu::Device,
    label: &str,
    wgsl_source: &str,
    entry_point: &str,
) -> wgpu::ComputePipeline {
    create_compute_pipeline_with_constants(device, label, wgsl_source, entry_point, &[])
}

/// Like [`create_compute_pipeline`], but also sets `constants` on
/// [`wgpu::PipelineCompilationOptions`] -- WGSL `override` name/value pairs resolved at
/// pipeline creation.
///
/// The material-class pipelines of `GpuFrameRenderer` fix `MATERIAL_CLASS` this way, so the
/// compiler can drop the per-ray state of the other material classes.
///
/// # Panics
///
/// Same as [`create_compute_pipeline`], plus if `constants` names an identifier with no
/// matching `override`, or a value that doesn't fit its declared type.
#[must_use]
pub fn create_compute_pipeline_with_constants(
    device: &wgpu::Device,
    label: &str,
    wgsl_source: &str,
    entry_point: &str,
    constants: &[(&str, f64)],
) -> wgpu::ComputePipeline {
    create_compute_pipeline_cached(device, None, label, wgsl_source, entry_point, constants)
}

/// Names the pipeline being compiled when a panic unwinds out of wgpu.
///
/// naga's backends panic rather than return an error on IR they cannot lower (for example
/// "Expression [89] is not cached!"), and that message names neither the kernel nor the
/// material class. The guard prints both as the panic unwinds through
/// [`create_compute_pipeline_cached`].
struct CompileTrace<'a> {
    label: &'a str,
    entry_point: &'a str,
    constants: &'a [(&'a str, f64)],
}

impl Drop for CompileTrace<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!(
                "panic while compiling compute pipeline `{}` (entry point `{}`, pipeline constants {:?})",
                self.label, self.entry_point, self.constants
            );
        }
    }
}

/// Like [`create_compute_pipeline_with_constants`], but compiles through `cache` when one
/// is given (see [`create_persisted_compute_pipeline`]). `None` is the uncached call.
///
/// # Panics
///
/// Same as [`create_compute_pipeline_with_constants`].
#[must_use]
pub fn create_compute_pipeline_cached(
    device: &wgpu::Device,
    cache: Option<&wgpu::PipelineCache>,
    label: &str,
    wgsl_source: &str,
    entry_point: &str,
    constants: &[(&str, f64)],
) -> wgpu::ComputePipeline {
    let _trace = CompileTrace {
        label,
        entry_point,
        constants,
    };
    // A driver compile has no timeout: in a test build the watchdog names a stuck one.
    #[cfg(all(test, not(target_arch = "wasm32")))]
    let _watch = super::test_support::watch(
        &format!("compiling the compute pipeline `{label}` (entry point `{entry_point}`)"),
        super::test_support::PIPELINE_COMPILE_BOUND,
    );
    tracing::info!(
        label,
        entry_point,
        ?constants,
        "GPU pipeline compilation started"
    );
    let class = constants_class_name(constants);
    // The first compile of each kernel and class in this process is a breadcrumb step.
    let _step = crate::diag::first_time(crate::diag::StepKind::Compile, label, class).then(|| {
        crate::diag::enter(&crate::diag::Step {
            kind: crate::diag::StepKind::Compile,
            engine: None,
            label,
            class,
        })
    });
    tracing::info!(
        target: crate::diag::TRACER_TARGET,
        kernel = label,
        class,
        entry_point,
        "compile start"
    );
    #[cfg(not(target_arch = "wasm32"))]
    let started = std::time::Instant::now();
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(label),
        source: wgpu::ShaderSource::Wgsl(wgsl_source.into()),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some(label),
        layout: None,
        module: &shader,
        entry_point: Some(entry_point),
        compilation_options: wgpu::PipelineCompilationOptions {
            constants,
            zero_initialize_workgroup_memory: true,
        },
        cache,
    });
    #[cfg(not(target_arch = "wasm32"))]
    {
        let elapsed = started.elapsed();
        #[cfg(any(test, feature = "gpu-bench-telemetry"))]
        super::bench_timing::pipeline_created(elapsed);
        let ms = elapsed.as_millis();
        tracing::info!(label, elapsed_ms = ms, "GPU pipeline compilation finished");
        tracing::info!(
            target: crate::diag::TRACER_TARGET,
            kernel = label,
            class,
            entry_point,
            ms,
            "compile finished"
        );
    }
    #[cfg(target_arch = "wasm32")]
    {
        tracing::info!(label, "GPU pipeline compilation finished");
        tracing::info!(
            target: crate::diag::TRACER_TARGET,
            kernel = label,
            class,
            entry_point,
            "compile finished"
        );
    }
    pipeline
}

/// The pass class a pipeline's override constants select, as a word, or "" for none.
///
/// Reads `MATERIAL_CLASS` (the class value's kind bits, see
/// `frame::material_class::pipeline_constants`).
fn constants_class_name(constants: &[(&str, f64)]) -> &'static str {
    constants
        .iter()
        .find(|(name, _)| *name == "MATERIAL_CLASS")
        .map_or("", |(_, value)| class_kind_name(kind_bits_of(*value)))
}

/// The kind bits (0..=3) a `MATERIAL_CLASS` constant value rounds to, clamped, without a cast:
/// half-way values round up, anything below 0.5 (also a negative or NaN) is 0.
const fn kind_bits_of(value: f64) -> u32 {
    if value >= 2.5 {
        3
    } else if value >= 1.5 {
        2
    } else if value >= 0.5 {
        1
    } else {
        0
    }
}

/// The word for a class value's kind bits (`class & material_class::KIND_MASK`): "isotropic",
/// "uniaxial", "biaxial", or "" for the generic kind.
#[must_use]
pub(crate) const fn class_kind_name(kind: u32) -> &'static str {
    match kind {
        1 => "isotropic",
        2 => "uniaxial",
        3 => "biaxial",
        _ => "",
    }
}

mod validated_pipeline;
#[cfg(all(test, not(target_arch = "wasm32")))]
pub(super) use validated_pipeline::validate_compute_pipeline_in;
pub(super) use validated_pipeline::{PipelineSource, ValidatedPipeline, validate_compute_pipeline};

/// Compiles a compute pipeline through its own persistent cache shard.
///
/// The shard belongs to this shader, entry point and override set, so other
/// renderers cannot overwrite its variants.
/// Devices without `PIPELINE_CACHE` follow normal uncached compilation.
///
/// # Panics
///
/// Same shader validation requirements as [`create_compute_pipeline`].
#[must_use]
pub fn create_persisted_compute_pipeline(
    device: &wgpu::Device,
    adapter_info: &wgpu::AdapterInfo,
    label: &str,
    wgsl_source: &str,
    entry_point: &str,
    constants: &[(&str, f64)],
) -> wgpu::ComputePipeline {
    create_persisted_compute_pipeline_in(
        super::pipeline_cache::folder(),
        device,
        adapter_info,
        label,
        wgsl_source,
        entry_point,
        constants,
    )
}

/// [`create_persisted_compute_pipeline`] with the shard files below `folder`.
pub(super) fn create_persisted_compute_pipeline_in(
    folder: Option<&Path>,
    device: &wgpu::Device,
    adapter_info: &wgpu::AdapterInfo,
    label: &str,
    wgsl_source: &str,
    entry_point: &str,
    constants: &[(&str, f64)],
) -> wgpu::ComputePipeline {
    if !device.features().contains(wgpu::Features::PIPELINE_CACHE) {
        return create_compute_pipeline_with_constants(
            device,
            label,
            wgsl_source,
            entry_point,
            constants,
        );
    }
    let shard = super::pipeline_cache::shard_key(wgsl_source, entry_point, constants);
    let opened = create_pipeline_cache_shard(folder, device, adapter_info, &shard);
    let pipeline = create_compute_pipeline_cached(
        device,
        opened.as_ref().map(|(cache, _)| cache),
        label,
        wgsl_source,
        entry_point,
        constants,
    );
    if let Some((cache, file)) = &opened {
        let _save = cache_step(crate::diag::StepKind::CacheSave, &shard);
        file.persist(cache);
    }
    pipeline
}

/// A breadcrumb step for one cache action on `shard`: loading, creating or saving its cache.
///
/// The label is the shard key, never a path.
fn cache_step(kind: crate::diag::StepKind, shard: &str) -> crate::diag::StepGuard {
    crate::diag::enter(&crate::diag::Step {
        kind,
        engine: None,
        label: shard,
        class: "",
    })
}

/// Whether a pipeline shard gets a cache object: the device offers `PIPELINE_CACHE` and a cache
/// folder is set.
///
/// Without a folder nothing would be loaded or saved, so the driver call is skipped.
const fn shard_cache_wanted(device_offers_cache: bool, folder_set: bool) -> bool {
    device_offers_cache && folder_set
}

/// An in-memory cache for callers that share one across multiple pipeline builds.
///
/// Use [`create_persisted_compute_pipeline`] for persistent, isolated variant shards.
/// Returns `None` when `PIPELINE_CACHE` is not enabled on the device.
#[must_use]
pub fn create_pipeline_cache(device: &wgpu::Device) -> Option<wgpu::PipelineCache> {
    if !device.features().contains(wgpu::Features::PIPELINE_CACHE) {
        return None;
    }
    // SAFETY: no initial driver data is supplied.
    Some(unsafe {
        device.create_pipeline_cache(&wgpu::PipelineCacheDescriptor {
            label: Some("pleochroma session pipeline cache"),
            data: None,
            fallback: true,
        })
    })
}

/// Creates a cache for one pipeline identity; wgpu checks driver compatibility. Also returns the
/// opened shard, which holds the blob loaded from disk and saves the driver's data after the
/// build. `None` without the device feature or without a `folder`.
fn create_pipeline_cache_shard(
    folder: Option<&Path>,
    device: &wgpu::Device,
    adapter_info: &wgpu::AdapterInfo,
    shard: &str,
) -> Option<(wgpu::PipelineCache, Shard)> {
    if !shard_cache_wanted(
        device.features().contains(wgpu::Features::PIPELINE_CACHE),
        folder.is_some(),
    ) {
        return None;
    }
    // A miss is counted by the open, before the compile starts, so the shader cache card can
    // come up during it.
    let opened = {
        let _load = cache_step(crate::diag::StepKind::CacheLoad, shard);
        Shard::open(folder?, adapter_info, shard)
    };
    // The cache object is made before the kernel's failure check, and a failure to make one
    // never rejects a kernel: wgpu returns the object, and a device error it raises is read by
    // the caller's own check after the build.
    let _create = cache_step(crate::diag::StepKind::CacheCreate, shard);
    // SAFETY: data comes from get_data in the application-controlled cache
    // directory. wgpu's cache header validation and fallback reject incompatible
    // or corrupt blobs; shader and pipeline validation stay enabled on every load.
    let cache = unsafe {
        device.create_pipeline_cache(&wgpu::PipelineCacheDescriptor {
            label: Some("pleochroma gpu pipeline shard"),
            data: opened.loaded(),
            fallback: true,
        })
    };
    Some((cache, opened))
}

/// Uploads `data` into a new buffer with `usage` via
/// [`wgpu::util::DeviceExt::create_buffer_init`].
#[must_use]
pub fn upload<T: bytemuck::Pod>(
    device: &wgpu::Device,
    label: &str,
    data: &[T],
    usage: wgpu::BufferUsages,
) -> wgpu::Buffer {
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some(label),
        contents: bytemuck::cast_slice(data),
        usage,
    })
}

/// A buffer created for an upload could not be mapped, or its contents do not fit the GPU's
/// 32-bit sizes, so the frame cannot be submitted.
#[derive(Debug)]
pub(crate) struct UploadError {
    label: String,
    source: UploadCause,
}

/// Why an upload failed.
#[derive(Debug)]
enum UploadCause {
    /// The initial mapping of the new buffer failed (a destroyed device, a memory failure).
    Map(wgpu::MapRangeError),
    /// A size does not fit the `u32` the shader reads; the data cannot be uploaded at all.
    TooLarge(String),
}

impl std::fmt::Display for UploadCause {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Map(source) => write!(f, "{source}"),
            Self::TooLarge(what) => write!(f, "{what} does not fit a 32-bit GPU size"),
        }
    }
}

impl std::fmt::Display for UploadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.source {
            UploadCause::Map(source) => {
                write!(
                    f,
                    "initial mapping of {} failed before dispatch: {source}",
                    self.label
                )
            }
            too_large @ UploadCause::TooLarge(_) => {
                write!(f, "upload of {}: {too_large}", self.label)
            }
        }
    }
}

impl std::error::Error for UploadError {}

/// `value` as the `u32` a GPU struct carries, or the typed upload error naming `what`.
///
/// # Errors
///
/// [`UploadError`] when `value` exceeds `u32::MAX`.
pub(crate) fn gpu_size(value: usize, label: &str, what: &str) -> Result<u32, UploadError> {
    u32::try_from(value).map_err(|_| UploadError {
        label: label.to_owned(),
        source: UploadCause::TooLarge(what.to_owned()),
    })
}

impl UploadError {
    /// Keep a validation or memory decline recoverable and preserve any earlier device error.
    /// A destroyed device can fail the map before its deferred loss callback fires.
    pub(crate) fn classify<E>(
        &self,
        ctx: &super::GpuContext,
        declined: fn(String) -> E,
        lost: fn(String) -> E,
    ) -> E {
        use super::context::GpuFailure;

        if matches!(self.source, UploadCause::TooLarge(_)) {
            return declined(self.to_string());
        }
        let symptom = format!("{}: {self}", ComputeWaitError::NotSubmitted);
        match ctx.classify_failed_operation(&symptom) {
            GpuFailure::Declined(detail) => declined(detail),
            GpuFailure::Lost(detail) => lost(detail),
        }
    }
}

/// Like `create_buffer_init`, but propagate the map error instead of assuming a valid device.
/// Empty buffers are never mapped and only the unpadded bytes are copied.
pub(crate) fn try_upload<T: bytemuck::Pod>(
    device: &wgpu::Device,
    label: &str,
    data: &[T],
    usage: wgpu::BufferUsages,
) -> Result<wgpu::Buffer, UploadError> {
    let bytes = bytemuck::cast_slice::<T, u8>(data);
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: (bytes.len() as u64).next_multiple_of(wgpu::COPY_BUFFER_ALIGNMENT),
        usage,
        mapped_at_creation: !bytes.is_empty(),
    });
    if !bytes.is_empty() {
        buffer
            .get_mapped_range_mut(..)
            .map_err(|source| UploadError {
                label: label.to_owned(),
                source: UploadCause::Map(source),
            })?
            .slice(..bytes.len())
            .copy_from_slice(bytes);
        buffer.unmap();
    }
    Ok(buffer)
}

/// Creates a new, zero-initialized buffer sized for `count` `T`s with `usage`.
///
/// Used for self-test output buffers: starting from known zeros makes a byte the
/// kernel fails to write (e.g. a struct-layout mismatch clobbering padding)
/// distinguishable from allocator garbage.
#[must_use]
pub fn zeroed_buffer<T: bytemuck::Pod>(
    device: &wgpu::Device,
    label: &str,
    count: usize,
    usage: wgpu::BufferUsages,
) -> wgpu::Buffer {
    // A created buffer is zero-filled by the API's own guarantee, so no host vector of zeros is
    // built and copied (64 MiB twice for a grown chunk output).
    let bytes = (count * size_of::<T>()) as wgpu::BufferAddress;
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: bytes.next_multiple_of(wgpu::COPY_BUFFER_ALIGNMENT),
        usage,
        mapped_at_creation: false,
    })
}

/// Blocking readback of `count` `T`s from a `COPY_SRC` buffer, without the failure check.
///
/// Self-test code calls `GpuContext::checked_readback`, which runs this and then fails on a GPU
/// error the context recorded; only `renderer::gpu::context` calls this function.
///
/// Copies into a fresh `MAP_READ` staging buffer, submits, blocks (bounded by
/// [`SELF_TEST_WAIT_TIMEOUT`]) on the poll, and returns the mapped bytes reinterpreted as `T`.
/// Self-test only; the wait is bounded, and a failure comes back as an error.
///
/// The poll waits for the copy's own submission, so it also covers every earlier submission on the
/// queue, such as a dispatch queued just before, which can run longer than a
/// production chunk. That is why this uses the self-test bound rather than [`GPU_WAIT_TIMEOUT`].
/// A submission another thread makes later is not waited for. `count == 0` returns an empty
/// vector without touching the device.
///
/// # Errors
///
/// [`ComputeWaitError::NotSubmitted`] if the copy is not submitted, [`ComputeWaitError::Poll`],
/// [`ComputeWaitError::MapTimeout`], [`ComputeWaitError::Map`] or
/// [`ComputeWaitError::MapRange`] if the wait or the mapping fails.
#[cfg(all(any(test, feature = "gpu-self-test"), not(target_arch = "wasm32")))]
pub(in crate::renderer::gpu) fn readback<T: bytemuck::Pod>(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    source: &wgpu::Buffer,
    count: usize,
) -> Result<Vec<T>, ComputeWaitError> {
    if count == 0 {
        return Ok(Vec::new());
    }
    let (staging, copy_index) = copy_to_staging::<T>(
        device,
        queue,
        source,
        count,
        "pleochroma gpu self-test readback",
    )?;
    let rx = begin_map_read(&staging);
    finish_map_read_within::<T>(device, &staging, copy_index, &rx, SELF_TEST_WAIT_TIMEOUT)
}

/// Dispatches `pipeline` once with a single bind group (group 0), then blocks until the
/// GPU finishes (bounded by [`GPU_WAIT_TIMEOUT`]).
///
/// Self-test only: a failed wait comes back as an error, which the self-check carries up to its
/// report; a production path uses [`dispatch`] with its own wait.
///
/// # Errors
///
/// As [`dispatch_and_wait_for`].
#[cfg(all(any(test, feature = "gpu-self-test"), not(target_arch = "wasm32")))]
pub fn dispatch_and_wait(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    pipeline: &wgpu::ComputePipeline,
    bind_group: &wgpu::BindGroup,
    workgroups: (u32, u32, u32),
) -> Result<(), ComputeWaitError> {
    dispatch_and_wait_for(
        device,
        queue,
        pipeline,
        bind_group,
        workgroups,
        GPU_WAIT_TIMEOUT,
    )
}

/// The blocking one-shot dispatch with its own bound on the wait. Present in the unit tests and
/// with the `gpu-self-test` feature.
///
/// # Errors
///
/// [`ComputeWaitError::NotSubmitted`] if the queue did not start the dispatch,
/// [`ComputeWaitError::Poll`] if the device poll timed out or failed.
#[cfg(all(any(test, feature = "gpu-self-test"), not(target_arch = "wasm32")))]
pub fn dispatch_and_wait_for(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    pipeline: &wgpu::ComputePipeline,
    bind_group: &wgpu::BindGroup,
    workgroups: (u32, u32, u32),
    timeout: Duration,
) -> Result<(), ComputeWaitError> {
    let submission = dispatch(device, queue, pipeline, bind_group, workgroups)?;
    wait_for_submission(device, submission, timeout)
}

/// Builds a single-group bind group from `(binding, buffer)` pairs, using `pipeline`'s
/// auto-inferred layout for group 0 (see [`create_compute_pipeline`]'s `layout: None`).
#[must_use]
pub fn bind_buffers(
    device: &wgpu::Device,
    label: &str,
    pipeline: &wgpu::ComputePipeline,
    buffers: &[(u32, &wgpu::Buffer)],
) -> wgpu::BindGroup {
    let layout = pipeline.get_bind_group_layout(0);
    let entries: Vec<wgpu::BindGroupEntry<'_>> = buffers
        .iter()
        .map(|(binding, buffer)| wgpu::BindGroupEntry {
            binding: *binding,
            resource: buffer.as_entire_binding(),
        })
        .collect();
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some(label),
        layout: &layout,
        entries: &entries,
    })
}

/// Like [`bind_buffers`], but each entry may bind an explicit BYTE size rather than the
/// buffer's whole allocation.
///
/// `renderer::gpu::frame`'s persistent scene buffers (`planes`/`facet_finishes`) are
/// grown-never-shrunk across frames -- a buffer can be LARGER than the live scene
/// currently bound to it. Binding the whole (possibly stale, larger) allocation via
/// [`bind_buffers`]'s `as_entire_binding` would make the shader's `arrayLength(&planes)`
/// see the buffer's full capacity rather than the live element count. Passing
/// `Some(bytes)` here binds exactly the first `bytes` bytes instead; `None` binds the
/// whole buffer, identical to [`bind_buffers`].
///
/// `Some(0)` degenerates to `None` (binding the whole buffer) rather than a genuine
/// empty range -- `wgpu::BufferSize` cannot represent zero, and in practice this crate
/// never dispatches a zero-facet scene, so the fallback is unreachable in normal use.
#[must_use]
pub fn bind_buffers_sized(
    device: &wgpu::Device,
    label: &str,
    pipeline: &wgpu::ComputePipeline,
    buffers: &[(u32, &wgpu::Buffer, Option<wgpu::BufferAddress>)],
) -> wgpu::BindGroup {
    debug_assert!(
        buffers.iter().all(|&(_, _, size)| size != Some(0)),
        "a zero byte size would bind the whole buffer; callers never bind an empty range"
    );
    let layout = pipeline.get_bind_group_layout(0);
    let entries: Vec<wgpu::BindGroupEntry<'_>> = buffers
        .iter()
        .map(|(binding, buffer, size)| wgpu::BindGroupEntry {
            binding: *binding,
            resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                buffer,
                offset: 0,
                size: size.and_then(wgpu::BufferSize::new),
            }),
        })
        .collect();
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some(label),
        layout: &layout,
        entries: &entries,
    })
}

#[cfg(test)]
mod tests;
