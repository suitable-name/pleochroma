//! The one place that submits command buffers to a queue and waits on a submission.
//!
//! [`wgpu::Queue::submit`] returns `Option<SubmissionIndex>`. Its documentation reads: "Returns `Some` if the submission started and can be waited on via a poll, or `None`
//! otherwise. On the WebGPU backend, it always returns `None` (even for successful
//! submissions)." So a native submission without an index did not start, and nothing may wait on
//! it or read what it was meant to write. On the WebGPU backend `None` is the normal value and
//! nothing waits at all, because [`wgpu::PollType::Wait`] is not supported there.
//!
//! Every path that waits submits through [`submit`] and waits through [`wait_for_submission`].
//! A path that waits for everything on purpose uses [`wait_for_all_submissions`]. A path that
//! keeps no index submits through [`submit_detached`]. No other code calls `Queue::submit` or
//! builds a [`wgpu::PollType::Wait`] by hand.

#[cfg(not(target_arch = "wasm32"))]
use std::time::Duration;

use super::ComputeWaitError;

/// Turns the result of a submission into its index: a missing one means the work did not start.
///
/// # Errors
///
/// [`ComputeWaitError::NotSubmitted`] for `None`.
fn accept<T>(index: Option<T>) -> Result<T, ComputeWaitError> {
    index.ok_or(ComputeWaitError::NotSubmitted)
}

/// The same step for a submission whose index nobody keeps: `has_index` says whether the queue
/// returned one. A missing index is an error unless `missing_is_normal`, the rule of the browser
/// backend.
///
/// # Errors
///
/// [`ComputeWaitError::NotSubmitted`] without an index when `missing_is_normal` is false.
const fn accept_detached(has_index: bool, missing_is_normal: bool) -> Result<(), ComputeWaitError> {
    if has_index || missing_is_normal {
        Ok(())
    } else {
        Err(ComputeWaitError::NotSubmitted)
    }
}

/// Submits finished command buffers and returns the index of the submission, the only thing a
/// later [`wait_for_submission`] can wait on.
///
/// Use this where a wait on the submission follows. Where no wait follows, use
/// [`submit_detached`].
///
/// # Errors
///
/// [`ComputeWaitError::NotSubmitted`] if the queue returned no index: the commands did not
/// start, so a caller must not go on as if they had run.
pub fn submit(
    queue: &wgpu::Queue,
    commands: impl IntoIterator<Item = wgpu::CommandBuffer>,
) -> Result<wgpu::SubmissionIndex, ComputeWaitError> {
    accept(submit_commands(queue, commands))
}

/// Submits finished command buffers without keeping the index of the submission.
///
/// On a native target a missing index means the work did not start (see the module
/// documentation), and the result is [`ComputeWaitError::NotSubmitted`]. On wasm32 the WebGPU
/// backend "always returns `None` (even for successful submissions)", so a missing index is the
/// normal value there and the result is `Ok`.
///
/// # Errors
///
/// [`ComputeWaitError::NotSubmitted`] on a native target if the queue returned no index.
pub fn submit_detached(
    queue: &wgpu::Queue,
    commands: impl IntoIterator<Item = wgpu::CommandBuffer>,
) -> Result<(), ComputeWaitError> {
    accept_detached(
        submit_commands(queue, commands).is_some(),
        cfg!(target_arch = "wasm32"),
    )
}

#[cfg(all(
    any(test, feature = "gpu-bench-telemetry"),
    not(target_arch = "wasm32")
))]
#[inline]
fn submit_commands(
    queue: &wgpu::Queue,
    commands: impl IntoIterator<Item = wgpu::CommandBuffer>,
) -> Option<wgpu::SubmissionIndex> {
    super::super::bench_timing::submitted(|| queue.submit(commands))
}

#[cfg(not(all(
    any(test, feature = "gpu-bench-telemetry"),
    not(target_arch = "wasm32")
)))]
#[inline]
fn submit_commands(
    queue: &wgpu::Queue,
    commands: impl IntoIterator<Item = wgpu::CommandBuffer>,
) -> Option<wgpu::SubmissionIndex> {
    queue.submit(commands)
}

/// Blocks until the submission `index` completes, or `timeout` passes.
///
/// Native only; the browser path awaits the map in `frame/async_impl.rs`. `PollType::Wait` is
/// not supported on the WebGPU backend, so on wasm32 the function does not exist (a caller there
/// fails to compile instead of blocking).
///
/// # Errors
///
/// [`ComputeWaitError::Poll`] if the poll times out or fails.
#[cfg(not(target_arch = "wasm32"))]
pub fn wait_for_submission(
    device: &wgpu::Device,
    index: wgpu::SubmissionIndex,
    timeout: Duration,
) -> Result<(), ComputeWaitError> {
    device
        .poll(wgpu::PollType::Wait {
            submission_index: Some(index),
            timeout: Some(timeout),
        })
        .map(|_| ())
        .map_err(ComputeWaitError::Poll)
}

