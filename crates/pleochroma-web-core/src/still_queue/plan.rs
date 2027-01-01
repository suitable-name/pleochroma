//! The commands: each is planned on the queue's committed state, by job id, and becomes a
//! [`Commit`] or a [`Refusal`]. Planning changes nothing.
//!
//! The rules are the desktop queue's (`command_effect`, `moved`, `moved_to_front`,
//! `next_to_run`, `finish_rule`, `edit_rule`).

use std::fmt;

use pleochroma_render_jobs::{
    edit::EditRefusal,
    order::{QueueEntry, moved, moved_to_front, next_to_run},
    run::{JobOutcome, finish_rule},
    state::{BEING_CANCELLED, CommandEffect, JobCommand, JobState, StopReason, command_effect},
};

pub use self::{
    add::NewStill,
    edit::{EditChange, MaterialCopy, StillValues},
};
use super::{
    commit::{Commit, Draft},
    queue::StillQueue,
    record::{Delivery, StillMeta},
};

mod add;
mod edit;

/// What a planned command depends on besides the queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Situation {
    /// The time now, milliseconds since the Unix epoch.
    pub now_ms: i64,
    /// Whether another tab holds the queue and renders it.
    pub owned_elsewhere: bool,
}

/// Something the person or the renderer asks the queue to do.
#[derive(Debug, Clone)]
pub enum Command {
    /// Add to Queue.
    Enqueue(Box<NewStill>),
    /// A row command on the job with this id.
    Row(i64, JobCommand),
    /// Start Queue.
    StartQueue,
    /// Pause Queue: the running job stops and nothing follows.
    PauseQueue,
    /// Stop After This Job, or its undo.
    StopAfterCurrent(bool),
    /// Clear Finished: remove the Done and Cancelled jobs.
    ClearFinished,
    /// The first waiting job starts.
    BeginNext,
    /// A run ended.
    Finish {
        /// The job.
        id: i64,
        /// The run.
        attempt: u32,
        /// How it ended. The written file's path is not read.
        outcome: JobOutcome,
    },
    /// The browser took the finished picture.
    DeliveryConfirmed {
        /// The job.
        id: i64,
        /// The run.
        attempt: u32,
    },
    /// The finished picture could not be handed to the browser.
    DeliveryFailed {
        /// The job.
        id: i64,
        /// The run.
        attempt: u32,
        /// Why.
        reason: String,
    },
    /// A queued copy of the job, right after it.
    Duplicate(i64),
    /// Edit..., Update from View or Copy to Materials.
    Edit {
        /// The job.
        id: i64,
        /// The scene revision the change was made from.
        scene_revision: u32,
        /// The change.
        change: Box<EditChange>,
    },
}

/// Why a command is not carried out. Nothing changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The job is not in the list.
    NoSuchJob,
    /// The job's record is not read; only Delete applies.
    Unreadable,
    /// The row command does not apply; the sentence says why.
    Command(&'static str),
    /// The job cannot be edited.
    Edit(EditRefusal),
    /// The job is finished or cancelled: the change renders it again and must be confirmed.
    ConfirmationNeeded,
    /// The job's scene changed since it was read.
    SceneChanged,
    /// Start Queue with nothing waiting.
    NoWaitingJobs,
    /// The running job has not stopped yet.
    StillStopping,
    /// A job was to start on a queue that is not running.
    QueueNotRunning,
    /// A job was to start while one renders.
    AlreadyRunning,
    /// Another tab renders the queue.
    HeldElsewhere,
    /// A result, stop or confirmation of a run that is not the job's current one.
    NotThisRun,
    /// The job's HDR map is not stored.
    MissingMap,
    /// The job breaks a rule; the sentence says which.
    Invalid(String),
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let sentence = match self {
            Self::NoSuchJob => "This job is no longer in the list.",
            Self::Unreadable => "This job cannot be read; it can only be deleted.",
            Self::Command(sentence) => sentence,
            Self::Edit(refusal) => return fmt::Display::fmt(refusal, f),
            Self::ConfirmationNeeded => "Render this job again?",
            Self::SceneChanged => "The job changed while it was open. Try again.",
            Self::NoWaitingJobs => "There are no waiting jobs.",
            Self::StillStopping => "The running job is still stopping. Try again in a moment.",
            Self::QueueNotRunning => "The queue is not running.",
            Self::AlreadyRunning => "A job is already rendering.",
            Self::HeldElsewhere => "Another tab is rendering the queue.",
            Self::NotThisRun => "This result belongs to an earlier run of the job.",
            Self::MissingMap => "The HDR map of this job is missing.",
            Self::Invalid(sentence) => sentence,
        };
        f.write_str(sentence)
    }
}

