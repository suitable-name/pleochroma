//! Which Worker runs which page job, and how jobs share a Worker.
//!
//! Every rule here is pure Rust and runs on the page's main thread; the host's lanes
//! (`host::lanes`) only execute them, so the native tests cover every decision.
//!
//! # Which Worker runs what
//!
//! - **Solve Worker** (`WorkerPool::solve`, no lane): the auto-solve, Optimize, Retarget
//!   and Deep Solve. The newest request supersedes (the client's own rule): an edit's
//!   auto-solve ends a running search, and its panel says the design changed. Nothing
//!   else is ever sent there.
//! - **Analysis lane:** the metrics HUD, the Tilt Performance sweep, Angle Sweep (one and
//!   two tiers), Tune's small sweep and Design Paths. Why: these are the open design's
//!   readings, and this Worker holds the viewport's HDR map and the metrics cache.
//! - **Figures lane:** color solves (`BodyColor`, `PatternColors`), the solids of a library
//!   import (`ImportSolid`), and the card scores, trial re-scores, trial preview solves,
//!   pattern measures, compare strip sides, the Paths detail page's rock maps and Edit as
//!   Text's saved-file and Baseline solves (`Card`, `Rescore`, `TrialPreview`, `Pattern`,
//!   `Compare`, `PathsMap`, `PathsBaseMap`, `RawTextCompare`). Why: short answers a card or
//!   dialog waits for.
//!   They must never wait behind a minutes-long sweep, nor stop one.
//! - **Planner lane:** the Rough Planner's jobs. Why: they concern a rough, not the open
//!   design; plans run for minutes and readouts are frequent.
//! - The render pool (live render and its lease) and the GPU Worker are not lanes.
//!
//! # How jobs share a lane
//!
//! - One job runs at a time.
//! - Holding jobs start first, then queued jobs, then yielding jobs; first come, first
//!   served within each.
//! - A newer job with the same key replaces its waiting twin, and stops its running twin,
//!   whose answer is dropped.
//! - A holding job is refused while another holding job runs or waits on its lane.
//! - Nothing else stops a running job, except the user's Cancel.
//! - Design edits stop nothing: each feature's generation or epoch guard decides what a
//!   late answer means.
//! - The HUD keeps its last figures while its request waits.

use pleochroma_editor::{
    baseline_view::Side, explore_view::text::disabled_while, rough_planner::axis::notes::StoneKey,
};

/// Which of the three job lanes a job runs on (see the module doc).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lane {
    /// The open design's readings: the metrics HUD, the Tilt Performance sweep, Angle
    /// Sweep, Tune's small sweep and Design Paths. Its Worker holds the viewport's HDR
    /// map and the metrics cache.
    Analysis,
    /// Short keyed answers a card or dialog waits for: color solves, import solids, card
    /// scores, pattern measures, compare strip sides and the Paths detail page's rock maps.
    /// They never wait behind a sweep or stop one.
    Figures,
    /// The Rough Planner's jobs: they concern a rough, not the open design.
    Planner,
}

/// How a job takes its turn on its lane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Share {
    /// User-started with progress and Cancel.
    Holds,
    /// A short keyed answer.
    Queues,
    /// The HUD.
    Yields,
}

/// The identity of a page job: which lane it runs on, how it shares that lane and which
/// job it is (a newer job with the same key replaces its waiting twin and stops its
/// running twin).
///
/// Each variant names the plan that submits it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobKey {
    /// The Render tab's current-view metrics HUD.
    Hud,
    /// The Tilt Performance sweep.
    Tilt,
    /// Angle Sweep, one or two tiers.
    AngleSweep,
    /// Tune's small sweep.
    TuneSweep,
    /// Design Paths: Look at This Design and Explore Paths.
    Paths,
    /// One row of a color editor: Design Settings.
    BodyColor {
        /// The editor row the solve is for.
        row: u32,
    },
    /// The design's pattern colors.
    PatternColors,
    /// One imported design's solid.
    ImportSolid {
        /// The import's sequence number.
        seq: u32,
    },
    /// The score of one Baseline or trial card side.
    Card(Side),
    /// A trial's re-score, by trial id.
    Rescore(u32),
    /// One trial's design solved for its preview on the stone, by trial number.
    TrialPreview(u32),
    /// "Measure the Pattern".
    Pattern,
    /// One side of the compare strip.
    Compare(u8),
    /// The Paths detail page's rock maps of the path with this id in the result.
    PathsMap(u32),
    /// The Paths detail page's rock maps of the run's base design.
    PathsBaseMap,
    /// Edit as Text's Compare With...: the solve of the saved design file or the Baseline
    /// that the line comparison reads beside the text in the box.
    RawTextCompare,
    /// The Rough Planner's readout of the rough.
    RoughReadout,
    /// The Rough Planner's import of a rough or of an inclusion mesh.
    RoughImport,
    /// The Rough Planner's scale of a rough.
    RoughScale,
    /// The Rough Planner's plan search.
    RoughPlan,
    /// The Rough Planner's meshes of a plan.
    RoughMeshes,
    /// The Rough Planner's re-fit of one stone: the jobs of two stones wait side by side.
    RoughRefit {
        /// The stone the job is for.
        stone: StoneKey,
    },
    /// The Rough Planner's measurement of the designs a saved plan needs.
    RoughMeasure,
    /// The Rough Planner's measurement of a planned rough and its pieces.
    RoughFill,
}

