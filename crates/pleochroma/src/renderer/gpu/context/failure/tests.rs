use super::{FailureTracker, GpuFailure, OUT_OF_MEMORY_TAG, classify_uncaptured};

fn decline(detail: &str) -> GpuFailure {
    GpuFailure::Declined(detail.to_owned())
}

fn lost(detail: &str) -> GpuFailure {
    GpuFailure::Lost(detail.to_owned())
}

/// Recording a failure at the last generation value wraps instead of panicking, and a
/// token observed before the wrap no longer acknowledges the new failure.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn recording_a_failure_at_the_last_generation_wraps_without_panicking() {
    let tracker = FailureTracker::default();
    tracker.lock().generation = u64::MAX;
    tracker.record(decline("first"), false);
    assert_eq!(tracker.observe().map(|(generation, _)| generation), Some(0));
    assert!(
        !tracker.acknowledge(u64::MAX),
        "a stale token must not clear the new failure"
    );
    assert!(tracker.acknowledge(0));
    assert_eq!(tracker.failure(), None);
}

#[test]
fn an_out_of_memory_error_is_declined_with_the_out_of_memory_tag() {
    let oom = wgpu::Error::OutOfMemory {
        source: Box::new(std::io::Error::other("no room")),
    };
    let expected = format!("{OUT_OF_MEMORY_TAG}{oom}");
    assert_eq!(classify_uncaptured(&oom), decline(&expected));

    let internal = wgpu::Error::Internal {
        source: Box::new(std::io::Error::other("driver")),
        description: "out of memory in a label".to_owned(),
    };
    assert_eq!(classify_uncaptured(&internal), lost(&internal.to_string()));
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn the_out_of_memory_recorder_sets_the_state_the_uncaptured_error_handler_sets() {
    let name = "the_out_of_memory_recorder_sets_the_state_the_uncaptured_error_handler_sets";
    let Some(ctx) = crate::renderer::gpu::test_support::context_or_skip(name) else {
        return;
    };
    let oom = wgpu::Error::OutOfMemory {
        source: Box::new(std::io::Error::other("no room")),
    };
    ctx.record_out_of_memory(&oom.to_string());
    ctx.record_out_of_memory("a second error");
    assert_eq!(ctx.failure(), Some(classify_uncaptured(&oom).into_text()));
    assert_eq!(ctx.take_declined_failure(), Some(classify_uncaptured(&oom)));
    assert_eq!(ctx.failure(), None);
}

#[test]
fn driver_text_cannot_change_a_decline_into_a_loss() {
    let tracker = FailureTracker::default();
    tracker.record(decline("invalid label device lost (test)"), false);
    assert_eq!(
        tracker.take_decline(),
        Some(decline("invalid label device lost (test)"))
    );
    assert_eq!(tracker.observe(), None);
    tracker.record(lost("reset"), true);
    tracker.record(decline("cascading error"), false);
    assert_eq!(tracker.take_decline(), Some(lost("reset")));
    assert_eq!(tracker.take_decline(), Some(lost("reset")));
}

#[test]
fn the_first_decline_fatal_internal_error_and_actual_loss_are_all_preserved() {
    let tracker = FailureTracker::default();
    tracker.record(decline("invalid size"), false);
    tracker.record(lost("driver fault"), false);
    assert_eq!(
        tracker.take_decline(),
        Some(lost("request rejected: invalid size; driver fault"))
    );
    tracker.record(lost("device reset"), true);
    tracker.record(lost("duplicate device reset"), true);
    assert_eq!(
        tracker.take_decline(),
        Some(lost(
            "request rejected: invalid size; driver fault; device reset"
        ))
    );
}

#[cfg(not(target_arch = "wasm32"))]
mod schedules;
