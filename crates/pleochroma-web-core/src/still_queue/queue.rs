//! The still queue in memory: the committed rows in order and the queue switch.
//!
//! It changes only by [`StillQueue::apply`], after the store has committed, and by the two
//! rules of an interrupted run ([`StillQueue::load`], [`StillQueue::commit_failed`]), which
//! show a row as a reload would.

use std::collections::BTreeSet;

use pleochroma_render_jobs::state::{INTERRUPTED_NOTE, JobState, StopRequest, state_on_app_start};

use super::{
    commit::{Commit, Draft},
    record::{StillMeta, Unread},
};

/// What the stores hold, as the app read them.
#[derive(Debug, Clone, Default)]
pub struct Stored {
    /// The job records as `(key, JSON text)`.
    pub jobs: Vec<(i64, String)>,
    /// The keys of the map store.
    pub maps: Vec<String>,
    /// The number stored under [`super::record::NEXT_ID_KEY`].
    pub next_id: Option<i64>,
}

/// A record that is kept in the store but not read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnreadableRow {
    /// Its key in the job store.
    pub id: i64,
    /// Why it is not read.
    pub unread: Unread,
}

/// The queue.
#[derive(Debug, Clone, Default)]
pub struct StillQueue {
    rows: Vec<StillMeta>,
    unreadable: Vec<UnreadableRow>,
    maps: BTreeSet<String>,
    stored_next_id: Option<i64>,
    running: bool,
    stop_after_current: bool,
    stop_requested: Option<(i64, StopRequest)>,
    delivering: Option<(i64, u32)>,
}

impl StillQueue {
    /// The queue of `stored`, and the commit that records what a load changes.
    ///
    /// A job found Running was interrupted and reads as Paused, unless `owned_elsewhere`:
    /// another tab holds the queue and renders it. Nothing is rendered or downloaded by a load.
    #[must_use]
    pub fn load(stored: Stored, owned_elsewhere: bool) -> (Self, Commit) {
        let mut queue = Self {
            maps: stored.maps.into_iter().collect(),
            stored_next_id: stored.next_id,
            ..Self::default()
        };
        for (key, text) in stored.jobs {
            match StillMeta::decode(&text) {
                Ok(meta) if meta.id == key => queue.rows.push(meta),
                Ok(meta) => queue.unreadable.push(UnreadableRow {
                    id: key,
                    unread: Unread::Damaged(format!("it is stored as {key} but says {}", meta.id)),
                }),
                Err(unread) => queue.unreadable.push(UnreadableRow { id: key, unread }),
            }
        }
        queue.sort();
        queue.unreadable.sort_by_key(|row| row.id);
        let interrupted: Vec<i64> = queue
            .rows
            .iter()
            .filter(|row| {
                !owned_elsewhere && state_on_app_start(row.job_state()) != row.job_state()
            })
            .map(|row| row.id)
            .collect();
        let mut draft = queue.draft();
        for row in &mut draft.rows {
            if interrupted.contains(&row.id) {
                pause(row, INTERRUPTED_NOTE);
            }
        }
        // A record that cannot be written again stays as it is; the row still reads Paused.
        let commit = if interrupted.is_empty() {
            Commit::default()
        } else {
            draft.finish(&queue).unwrap_or_default()
        };
        for id in interrupted {
            queue.interrupt(id, INTERRUPTED_NOTE);
        }
        (queue, commit)
    }

    /// Takes over a commit the store has committed.
    pub fn apply(&mut self, commit: &Commit) {
        let deleted = |id: i64| commit.delete_rows.iter().any(|delete| delete.id == id);
        self.rows.retain(|row| !deleted(row.id));
        self.unreadable.retain(|row| !deleted(row.id));
        for put in &commit.put_metas {
            if let Some(row) = self.rows.iter_mut().find(|row| row.id == put.meta.id) {
                row.clone_from(&put.meta);
            } else {
                self.rows.push(put.meta.clone());
            }
            let stopped = put.meta.job_state() != JobState::Running;
            if stopped && self.stop_requested.is_some_and(|(id, _)| id == put.meta.id) {
                self.stop_requested = None;
            }
        }
        self.sort();
        self.maps
            .extend(commit.put_maps.iter().map(|(sha, _)| sha.clone()));
        for sha in &commit.delete_maps {
            self.maps.remove(sha);
        }
        if commit.next_id.is_some() {
            self.stored_next_id = commit.next_id;
        }
        self.running = commit.running.unwrap_or(self.running);
        self.stop_after_current = commit.stop_after_current.unwrap_or(self.stop_after_current);
        if commit.started.is_some() {
            self.stop_requested = None;
        }
        if commit.stop.is_some() {
            self.stop_requested = commit.stop;
        }
        if commit.delivering.is_some() {
            self.delivering = commit.delivering;
        }
    }

