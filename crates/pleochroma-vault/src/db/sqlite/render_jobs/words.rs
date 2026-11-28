//! The words of a render job's `state` and `kind` columns, as enums.
//!
//! The stored texts are the ones the `CHECK` constraint of the table lists; the enums name them
//! once, so that a writer cannot misspell one.

/// The state of a render job, stored in `render_jobs.state`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RenderJobState {
    /// Waiting in the queue.
    Queued,
    /// Rendering now.
    Running,
    /// Stopped by the person, or cut off by a closing window; goes on from `frames_done`.
    Paused,
    /// Finished.
    Done,
    /// Ended with an error.
    Failed,
    /// Cancelled by the person.
    Cancelled,
}

impl RenderJobState {
    /// Every state, in display order.
    pub const ALL: [Self; 6] = [
        Self::Queued,
        Self::Running,
        Self::Paused,
        Self::Done,
        Self::Failed,
        Self::Cancelled,
    ];

    /// The text stored in the `state` column.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Running => "running",
            Self::Paused => "paused",
            Self::Done => "done",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }

    /// The state stored as `text`; `None` for a word the table does not accept.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|state| state.as_str() == text)
    }
}

/// The kind of a render job, stored in `render_jobs.kind`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RenderJobKind {
    /// One picture.
    Still,
    /// A tilt video: a folder of frames.
    TiltVideo,
}

impl RenderJobKind {
    /// Every kind.
    pub const ALL: [Self; 2] = [Self::Still, Self::TiltVideo];

    /// The text stored in the `kind` column.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Still => "still",
            Self::TiltVideo => "tilt_video",
        }
    }

    /// The kind stored as `text`; `None` for a word the table does not accept.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == text)
    }
}
