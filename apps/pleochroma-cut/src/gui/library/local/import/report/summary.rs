//! The text a pick ends with: its counts and the lists of what needs a look.

use super::{PickReport, unread_sentence};
use pleochroma_editor::material_reference::text::count_text;
use std::{fmt::Write as _, path::Path};
use tracing::warn;

/// The sentence that counts the designs the library already held, with a leading space; `None`
/// when there are none.
#[must_use]
fn already_there_sentence(count: usize) -> Option<String> {
    match count {
        0 => None,
        1 => Some(" 1 design was already in the library.".to_owned()),
        more => Some(format!(" {more} designs were already in the library.")),
    }
}

/// The sentence that counts the files a cancelled import did not start, with a leading space;
/// `None` when there are none.
#[must_use]
fn cancelled_sentence(not_reached: usize) -> Option<String> {
    match not_reached {
        0 => None,
        1 => Some(" Cancelled: 1 file was not imported.".to_owned()),
        more => Some(format!(" Cancelled: {more} files were not imported.")),
    }
}

/// The sentence about the files that wait for an answer, with a leading space; `None` when
/// there are none.
#[must_use]
pub(in crate::gui::library::local::import) fn waiting_sentence(files: usize) -> Option<String> {
    match files {
        0 => None,
        1 => Some(" 1 file waits for your answer.".to_owned()),
        more => Some(format!(" {more} files wait for your answer.")),
    }
}

/// The sentence that says where `arrived` designs are while the list shows a `remote` library.
#[must_use]
pub(in crate::gui::library::local::import) const fn elsewhere_sentence(
    remote: bool,
    arrived: usize,
) -> Option<&'static str> {
    if remote && arrived > 0 {
        Some(" The designs are in the local library; the list shows another library.")
    } else {
        None
    }
}

/// How many file names the import summary lists before it says "and N more".
///
/// The dialog that shows the summary has a fixed size; the complete list always goes to the
/// log ([`PickReport::log`]).
const SUMMARY_NAME_PREVIEW: usize = 8;

/// Joins at most [`SUMMARY_NAME_PREVIEW`] of `names` with `separator`.
///
/// The rest are counted as "and N more", so a large batch cannot turn the summary into a wall
/// of file names.
#[must_use]
pub(in crate::gui::library::local::import) fn name_preview(
    names: &[String],
    separator: &str,
) -> String {
    let shown = names
        .iter()
        .take(SUMMARY_NAME_PREVIEW)
        .cloned()
        .collect::<Vec<_>>();
    let mut text = shown.join(separator);
    let rest = names.len().saturating_sub(SUMMARY_NAME_PREVIEW);
    if rest > 0 {
        let _ = write!(text, "{separator}and {rest} more");
    }
    text
}

impl PickReport {
    /// The summary of the pick: the designs that arrived, the updated designs, the designs
    /// already in the library, the files stored under another name because a different design
    /// held theirs, the files not imported and why, the notes, what the scan left out, refused
    /// or could not read, and what was cancelled. Each list is capped by [`name_preview`].
    #[must_use]
    pub(in crate::gui::library::local::import) fn summary(&self) -> String {
        let mut summary = match self.imported_ids().len() {
            0 => "No design was imported.".to_owned(),
            count => format!("Imported {}.", count_text(count, "design", "designs")),
        };
        if !self.updated.is_empty() {
            let _ = write!(
                summary,
                " {} ({}).",
                count_text(
                    self.updated.len(),
                    "design was updated",
                    "designs were updated"
                ),
                name_preview(&self.updated, ", ")
            );
        }
        if let Some(sentence) = already_there_sentence(self.unchanged_ids().len()) {
            summary.push_str(&sentence);
        }
        if !self.renamed.is_empty() {
            let _ = write!(
                summary,
                " {} ({}).",
                count_text(
                    self.renamed.len(),
                    "file shares a name with a different design and was stored under a numbered \
                     name",
                    "files share a name with a different design and were stored under a numbered \
                     name"
                ),
                name_preview(&self.renamed, ", ")
            );
        }
        if !self.failed.is_empty() {
            let _ = write!(
                summary,
                " {} ({}).",
                count_text(
                    self.failed.len(),
                    "file was not imported",
                    "files were not imported"
                ),
                name_preview(&self.failed, "; ")
            );
        }
        if !self.notes.is_empty() {
            let _ = write!(summary, " Notes: {}.", name_preview(&self.notes, " | "));
        }
        self.write_scan_notes(&mut summary);
        if let Some(sentence) = cancelled_sentence(self.not_reached) {
            summary.push_str(&sentence);
        }
        summary
    }

