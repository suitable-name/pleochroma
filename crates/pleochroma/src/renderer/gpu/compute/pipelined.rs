//! The pipelined dispatch and readback of the production paths: submit without waiting, begin the
//! map, wait later on the copy's own submission.
//!
//! Every function here submits through [`super::submit`] or [`super::submit_detached`] and waits
//! through [`super::wait_for_submission`], so a submission the queue did not start is an error
//! and never an index nobody can wait on.

use super::{ComputeWaitError, submit, submit_detached};
#[cfg(not(target_arch = "wasm32"))]
use super::{GPU_WAIT_TIMEOUT, wait_for_submission};
#[cfg(not(target_arch = "wasm32"))]
use crate::renderer::gpu::timing;

/// The non-blocking counterpart to the self-tests' blocking dispatch: submits `pipeline` once
/// but does not poll or wait.
///
/// `GpuFrameRenderer`'s chunked dispatch pairs this with
/// [`copy_to_staging`]/[`begin_map_read`]/[`finish_map_read`] to queue a chunk's work
/// without stalling the CPU.
///
/// Returns the index of the submission, the one a later wait names (see [`submit`]).
///
/// # Errors
///
/// [`ComputeWaitError::NotSubmitted`] if the queue did not start the dispatch.
pub fn dispatch(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    pipeline: &wgpu::ComputePipeline,
    bind_group: &wgpu::BindGroup,
    workgroups: (u32, u32, u32),
) -> Result<wgpu::SubmissionIndex, ComputeWaitError> {
    dispatch_with(device, queue, pipeline, bind_group, workgroups, || {})
}

/// [`dispatch`] with a hook called after encoding and just before submission.
///
/// `on_encoded` runs once the command buffer is finished -- the seam `renderer::gpu::timing`
/// splits encode time from submit time with. The commands recorded are exactly
/// [`dispatch`]'s.
///
/// # Errors
///
/// [`ComputeWaitError::NotSubmitted`] if the queue did not start the dispatch.
pub fn dispatch_with(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    pipeline: &wgpu::ComputePipeline,
    bind_group: &wgpu::BindGroup,
    workgroups: (u32, u32, u32),
    on_encoded: impl FnOnce(),
) -> Result<wgpu::SubmissionIndex, ComputeWaitError> {
    let commands = encode_dispatch(device, pipeline, bind_group, workgroups);
    on_encoded();
    submit(queue, Some(commands))
}

/// [`dispatch`] for a caller that never waits on this submission itself.
///
/// A later wait on a later submission covers it, or the target is the browser, where no
/// submission can be waited on. The rule for a missing submission index is that of
/// [`submit_detached`].
///
/// # Errors
///
/// [`ComputeWaitError::NotSubmitted`] on a native target if the queue did not start the
/// dispatch.
pub fn dispatch_detached(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    pipeline: &wgpu::ComputePipeline,
    bind_group: &wgpu::BindGroup,
    workgroups: (u32, u32, u32),
) -> Result<(), ComputeWaitError> {
    dispatch_with_detached(device, queue, pipeline, bind_group, workgroups, || {})
}

/// [`dispatch_detached`] with the hook of [`dispatch_with`]: `on_encoded` runs once the command
/// buffer is finished, just before submission.
///
/// # Errors
///
/// As [`dispatch_detached`].
pub fn dispatch_with_detached(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    pipeline: &wgpu::ComputePipeline,
    bind_group: &wgpu::BindGroup,
    workgroups: (u32, u32, u32),
    on_encoded: impl FnOnce(),
) -> Result<(), ComputeWaitError> {
    let commands = encode_dispatch(device, pipeline, bind_group, workgroups);
    on_encoded();
    submit_detached(queue, Some(commands))
}

/// Records one compute pass of `pipeline` with a single bind group (group 0) and finishes it.
fn encode_dispatch(
    device: &wgpu::Device,
    pipeline: &wgpu::ComputePipeline,
    bind_group: &wgpu::BindGroup,
    workgroups: (u32, u32, u32),
) -> wgpu::CommandBuffer {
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
    encoder.finish()
}

