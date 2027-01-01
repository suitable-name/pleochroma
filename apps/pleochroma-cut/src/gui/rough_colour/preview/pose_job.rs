//! The work of the "Stone Orientation" option.
//!
//! The job reads the plan, scores every stone ([`score_poses`]) and stores all layouts in one
//! transaction ([`commit_poses`]), all on its own thread. The window thread can only withdraw
//! it, up to the instant of the commit ([`PoseJobs`]). A write withdrawn after that instant is
//! stored, and it is right for the plan it compared, because the transaction has compared the
//! stored plan with the one the job read.

use super::PoseOption;
use crate::gui::{
    background::{Asked, Question},
    rough_colour::store::rough_colour_of,
};
use anyhow::{Context, Result, ensure};
use pleochroma::optics::zoning::ZonedAbsorption;
use pleochroma_cut_core::rough_plan::{
    RoughLayout,
    zoned_plan::{POSE_COUNT, PoseGoal},
};
use pleochroma_vault::{
    db::sqlite::Database,
    model::zoning::{PoseRevision, PoseWrite, StonePoseChoiceRow},
};

/// The identity of one orientation job: the mark that says whether it may still store, and
/// what results it was started for.
#[derive(Debug, Clone)]
pub struct PoseTicket {
    /// Whether the job is still wanted; read by any thread.
    pub asked: Asked,
    /// The results generation the job scores.
    pub generation: u64,
    /// The saved plan of those results.
    pub plan_id: i64,
}

/// Which orientation job owns the planner: at most one, the newest.
#[derive(Debug, Default)]
pub struct PoseJobs {
    question: Question,
    current: Option<PoseTicket>,
}

impl PoseJobs {
    /// Starts a job for `generation` of plan `plan_id`, or `None` while one for the same
    /// results runs. A job for other results is superseded.
    pub fn begin(&mut self, generation: u64, plan_id: i64) -> Option<PoseTicket> {
        self.retire_unless(generation, Some(plan_id));
        if self.current.is_some() {
            return None;
        }
        let ticket = PoseTicket {
            asked: self.question.ask(),
            generation,
            plan_id,
        };
        self.current = Some(ticket.clone());
        Some(ticket)
    }

    /// Cancels the running job unless it scores `generation` of the shown plan.
    pub fn retire_unless(&mut self, generation: u64, shown_plan: Option<i64>) {
        let kept = self.current.as_ref().is_some_and(|job| {
            job.generation == generation && shown_plan == Some(job.plan_id)
        });
        if !kept {
            self.cancel();
        }
    }

    /// Cancels the running job, whatever it scores: it may not store any more.
    pub fn cancel(&mut self) {
        if self.current.take().is_some() {
            self.question.withdraw();
        }
    }

    /// Whether a job runs.
    #[must_use]
    pub const fn is_busy(&self) -> bool {
        self.current.is_some()
    }

    /// Ends `ticket` and returns `true` when it was not withdrawn; another job's busy state is
    /// never cleared.
    pub fn finish(&mut self, ticket: &PoseTicket) -> bool {
        let owns = ticket.asked.still_wanted();
        if owns {
            self.current = None;
        }
        owns
    }
}

/// The poses a job chose, with the stored state it chose them from.
#[derive(Debug, Clone)]
pub struct ScoredPoses {
    revision: PoseRevision,
    choices: Vec<StonePoseChoiceRow>,
    option: PoseOption,
}

impl ScoredPoses {
    /// The chosen pose of every stone, pose `0` included.
    #[must_use]
    pub fn choices(&self) -> &[StonePoseChoiceRow] {
        &self.choices
    }
}

/// Scores every stone of `layouts` (the results of plan `plan_id` in rank order) with
/// `evaluate`, against the stored state `revision` the caller read. No library is touched.
///
/// # Errors
///
/// The plan has no usable rough color, or `evaluate` answers a pose index that does not exist.
pub fn score_poses(
    revision: PoseRevision,
    plan_id: i64,
    layouts: &[RoughLayout],
    option: PoseOption,
    evaluate: impl Fn(&ZonedAbsorption, &RoughLayout, PoseGoal) -> Vec<u8>,
) -> Result<ScoredPoses> {
    let row = revision
        .colour
        .clone()
        .context("The plan has no rough color any more")?;
    let zoned = rough_colour_of(row, plan_id)?.zoned;
    let goal = option.goal(&zoned);
    let mut choices = Vec::new();
    for (layout_index, layout) in layouts.iter().enumerate() {
        let layout_index = u32::try_from(layout_index).context("Too many layouts")?;
        for (stone_index, pose) in evaluate(&zoned, layout, goal).into_iter().enumerate() {
            ensure!(
                pose < POSE_COUNT,
                "Pose {pose} does not exist; a stone has {POSE_COUNT} poses"
            );
            choices.push(StonePoseChoiceRow {
                layout_index,
                stone_index: u32::try_from(stone_index).context("Too many stones in a layout")?,
                pose,
            });
        }
    }
    Ok(ScoredPoses {
        revision,
        choices,
        option,
    })
}

/// What became of a finished orientation job.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PoseCommit {
    /// Every layout's poses were stored.
    Stored,
    /// The job no longer owns the planner (cancelled, replaced, other results): nothing stored.
    Superseded,
    /// The stored plan changed since the job read it: nothing stored.
    DataChanged,
}

/// Stores `scored` for plan `plan_id` when the stored plan is unchanged and `still_wanted`,
/// asked inside the transaction directly before the commit, answers `true`.
///
/// # Errors
///
/// A vault read or write fails; nothing is then stored.
pub fn commit_poses(
    db: &Database,
    plan_id: i64,
    scored: &ScoredPoses,
    still_wanted: &dyn Fn() -> bool,
) -> Result<PoseCommit> {
    let written = db.set_stone_pose_choices_if_unchanged(
        plan_id,
        &scored.revision,
        &scored.choices,
        scored.option == PoseOption::BestColour,
        still_wanted,
    )?;
    Ok(match written {
        PoseWrite::Stored => PoseCommit::Stored,
        PoseWrite::Changed => PoseCommit::DataChanged,
        PoseWrite::Withdrawn => PoseCommit::Superseded,
    })
}

#[cfg(test)]
mod tests;
