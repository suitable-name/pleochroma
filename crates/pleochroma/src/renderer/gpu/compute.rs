//! Minimal compute-pipeline harness shared by every `gpu`-feature self-test.
//!
//! Shader-module/pipeline creation, POD buffer upload, and blocking storage-buffer
//! readback, used across `renderer::gpu`. Generic `wgpu` plumbing, not specific to
//! `pleochroma`'s physics -- no render passes, no textures, no async scheduling beyond
//! a single blocking [`wgpu::Device::poll`] per readback.

use std::time::Duration;

use wgpu::util::DeviceExt;

/// Bound on every production-path GPU wait.
///
/// It covers the device poll and the map callback of [`finish_map_read`] and
/// [`finish_map_read_into`], and the device poll of the frame renderer's own waits. The
/// self-test helpers `dispatch_and_wait` (this bound) and `readback`
/// (`SELF_TEST_WAIT_TIMEOUT`) panic when the wait fails, so no production path calls them; they
/// exist only with the feature `gpu-self-test` and in unit tests.
///
/// Without a bound a hung driver blocks forever. 4 s sits well above the ~50 ms per-chunk target
/// (`TARGET_CHUNK_MS`) even on a slow integrated GPU, and the production readers surface a
/// wedged driver as `GpuFrameError::DeviceLost`. Beam fragment chunks wait with the longer
/// `BEAM_CHUNK_WAIT_TIMEOUT` (`gpu::beam::fragments`) because they exceed that target.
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
        let ms = started.elapsed().as_millis();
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
        .map_or("", |(_, value)| {
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "the value is clamped to 0..=3 first"
            )]
            let kind = value.round().clamp(0.0, 3.0) as u32;
            class_kind_name(kind)
        })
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
    let (cache, loaded) = create_pipeline_cache_shard(device, adapter_info, &shard);
    let pipeline = create_compute_pipeline_cached(
        device,
        cache.as_ref(),
        label,
        wgsl_source,
        entry_point,
        constants,
    );
    if let Some(cache) = &cache {
        let _save = cache_step(crate::diag::StepKind::CacheSave, &shard);
        super::pipeline_cache::persist(cache, adapter_info, &shard, loaded.as_deref());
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
pub fn create_pipeline_cache(
    device: &wgpu::Device,
    _adapter_info: &wgpu::AdapterInfo,
) -> Option<wgpu::PipelineCache> {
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
/// blob loaded from disk, so [`super::pipeline_cache::persist`] can skip an unchanged rewrite.
fn create_pipeline_cache_shard(
    device: &wgpu::Device,
    adapter_info: &wgpu::AdapterInfo,
    shard: &str,
) -> (Option<wgpu::PipelineCache>, Option<Vec<u8>>) {
    let configured = super::pipeline_cache::configured();
    if !shard_cache_wanted(
        device.features().contains(wgpu::Features::PIPELINE_CACHE),
        configured,
    ) {
        return (None, None);
    }
    let blob = {
        let _load = cache_step(crate::diag::StepKind::CacheLoad, shard);
        super::pipeline_cache::load_blob(adapter_info, shard)
    };
    // Count the miss before the compile starts, so the shader cache card can come up during it.
    #[cfg(not(target_arch = "wasm32"))]
    if blob.is_none() {
        super::pipeline_cache::note_missing_blob();
    }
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
            data: blob.as_deref(),
            fallback: true,
        })
    };
    (Some(cache), blob)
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
    let zeros = vec![T::zeroed(); count];
    upload(device, label, &zeros, usage)
}