/// Blocks until every submission made so far completes, or `timeout` passes.
///
/// For a caller that has no single submission to name, such as a readback that maps a buffer
/// written by several earlier submissions. It keeps the wgpu error, so the caller can tell a
/// slow device ([`wgpu::PollError::Timeout`]) from a failed one.
///
/// Native only; the browser path awaits the map in `frame/async_impl.rs`. It returns a bare
/// [`wgpu::PollError`], which has no "unsupported" case, so on wasm32 the function does not
/// exist (a caller there fails to compile instead of blocking).
///
/// # Errors
///
/// The [`wgpu::PollError`] of the poll.
#[cfg(not(target_arch = "wasm32"))]
pub fn wait_for_all_submissions(
    device: &wgpu::Device,
    timeout: Duration,
) -> Result<(), wgpu::PollError> {
    device
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(timeout),
        })
        .map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::{accept, accept_detached};
    use crate::renderer::gpu::{
        compute::{self, ComputeWaitError},
        self_check_error::InCheck,
    };

    /// A submission without an index did not start: the step that turns the result into an index
    /// refuses it, and keeps a real one.
    #[test]
    fn a_submission_without_an_index_is_not_submitted() {
        assert!(matches!(
            accept::<u64>(None),
            Err(ComputeWaitError::NotSubmitted)
        ));
        assert!(matches!(accept(Some(7_u64)), Ok(7)));
        assert_eq!(
            ComputeWaitError::NotSubmitted.to_string(),
            "the GPU did not accept the submission"
        );
    }

    /// Without a kept index a missing one is an error on a native target and the normal value
    /// of the browser backend. The host cannot compile the wasm32 rule, but the step
    /// takes it as a flag, so every case is checked here on any target.
    #[test]
    fn a_detached_submission_follows_the_rule_of_its_target() {
        assert!(matches!(
            accept_detached(false, false),
            Err(ComputeWaitError::NotSubmitted)
        ));
        assert!(accept_detached(false, true).is_ok());
        assert!(accept_detached(true, false).is_ok());
        assert!(accept_detached(true, true).is_ok());
    }

    /// A destroyed device gives no submission index, so every submission function of this
    /// module reports [`ComputeWaitError::NotSubmitted`] (a real queue, not the mapping step).
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn a_destroyed_device_refuses_every_submission() {
        let Some(ctx) = crate::renderer::gpu::test_support::context_or_skip(
            "a_destroyed_device_refuses_every_submission",
        ) else {
            return;
        };
        let buffer = compute::zeroed_buffer::<u32>(
            &ctx.device,
            "destroyed device data",
            4,
            wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        );
        ctx.device.destroy();
        assert!(matches!(
            compute::submit(&ctx.queue, std::iter::empty()),
            Err(ComputeWaitError::NotSubmitted)
        ));
        assert!(matches!(
            compute::submit_detached(&ctx.queue, std::iter::empty()),
            Err(ComputeWaitError::NotSubmitted)
        ));
        assert!(matches!(
            compute::copy_to_staging::<u32>(
                &ctx.device,
                &ctx.queue,
                &buffer,
                4,
                "destroyed device staging"
            ),
            Err(ComputeWaitError::NotSubmitted)
        ));
    }

    /// The self-test helpers report a destroyed device as an error value; on a live
    /// device the values come through.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn the_self_test_helpers_return_the_failure_of_a_destroyed_device() {
        const KERNEL: &str = "
            @group(0) @binding(0) var<storage, read_write> data: array<u32>;
            @compute @workgroup_size(4)
            fn main(@builtin(global_invocation_id) id: vec3<u32>) {
                data[id.x] = id.x + 9u;
            }
        ";
        let Some(ctx) = crate::renderer::gpu::test_support::context_or_skip(
            "the_self_test_helpers_return_the_failure_of_a_destroyed_device",
        ) else {
            return;
        };
        let pipeline = compute::create_compute_pipeline(&ctx.device, "try helpers", KERNEL, "main");
        let buffer = compute::zeroed_buffer::<u32>(
            &ctx.device,
            "try helpers data",
            4,
            wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        );
        let bind_group =
            compute::bind_buffers(&ctx.device, "try helpers bind", &pipeline, &[(0, &buffer)]);
        compute::dispatch_and_wait(&ctx.device, &ctx.queue, &pipeline, &bind_group, (1, 1, 1))
            .expect("the dispatch finishes on a live device");
        assert_eq!(
            compute::readback::<u32>(&ctx.device, &ctx.queue, &buffer, 4)
                .expect("the read-back finishes on a live device"),
            [9, 10, 11, 12]
        );
        assert_eq!(
            ctx.checked_readback::<u32>(&buffer, 4, "try helpers")
                .expect("the checked read-back finishes on a live device"),
            [9, 10, 11, 12]
        );
        ctx.device.destroy();
        assert!(matches!(
            compute::dispatch_and_wait(&ctx.device, &ctx.queue, &pipeline, &bind_group, (1, 1, 1)),
            Err(ComputeWaitError::NotSubmitted)
        ));
        assert!(matches!(
            compute::readback::<u32>(&ctx.device, &ctx.queue, &buffer, 4),
            Err(ComputeWaitError::NotSubmitted)
        ));
        let error = ctx
            .checked_readback::<u32>(&buffer, 4, "try helpers")
            .expect_err("a destroyed device is an error");
        assert!(error.message().contains("try helpers"), "{error}");
        // A self-check names itself in the error of its dispatch.
        let dispatch_error =
            compute::dispatch_and_wait(&ctx.device, &ctx.queue, &pipeline, &bind_group, (1, 1, 1))
                .in_check("destroyed::self_check")
                .expect_err("a destroyed device is an error");
        assert!(
            dispatch_error.message().contains("destroyed::self_check"),
            "{dispatch_error}"
        );
    }

    /// A dispatch followed by the copy, the begin of the map and the finish still returns the
    /// values the kernel wrote.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn a_dispatch_copy_and_map_read_returns_the_written_values() {
        const KERNEL: &str = "
            @group(0) @binding(0) var<storage, read_write> data: array<u32>;
            @compute @workgroup_size(4)
            fn main(@builtin(global_invocation_id) id: vec3<u32>) {
                data[id.x] = id.x * 3u + 1u;
            }
        ";
        let Some(ctx) = crate::renderer::gpu::test_support::require_gpu() else {
            return;
        };
        let pipeline =
            compute::create_compute_pipeline(&ctx.device, "submission test", KERNEL, "main");
        let buffer = compute::zeroed_buffer::<u32>(
            &ctx.device,
            "submission test data",
            4,
            wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        );
        let bind_group = compute::bind_buffers(
            &ctx.device,
            "submission test bind",
            &pipeline,
            &[(0, &buffer)],
        );
        let dispatched =
            compute::dispatch(&ctx.device, &ctx.queue, &pipeline, &bind_group, (1, 1, 1))
                .expect("the dispatch starts");
        compute::wait_for_submission(&ctx.device, dispatched, compute::GPU_WAIT_TIMEOUT)
            .expect("the dispatch finishes");
        let (staging, copy) = compute::copy_to_staging::<u32>(
            &ctx.device,
            &ctx.queue,
            &buffer,
            4,
            "submission test staging",
        )
        .expect("the copy starts");
        let rx = compute::begin_map_read(&staging);
        let values = compute::finish_map_read::<u32>(&ctx.device, &staging, copy, &rx)
            .expect("the read-back finishes");
        assert_eq!(values, [1, 4, 7, 10]);
    }

    /// The detached dispatch and copy run the work too: the values arrive through a wait that
    /// names the later submission.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn a_detached_dispatch_still_runs_before_the_copy_that_is_waited_on() {
        const KERNEL: &str = "
            @group(0) @binding(0) var<storage, read_write> data: array<u32>;
            @compute @workgroup_size(2)
            fn main(@builtin(global_invocation_id) id: vec3<u32>) {
                data[id.x] = id.x + 5u;
            }
        ";
        let Some(ctx) = crate::renderer::gpu::test_support::require_gpu() else {
            return;
        };
        let pipeline =
            compute::create_compute_pipeline(&ctx.device, "detached test", KERNEL, "main");
        let buffer = compute::zeroed_buffer::<u32>(
            &ctx.device,
            "detached test data",
            2,
            wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        );
        let bind_group = compute::bind_buffers(
            &ctx.device,
            "detached test bind",
            &pipeline,
            &[(0, &buffer)],
        );
        compute::dispatch_detached(&ctx.device, &ctx.queue, &pipeline, &bind_group, (1, 1, 1))
            .expect("the dispatch starts");
        let (staging, copy) = compute::copy_to_staging::<u32>(
            &ctx.device,
            &ctx.queue,
            &buffer,
            2,
            "detached staging",
        )
        .expect("the copy starts");
        let rx = compute::begin_map_read(&staging);
        let values = compute::finish_map_read::<u32>(&ctx.device, &staging, copy, &rx)
            .expect("the read-back finishes");
        assert_eq!(values, [5, 6]);
    }
}