impl std::error::Error for Refusal {}

impl StillQueue {
    /// What `command` would do now.
    ///
    /// # Errors
    ///
    /// [`Refusal`] when the command does not apply.
    pub fn plan(&self, command: Command, situation: Situation) -> Result<Commit, Refusal> {
        let draft = match command {
            Command::Enqueue(new) => self.enqueue(&new, situation)?,
            Command::Row(id, command) => self.row_command(id, command, situation)?,
            Command::StartQueue => self.start_queue(situation)?,
            Command::PauseQueue => self.pause_queue(situation)?,
            Command::StopAfterCurrent(on) => self.plan_stop_after(on),
            Command::ClearFinished => self.clear_finished(),
            Command::BeginNext => self.begin_next(situation)?,
            Command::Finish {
                id,
                attempt,
                outcome,
            } => self.finish(id, attempt, &outcome)?,
            Command::DeliveryConfirmed { id, attempt } => self.delivered(id, attempt, None)?,
            Command::DeliveryFailed {
                id,
                attempt,
                reason,
            } => self.delivered(id, attempt, Some(reason))?,
            Command::Duplicate(id) => self.duplicate(id, situation)?,
            Command::Edit {
                id,
                scene_revision,
                change,
            } => self.edit(id, scene_revision, *change, situation)?,
        };
        draft.finish(self)
    }

    /// The read row of job `id`.
    fn known(&self, id: i64) -> Result<&StillMeta, Refusal> {
        self.row(id).ok_or_else(|| {
            if self.unreadable_ids().any(|unread| unread == id) {
                Refusal::Unreadable
            } else {
                Refusal::NoSuchJob
            }
        })
    }

    /// The row that renders.
    fn running_row(&self) -> Option<&StillMeta> {
        self.rows()
            .iter()
            .find(|row| row.job_state() == JobState::Running)
    }

    fn row_command(
        &self,
        id: i64,
        command: JobCommand,
        situation: Situation,
    ) -> Result<Draft, Refusal> {
        let mut draft = self.draft();
        if command == JobCommand::Delete && self.unreadable_ids().any(|unread| unread == id) {
            draft.drop_unreadable.push(id);
            return Ok(draft);
        }
        let state = self.known(id)?.job_state();
        let ids: Vec<i64> = self.rows().iter().map(|row| row.id).collect();
        match command_effect(state, command) {
            CommandEffect::Refused(sentence) => return Err(Refusal::Command(sentence)),
            CommandEffect::StopRunning(reason) => {
                if situation.owned_elsewhere {
                    return Err(Refusal::HeldElsewhere);
                }
                let asked = self.asked_of(id);
                if asked.cancels() && reason == StopReason::Pause {
                    return Err(Refusal::Command(BEING_CANCELLED));
                }
                draft.commit.stop = Some((id, asked.with(reason)));
            }
            CommandEffect::SetState {
                state,
                reset_progress,
            } => change_row(&mut draft, id, |row| set_state(row, state, reset_progress)),
            CommandEffect::Delete => draft.rows.retain(|row| row.id != id),
            CommandEffect::MoveToFront { requeue } => {
                reorder(&mut draft, &moved_to_front(&ids, id));
                if requeue {
                    change_row(&mut draft, id, |row| {
                        set_state(row, JobState::Queued, false);
                    });
                }
            }
            CommandEffect::Move(by) => reorder(&mut draft, &moved(&ids, id, by)),
        }
        Ok(draft)
    }

    fn start_queue(&self, situation: Situation) -> Result<Draft, Refusal> {
        if situation.owned_elsewhere {
            return Err(Refusal::HeldElsewhere);
        }
        if !self
            .rows()
            .iter()
            .any(|row| row.job_state() == JobState::Queued)
        {
            return Err(Refusal::NoWaitingJobs);
        }
        if self.stop_requested().is_some() && self.running_row().is_some() {
            return Err(Refusal::StillStopping);
        }
        let mut draft = self.draft();
        draft.commit.running = Some(true);
        draft.commit.stop_after_current = Some(false);
        Ok(draft)
    }

