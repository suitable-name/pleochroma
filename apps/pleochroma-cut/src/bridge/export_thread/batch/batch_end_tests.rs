//! How a local batch ends: a CPU refusal is a failed export with its reason, never a cancel.

use super::{BatchEnd, cpu_batch_end};
use pleochroma::renderer::frame_scene::SceneError;

/// An abandoned loop has stopped, and the reason is the other lane's.
#[test]
fn an_abandoned_loop_has_stopped_and_has_no_reason_of_its_own() {
    assert!(BatchEnd::Abandoned.stopped());
    assert_eq!(BatchEnd::Abandoned.failure(), None);
}

/// The CPU tracer's typed refusal reaches the export as `Failed` carrying
/// the reason, and only a failed end becomes the export's fatal message (a cancel and a finished
/// loop have none).
#[test]
fn a_cpu_refusal_is_a_failed_export_with_its_reason_not_a_cancel() {
    assert_eq!(cpu_batch_end(Ok(())), BatchEnd::Done);
    let end = cpu_batch_end(Err(SceneError::Buffer));
    assert_ne!(end, BatchEnd::Cancelled, "a refusal is not a cancel");
    assert!(end.stopped(), "the local loop stops on a refusal");
    let reason = end.failure().expect("a refusal carries its reason");
    assert!(
        reason.contains(SceneError::Buffer.message()),
        "the message names the typed reason: {reason}"
    );
    assert_eq!(BatchEnd::Cancelled.failure(), None);
    assert!(BatchEnd::Cancelled.stopped());
    assert_eq!(BatchEnd::Done.failure(), None);
    assert!(!BatchEnd::Done.stopped());
}
