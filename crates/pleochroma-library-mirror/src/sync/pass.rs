//! The mirror algorithm itself: one full pass over the remote catalogue, deciding
//! per design whether to skip, add or update.

use super::{
    catalogue::enumerate_remote_catalogue,
    design::{DesignFailure, SyncedDesign, sync_one_design},
};
use crate::{
    options::{MirrorCounts, MirrorOptions, MirrorOutcome, MirrorProgress},
    transport::{Failure, LibraryTransport},
};
use pleochroma_net::library::DesignSummary;
use pleochroma_vault::{db::sqlite::Database, model::mirror::MirrorState};
use std::sync::{
    Arc, Mutex, PoisonError,
    atomic::{AtomicBool, Ordering},
};
use tracing::warn;

/// What [`run_mirror_sync`] does with one remote design, given the mirror state stored
/// for its `url` (see [`decide`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    /// The user deleted this mirrored design locally: never fetched, never re-created,
    /// whatever the remote versions say ("local delete wins").
    SkipDeleted,
    /// Neither remote version moved since the last sync.
    SkipUnchanged,
    /// Never mirrored, or a remote version moved: fetch and save.
    Sync,
}

/// The remote design's revision token as the wire summary states it
/// ([`DesignSummary::design_version`]), or `None` when the server could not state one (it
/// sends all zero bytes then): [`decide`] treats that as changed, since there is nothing to
/// compare against the stored token.
///
/// The token is what `sync_one_design` stored from the fetched record's `version`, so the
/// two are equal exactly while the design has not been edited on the remote since.
pub fn remote_design_version(summary: &DesignSummary) -> Option<[u8; 32]> {
    (summary.design_version != [0u8; 32]).then_some(summary.design_version)
}

/// Classifies one remote design against its stored mirror `state`: a tombstone always
/// wins; otherwise the design is unchanged only while the summary hash matches AND the
/// revision token (`remote_design`) matches -- a remote edit to the angle table, notes,
/// attachments or ratios can leave the summary hash untouched and is caught only by the
/// second. A `remote_design` of `None` (no token stated) counts as moved.
pub fn decide(
    state: Option<&MirrorState>,
    summary: &DesignSummary,
    remote_design: Option<[u8; 32]>,
) -> Decision {
    let Some(state) = state else {
        return Decision::Sync;
    };
    if state.deleted_locally {
        return Decision::SkipDeleted;
    }
    let summary_moved = state.summary_version != summary.version;
    let design_moved = remote_design.is_none_or(|version| version != state.design_version);
    if summary_moved || design_moved {
        Decision::Sync
    } else {
        Decision::SkipUnchanged
    }
}

/// How the pass reads the library between its writes.
///
/// A pass over unchanged designs is one query after the other with nothing in between. Through
/// the shared handle that is a loop that takes the lock again the moment it released it, and
/// `std::sync::Mutex` gives a waiting window no turn. The reads therefore go through a
/// read-only connection of the pass's own and take no lock at all; only a library without a
/// file is read through the shared handle.
struct StateReader<'a> {
    shared: &'a Arc<Mutex<Database>>,
    own: Option<Database>,
}

impl<'a> StateReader<'a> {
    /// Opens the pass's connection to the file `shared` has open.
    fn new(shared: &'a Arc<Mutex<Database>>) -> Self {
        let path = shared
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .path()
            .map(str::to_owned);
        let own = path.and_then(|path| {
            Database::open_read_only(&path)
                .inspect_err(|e| {
                    warn!("Mirror sync: no read connection to {path} ({e}); sharing the handle");
                })
                .ok()
        });
        Self { shared, own }
    }

    fn read<T>(&self, read: impl FnOnce(&Database) -> T) -> T {
        match &self.own {
            Some(own) => read(own),
            None => read(&self.shared.lock().unwrap_or_else(PoisonError::into_inner)),
        }
    }
}

/// Reads `summary`'s stored mirror state. `Err(())` (logged) when it cannot be read: that
/// is neither "never mirrored" nor "unchanged" -- treating it as new would re-create a
/// design the user deleted -- so the caller leaves the design for the next sync.
fn load_mirror_state(
    reader: &StateReader<'_>,
    summary: &DesignSummary,
) -> Result<Option<MirrorState>, ()> {
    reader
        .read(|db| db.get_mirror_state(&summary.url))
        .map_err(|e| {
            warn!(
                "Mirror sync: cannot read the mirror state of {} ({e}); leaving it for the \
                 next sync",
                summary.url
            );
        })
}

/// The progress update after the `processed`-th (0-based) design of the pass.
fn progress_after(
    processed: usize,
    counts: MirrorCounts,
    summary: &DesignSummary,
    written: Option<i64>,
) -> MirrorProgress {
    MirrorProgress {
        processed: processed + 1,
        counts,
        current_title: summary.title.clone(),
        written,
    }
}

/// What the pass does after a design that was not copied.
#[derive(Debug, PartialEq, Eq)]
enum Next {
    /// Count it as failed and take the next design.
    GoOn {
        /// The connection was lost during this design.
        dropped: bool,
    },
    /// The connection is gone: end the pass with this reason.
    End(String),
}

/// `dropped_before`: the connection was lost during the design before this one too.
fn after_failure(failure: DesignFailure, dropped_before: bool) -> Next {
    match failure {
        DesignFailure::Transport(kind, reason)
            if kind == Failure::Unreachable || (kind == Failure::Dropped && dropped_before) =>
        {
            Next::End(reason)
        }
        DesignFailure::Transport(Failure::Dropped, _) => Next::GoOn { dropped: true },
        DesignFailure::Design | DesignFailure::Transport(..) => Next::GoOn { dropped: false },
    }
}

