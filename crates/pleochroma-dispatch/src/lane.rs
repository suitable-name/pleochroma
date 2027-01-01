//! [`WorkerLane`]: one backend that traces sample chunks, and what it returns.

use crate::CancelToken;
use glam::Vec3;
use pleochroma_net::{SceneState, messages::LostLight};

/// A contiguous absolute sample range `[first_sample, first_sample + samples)`, named
/// like the protocol's `RenderRequest` fields.
///
/// The fields are private outside this crate and every constructor checks that the end
/// fits `u32`, so every `SampleRange` is valid: [`Self::end`] and [`Self::after_prefix`]
/// can never overflow.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SampleRange {
    /// The first absolute sample index.
    pub(crate) first_sample: u32,
    /// How many samples, starting at `first_sample`.
    pub(crate) samples: u32,
}

impl SampleRange {
    /// `[first_sample, first_sample + samples)`, or `None` when `first_sample + samples`
    /// does not fit `u32` (the range would run past the last sample index).
    #[must_use]
    pub const fn new(first_sample: u32, samples: u32) -> Option<Self> {
        match first_sample.checked_add(samples) {
            Some(_) => Some(Self {
                first_sample,
                samples,
            }),
            None => None,
        }
    }

    /// A range cut down to what fits: `samples` is limited so that the end is at most
    /// `u32::MAX`. For ranges a cursor handed out, which already end below its target.
    pub(crate) const fn clamped(first_sample: u32, samples: u32) -> Self {
        let room = u32::MAX - first_sample;
        Self {
            first_sample,
            samples: if samples > room { room } else { samples },
        }
    }

    /// The first absolute sample index.
    #[must_use]
    pub const fn first_sample(self) -> u32 {
        self.first_sample
    }

    /// How many samples the range holds.
    #[must_use]
    pub const fn samples(self) -> u32 {
        self.samples
    }

    /// One past the last sample index.
    #[must_use]
    pub const fn end(self) -> u32 {
        self.first_sample.saturating_add(self.samples)
    }

    /// Whether the range holds no samples.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.samples == 0
    }

    /// The untraced tail after a valid prefix of `done` samples, `[first_sample +
    /// done, end)`. `done` larger than the range yields an empty tail.
    #[must_use]
    pub const fn after_prefix(self, done: u32) -> Self {
        let done = if done > self.samples {
            self.samples
        } else {
            done
        };
        Self {
            first_sample: self.first_sample + done,
            samples: self.samples - done,
        }
    }
}

/// What one [`WorkerLane::render_chunk`] call produced.
///
/// `done` is always a PREFIX of the assigned range: `sum` holds exactly the samples
/// `[first_sample, first_sample + done)`, never a gap and never anything past it. This
/// is the worker protocol's own guarantee (a stream's delivered `FRAME`s cover the
/// request from its start), so a lane over a real connection gets it for free.
#[derive(Debug, Clone, PartialEq)]
pub struct ChunkResult {
    /// Per-pixel summed CIE XYZ radiance of the `done` traced samples, `width *
    /// height` long. May be empty when `done == 0`.
    pub sum: Vec<Vec3>,
    /// How many samples of the assigned range were traced: the valid prefix.
    pub done: u32,
    /// The lane's own steady-state throughput measurement for this chunk, in
    /// samples per second, excluding one-time costs such as connection setup, scene
    /// upload and the final frame's encode and upload (for a remote lane: the marginal
    /// rate between its first and its last progress report that advanced the count).
    /// `None` lets the pool fall back to `done / wall time`.
    pub rate: Option<f64>,
    /// Why the chunk ended short, when it did. `None` together with `done` short of
    /// the range is reported as "ended early".
    pub error: Option<String>,
    /// What the `done` samples lost to failed field solves. It is told on only with the
    /// merge of those samples ([`WorkerLane::chunk_merged`]), so a range that is traced
    /// again is not counted twice.
    pub lost: LostLight,
}

impl ChunkResult {
    /// This result, saying what its `done` samples lost.
    #[must_use]
    pub const fn with_lost(mut self, lost: LostLight) -> Self {
        self.lost = lost;
        self
    }

    /// Every sample of the range was traced.
    #[must_use]
    pub const fn complete(sum: Vec<Vec3>, done: u32, rate: Option<f64>) -> Self {
        Self {
            sum,
            done,
            rate,
            error: None,
            lost: LostLight::NONE,
        }
    }

