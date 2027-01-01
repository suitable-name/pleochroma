//! Opt-in host timing for the native synchronous GPU benchmarks.
//!
//! The benchmarks poll their futures on the calling thread. Only pipeline creation and
//! queue submission issued by that thread can enter its active timing scope.

use std::{
    cell::Cell,
    time::{Duration, Instant},
};

/// Host API time inside a benchmark scope. These intervals are included in end-to-end time.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HostPhases {
    /// Time creating shader modules and compute pipelines.
    pub compile: Duration,
    /// Number of real pipeline creation calls.
    pub pipelines: u64,
    /// Time in successful queue submissions.
    pub submit: Duration,
    /// Number of successful queue submissions.
    pub submissions: u64,
}

thread_local! {
    static ACTIVE: Cell<Option<HostPhases>> = const { Cell::new(None) };
}

struct Restore(Option<HostPhases>);

impl Drop for Restore {
    fn drop(&mut self) {
        ACTIVE.set(self.0);
    }
}

/// Captures host stages on the calling thread for one synchronous operation.
/// Nested captures get their own times and restore the caller's counters on return or panic.
pub fn capture<T>(run: impl FnOnce() -> T) -> (T, HostPhases) {
    let _restore = Restore(ACTIVE.replace(Some(HostPhases::default())));
    let result = run();
    (result, ACTIVE.get().unwrap_or_default())
}

fn record(update: impl FnOnce(&mut HostPhases)) {
    if let Some(mut current) = ACTIVE.get() {
        update(&mut current);
        ACTIVE.set(Some(current));
    }
}

pub(super) fn pipeline_created(elapsed: Duration) {
    record(|timing| {
        timing.compile += elapsed;
        timing.pipelines += 1;
    });
}

pub(super) fn submitted<T>(run: impl FnOnce() -> Option<T>) -> Option<T> {
    if ACTIVE.get().is_none() {
        return run();
    }
    let started = Instant::now();
    let result = run();
    let elapsed = started.elapsed();
    if result.is_some() {
        record(|timing| {
            timing.submit += elapsed;
            timing.submissions += 1;
        });
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::renderer::gpu::{compute, test_support::require_gpu};

    #[test]
    fn host_timing_scopes_isolate_nesting_other_threads_and_failed_submissions() {
        let ((), outer) = capture(|| {
            pipeline_created(Duration::from_millis(12));
            let ((), inner) = capture(|| {
                pipeline_created(Duration::from_millis(3));
                assert_eq!(submitted(|| Some(7)), Some(7));
                assert_eq!(submitted(|| None::<u8>), None);
            });
            assert_eq!(inner.compile, Duration::from_millis(3));
            assert_eq!((inner.pipelines, inner.submissions), (1, 1));
            std::thread::spawn(|| pipeline_created(Duration::from_millis(80)))
                .join()
                .unwrap();
            let panic =
                std::panic::catch_unwind(|| capture::<()>(|| panic!("timing scope panics")));
            assert!(panic.is_err());
            pipeline_created(Duration::from_millis(5));
        });
        assert_eq!(outer.compile, Duration::from_millis(17));
        assert_eq!((outer.pipelines, outer.submissions), (2, 0));
        assert!(outer.submit.is_zero());
        let ((), next) = capture(|| {});
        assert_eq!(next, HostPhases::default());
    }

    #[test]
    fn host_timing_counts_real_pipeline_creation_and_readable_submission_separately() {
        let Some(ctx) = require_gpu() else {
            return;
        };
        let (pipeline, compile) = capture(|| {
            compute::create_compute_pipeline(
                &ctx.device,
                "benchmark phase control",
                "@group(0) @binding(0) var<storage, read_write> data: u32;
                 @compute @workgroup_size(1) fn main() { data = 7u; }",
                "main",
            )
        });
        assert_eq!((compile.pipelines, compile.submissions), (1, 0));
        let data = compute::zeroed_buffer::<u32>(
            &ctx.device,
            "control data",
            1,
            wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        );
        let bindings =
            compute::bind_buffers(&ctx.device, "control bindings", &pipeline, &[(0, &data)]);
        let (result, submit) = capture(|| {
            compute::dispatch_and_wait(&ctx.device, &ctx.queue, &pipeline, &bindings, (1, 1, 1))
        });
        result.expect("GPU accepted and finished the control dispatch");
        assert_eq!((submit.pipelines, submit.submissions), (0, 1));
        assert_eq!(
            ctx.checked_readback::<u32>(&data, 1, "control").unwrap(),
            [7]
        );
    }
}
