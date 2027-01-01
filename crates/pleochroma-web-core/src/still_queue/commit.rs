//! What one transaction over the four stores has to do, and how a planned change becomes it.

use std::collections::BTreeSet;

use pleochroma_render_jobs::state::{JobState, StopRequest};

use super::{plan::Refusal, queue::StillQueue, record::StillMeta};

/// A job record to write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MetaPut {
    /// The record as it will be.
    pub meta: StillMeta,
    /// Its JSON text, to store under `meta.id`.
    pub text: String,
    /// The revision the stored record must still have; `None` when there must be none.
    pub expected_revision: Option<u32>,
}

/// A job to remove: its record and its scene.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RowDelete {
    /// The job id.
    pub id: i64,
    /// The revision the stored record must still have; `None` for a record that is not read.
    pub expected_revision: Option<u32>,
}

/// A scene record to copy as it is stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SceneCopy {
    /// The job whose scene record is read.
    pub from: i64,
    /// The job it is written for.
    pub to: i64,
}

/// What the store holds for one job id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoredRow {
    /// No record.
    Absent,
    /// A record that is not read.
    Unreadable,
    /// A record at this revision.
    Revision(u32),
}

impl StoredRow {
    /// What the stored text of a job record says.
    #[must_use]
    pub fn of(text: Option<&str>) -> Self {
        text.map_or(Self::Absent, |text| {
            StillMeta::decode(text).map_or(Self::Unreadable, |meta| Self::Revision(meta.revision))
        })
    }
}

/// The stores changed since the commit was planned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Conflict;

impl std::fmt::Display for Conflict {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("The job list changed in another tab. Try again.")
    }
}

impl std::error::Error for Conflict {}

/// One accepted change: what the transaction writes, and what the queue takes over once it has
/// committed.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Commit {
    /// The number [`super::record::NEXT_ID_KEY`] must still hold (`None`: no number yet).
    pub expected_next_id: Option<i64>,
    /// The new number to store there.
    pub next_id: Option<i64>,
    /// Job records to write.
    pub put_metas: Vec<MetaPut>,
    /// Scene records to write, as `(job id, JSON text)`.
    pub put_scenes: Vec<(i64, String)>,
    /// Scene records to copy.
    pub copy_scenes: Vec<SceneCopy>,
    /// Maps to write, as `(SHA-256, file bytes)`.
    pub put_maps: Vec<(String, Vec<u8>)>,
    /// Jobs to remove.
    pub delete_rows: Vec<RowDelete>,
    /// Maps no remaining job names.
    pub delete_maps: Vec<String>,
    /// Records this commit does not write whose revision must still be this one.
    pub unchanged: Vec<(i64, u32)>,
    /// The queue switch after the commit.
    pub running: Option<bool>,
    /// The Stop After This Job switch after the commit.
    pub stop_after_current: Option<bool>,
    /// The running job the app must ask to stop, and everything that was asked of it.
    pub stop: Option<(i64, StopRequest)>,
    /// The job and run the app must now render.
    pub started: Option<(i64, u32)>,
    /// The job whose run this commit ends.
    pub finished: Option<i64>,
    /// The job and run whose picture the app must hand to the browser now.
    pub delivering: Option<(i64, u32)>,
}

impl Commit {
    /// Whether no store changes (the queue switches may).
    #[must_use]
    pub const fn writes_nothing(&self) -> bool {
        self.next_id.is_none()
            && self.put_metas.is_empty()
            && self.put_scenes.is_empty()
            && self.copy_scenes.is_empty()
            && self.put_maps.is_empty()
            && self.delete_rows.is_empty()
            && self.delete_maps.is_empty()
    }