    /// Only the prefix `done` was traced before `error` ended the chunk.
    #[must_use]
    pub const fn partial(sum: Vec<Vec3>, done: u32, error: String) -> Self {
        Self {
            sum,
            done,
            rate: None,
            error: Some(error),
            lost: LostLight::NONE,
        }
    }

    /// Nothing was traced.
    #[must_use]
    pub const fn failed(error: String) -> Self {
        Self {
            sum: Vec::new(),
            done: 0,
            rate: None,
            error: Some(error),
            lost: LostLight::NONE,
        }
    }
}

/// One backend contributing samples to an image: a joined remote worker, a TLS
/// connection to a plain worker, or the local CPU/GPU. The [`crate::LanePool`] does
/// not care which.
///
/// Implementations are shared across the pool's lane threads, hence `Send + Sync`;
/// one lane is only ever asked for one chunk at a time by the pool.
pub trait WorkerLane: Send + Sync {
    /// A short human-readable name for notes ("worker gpu-01", "local CPU").
    fn name(&self) -> &str;

    /// Traces `range` of `scene` at `scene.width x scene.height` and returns the summed
    /// radiance of the traced prefix.
    ///
    /// Must return promptly (with whatever prefix is done) once `cancel` is raised.
    /// Must never trace or report samples outside `range`: a result whose `done`
    /// exceeds `range.samples`, or whose `sum` has the wrong length, is discarded and
    /// counted as a failed chunk.
    fn render_chunk(
        &self,
        scene: &SceneState,
        range: SampleRange,
        cancel: &CancelToken,
    ) -> ChunkResult;

    /// Whether this lane's backing resource is gone for good (a joined worker's
    /// connection closed): the pool then removes the lane from a running epoch instead
    /// of retrying it through its backoff schedule, provided another lane remains. A lane
    /// that is the pool's last keeps going through the ordinary failure path, so a lane
    /// that can replace its resource on its own still gets the chance. Defaults to `false`.
    fn lost(&self) -> bool {
        false
    }

    /// Why this lane's last chunk failed in a way no retry can fix (a backend that refused the
    /// job itself, so every other backend would refuse it the same way): the pool then ends the
    /// whole run at once with this text, like a merge that can never succeed, instead of
    /// retrying the range through the failure schedule. The pool asks after every chunk that
    /// did not complete, and a lane reports a reason once. Defaults to `None`.
    fn fatal(&self) -> Option<String> {
        None
    }

    /// Whether the lane's owner wants its resource back now (a joined worker's connection that
    /// another request is waiting for). The pool asks between chunks, after one that
    /// completed, and only then: when it answers `true` and another lane remains, the lane
    /// leaves the run with [`PoolEvent::LaneYielded`](crate::PoolEvent::LaneYielded), no chunk
    /// held and nothing counted as a failure. The last lane of a run never yields, so a run
    /// is never left without a lane. Defaults to `false`.
    fn should_yield(&self) -> bool {
        false
    }

    /// Called by the pool when the merger accepted the chunk this lane returned for
    /// `range`: `done` samples, summed in `sum` (the validated buffer the merger folds,
    /// `width * height` long), which lost `lost` to failed field solves
    /// ([`ChunkResult::lost`]). Defaults to doing nothing.
    ///
    /// This is the merge-time hook: the lane reads what it needs from the buffer here
    /// (forwarding the chunk to a viewer, say) instead of keeping a copy of every chunk
    /// until a [`PoolEvent::ChunkMerged`](crate::PoolEvent::ChunkMerged) arrives. The
    /// call comes from the lane's own thread, after [`Self::render_chunk`] returned and
    /// before the next one starts, and before the event; it runs while the merger's lock
    /// is held, so it must be short and must not wait for another lane. It sees the
    /// chunk before the merger folds it, the first chunk of a run included (the merger
    /// adopts that buffer as the frame only afterwards). A panic in it is contained like
    /// a panic of the event observer: the run goes on. A chunk the merger refuses, or
    /// that a lane gives up under the progress rule, never reaches it, and a chunk the
    /// merger accepted reaches it once.
    fn chunk_merged(&self, range: SampleRange, done: u32, sum: &[Vec3], lost: LostLight) {
        let _ = (range, done, sum, lost);
    }
}

#[cfg(test)]
mod tests;