    /// Adds what the scan left out, refused or could not read.
    fn write_scan_notes(&self, summary: &mut String) {
        if !self.left_out.is_empty() {
            let _ = write!(
                summary,
                " Left out: {}.",
                name_preview(&self.left_out, " | ")
            );
        }
        if !self.invalid.is_empty() {
            let _ = write!(
                summary,
                " {} ({}).",
                count_text(
                    self.invalid.len(),
                    "design file is not valid and was not attached",
                    "design files are not valid and were not attached"
                ),
                name_preview(&self.invalid, "; ")
            );
        }
        if !self.unread.is_empty() {
            summary.push_str(&unread_sentence(&self.unread));
        }
    }

    /// Writes the full lists of the pick from `origin` to the log.
    pub(in crate::gui::library::local::import) fn log(&self, origin: &Path) {
        let from = origin.display();
        if !self.failed.is_empty() {
            warn!("Import from {from}: failed: {:?}", self.failed);
        }
        let known = self.unchanged_ids();
        if !known.is_empty() {
            tracing::info!("Import from {from}: already in the library: {known:?}");
        }
        if !self.updated.is_empty() {
            tracing::info!("Import from {from}: replaced by file name: {:?}", self.updated);
        }
        if !self.renamed.is_empty() {
            tracing::info!(
                "Import from {from}: stored under another file name: {:?}",
                self.renamed
            );
        }
        if !self.left_out.is_empty() {
            tracing::info!("Import from {from}: schedules left out: {:?}", self.left_out);
        }
        if !self.invalid.is_empty() {
            warn!("Import from {from}: invalid design files: {:?}", self.invalid);
        }
        if !self.unread.is_empty() {
            warn!("Import from {from}: incomplete scan: {:?}", self.unread);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        SUMMARY_NAME_PREVIEW, already_there_sentence, cancelled_sentence, elsewhere_sentence,
        name_preview, waiting_sentence,
    };

    #[test]
    fn a_short_list_is_joined_in_full() {
        let names = vec!["a.asc".to_string(), "b.asc".to_string()];
        assert_eq!(name_preview(&names, ", "), "a.asc, b.asc");
    }

    #[test]
    fn a_long_list_is_capped_with_a_count_of_the_rest() {
        let names: Vec<String> = (0..300).map(|i| format!("f{i}.asc")).collect();
        let text = name_preview(&names, ", ");
        assert!(text.starts_with("f0.asc, f1.asc"));
        assert!(text.ends_with(&format!("and {} more", 300 - SUMMARY_NAME_PREVIEW)));
        assert_eq!(text.matches(".asc").count(), SUMMARY_NAME_PREVIEW);
    }

    #[test]
    fn the_known_designs_are_counted_in_words() {
        assert_eq!(already_there_sentence(0), None);
        assert_eq!(
            already_there_sentence(1).as_deref(),
            Some(" 1 design was already in the library.")
        );
        assert_eq!(
            already_there_sentence(497).as_deref(),
            Some(" 497 designs were already in the library.")
        );
    }

    #[test]
    fn the_cancelled_sentence_counts_in_words() {
        assert_eq!(cancelled_sentence(0), None);
        assert_eq!(
            cancelled_sentence(1).as_deref(),
            Some(" Cancelled: 1 file was not imported.")
        );
        assert_eq!(
            cancelled_sentence(380).as_deref(),
            Some(" Cancelled: 380 files were not imported.")
        );
    }

    #[test]
    fn the_waiting_sentence_counts_the_files() {
        assert_eq!(waiting_sentence(0), None);
        assert_eq!(
            waiting_sentence(1).as_deref(),
            Some(" 1 file waits for your answer.")
        );
        assert_eq!(
            waiting_sentence(3).as_deref(),
            Some(" 3 files wait for your answer.")
        );
    }

    #[test]
    fn the_summary_says_where_the_designs_are() {
        assert_eq!(
            elsewhere_sentence(true, 1),
            Some(" The designs are in the local library; the list shows another library.")
        );
        assert_eq!(elsewhere_sentence(true, 0), None);
        assert_eq!(elsewhere_sentence(false, 1), None);
    }
}
