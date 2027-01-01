//! Who may store what, and whose job runs next: the store's two fairness decisions, as pure
//! functions over the records so a test can drive them without files or threads.
//!
//! - [`admit`]: a submission is counted against its OWNER (unfinished jobs, stored jobs, stored
//!   bytes) and against the whole store. When a limit is reached, the submitting owner's own
//!   oldest finished jobs make room; another owner's jobs are never touched, and an owner
//!   cannot fill the store for the others.
//! - [`pick_next`]: the executor serves the owner it served longest ago (round-robin over the
//!   owners that have a job waiting), and an owner's own jobs in the order they were submitted.
//! - [`fits_result`]: whether the executor can reserve a new picture alongside pending maps.

use super::{Inner, Limits, state_file::Record, terminal};
use pleochroma_net::messages::JobId;
use pleochroma_render_jobs::JobState;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

/// What a submission may do to the store.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Admission {
    /// Store it, after removing these finished jobs of the same owner (oldest first).
    Admit(Vec<JobId>),
    /// Refuse it, with the sentence that says why.
    Refuse(String),
}

/// A submission being written. The chosen jobs stay intact until the new state file is durable.
pub(super) struct Submission {
    pub(super) owner: String,
    pub(super) bytes: u64,
    pub(super) evict: Vec<JobId>,
}

#[derive(Default)]
struct Usage {
    mine_active: usize,
    mine_jobs: usize,
    all_jobs: usize,
    mine_bytes: u128,
    all_bytes: u128,
    claimed: HashSet<JobId>,
}

impl Usage {
    fn fits(&self, limits: &Limits, incoming: u64) -> bool {
        self.mine_bytes + u128::from(incoming) <= u128::from(limits.max_stored_bytes_per_owner)
            && self.all_bytes + u128::from(incoming) <= u128::from(limits.max_stored_bytes)
    }
}

/// Count both committed files and promises. A pending replacement holds at least the space
/// of its victims until it succeeds. Nobody else can spend a saving that might never happen.
/// When the retained map differs in size, replan that submission without its old reservation.
fn usage(inner: &Inner, owner: &str, replacing: Option<&JobId>) -> Usage {
    let mut used = Usage {
        all_jobs: inner.records.len(),
        ..Usage::default()
    };
    for (id, record) in &inner.records {
        let bytes = u128::from(record.stored_bytes()) + u128::from(inner.reserved_bytes(id));
        used.all_bytes += bytes;
        if record.owner == owner {
            used.mine_bytes += bytes;
            used.mine_jobs += 1;
            used.mine_active += usize::from(!terminal(record.state));
        }
    }
    used.all_bytes += u128::from(inner.orphan_bytes());
    for (id, pending) in &inner.submitting {
        if Some(id) == replacing {
            continue;
        }
        let mut extra = pending.bytes;
        for victim in &pending.evict {
            used.claimed.insert(*victim);
            extra = extra.saturating_sub(inner.records[victim].stored_bytes());
        }
        let slots = usize::from(pending.evict.is_empty());
        used.all_jobs += slots;
        used.all_bytes += u128::from(extra);
        if pending.owner == owner {
            used.mine_active += 1;
            used.mine_jobs += slots;
            used.mine_bytes += u128::from(extra);
        }
    }
    used
}

/// Whether the store still has the room for one more job of `owner` holding `bytes`, asked
/// again when an eviction planned for it may not have happened.
pub(super) fn still_fits(inner: &Inner, limits: &Limits, owner: &str, bytes: u64) -> bool {
    let used = usage(inner, owner, None);
    used.fits(limits, bytes)
        && used.mine_jobs < limits.max_jobs_per_owner
        && used.all_jobs < limits.max_jobs
}

pub(super) fn fits_result(inner: &Inner, limits: &Limits, owner: &str, length: u32) -> bool {
    usage(inner, owner, None).fits(limits, u64::from(length))
}

