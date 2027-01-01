//! The scheduling knobs of coordinator jobs.

use super::super::LaneTimeouts;
use crate::stream_emit;
use pleochroma_dispatch::{ChunkPolicy, DEFAULT_MAX_DEFERRALS, PoolConfig};
use std::{num::NonZeroU32, time::Duration};

/// Scheduling knobs of coordinator jobs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct JobConfig {
    /// Throughput jobs: `ChunkPolicy::EXPORT` sizing with a coordinator failure schedule
    /// (see [`Self::default`]).
    pub batch: PoolConfig,
    /// Interactive/progressive jobs: `PoolConfig::INTERACTIVE`.
    pub interactive: PoolConfig,
    /// Joined lanes' liveness deadlines.
    pub lane: LaneTimeouts,
    /// How long a `FinalImageRequest`'s reserved viewer range waits for its
    /// `CONTRIBUTION` once the server's own lanes finish, before the coordinator
    /// renders that range itself (see `stream_emit::ContributionSlot::await_until`).
    /// The wait starts only once the server side is done and is extended while an
    /// upload is in flight, so it only has to absorb the viewer's rate-estimate error.
    pub contribution_wait: Duration,
    /// A `Batch` request whose estimated render time on the fastest eligible joined worker
    /// is below this many seconds is rendered whole, as one chunk on one lane (see the
    /// module doc comment). `0` never holds. Default
    /// [`crate::cli::DEFAULT_WHOLE_IMAGE_SECS`].
    pub whole_image_secs: f64,
    /// The same decision while no eligible joined worker has a measured rate: whole when
    /// `width * height * samples` is at most this. Default
    /// [`crate::cli::DEFAULT_WHOLE_IMAGE_PIXEL_SAMPLES`].
    pub whole_image_pixel_samples: u64,
    /// The most whole-image jobs one viewer has running at once (at least 1). Default
    /// [`crate::cli::DEFAULT_JOBS_PER_VIEWER`].
    pub jobs_per_viewer: u32,
}

impl Default for JobConfig {
    /// `batch` keeps the export's chunk sizing but not its 15-120 s backoff: a joined
    /// lane re-checks out any idle worker per attempt (and a dropped worker reconnects by
    /// itself), so a short 1-8 s schedule retiring after 4 failures in a row is enough --
    /// and a job whose workers are all gone ends with `ALL_WORKERS_LOST` within seconds
    /// instead of minutes.
    fn default() -> Self {
        Self {
            batch: PoolConfig::new(
                ChunkPolicy::EXPORT,
                NonZeroU32::MIN,
                NonZeroU32::new(4),
                Duration::from_secs(1),
                Duration::from_secs(8),
                DEFAULT_MAX_DEFERRALS,
            ),
            interactive: PoolConfig::INTERACTIVE,
            lane: LaneTimeouts::default(),
            contribution_wait: stream_emit::DEFAULT_CONTRIBUTION_WAIT,
            whole_image_secs: crate::cli::DEFAULT_WHOLE_IMAGE_SECS,
            whole_image_pixel_samples: crate::cli::DEFAULT_WHOLE_IMAGE_PIXEL_SAMPLES,
            jobs_per_viewer: crate::cli::DEFAULT_JOBS_PER_VIEWER,
        }
    }
}