/// Blocking readback of `count` `T`s from a `COPY_SRC` buffer.
///
/// Copies into a fresh `MAP_READ` staging buffer, submits, blocks (bounded by
/// [`SELF_TEST_WAIT_TIMEOUT`]) on the poll, and returns the mapped bytes reinterpreted as `T`.
/// Self-test only: it panics (unlike [`finish_map_read`]), but the wait is still bounded.
///
/// The poll waits for the copy's own submission, so it also covers every earlier submission on the
/// queue, such as a beam fragment dispatch queued just before, which can run longer than a
/// production chunk. That is why this uses the self-test bound rather than [`GPU_WAIT_TIMEOUT`].
/// A submission another thread makes later is not waited for. `count == 0` returns an empty
/// vector without touching the device.
///
/// # Panics
///
/// Panics if the device poll times out or errors, or the buffer never finishes mapping.
#[cfg(any(test, feature = "gpu-self-test"))]
#[must_use]
pub fn readback<T: bytemuck::Pod>(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    source: &wgpu::Buffer,
    count: usize,
) -> Vec<T> {
    if count == 0 {
        return Vec::new();
    }
    let byte_len = (count * size_of::<T>()) as wgpu::BufferAddress;
    let staging = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("pleochroma gpu self-test readback staging buffer"),
        size: byte_len,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });

    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("pleochroma gpu self-test readback encoder"),
    });
    encoder.copy_buffer_to_buffer(source, 0, &staging, 0, byte_len);
    let copy_index = queue.submit(Some(encoder.finish()));

    let slice = staging.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |result| {
        let _ = tx.send(result);
    });
    device
        .poll(wgpu::PollType::Wait {
            submission_index: Some(copy_index),
            timeout: Some(SELF_TEST_WAIT_TIMEOUT),
        })
        .unwrap_or_else(|error| {
            panic!(
                "device poll failed or timed out during readback of {count} x {} bytes \
                 (bound {SELF_TEST_WAIT_TIMEOUT:?}): {error}",
                size_of::<T>()
            )
        });
    rx.recv_timeout(SELF_TEST_WAIT_TIMEOUT)
        .expect("map_async callback did not fire within SELF_TEST_WAIT_TIMEOUT")
        .expect("failed to map readback staging buffer");

    let out = {
        let data = slice
            .get_mapped_range()
            .expect("staging buffer should be mapped at this point");
        bytemuck::cast_slice::<u8, T>(&data).to_vec()
    };
    staging.unmap();
    out
}

/// Dispatches `pipeline` once with a single bind group (group 0), then blocks until the
/// GPU finishes (bounded by [`GPU_WAIT_TIMEOUT`]).
///
/// Self-test only: it panics on a failed wait (unlike [`finish_map_read`]); a production path
/// uses [`dispatch`] with its own wait that returns an error.
///
/// # Panics
///
/// Panics if the device poll times out or reports an error.
#[cfg(any(test, feature = "gpu-self-test"))]
pub fn dispatch_and_wait(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    pipeline: &wgpu::ComputePipeline,
    bind_group: &wgpu::BindGroup,
    workgroups: (u32, u32, u32),
) {
    dispatch_and_wait_for(
        device,
        queue,
        pipeline,
        bind_group,
        workgroups,
        GPU_WAIT_TIMEOUT,
    );
}

/// The blocking one-shot dispatch with its own bound on the wait. Present in the unit tests and
/// with the `gpu-self-test` feature.
///
/// # Panics
///
/// Panics if the device poll times out or reports an error.
#[cfg(any(test, feature = "gpu-self-test"))]
pub fn dispatch_and_wait_for(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    pipeline: &wgpu::ComputePipeline,
    bind_group: &wgpu::BindGroup,
    workgroups: (u32, u32, u32),
    timeout: Duration,
) {
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("pleochroma gpu self-test dispatch encoder"),
    });
    {
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("pleochroma gpu self-test compute pass"),
            timestamp_writes: None,
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, bind_group, &[]);
        pass.dispatch_workgroups(workgroups.0, workgroups.1, workgroups.2);
    }
    let submission = queue.submit(Some(encoder.finish()));
    device
        .poll(wgpu::PollType::Wait {
            submission_index: Some(submission),
            timeout: Some(timeout),
        })
        .expect("device poll failed or timed out during dispatch");
}

/// The non-blocking counterpart to the self-tests' blocking dispatch: submits `pipeline` once
/// but does not poll or wait.
///
/// `GpuFrameRenderer`'s chunked dispatch pairs this with
/// [`copy_to_staging`]/[`begin_map_read`]/[`finish_map_read`] to queue a chunk's work
/// without stalling the CPU.
#[must_use]
pub fn dispatch(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    pipeline: &wgpu::ComputePipeline,
    bind_group: &wgpu::BindGroup,
    workgroups: (u32, u32, u32),
) -> wgpu::SubmissionIndex {
    dispatch_with(device, queue, pipeline, bind_group, workgroups, || {})
}

/// [`dispatch`], calling `on_encoded` once the command buffer is finished and just before it
/// is submitted -- the seam `renderer::gpu::timing` splits encode time from submit time
/// with. The commands recorded are exactly [`dispatch`]'s.
#[must_use]
pub(crate) fn dispatch_with(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    pipeline: &wgpu::ComputePipeline,
    bind_group: &wgpu::BindGroup,
    workgroups: (u32, u32, u32),
    on_encoded: impl FnOnce(),
) -> wgpu::SubmissionIndex {
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("pleochroma gpu pipelined dispatch encoder"),
    });
    {
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("pleochroma gpu pipelined compute pass"),
            timestamp_writes: None,
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, bind_group, &[]);
        pass.dispatch_workgroups(workgroups.0, workgroups.1, workgroups.2);
    }
    let commands = encoder.finish();
    on_encoded();
    queue.submit(Some(commands))
}

