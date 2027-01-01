//! Render jobs: model types for the desktop render queue stored in `render_jobs`.
//!
//! See `crate::db::sqlite::Database::add_render_job` and its sibling methods for the
//! storage side. The vault does not parse a job's snapshot: it is opaque text, like
//! `design_lighting.settings_json`.

/// The state of a render job, stored in `render_jobs.state`.
///
/// The stored texts are the ones the `CHECK` constraint of the table lists; the enum names them
/// once, so that neither a writer nor a reader handles a bare word.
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

/// Metadata of a render job: every column except the snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderJobMeta {
    /// The unique primary key of the job.
    pub job_id: i64,
    /// Queue order, ascending. Gaps are allowed.
    pub position: i64,
    /// What the job renders.
    pub kind: RenderJobKind,
    /// Name the job list shows.
    pub label: String,
    /// One-line detail text for lists, written when the job is added.
    pub summary: String,
    /// Where the job is in its life.
    pub state: RenderJobState,
    /// Frames finished so far (a still counts 0 or 1).
    pub frames_done: u32,
    /// Frames the job renders in total (1 for a still).
    pub frames_total: u32,
    /// The PNG path (still) or the frame folder (tilt video).
    pub output_path: String,
    /// What was actually written: the picture, the video, or the frame folder.
    pub result_path: Option<String>,
    /// Why the job failed, or the note left when it was interrupted.
    pub error_text: Option<String>,
    /// Unix seconds when the job was added.
    pub created_at: i64,
    /// Unix seconds of the last change to the row.
    pub updated_at: i64,
    /// Unix seconds when the job last started running.
    pub started_at: Option<i64>,
    /// Unix seconds when the job last stopped for good (done, failed or cancelled).
    pub finished_at: Option<i64>,
    /// How many edits the row has had. An edit is written only while the row still has the revision it was seeded from.
    pub revision: u32,
}

/// A complete render job including its frozen snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderJob {
    /// Job metadata.
    pub meta: RenderJobMeta,
    /// Version number of the snapshot format (for compatibility checks).
    pub snapshot_version: u32,
    /// The job file as JSON text, opaque to the vault.
    pub snapshot: String,
}

/// The values needed to add a job to the queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NewRenderJob<'a> {
    /// What the job renders.
    pub kind: RenderJobKind,
    /// Name the job list shows. Must not be empty.
    pub label: &'a str,
    /// One-line detail text for lists.
    pub summary: &'a str,
    /// Frames the job renders in total (1 for a still).
    pub frames_total: u32,
    /// The PNG path (still) or the frame folder (tilt video).
    pub output_path: &'a str,
    /// Version number of the snapshot format.
    pub snapshot_version: u32,
    /// The job file as JSON text.
    pub snapshot: &'a str,
}
