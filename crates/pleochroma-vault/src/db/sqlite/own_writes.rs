//! The journal of the row writes a handle's owner made itself.
//!
//! The owner of a handle can tell its own writes to a catalogue row from those of another
//! window, program or sync only if it records them. A row revision is an opaque digest here:
//! the owner decides what a revision compares. The journal lives in memory, with the handle.

use super::Database;
use anyhow::{Context, Result};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, PoisonError},
};

/// `(entry id, revision)` to the revision the owner's write turned it into.
type Journal = HashMap<(i64, [u8; 32]), [u8; 32]>;

/// The journal, shared by its clones. It can be asked without the database.
#[derive(Debug, Clone, Default)]
pub struct OwnWrites(Arc<Mutex<Journal>>);

impl OwnWrites {
    /// Whether the recorded writes turn revision `from` of the entry `entry_id` into `to`; also
    /// `true` when the two are equal.
    #[must_use]
    pub fn lead(&self, entry_id: i64, from: [u8; 32], to: [u8; 32]) -> bool {
        let writes = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let mut at = from;
        // Bounded: a mark taken off again can lead back to an earlier revision.
        let mut steps = writes.len();
        while at != to
            && steps > 0
            && let Some(next) = writes.get(&(entry_id, at))
        {
            at = *next;
            steps -= 1;
        }
        drop(writes);
        at == to
    }
}

impl Database {
    /// A handle to the journal of this handle's writes, for a caller that must ask it without
    /// the database.
    #[must_use]
    pub fn own_writes(&self) -> OwnWrites {
        self.own_writes.clone()
    }

    /// A number that differs from an earlier one whenever any other connection to the file
    /// committed a write since. The writes of this handle do not move it.
    ///
    /// # Errors
    ///
    /// Returns an error if the pragma cannot be read; a caller treats that as "moved".
    pub fn foreign_commits(&self) -> Result<i64> {
        self.conn
            .query_row("PRAGMA data_version", [], |row| row.get(0))
            .context("Failed to read the data version of the library")
    }

    /// Records that a write by this handle's owner turned revision `before` of the entry
    /// `entry_id` into `after`.
    pub fn note_own_write(&self, entry_id: i64, before: [u8; 32], after: [u8; 32]) {
        if before != after {
            self.own_writes
                .0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert((entry_id, before), after);
        }
    }

    /// Whether the recorded writes turn revision `from` of the entry `entry_id` into `to`; also
    /// `true` when the two are equal.
    #[must_use]
    pub fn own_writes_lead(&self, entry_id: i64, from: [u8; 32], to: [u8; 32]) -> bool {
        self.own_writes.lead(entry_id, from, to)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only a chain of recorded writes of the same entry leads from one
    /// revision to another. Fails when a gap (another writer) is bridged, when the entry is not
    /// part of the key, or when a revision that returns makes the walk endless.
    #[test]
    fn only_recorded_writes_lead_from_one_revision_to_another() {
        let db = Database::new(Some(":memory:")).expect("an in-memory database opens");
        let [a, b, c, d] = [[1_u8; 32], [2; 32], [3; 32], [4; 32]];
        let journal = db.own_writes();
        db.note_own_write(1, a, b);
        db.note_own_write(1, b, a);
        assert!(db.own_writes_lead(1, a, a));
        assert!(journal.lead(1, a, a));
        assert!(db.own_writes_lead(1, a, b));
        assert!(journal.lead(1, a, b));
        assert!(!db.own_writes_lead(1, a, c), "never written");
        assert!(!journal.lead(1, a, c), "never written");
        assert!(!db.own_writes_lead(2, a, b), "another entry");
        assert!(!journal.lead(2, a, b), "another entry");
        // Another writer turned `a` into `c`; the owner's write after it starts at `c`.
        db.note_own_write(1, c, d);
        assert!(!db.own_writes_lead(1, a, d), "the gap stays a gap");
        assert!(!journal.lead(1, a, d), "the gap stays a gap");
        assert!(db.own_writes_lead(1, c, d));
        assert!(journal.lead(1, c, d));
    }

    /// The journal is asked while another thread holds the library lock, and sees the writes
    /// recorded after it was taken.
    #[test]
    fn the_journal_answers_while_the_database_is_locked() {
        let db = Mutex::new(Database::new(Some(":memory:")).expect("an in-memory database opens"));
        let [a, b, c] = [[1_u8; 32], [2; 32], [3; 32]];
        let journal = db.lock().expect("lock").own_writes();
        db.lock().expect("lock").note_own_write(1, a, b);

        let guard = db.lock().expect("lock");
        let answers = std::thread::spawn(move || {
            (
                journal.lead(1, a, b),
                journal.lead(1, a, c),
                journal.lead(2, a, b),
                journal.lead(1, c, c),
            )
        })
        .join()
        .expect("the asking thread ends");
        drop(guard);

        assert_eq!(answers, (true, false, false, true));
    }
}