/// Counts a design that was handled without a failure.
const fn count_synced(counts: &mut MirrorCounts, synced: &SyncedDesign, is_new: bool) {
    match synced {
        SyncedDesign::Saved(_) if is_new => counts.new_count += 1,
        SyncedDesign::Saved(_) => counts.updated_count += 1,
        SyncedDesign::SkippedLocalConflict => counts.local_conflicts_skipped += 1,
        SyncedDesign::SkippedDeleted => counts.skipped_deleted += 1,
        SyncedDesign::SkippedTooLarge => counts.designs_skipped_too_large += 1,
    }
}

/// The counts of a pass that ends after the listing, with the orphaned mirror states.
fn closed(mut counts: MirrorCounts, reader: &StateReader<'_>) -> MirrorCounts {
    counts.orphaned_mirror_states = count_orphaned_mirror_states(reader);
    counts
}

/// The mirror algorithm itself, generic over [`LibraryTransport`].
///
/// Generic so it is testable
/// without a socket (see that trait's doc comment). See the crate's own doc
/// comment for the full design: additive/update-only, `url`-keyed identity, two-tier
/// version-token skipping, tombstoned local deletes, eager (capped) attachment fetching,
/// and per-design cancellation safety.
///
/// `source_id` (see [`crate::source_id()`]) is stamped on every design the pass saves. `cancel` is
/// checked once per design; `on_progress` is called after each design examined.
#[must_use]
pub fn run_mirror_sync<T: LibraryTransport>(
    db: &Arc<Mutex<Database>>,
    transport: &T,
    source_id: &str,
    options: MirrorOptions,
    cancel: &AtomicBool,
    mut on_progress: impl FnMut(MirrorProgress),
) -> MirrorOutcome {
    let summaries = match enumerate_remote_catalogue(transport) {
        Ok(list) => list,
        // The cancel ended the request.
        Err(_) if cancel.load(Ordering::Relaxed) => {
            return MirrorOutcome::Cancelled(MirrorCounts::default());
        }
        Err(reason) => return MirrorOutcome::Failed(reason),
    };

    let mut counts = MirrorCounts {
        total_found: summaries.len(),
        ..MirrorCounts::default()
    };

    let reader = StateReader::new(db);
    // The connection was lost during the last design that asked for something.
    let mut dropped = false;
    for (processed, summary) in summaries.into_iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return MirrorOutcome::Cancelled(closed(counts, &reader));
        }

        let Ok(existing_state) = load_mirror_state(&reader, &summary) else {
            counts.failed += 1;
            on_progress(progress_after(processed, counts, &summary, None));
            continue;
        };

        match decide(
            existing_state.as_ref(),
            &summary,
            remote_design_version(&summary),
        ) {
            Decision::SkipUnchanged => {
                counts.skipped_unchanged += 1;
                on_progress(progress_after(processed, counts, &summary, None));
                continue;
            }
            // `orphaned_mirror_states` is the separate end-of-pass count of every mirror
            // state without a local design, whether or not the remote still lists it.
            Decision::SkipDeleted => {
                counts.skipped_deleted += 1;
                on_progress(progress_after(processed, counts, &summary, None));
                continue;
            }
            Decision::Sync => {}
        }

        let is_new = existing_state.is_none();
        let written = match sync_one_design(
            db,
            transport,
            source_id,
            options,
            &summary,
            is_new,
            &mut counts,
        ) {
            Ok(synced) => {
                dropped = false;
                count_synced(&mut counts, &synced, is_new);
                synced.written()
            }
            // A request the cancel ended is neither a failure nor a lost connection.
            Err(_) if cancel.load(Ordering::Relaxed) => {
                return MirrorOutcome::Cancelled(closed(counts, &reader));
            }
            Err(failure) => match after_failure(failure, dropped) {
                Next::GoOn { dropped: now } => {
                    dropped = now;
                    counts.failed += 1;
                    None
                }
                // `processed` is this design's index: it and all after it are not reached.
                Next::End(reason) => {
                    return MirrorOutcome::Interrupted {
                        not_reached: counts.total_found - processed,
                        counts: closed(counts, &reader),
                        reason,
                    };
                }
            },
        };

        on_progress(progress_after(processed, counts, &summary, written));
    }

    MirrorOutcome::Completed(closed(counts, &reader))
}

/// [`pleochroma_vault::db::sqlite::Database::count_mirror_states_without_entry`], with any error
/// collapsed to `0`, so a failed count never fails an otherwise successful sync. The query only
/// reads.
fn count_orphaned_mirror_states(reader: &StateReader<'_>) -> u64 {
    reader
        .read(Database::count_mirror_states_without_entry)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_follows_a_failed_design() {
        let lost = |kind: Failure| DesignFailure::Transport(kind, "x".to_owned());
        let go_on = |dropped: bool| Next::GoOn { dropped };
        let end = || Next::End("x".to_owned());
        let rows = [
            (DesignFailure::Design, false, go_on(false)),
            (DesignFailure::Design, true, go_on(false)),
            (lost(Failure::Request), true, go_on(false)),
            (lost(Failure::Dropped), false, go_on(true)),
            (lost(Failure::Dropped), true, end()),
            (lost(Failure::Unreachable), false, end()),
            (lost(Failure::Unreachable), true, end()),
        ];
        for (failure, dropped_before, next) in rows {
            assert_eq!(
                after_failure(failure.clone(), dropped_before),
                next,
                "{failure:?} after a drop: {dropped_before}"
            );
        }
    }
}