impl JobKey {
    /// The lane this job runs on.
    #[must_use]
    pub const fn lane(self) -> Lane {
        match self {
            Self::Hud | Self::Tilt | Self::AngleSweep | Self::TuneSweep | Self::Paths => {
                Lane::Analysis
            }
            Self::BodyColor { .. }
            | Self::PatternColors
            | Self::ImportSolid { .. }
            | Self::Card(_)
            | Self::Rescore(_)
            | Self::TrialPreview(_)
            | Self::Pattern
            | Self::Compare(_)
            | Self::PathsMap(_)
            | Self::PathsBaseMap
            | Self::RawTextCompare => Lane::Figures,
            Self::RoughReadout
            | Self::RoughImport
            | Self::RoughScale
            | Self::RoughPlan
            | Self::RoughMeshes
            | Self::RoughRefit { .. }
            | Self::RoughMeasure
            | Self::RoughFill => Lane::Planner,
        }
    }

    /// How this job takes its turn on its lane.
    #[must_use]
    pub const fn share(self) -> Share {
        match self {
            Self::Tilt | Self::AngleSweep | Self::Paths | Self::RoughPlan => Share::Holds,
            Self::Hud => Share::Yields,
            Self::TuneSweep
            | Self::BodyColor { .. }
            | Self::PatternColors
            | Self::ImportSolid { .. }
            | Self::Card(_)
            | Self::Rescore(_)
            | Self::TrialPreview(_)
            | Self::Pattern
            | Self::Compare(_)
            | Self::PathsMap(_)
            | Self::PathsBaseMap
            | Self::RawTextCompare
            | Self::RoughReadout
            | Self::RoughImport
            | Self::RoughScale
            | Self::RoughMeshes
            | Self::RoughRefit { .. }
            | Self::RoughMeasure
            | Self::RoughFill => Share::Queues,
        }
    }

    /// The feature's name in the refusal sentence, for a holding job; `None` otherwise.
    #[must_use]
    pub const fn title(self) -> Option<&'static str> {
        match self {
            Self::Tilt => Some("Tilt Performance"),
            Self::AngleSweep => Some("Angle Sweep"),
            Self::Paths => Some("Design Paths"),
            Self::RoughPlan => Some("Rough Planner"),
            Self::Hud
            | Self::TuneSweep
            | Self::BodyColor { .. }
            | Self::PatternColors
            | Self::ImportSolid { .. }
            | Self::Card(_)
            | Self::Rescore(_)
            | Self::TrialPreview(_)
            | Self::Pattern
            | Self::Compare(_)
            | Self::PathsMap(_)
            | Self::PathsBaseMap
            | Self::RawTextCompare
            | Self::RoughReadout
            | Self::RoughImport
            | Self::RoughScale
            | Self::RoughMeshes
            | Self::RoughRefit { .. }
            | Self::RoughMeasure
            | Self::RoughFill => None,
        }
    }
}

/// Why a control for the holding job `holder` is disabled while it runs: "Disabled while
/// {name} is running.", or empty when `holder` is not a holding job.
#[must_use]
pub fn refusal(holder: JobKey) -> String {
    holder.title().map_or_else(String::new, disabled_while)
}

/// The ticket a lane gives a job: unique within the lane queue and handed back to
/// [`LaneQueue::finish`].
pub type Ticket = u64;

/// What [`LaneQueue::push`] decided.
#[derive(Debug, PartialEq, Eq)]
pub enum Push<T> {
    /// A holding job was refused: `holder` runs or waits on the lane and `job` was not
    /// queued.
    Refused {
        /// The holding job that keeps the lane.
        holder: JobKey,
        /// The job that was refused.
        job: T,
    },
    /// The job was queued.
    Admitted {
        /// The job's ticket.
        ticket: Ticket,
        /// The waiting jobs with the same key that this job replaced.
        replaced: Vec<T>,
        /// Whether the running job has this key and must be stopped; its answer is
        /// dropped.
        stop_running: bool,
    },
}

/// A job the lane started: it is now the running job.
#[derive(Debug, PartialEq, Eq)]
pub struct Start<T> {
    /// The job's ticket.
    pub ticket: Ticket,
    /// The job's key.
    pub key: JobKey,
    /// The job.
    pub job: T,
}

/// How the running job's [`LaneQueue::finish`] is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    /// The job ended normally: its answer reaches its caller.
    Answer,
    /// The job was superseded or the ticket is not the running one: its answer is
    /// dropped.
    Dropped,
}