    /// Whether the stores still hold what the commit was planned on. The app calls this inside
    /// the transaction that runs the commit, and aborts it on a conflict. A commit that writes
    /// nothing needs no transaction and never conflicts.
    ///
    /// # Errors
    ///
    /// [`Conflict`] when the next id or a record's revision differs.
    pub fn check(
        &self,
        stored_next_id: Option<i64>,
        row: impl Fn(i64) -> StoredRow,
    ) -> Result<(), Conflict> {
        if self.writes_nothing() {
            return Ok(());
        }
        let puts = self.put_metas.iter().all(|put| {
            row(put.meta.id)
                == put
                    .expected_revision
                    .map_or(StoredRow::Absent, StoredRow::Revision)
        });
        let deletes = self.delete_rows.iter().all(|delete| {
            delete
                .expected_revision
                .is_none_or(|revision| row(delete.id) == StoredRow::Revision(revision))
        });
        let others = self
            .unchanged
            .iter()
            .all(|&(id, revision)| row(id) == StoredRow::Revision(revision));
        if stored_next_id == self.expected_next_id && puts && deletes && others {
            Ok(())
        } else {
            Err(Conflict)
        }
    }
}

/// A change being planned: the rows as they shall be, and what else the commit carries.
#[derive(Debug)]
pub(super) struct Draft {
    /// The read rows in their new order.
    pub rows: Vec<StillMeta>,
    /// Records that are not read and shall be removed.
    pub drop_unreadable: Vec<i64>,
    /// Everything of the commit that the rows do not give.
    pub commit: Commit,
}

impl Draft {
    /// Turns the draft into the commit against `queue`: places, revisions, record texts,
    /// removed jobs and maps, and the queue switch of a queue with nothing left.
    pub(super) fn finish(mut self, queue: &StillQueue) -> Result<Commit, Refusal> {
        self.assign_places();
        self.commit.expected_next_id = queue.stored_next_id();
        let mut maps_may_be_orphaned = false;
        for row in &mut self.rows {
            let old = queue.row(row.id);
            if old == Some(&*row) {
                continue;
            }
            maps_may_be_orphaned |= old.is_some_and(|old| old.map_sha256 != row.map_sha256);
            row.revision = old.map_or(0, |old| old.revision.saturating_add(1));
            self.commit.put_metas.push(MetaPut {
                meta: row.clone(),
                text: row.encode().map_err(Refusal::Invalid)?,
                expected_revision: old.map(|old| old.revision),
            });
        }
        for old in queue.rows() {
            if !self.rows.iter().any(|row| row.id == old.id) {
                self.commit.delete_rows.push(RowDelete {
                    id: old.id,
                    expected_revision: Some(old.revision),
                });
            }
        }
        self.commit
            .delete_rows
            .extend(self.drop_unreadable.iter().map(|&id| RowDelete {
                id,
                expected_revision: None,
            }));
        if maps_may_be_orphaned || !self.commit.delete_rows.is_empty() {
            self.collect_maps(queue);
        }
        self.stop_an_idle_queue(queue);
        Ok(self.commit)
    }

    /// Positions rise along the rows; a row keeps its own where it still fits.
    fn assign_places(&mut self) {
        let mut last: Option<u32> = None;
        for row in &mut self.rows {
            if let Some(last) = last
                && row.position <= last
            {
                row.position = last.saturating_add(1);
            }
            last = Some(row.position);
        }
    }

    /// Removes the stored maps no remaining row names. None while a record is not read: it may
    /// name any of them.
    fn collect_maps(&mut self, queue: &StillQueue) {
        let unread_remains = queue
            .unreadable_ids()
            .any(|id| !self.drop_unreadable.contains(&id));
        if unread_remains {
            return;
        }
        let named: BTreeSet<&str> = self
            .rows
            .iter()
            .filter_map(|row| row.map_sha256.as_deref())
            .collect();
        self.commit.delete_maps = queue
            .maps()
            .filter(|sha| !named.contains(sha))
            .map(str::to_string)
            .collect();
        if self.commit.delete_maps.is_empty() {
            return;
        }
        // Another tab must not have given one of them to a row in the meantime.
        for row in &self.rows {
            let written = self
                .commit
                .put_metas
                .iter()
                .any(|put| put.meta.id == row.id);
            if !written {
                self.commit.unchanged.push((row.id, row.revision));
            }
        }
    }

    /// A running queue with no waiting and no running job stops.
    fn stop_an_idle_queue(&mut self, queue: &StillQueue) {
        let running = self.commit.running.unwrap_or_else(|| queue.is_running());
        let work = self
            .rows
            .iter()
            .any(|row| matches!(row.job_state(), JobState::Queued | JobState::Running));
        if running && !work {
            self.commit.running = Some(false);
        }
    }
}
