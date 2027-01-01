//! The stored rows of a library that do not decode, and how a reader says so.
//!
//! One rule holds for every reader. A FULL read of a design is strict: it fails with
//! [`DamagedRows`] when a row of the design is malformed, and so does every write that would
//! replace that row. BROWSING (metadata, lists, statistics) goes on without the row, and its
//! result names each one as a [`DamagedRow`], so it is marked incomplete.

use serde::{Deserialize, Serialize};
use std::fmt;

/// How many rows a text names before it only counts the rest.
const NAMED_ROWS: usize = 5;

/// What of a design does not decode.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DamagedItem {
    /// One row of `attached_files`.
    Attachment {
        /// The id of the row.
        id: i64,
        /// The file name, when that column can still be read.
        name: Option<String>,
    },
    /// One row of `angle_settings`.
    AngleSetting {
        /// The id of the row.
        id: i64,
    },
    /// One value of the design's `diagram_details` row.
    Value {
        /// The column of the value.
        column: String,
    },
}

/// One stored row or value of one design that does not decode.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DamagedRow {
    /// `diagram_entries.id` of the design.
    pub entry_id: i64,
    /// What is damaged.
    pub item: DamagedItem,
}

impl fmt::Display for DamagedRow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "design {}, ", self.entry_id)?;
        match &self.item {
            DamagedItem::Attachment {
                id,
                name: Some(name),
            } => write!(f, "attachment {id} ({name})"),
            DamagedItem::Attachment { id, name: None } => write!(f, "attachment {id}"),
            DamagedItem::AngleSetting { id } => write!(f, "angle row {id}"),
            DamagedItem::Value { column } => write!(f, "the {column} value"),
        }
    }
}

/// The first [`NAMED_ROWS`] of `rows`, then how many more there are.
fn name_rows<T: fmt::Display>(rows: &[T]) -> String {
    let named: Vec<String> = rows.iter().take(NAMED_ROWS).map(T::to_string).collect();
    let named = named.join("; ");
    match rows.len().saturating_sub(NAMED_ROWS) {
        0 => named,
        more => format!("{named}; and {more} more"),
    }
}

/// The notice a view shows beside a result that left `rows` out; `None` for a complete result.
///
/// `rows` are [`DamagedRow`]s, or the texts of them that a remote library sends.
#[must_use]
pub fn left_out_notice<T: fmt::Display>(rows: &[T]) -> Option<String> {
    let count = rows.len();
    let subject = match count {
        0 => return None,
        1 => "1 damaged row is".to_string(),
        _ => format!("{count} damaged rows are"),
    };
    Some(format!(
        "Incomplete: {subject} left out ({}).",
        name_rows(rows)
    ))
}

/// The error of a full read, or of a rewrite, of a design that has damaged rows.
///
/// A caller tells it from another database failure with `error.downcast_ref::<DamagedRows>()`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DamagedRows {
    /// The damaged rows.
    pub rows: Vec<DamagedRow>,
}

impl fmt::Display for DamagedRows {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} damaged row(s), so the design is neither read as a whole nor rewritten: {}",
            self.rows.len(),
            name_rows(&self.rows)
        )
    }
}

impl std::error::Error for DamagedRows {}

#[cfg(test)]
mod tests {
    use super::{DamagedItem, DamagedRow, left_out_notice};

    /// The notice states the count and names the rows. Fails when a
    /// notice drops either.
    #[test]
    fn the_notice_counts_and_names_the_rows() {
        assert_eq!(left_out_notice::<DamagedRow>(&[]), None);
        let row = |id| DamagedRow {
            entry_id: 5,
            item: DamagedItem::Attachment { id, name: None },
        };
        assert_eq!(
            left_out_notice(&[row(7)]).as_deref(),
            Some("Incomplete: 1 damaged row is left out (design 5, attachment 7).")
        );
        let many: Vec<DamagedRow> = (1..=7).map(row).collect();
        let notice = left_out_notice(&many).unwrap_or_default();
        assert!(notice.starts_with("Incomplete: 7 damaged rows are left out ("));
        assert!(notice.ends_with("design 5, attachment 5; and 2 more)."));
    }
}