/// Decides whether `owner` may store one more job that holds `incoming_bytes` (its HDR map).
pub(super) fn admit(
    inner: &Inner,
    limits: &Limits,
    owner: &str,
    incoming_bytes: u64,
    replacing: Option<&JobId>,
) -> Admission {
    let mut used = usage(inner, owner, replacing);
    if used.mine_active >= limits.max_active_per_owner {
        return Admission::Refuse(format!(
            "this owner already has {} unfinished jobs (the limit is {}); wait for one or cancel it",
            used.mine_active, limits.max_active_per_owner
        ));
    }
    let mut finished = Vec::new();
    for (id, record) in &inner.records {
        // A job with a file that would not go is no room: its bytes cannot be promised.
        let stuck = record.removing || record.leftover;
        if record.owner == owner && terminal(record.state) && !stuck && !used.claimed.contains(id) {
            let ended = record.finished_unix.unwrap_or(record.created_unix);
            finished.push((ended, *id, u128::from(record.stored_bytes())));
        }
    }
    finished.sort_unstable();
    let mut evict = Vec::new();
    let mut oldest = finished.into_iter();
    while used.mine_jobs >= limits.max_jobs_per_owner || used.all_jobs >= limits.max_jobs {
        let Some((_, id, bytes)) = oldest.next() else {
            return Admission::Refuse(if used.mine_jobs >= limits.max_jobs_per_owner {
                format!(
                    "this owner already stores {} jobs (the limit is {}) and none has finished; wait for one or cancel it",
                    used.mine_jobs, limits.max_jobs_per_owner
                )
            } else {
                format!(
                    "the server stores at most {} jobs and none of this owner's has finished; try again later",
                    limits.max_jobs
                )
            });
        };
        evict.push(id);
        used.mine_jobs -= 1;
        used.all_jobs -= 1;
        used.mine_bytes -= bytes;
        used.all_bytes -= bytes;
    }
    let mut with_bytes = oldest.filter(|(_, _, bytes)| *bytes > 0);
    while !used.fits(limits, incoming_bytes) {
        let Some((_, id, bytes)) = with_bytes.next() else {
            return Admission::Refuse(
                "the server's job storage is full for this owner or in total; delete a finished job first"
                    .to_owned(),
            );
        };
        evict.push(id);
        used.mine_bytes -= bytes;
        used.all_bytes -= bytes;
    }
    Admission::Admit(evict)
}

/// The bytes `owner` holds in the store, and the bytes everyone holds.
pub(super) fn bytes_held(records: &BTreeMap<JobId, Record>, owner: &str) -> (u64, u64) {
    records.values().fold((0, 0), |(mine, all), record| {
        let bytes = record.stored_bytes();
        (
            mine + if record.owner == owner { bytes } else { 0 },
            all + bytes,
        )
    })
}

/// The index in `queue` of the job to run next, or `None` for an empty queue. An entry that is
/// no longer a waiting job is returned at once, so the caller drops it.
///
/// `served` holds, per owner, the turn number of the owner's last claim (an owner that never
/// ran has none and goes first); the owner served longest ago wins, the oldest waiting job of
/// that owner is the one.
pub(super) fn pick_next(
    queue: &VecDeque<JobId>,
    records: &BTreeMap<JobId, Record>,
    served: &HashMap<String, u64>,
) -> Option<usize> {
    let mut best: Option<(u64, usize)> = None;
    let mut seen: HashSet<&str> = HashSet::new();
    for (index, id) in queue.iter().enumerate() {
        let Some(record) = records
            .get(id)
            .filter(|record| record.state == JobState::Queued)
        else {
            return Some(index);
        };
        if !seen.insert(record.owner.as_str()) {
            continue;
        }
        let turn = served.get(&record.owner).copied().unwrap_or(0);
        if best.is_none_or(|(earliest, _)| turn < earliest) {
            best = Some((turn, index));
        }
    }
    best.map(|(_, index)| index)
}