/// Submits a copy of `count` `T`s from `source` (must carry `COPY_SRC`) into a fresh
/// `MAP_READ` staging buffer, without blocking or mapping.
///
/// Pairs with [`begin_map_read`]/[`finish_map_read`] so the eventual blocking wait
/// overlaps later queued GPU work rather than idling.
///
/// A zero `count` makes a zero-size staging buffer. `Buffer::slice(..)` accepts it (wgpu 30's
/// bounds check allows an empty range), but nothing is gained by mapping it, so callers skip an
/// empty read.
#[must_use]
pub fn copy_to_staging<T: bytemuck::Pod>(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    source: &wgpu::Buffer,
    count: usize,
    label: &str,
) -> (wgpu::Buffer, wgpu::SubmissionIndex) {
    let byte_len = (count * size_of::<T>()) as wgpu::BufferAddress;
    let staging = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: byte_len,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("pleochroma gpu pipelined readback copy encoder"),
    });
    encoder.copy_buffer_to_buffer(source, 0, &staging, 0, byte_len);
    let index = queue.submit(Some(encoder.finish()));
    (staging, index)
}

/// Begins the async map for a staging buffer created by [`copy_to_staging`]. Returns a
/// receiver that resolves once [`finish_map_read`] drives the device's callbacks.
///
/// Splitting "begin" from "block until done" lets a caller queue several chunks before
/// blocking on any one.
#[must_use]
pub fn begin_map_read(
    staging: &wgpu::Buffer,
) -> std::sync::mpsc::Receiver<Result<(), wgpu::BufferAsyncError>> {
    let (tx, rx) = std::sync::mpsc::channel();
    staging
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |result| {
            let _ = tx.send(result);
        });
    rx
}