    fn pause_queue(&self, situation: Situation) -> Result<Draft, Refusal> {
        if situation.owned_elsewhere {
            return Err(Refusal::HeldElsewhere);
        }
        let mut draft = self.draft();
        draft.commit.running = Some(false);
        draft.commit.stop_after_current = Some(false);
        draft.commit.stop = self
            .running_row()
            .map(|row| (row.id, self.asked_of(row.id).with(StopReason::PauseQueue)));
        Ok(draft)
    }

    /// Only a running queue with a running job has the switch.
    fn plan_stop_after(&self, on: bool) -> Draft {
        let mut draft = self.draft();
        if self.is_running() && self.running_row().is_some() {
            draft.commit.stop_after_current = Some(on);
        }
        draft
    }

    fn clear_finished(&self) -> Draft {
        let mut draft = self.draft();
        draft.rows.retain(|row| !row.job_state().is_terminal());
        draft
    }

    fn begin_next(&self, situation: Situation) -> Result<Draft, Refusal> {
        if situation.owned_elsewhere {
            return Err(Refusal::HeldElsewhere);
        }
        if !self.is_running() {
            return Err(Refusal::QueueNotRunning);
        }
        if self.running_row().is_some() {
            return Err(Refusal::AlreadyRunning);
        }
        let entries: Vec<QueueEntry> = self
            .rows()
            .iter()
            .map(|row| QueueEntry {
                id: row.id,
                state: row.job_state(),
            })
            .collect();
        let mut draft = self.draft();
        let Some(id) = next_to_run(&entries) else {
            draft.commit.running = Some(false);
            return Ok(draft);
        };
        let attempt = self.known(id)?.attempt.saturating_add(1);
        change_row(&mut draft, id, |row| {
            set_state(row, JobState::Running, false);
            row.attempt = attempt;
        });
        draft.commit.started = Some((id, attempt));
        Ok(draft)
    }

    /// The row of job `id` when `attempt` is its current run and it is in `state`.
    fn current_run(&self, id: i64, attempt: u32, state: JobState) -> Result<&StillMeta, Refusal> {
        let row = self.known(id)?;
        if row.attempt == attempt && row.job_state() == state {
            Ok(row)
        } else {
            Err(Refusal::NotThisRun)
        }
    }

    fn finish(&self, id: i64, attempt: u32, outcome: &JobOutcome) -> Result<Draft, Refusal> {
        self.current_run(id, attempt, JobState::Running)?;
        let goes_on = self.is_running() && !self.stop_after_current();
        let rule = finish_rule(outcome, self.asked_of(id), goes_on);
        let done = rule.new_state == JobState::Done;
        let mut draft = self.draft();
        change_row(&mut draft, id, |row| {
            set_state(row, rule.new_state, false);
            row.error_text.clone_from(&rule.error_text);
            if done {
                row.delivery = Delivery::Pending;
            }
        });
        draft.commit.running = Some(rule.queue_goes_on);
        draft.commit.stop_after_current = Some(false);
        draft.commit.finished = Some(id);
        draft.commit.delivering = done.then_some((id, attempt));
        Ok(draft)
    }

    /// The hand-over of a finished picture ended: taken, or failed for `failure`.
    fn delivered(&self, id: i64, attempt: u32, failure: Option<String>) -> Result<Draft, Refusal> {
        let row = self.current_run(id, attempt, JobState::Done)?;
        if row.delivery != Delivery::Pending {
            return Err(Refusal::NotThisRun);
        }
        let mut draft = self.draft();
        change_row(&mut draft, id, |row| match failure {
            None => row.delivery = Delivery::Sent,
            Some(reason) => {
                set_state(row, JobState::Failed, false);
                row.delivery = Delivery::None;
                row.error_text = Some(reason);
            }
        });
        Ok(draft)
    }
}

/// Writes `state` as a row command does: the error text goes, and a reset forgets the result.
fn set_state(row: &mut StillMeta, state: JobState, reset_progress: bool) {
    state.as_str().clone_into(&mut row.state);
    row.error_text = None;
    if reset_progress {
        row.delivery = Delivery::None;
    }
}

/// Applies `change` to the draft's row of job `id`.
fn change_row(draft: &mut Draft, id: i64, change: impl FnOnce(&mut StillMeta)) {
    if let Some(row) = draft.rows.iter_mut().find(|row| row.id == id) {
        change(row);
    }
}

/// Puts the draft's rows in the order of `ids`.
fn reorder(draft: &mut Draft, ids: &[i64]) {
    draft
        .rows
        .sort_by_key(|row| ids.iter().position(|id| *id == row.id));
}
