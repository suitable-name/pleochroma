//! The stream errors a coordinator job answers the viewer with when the pool ends a run
//! without a picture (and not by a stop): one mapping per cause, shared by the run and the
//! reclaim of the viewer's share.

use pleochroma_dispatch::{PoolStatus, RunRefused};
use pleochroma_net::messages::{ErrorMsg, error_codes};

/// The stream error a run the pool ended without a picture (and not by a stop) is answered
/// with, one mapping for the run and the reclaim of the viewer's share: exhausted lanes are
/// `ALL_WORKERS_LOST` (`exhausted` words the missing samples), a failed merge the internal
/// error, a lane's refusal of the job `UNSUPPORTED_REQUEST`. `PoolStatus` is non-exhaustive:
/// a status this code does not know is an internal error, never a finished picture.
pub(super) fn failure_of(status: &PoolStatus, exhausted: impl FnOnce(u32) -> String) -> ErrorMsg {
    match status {
        PoolStatus::LanesExhausted { missing } => lost(&exhausted(*missing)),
        PoolStatus::MergeFailed { error } => merge_failed(error),
        PoolStatus::LaneRefused { error } => lane_refused(error),
        other => merge_failed(&format!(
            "the pool ended with the unexpected status {other:?}"
        )),
    }
}

/// The `TRACE_PANIC` (internal error) stream error for a run the pool ended with
/// [`PoolStatus::MergeFailed`]: a merge that can never succeed is a bug in the
/// coordinator, not something the viewer can act on, so `why` goes to the log only.
pub(super) fn merge_failed(why: &str) -> ErrorMsg {
    tracing::error!("coordinator job: the merge of the lanes' chunks failed: {why}");
    ErrorMsg {
        code: error_codes::TRACE_PANIC,
        message: "internal error while merging this request".to_string(),
        request_id: None,
    }
}

/// The `UNSUPPORTED_REQUEST` stream error for a run the pool ended with
/// [`PoolStatus::LaneRefused`]: a lane's backend refused the job itself, which no other
/// backend would take either. The lane's own words (a joined worker's error code and text)
/// go to the log only, like a lane failure's.
pub(super) fn lane_refused(why: &str) -> ErrorMsg {
    tracing::warn!("coordinator job: a lane refused the request: {why}");
    ErrorMsg {
        code: error_codes::UNSUPPORTED_REQUEST,
        message: "a render worker refused this request".to_string(),
        request_id: None,
    }
}

/// The `VALIDATION_FAILED` stream error for an image the coordinator cannot address
/// ([`RunRefused::ImageTooLarge`]); the size is the request's own, so it is named.
pub(super) fn image_refused(refused: &RunRefused) -> ErrorMsg {
    ErrorMsg {
        code: error_codes::VALIDATION_FAILED,
        message: format!("the request cannot be rendered: {refused}"),
        request_id: None,
    }
}

/// The `ALL_WORKERS_LOST` stream error.
pub(super) fn lost(why: &str) -> ErrorMsg {
    ErrorMsg {
        code: error_codes::ALL_WORKERS_LOST,
        message: format!("the coordinator lost every lane that could finish this request: {why}"),
        // No request is in scope here to stamp.
        request_id: None,
    }
}
