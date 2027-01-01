//! How the local loop and its batches end.

/// How the local loop (and a cache batch) ended .
///
/// A CPU refusal is [`Self::Failed`] with its reason: an export that failed must not be reported
/// as cancelled, and a cancelled one must not be reported as failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::bridge::export_thread) enum BatchEnd {
    /// Every claimed batch was traced, or the cursor ran dry.
    Done,
    /// `cancel` was observed. The unfinished batch is not counted and reported to nobody; the
    /// buffers may hold a part of it, so every caller discards the buffers of a cancelled export.
    Cancelled,
    /// A batch was refused with this reason; nothing of it is in the buffers.
    Failed(String),
    /// Another lane failed the render; its reason is the render's.
    Abandoned,
}

impl BatchEnd {
    /// The reason of a failed end; `None` for every other end.
    pub(in crate::bridge::export_thread) fn failure(self) -> Option<String> {
        match self {
            Self::Failed(reason) => Some(reason),
            Self::Done | Self::Cancelled | Self::Abandoned => None,
        }
    }

    /// Whether the loop stopped before the cursor ran dry (a cancel, a failure, or another
    /// lane's failure).
    pub(in crate::bridge::export_thread) const fn stopped(&self) -> bool {
        !matches!(self, Self::Done)
    }
}

/// The end of one CPU batch: a refusal of the CPU tracer is a failed export carrying the typed
/// reason, never a cancel.
pub(in crate::bridge::export_thread) fn cpu_batch_end(
    result: Result<(), pleochroma::renderer::frame_scene::SceneError>,
) -> BatchEnd {
    match result {
        Ok(()) => BatchEnd::Done,
        Err(error) => {
            tracing::error!(%error, "The CPU declined the export batch");
            BatchEnd::Failed(format!(
                "The export stopped: the CPU declined the scene ({error})."
            ))
        }
    }
}