/// Blocks (bounded by [`GPU_WAIT_TIMEOUT`]) until `staging`'s producing submission completes.
///
/// Then it reads the buffer back and unmaps it. `copy_index` comes from [`copy_to_staging`] and
/// `rx` from [`begin_map_read`].
///
/// The read-back length is whatever `count` [`copy_to_staging`] sized `staging` for. Waiting on
/// `copy_index` rather than the latest submission avoids also waiting for later queued chunks.
/// Every failure returns [`ComputeWaitError`] rather than panicking, so the caller can report
/// `GpuFrameError::DeviceLost`.
///
/// # Errors
///
/// [`ComputeWaitError`] if the poll times out or errors, the mapping callback doesn't
/// resolve in time, the callback reports failure, or the mapped range can't be read.
pub fn finish_map_read<T: bytemuck::Pod>(
    device: &wgpu::Device,
    staging: &wgpu::Buffer,
    copy_index: wgpu::SubmissionIndex,
    rx: &std::sync::mpsc::Receiver<Result<(), wgpu::BufferAsyncError>>,
) -> Result<Vec<T>, ComputeWaitError> {
    device
        .poll(wgpu::PollType::Wait {
            submission_index: Some(copy_index),
            timeout: Some(GPU_WAIT_TIMEOUT),
        })
        .map_err(ComputeWaitError::Poll)?;
    rx.recv_timeout(GPU_WAIT_TIMEOUT)
        .map_err(|_| ComputeWaitError::MapTimeout)?
        .map_err(ComputeWaitError::Map)?;

    let out = {
        let data = staging
            .slice(..)
            .get_mapped_range()
            .map_err(ComputeWaitError::MapRange)?;
        bytemuck::cast_slice::<u8, T>(&data).to_vec()
    };
    staging.unmap();
    Ok(out)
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

/// Replaces `out`'s contents with the first `count` elements of `src` (clamped to
/// `src.len()`) and returns the number of elements copied.
///
/// A pure helper (no GPU access) so the "copy only the live prefix of a grown-never-shrunk
/// staging buffer" rule of [`finish_map_read_into`] is unit-testable. It clamps silently;
/// the caller decides whether a short source is a bug.
fn copy_prefix<T: Copy>(src: &[T], count: usize, out: &mut Vec<T>) -> usize {
    let n = count.min(src.len());
    out.clear();
    out.extend_from_slice(&src[..n]);
    n
}

/// Like [`finish_map_read`], but copies only the first `count` elements into a
/// caller-provided `Vec<T>`, reusing its allocation.
///
/// `GpuFrameRenderer::drain_pending_chunk` passes one scratch `Vec<f32>` for every chunk.
/// `count` is the chunk's live element count: staging buffers only grow, so the mapped range
/// can be far larger than this chunk wrote, and copying all of it would waste bandwidth and
/// skew the timing measurement. The mapping still covers the whole buffer. After a successful
/// call `out.len() == count`.
///
/// # Errors
///
/// Same conditions as [`finish_map_read`]'s, and [`ComputeWaitError::ShortStaging`] when the
/// staging buffer holds fewer than `count` elements (`out` then holds what it had).
pub fn finish_map_read_into<T: bytemuck::Pod>(
    device: &wgpu::Device,
    staging: &wgpu::Buffer,
    copy_index: wgpu::SubmissionIndex,
    rx: &std::sync::mpsc::Receiver<Result<(), wgpu::BufferAsyncError>>,
    out: &mut Vec<T>,
    count: usize,
) -> Result<(), ComputeWaitError> {
    let mut mark = super::timing::Mark::now();
    device
        .poll(wgpu::PollType::Wait {
            submission_index: Some(copy_index),
            timeout: Some(GPU_WAIT_TIMEOUT),
        })
        .map_err(ComputeWaitError::Poll)?;
    mark.lap(super::timing::Slot::PollWait);
    rx.recv_timeout(GPU_WAIT_TIMEOUT)
        .map_err(|_| ComputeWaitError::MapTimeout)?
        .map_err(ComputeWaitError::Map)?;
    mark.lap(super::timing::Slot::MapRecv);

    let copied = {
        let data = staging
            .slice(..)
            .get_mapped_range()
            .map_err(ComputeWaitError::MapRange)?;
        let src: &[T] = bytemuck::cast_slice(&data);
        copy_prefix(src, count, out)
    };
    staging.unmap();
    mark.lap(super::timing::Slot::MapCopy);
    if copied < count {
        return Err(ComputeWaitError::ShortStaging {
            copied,
            expected: count,
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{class_kind_name, constants_class_name, copy_prefix, shard_cache_wanted};

    /// A shard gets a cache object only with the device feature and a cache folder.
    #[test]
    fn a_shard_cache_needs_the_feature_and_a_folder() {
        assert!(shard_cache_wanted(true, true));
        assert!(!shard_cache_wanted(true, false));
        assert!(!shard_cache_wanted(false, true));
        assert!(!shard_cache_wanted(false, false));
    }

    /// Without a cache folder `create_pipeline_cache_shard` creates no cache object and loads no
    /// blob, whatever the device offers.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn without_a_folder_no_cache_object_is_created() {
        if crate::renderer::gpu::pipeline_cache::configured() {
            // Another test of this binary set a folder: the skip cannot be observed.
            return;
        }
        let Some(ctx) = crate::renderer::gpu::test_support::require_gpu() else {
            return;
        };
        let (cache, blob) =
            super::create_pipeline_cache_shard(&ctx.device, &ctx.adapter.get_info(), "shard");
        assert!(cache.is_none());
        assert!(blob.is_none());
    }

    /// The pass class words follow the kind bits of the pipeline constants.
    #[test]
    fn the_class_word_follows_the_material_class_constant() {
        assert_eq!(class_kind_name(1), "isotropic");
        assert_eq!(class_kind_name(2), "uniaxial");
        assert_eq!(class_kind_name(3), "biaxial");
        assert_eq!(class_kind_name(0), "");
        assert_eq!(constants_class_name(&[("MATERIAL_CLASS", 2.0)]), "uniaxial");
        assert_eq!(constants_class_name(&[("SCATTER_NEE", 1.0)]), "");
        assert_eq!(constants_class_name(&[]), "");
    }

    #[test]
    fn copy_prefix_copies_only_the_live_prefix() {
        let src = [1.0_f32, 2.0, 3.0, 9.0, 9.0, 9.0];
        let mut out = vec![7.0_f32; 10];
        let n = copy_prefix(&src, 3, &mut out);
        assert_eq!(n, 3);
        assert_eq!(out, [1.0, 2.0, 3.0]);
        assert_eq!(out.len(), 3);
    }

    #[test]
    fn copy_prefix_zero_count_empties_the_output() {
        let src = [1.0_f32, 2.0, 3.0];
        let mut out = vec![7.0_f32; 4];
        assert_eq!(copy_prefix(&src, 0, &mut out), 0);
        assert_eq!(out, [] as [f32; 0]);
    }

    /// The helper itself clamps silently (it never asserts), so this holds in debug and
    /// release alike; the debug assertion lives in `finish_map_read_into`, which needs a
    /// GPU and is covered by the gpu-feature hardware test instead.
    #[test]
    fn copy_prefix_clamps_a_count_beyond_the_source() {
        let src = [1.0_f32, 2.0, 3.0];
        let mut out = Vec::new();
        assert_eq!(copy_prefix(&src, 99, &mut out), 3);
        assert_eq!(out, [1.0, 2.0, 3.0]);
    }
}