/// Submits a copy of `count` `T`s from `source` (must carry `COPY_SRC`) into a fresh
/// `MAP_READ` staging buffer, without blocking or mapping.
///
/// Pairs with [`begin_map_read`]/[`finish_map_read`] so the eventual blocking wait
/// overlaps later queued GPU work rather than idling.
///
/// A zero `count` creates no buffer and submits nothing: it is [`ComputeWaitError::EmptyRead`],
/// because a zero-size staging buffer is never created or mapped (nothing is gained by it, and
/// `Buffer::slice(..)` documents no behavior for an empty one). Callers skip an empty read.
///
/// Returns the staging buffer and the index of the copy's submission, the one
/// [`finish_map_read`] waits on.
///
/// # Errors
///
/// [`ComputeWaitError::EmptyRead`] for `count == 0`, [`ComputeWaitError::NotSubmitted`] if the
/// queue did not start the copy.
pub fn copy_to_staging<T: bytemuck::Pod>(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    source: &wgpu::Buffer,
    count: usize,
    label: &str,
) -> Result<(wgpu::Buffer, wgpu::SubmissionIndex), ComputeWaitError> {
    if count == 0 {
        return Err(ComputeWaitError::EmptyRead);
    }
    let (staging, commands) = encode_copy_to_staging::<T>(device, source, count, label);
    let index = submit(queue, Some(commands))?;
    Ok((staging, index))
}

/// [`copy_to_staging`] for the browser, which never waits on a submission index.
///
/// The browser maps the staging buffer through the future of its map callback. The rule for a
/// missing submission index is that of [`submit_detached`].
///
/// # Errors
///
/// [`ComputeWaitError::EmptyRead`] for `count == 0` (see [`copy_to_staging`]),
/// [`ComputeWaitError::NotSubmitted`] on a native target if the queue did not start the copy.
pub fn copy_to_staging_detached<T: bytemuck::Pod>(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    source: &wgpu::Buffer,
    count: usize,
    label: &str,
) -> Result<wgpu::Buffer, ComputeWaitError> {
    if count == 0 {
        return Err(ComputeWaitError::EmptyRead);
    }
    let (staging, commands) = encode_copy_to_staging::<T>(device, source, count, label);
    submit_detached(queue, Some(commands))?;
    Ok(staging)
}

/// Creates the `MAP_READ` staging buffer for `count` `T`s and records the copy into it.
fn encode_copy_to_staging<T: bytemuck::Pod>(
    device: &wgpu::Device,
    source: &wgpu::Buffer,
    count: usize,
    label: &str,
) -> (wgpu::Buffer, wgpu::CommandBuffer) {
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
    (staging, encoder.finish())
}