/// What [`LaneQueue::cancel`] dropped and whether the running job is to stop.
#[derive(Debug, PartialEq, Eq)]
pub struct Cancelled<T> {
    /// The waiting jobs with the cancelled key.
    pub dropped: Vec<T>,
    /// Whether the running job has the cancelled key.
    pub stop_running: bool,
}

#[derive(Debug)]
struct RunningJob {
    ticket: Ticket,
    key: JobKey,
    dropped: bool,
}

#[derive(Debug)]
struct WaitingJob<T> {
    ticket: Ticket,
    key: JobKey,
    job: T,
}

/// One lane's jobs: the running one and the waiting ones, in arrival order.
#[derive(Debug)]
pub struct LaneQueue<T> {
    next_ticket: Ticket,
    running: Option<RunningJob>,
    waiting: Vec<WaitingJob<T>>,
}

impl<T> Default for LaneQueue<T> {
    fn default() -> Self {
        Self {
            next_ticket: 1,
            running: None,
            waiting: Vec::new(),
        }
    }
}

impl<T> LaneQueue<T> {
    /// Queues `job` under `key`, applying the lane rules: a holding job is refused while
    /// another holding job runs or waits on the lane; a newer job with the same key
    /// replaces its waiting twin and marks its running twin dropped (to stop); anything
    /// else waits its turn.
    pub fn push(&mut self, key: JobKey, job: T) -> Push<T> {
        if key.share() == Share::Holds
            && let Some(holder) = self.holder()
            && holder != key
        {
            return Push::Refused { holder, job };
        }
        let replaced = self.take_waiting(key);
        let stop_running = self.running.as_mut().is_some_and(|running| {
            let same = running.key == key;
            if same {
                running.dropped = true;
            }
            same
        });
        let ticket = self.next_ticket;
        self.next_ticket += 1;
        self.waiting.push(WaitingJob { ticket, key, job });
        Push::Admitted {
            ticket,
            replaced,
            stop_running,
        }
    }

    /// Starts the next waiting job when none runs: a holding job first, then a queued
    /// job, then a yielding one, first come first served within each.
    pub fn start_next(&mut self) -> Option<Start<T>> {
        if self.running.is_some() {
            return None;
        }
        let index = self
            .first_waiting(Share::Holds)
            .or_else(|| self.first_waiting(Share::Queues))
            .or_else(|| self.first_waiting(Share::Yields))?;
        let waiting = self.waiting.remove(index);
        self.running = Some(RunningJob {
            ticket: waiting.ticket,
            key: waiting.key,
            dropped: false,
        });
        Some(Start {
            ticket: waiting.ticket,
            key: waiting.key,
            job: waiting.job,
        })
    }

    /// Ends the running job with `ticket`. [`Ended::Dropped`] when it was marked dropped
    /// or `ticket` is not the running job's; else [`Ended::Answer`].
    pub fn finish(&mut self, ticket: Ticket) -> Ended {
        let Some(running) = self.running.as_ref().filter(|r| r.ticket == ticket) else {
            return Ended::Dropped;
        };
        let dropped = running.dropped;
        self.running = None;
        if dropped {
            Ended::Dropped
        } else {
            Ended::Answer
        }
    }

    /// The user's Cancel for `key`: drops the waiting jobs with that key and says whether
    /// the running job has it. The running job is not marked: its own answer, partial or
    /// cancelled, reaches its caller.
    pub fn cancel(&mut self, key: JobKey) -> Cancelled<T> {
        let dropped = self.take_waiting(key);
        let stop_running = self.running.as_ref().is_some_and(|r| r.key == key);
        Cancelled {
            dropped,
            stop_running,
        }
    }

    /// The key of the running job, if any.
    #[must_use]
    pub fn running(&self) -> Option<JobKey> {
        self.running.as_ref().map(|r| r.key)
    }

    /// The key of the running or waiting job that holds the lane (shares it with
    /// [`Share::Holds`]), if any.
    #[must_use]
    pub fn holder(&self) -> Option<JobKey> {
        self.running
            .as_ref()
            .map(|r| r.key)
            .filter(|key| key.share() == Share::Holds)
            .or_else(|| {
                self.waiting
                    .iter()
                    .find(|w| w.key.share() == Share::Holds)
                    .map(|w| w.key)
            })
    }

    /// The first waiting job with `share`'s position.
    fn first_waiting(&self, share: Share) -> Option<usize> {
        self.waiting.iter().position(|w| w.key.share() == share)
    }

    /// Removes and returns the waiting jobs with `key`, in arrival order.
    fn take_waiting(&mut self, key: JobKey) -> Vec<T> {
        let mut taken = Vec::new();
        let mut kept = Vec::with_capacity(self.waiting.len());
        for waiting in self.waiting.drain(..) {
            if waiting.key == key {
                taken.push(waiting.job);
            } else {
                kept.push(waiting);
            }
        }
        self.waiting = kept;
        taken
    }
}

#[cfg(test)]
mod tests;
