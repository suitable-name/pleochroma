//! The decision on a located HDR map's answer: which dialog it was asked for, and what it may
//! still do. The callbacks in [`super::hdr_locate`] read the facts and apply the verdict.

use pleochroma_render_jobs::RenderJobFile;

/// Identifies the edit dialog for a frozen HDR asset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct HdrStamp {
    /// The job id of the dialog.
    pub id: i64,
    /// The dialog's number (a reload of the same job gets a new one).
    pub generation: u64,
}

impl HdrStamp {
    /// Whether an answer stamped `self` still belongs to the dialog stamped `open`: the same job
    /// and the same dialog.
    pub(super) fn is_current(&self, open: &Self) -> bool {
        self == open
    }
}

/// What a located HDR map's answer does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum HdrVerdict {
    /// The dialog was closed, reloaded or asked again: drop the answer.
    Ignore,
    /// The row holds another job now, or it is gone: the dialog is refused.
    RowChanged,
    /// The job's row could not be read: ask the cutter to try again.
    RowUnread,
    /// The map matches the job: the dialog takes its place.
    Accept,
    /// The check failed: its sentence is shown.
    Failed,
}

/// Whether the job the worker read is still the dialog's own: `None` when it could not be
/// read. A job that is gone has changed; a start or a stop changes no content.
pub(super) fn row_current(
    row: &Result<Option<RenderJobFile>, String>,
    job: &RenderJobFile,
) -> Option<bool> {
    row.as_ref().ok().map(|row| row.as_ref() == Some(job))
}

/// The verdict from the facts: whether the ticket is current, the row check (`None`: the row
/// could not be read) and whether the file verified.
pub(super) const fn hdr_verdict(
    current: bool,
    row_current: Option<bool>,
    verified: bool,
) -> HdrVerdict {
    if !current {
        return HdrVerdict::Ignore;
    }
    match (row_current, verified) {
        (Some(false), _) => HdrVerdict::RowChanged,
        (None, _) => HdrVerdict::RowUnread,
        (Some(true), true) => HdrVerdict::Accept,
        (Some(true), false) => HdrVerdict::Failed,
    }
}