    /// A commit of this queue was not committed, for `reason`.
    ///
    /// Nothing changes, except for the two commits of a run. A run whose end cannot be stored
    /// stops the queue and reads as a reload would show it: Paused, with the reason. A start
    /// that cannot be stored stops the queue.
    pub fn commit_failed(&mut self, commit: &Commit, reason: &str) {
        if let Some(id) = commit.finished {
            self.interrupt(id, reason);
            self.stop_after_current = false;
            self.stop_requested = None;
            self.delivering = None;
        }
        if commit.finished.is_some() || commit.started.is_some() {
            self.running = false;
        }
    }

    /// The read rows in list order.
    #[must_use]
    pub fn rows(&self) -> &[StillMeta] {
        &self.rows
    }

    /// The read row of job `id`.
    #[must_use]
    pub fn row(&self, id: i64) -> Option<&StillMeta> {
        self.rows.iter().find(|row| row.id == id)
    }

    /// The records that are not read, by id.
    #[must_use]
    pub fn unreadable(&self) -> &[UnreadableRow] {
        &self.unreadable
    }

    /// Whether a started queue is running.
    #[must_use]
    pub const fn is_running(&self) -> bool {
        self.running
    }

    /// Whether the queue stops once the running job ends.
    #[must_use]
    pub const fn stop_after_current(&self) -> bool {
        self.stop_after_current
    }

    /// The job that was asked to stop, and everything that was asked of it.
    #[must_use]
    pub const fn stop_requested(&self) -> Option<(i64, StopRequest)> {
        self.stop_requested
    }

    /// What was asked of job `id`; nothing when the stored request is another job's.
    pub(super) fn asked_of(&self, id: i64) -> StopRequest {
        self.stop_requested
            .filter(|&(stopped, _)| stopped == id)
            .map_or_default(|(_, asked)| asked)
    }

    /// The job and run whose picture this page is handing to the browser, or handed last.
    #[must_use]
    pub const fn delivering(&self) -> Option<(i64, u32)> {
        self.delivering
    }

    pub(super) const fn stored_next_id(&self) -> Option<i64> {
        self.stored_next_id
    }

    pub(super) fn maps(&self) -> impl Iterator<Item = &str> {
        self.maps.iter().map(String::as_str)
    }

    pub(super) fn holds_map(&self, sha: &str) -> bool {
        self.maps.contains(sha)
    }

    pub(super) fn unreadable_ids(&self) -> impl Iterator<Item = i64> + '_ {
        self.unreadable.iter().map(|row| row.id)
    }

    /// The first id no job has had: the stored number, or past every record there is.
    pub(super) fn first_free_id(&self) -> i64 {
        let past_rows = self
            .rows
            .iter()
            .map(|row| row.id)
            .chain(self.unreadable_ids())
            .max()
            .map_or(1, |id| id.saturating_add(1));
        self.stored_next_id.unwrap_or(1).max(past_rows)
    }

    /// A draft that changes nothing yet.
    pub(super) fn draft(&self) -> Draft {
        Draft {
            rows: self.rows.clone(),
            drop_unreadable: Vec::new(),
            commit: Commit::default(),
        }
    }

    fn sort(&mut self) {
        self.rows.sort_by_key(|row| (row.position, row.id));
    }

    /// Shows job `id` as interrupted, at the revision the store still holds.
    fn interrupt(&mut self, id: i64, note: &str) {
        if let Some(row) = self.rows.iter_mut().find(|row| row.id == id) {
            pause(row, note);
        }
    }
}

/// `row` as Paused with `note`.
fn pause(row: &mut StillMeta, note: &str) {
    JobState::Paused.as_str().clone_into(&mut row.state);
    row.error_text = Some(note.to_string());
}