/// Begins the async map for a staging buffer created by [`copy_to_staging`]. Returns a
/// receiver that resolves once [`finish_map_read`] drives the device's callbacks.
///
/// Splitting "begin" from "block until done" lets a caller queue several chunks before
/// blocking on any one.
///
/// A zero-size `staging` is never mapped: the receiver already holds `Ok`, and
/// [`finish_map_read`] returns an empty result for it.
#[must_use]
pub fn begin_map_read(
    staging: &wgpu::Buffer,
) -> std::sync::mpsc::Receiver<Result<(), wgpu::BufferAsyncError>> {
    let (tx, rx) = std::sync::mpsc::channel();
    if staging.size() == 0 {
        let _ = tx.send(Ok(()));
        return rx;
    }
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
///
/// Native only; the browser path awaits the map in `frame/async_impl.rs`. On wasm32 the function
/// does not exist, so a caller there fails to compile instead of blocking.
#[cfg(not(target_arch = "wasm32"))]
pub fn finish_map_read<T: bytemuck::Pod>(
    device: &wgpu::Device,
    staging: &wgpu::Buffer,
    copy_index: wgpu::SubmissionIndex,
    rx: &std::sync::mpsc::Receiver<Result<(), wgpu::BufferAsyncError>>,
) -> Result<Vec<T>, ComputeWaitError> {
    finish_map_read_within(device, staging, copy_index, rx, GPU_WAIT_TIMEOUT)
}

/// [`finish_map_read`] with its own bound `timeout`.
///
/// It bounds the poll and the wait on the mapping callback, instead of [`GPU_WAIT_TIMEOUT`] (a
/// chunk that outran the first bound gets one longer read, see `frame/readback.rs`).
///
/// # Errors
///
/// As [`finish_map_read`], with `timeout` as the bound.
///
/// Native only; on wasm32 the function does not exist.
#[cfg(not(target_arch = "wasm32"))]
pub fn finish_map_read_within<T: bytemuck::Pod>(
    device: &wgpu::Device,
    staging: &wgpu::Buffer,
    copy_index: wgpu::SubmissionIndex,
    rx: &std::sync::mpsc::Receiver<Result<(), wgpu::BufferAsyncError>>,
    timeout: std::time::Duration,
) -> Result<Vec<T>, ComputeWaitError> {
    wait_for_submission(device, copy_index, timeout)?;
    rx.recv_timeout(timeout)
        .map_err(|_| ComputeWaitError::MapTimeout)?
        .map_err(ComputeWaitError::Map)?;

    if staging.size() == 0 {
        return Ok(Vec::new());
    }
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

/// Replaces `out`'s contents with the first `count` elements of `src` (clamped to
/// `src.len()`) and returns the number of elements copied.
///
/// A pure helper (no GPU access) so the "copy only the live prefix of a grown-never-shrunk
/// staging buffer" rule of [`finish_map_read_into`] is unit-testable. It clamps silently;
/// the caller decides whether a short source is a bug.
#[cfg(not(target_arch = "wasm32"))]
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
///
/// Native only; the browser path awaits the map in `frame/async_impl.rs`. On wasm32 the function
/// does not exist.
#[cfg(not(target_arch = "wasm32"))]
pub fn finish_map_read_into<T: bytemuck::Pod>(
    device: &wgpu::Device,
    staging: &wgpu::Buffer,
    copy_index: wgpu::SubmissionIndex,
    rx: &std::sync::mpsc::Receiver<Result<(), wgpu::BufferAsyncError>>,
    out: &mut Vec<T>,
    count: usize,
) -> Result<(), ComputeWaitError> {
    finish_map_read_into_within(
        device,
        staging,
        copy_index,
        rx,
        out,
        count,
        GPU_WAIT_TIMEOUT,
    )
}

/// [`finish_map_read_into`] with its own bound `timeout`.
///
/// It bounds both the poll and the wait for the
/// mapping callback, instead of [`GPU_WAIT_TIMEOUT`] (a chunk that outran the first bound gets
/// one longer read, see `frame/readback.rs`).
///
/// # Errors
///
/// As [`finish_map_read_into`], with `timeout` as the bound.
///
/// Native only; on wasm32 the function does not exist.
#[cfg(not(target_arch = "wasm32"))]
pub fn finish_map_read_into_within<T: bytemuck::Pod>(
    device: &wgpu::Device,
    staging: &wgpu::Buffer,
    copy_index: wgpu::SubmissionIndex,
    rx: &std::sync::mpsc::Receiver<Result<(), wgpu::BufferAsyncError>>,
    out: &mut Vec<T>,
    count: usize,
    timeout: std::time::Duration,
) -> Result<(), ComputeWaitError> {
    let mut mark = timing::Mark::now();
    wait_for_submission(device, copy_index, timeout)?;
    mark.lap(timing::Slot::PollWait);
    rx.recv_timeout(timeout)
        .map_err(|_| ComputeWaitError::MapTimeout)?
        .map_err(ComputeWaitError::Map)?;
    mark.lap(timing::Slot::MapRecv);

    if staging.size() == 0 {
        out.clear();
        return if count == 0 {
            Ok(())
        } else {
            Err(ComputeWaitError::ShortStaging {
                copied: 0,
                expected: count,
            })
        };
    }
    let data = staging
        .slice(..)
        .get_mapped_range()
        .map_err(ComputeWaitError::MapRange)?;
    let copied = copy_prefix(bytemuck::cast_slice::<u8, T>(&data), count, out);
    drop(data);
    staging.unmap();
    mark.lap(timing::Slot::MapCopy);
    if copied < count {
        return Err(ComputeWaitError::ShortStaging {
            copied,
            expected: count,
        });
    }
    Ok(())
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::copy_prefix;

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
    /// release alike; `finish_map_read_into` turns the short copy into an error (see
    /// `a_short_staging_buffer_is_an_error_not_a_short_output`).
    #[test]
    fn copy_prefix_clamps_a_count_beyond_the_source() {
        let src = [1.0_f32, 2.0, 3.0];
        let mut out = Vec::new();
        assert_eq!(copy_prefix(&src, 99, &mut out), 3);
        assert_eq!(out, [1.0, 2.0, 3.0]);
    }

    /// An empty read never creates or maps a zero-size buffer. The copy refuses it with
    /// `EmptyRead`, and a zero-size buffer handed to `begin_map_read` is not mapped (the receiver
    /// already holds `Ok`) and reads back as an empty result.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn an_empty_read_never_creates_or_maps_a_zero_size_buffer() {
        use crate::renderer::gpu::compute::{self, ComputeWaitError};
        let Some(ctx) = crate::renderer::gpu::test_support::require_gpu() else {
            return;
        };
        let source = compute::upload(
            &ctx.device,
            "empty read source",
            &[1.0_f32],
            wgpu::BufferUsages::COPY_SRC,
        );
        assert!(matches!(
            compute::copy_to_staging::<f32>(&ctx.device, &ctx.queue, &source, 0, "empty"),
            Err(ComputeWaitError::EmptyRead)
        ));
        assert!(matches!(
            compute::copy_to_staging_detached::<f32>(&ctx.device, &ctx.queue, &source, 0, "empty"),
            Err(ComputeWaitError::EmptyRead)
        ));
        let empty = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("empty staging"),
            size: 0,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let rx = compute::begin_map_read(&empty);
        assert!(matches!(rx.try_recv(), Ok(Ok(()))), "no map was started");
        let index = compute::submit(&ctx.queue, std::iter::empty()).expect("an empty submission");
        let rx = compute::begin_map_read(&empty);
        let values = compute::finish_map_read::<f32>(&ctx.device, &empty, index, &rx)
            .expect("an empty read finishes");
        assert_eq!(values, Vec::<f32>::new());
    }

    /// A staging buffer holding fewer elements than the caller's live count is a
    /// `ComputeWaitError::ShortStaging` in release as well as debug, never a silently short
    /// output.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn a_short_staging_buffer_is_an_error_not_a_short_output() {
        use crate::renderer::gpu::compute::{self, ComputeWaitError};
        let Some(ctx) = crate::renderer::gpu::test_support::require_gpu() else {
            return;
        };
        let source = compute::upload(
            &ctx.device,
            "short staging source",
            &[1.0_f32, 2.0],
            wgpu::BufferUsages::COPY_SRC,
        );
        let (staging, copy) =
            compute::copy_to_staging::<f32>(&ctx.device, &ctx.queue, &source, 2, "short staging")
                .expect("the copy starts");
        let rx = compute::begin_map_read(&staging);
        let mut out = Vec::new();
        let result =
            compute::finish_map_read_into::<f32>(&ctx.device, &staging, copy, &rx, &mut out, 4);
        assert!(matches!(
            result,
            Err(ComputeWaitError::ShortStaging {
                copied: 2,
                expected: 4
            })
        ));
    }
}
