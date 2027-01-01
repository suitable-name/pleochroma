//! Why designs of a library batch failed, for the summary line.

use std::{
    collections::BTreeMap,
    fmt::Write as _,
    sync::{Mutex, PoisonError},
};
use tracing::warn;

/// What a design failed at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum FailureKind {
    /// Its record could not be read.
    Unread,
    /// Its stone has no facets to measure.
    NoStone,
    /// No material could be chosen for it.
    NoMaterial,
    /// The remote coordinator failed on it.
    Remote,
    /// The result could not be saved.
    NotStored,
    /// The work on it stopped by a panic.
    Internal,
}

impl FailureKind {
    /// The words after the count, right for one design and for many.
    const fn phrase(self) -> &'static str {
        match self {
            Self::Unread => "could not be read",
            Self::NoStone => "gave no stone to measure",
            Self::NoMaterial => "got no material",
            Self::Remote => "failed on the remote coordinator",
            Self::NotStored => "could not be saved",
            Self::Internal => "stopped by an internal error",
        }
    }
}

/// The first design of a kind: its title ("" when it is not known) and the bare reason.
#[derive(Debug, Clone, PartialEq, Eq)]
struct First {
    title: String,
    reason: String,
}

/// Why designs of a batch failed: how many of each kind, and the first of each.
#[derive(Debug, Default)]
pub struct BatchFailures(Mutex<BTreeMap<FailureKind, (u32, First)>>);

impl BatchFailures {
    /// Logs and counts one failed design.
    pub fn note(&self, kind: FailureKind, entry_id: i64, title: &str, reason: &str) {
        warn!(entry_id, "{title}: {reason}");
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(kind)
            .and_modify(|slot| slot.0 = slot.0.saturating_add(1))
            .or_insert_with(|| {
                (
                    1,
                    First {
                        title: title.to_owned(),
                        reason: reason.trim_end_matches('.').to_owned(),
                    },
                )
            });
    }

    /// The reason alone, without a full stop, of the first kind of failure that has one.
    #[must_use]
    pub fn first_reason(&self) -> Option<String> {
        let kinds = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        kinds
            .values()
            .find(|(_, first)| !first.reason.is_empty())
            .map(|(_, first)| first.reason.clone())
    }

    /// The sentence for the summary line, with a leading space; empty when nothing failed.
    #[must_use]
    pub fn summary(&self) -> String {
        let kinds = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let mut parts = String::new();
        for (kind, (count, first)) in kinds.iter() {
            if !parts.is_empty() {
                parts.push_str("; ");
            }
            // Writing into a `String` cannot fail.
            let _ = write!(parts, "{count} {} (first: ", kind.phrase());
            if !first.title.is_empty() {
                let _ = write!(parts, "\"{}\": ", first.title);
            }
            let _ = write!(parts, "{})", first.reason);
        }
        drop(kinds);
        if parts.is_empty() {
            parts
        } else {
            format!(" Failed: {parts}.")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_summary_keeps_its_words_with_the_reason_apart() {
        let failures = BatchFailures::default();
        assert_eq!(failures.first_reason(), None);
        failures.note(FailureKind::NotStored, 3, "Oval", "the library is busy.");
        assert_eq!(
            failures.first_reason().as_deref(),
            Some("the library is busy")
        );
        failures.note(FailureKind::Unread, 4, "", "gone.");
        assert_eq!(failures.first_reason().as_deref(), Some("gone"));
    }

    #[test]
    fn the_summary_names_each_kind_once_with_its_first_design() {
        assert_eq!(BatchFailures::default().summary(), "");

        let mixed = BatchFailures::default();
        mixed.note(FailureKind::NotStored, 3, "Trillion", "disk full.");
        mixed.note(FailureKind::Unread, 1, "Oval 7", "database is locked");
        mixed.note(FailureKind::Unread, 2, "", "x");
        assert_eq!(
            mixed.summary(),
            " Failed: 2 could not be read (first: \"Oval 7\": database is locked); 1 could not be \
             saved (first: \"Trillion\": disk full)."
        );

        let internal = BatchFailures::default();
        internal.note(FailureKind::Internal, 1, "", "boom");
        assert_eq!(
            internal.summary(),
            " Failed: 1 stopped by an internal error (first: boom)."
        );

        let others = BatchFailures::default();
        others.note(FailureKind::Remote, 1, "A", "r");
        others.note(FailureKind::NoMaterial, 1, "A", "r");
        assert_eq!(
            others.summary(),
            " Failed: 1 got no material (first: \"A\": r); 1 failed on the remote coordinator \
             (first: \"A\": r)."
        );

        let unmeasured = BatchFailures::default();
        unmeasured.note(FailureKind::NoMaterial, 2, "B", "r");
        unmeasured.note(FailureKind::NoStone, 1, "A", "it has no facets");
        assert_eq!(
            unmeasured.summary(),
            " Failed: 1 gave no stone to measure (first: \"A\": it has no facets); 1 got no \
             material (first: \"B\": r)."
        );
    }
}
