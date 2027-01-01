//! The glossary of the embedded manual: Appendix A, read as a list of terms.
//!
//! Reading the appendix as terms, their names, the lookup and the filtering are
//! `pleochroma_editor::help::glossary`, shared with the browser. This module keeps the
//! desktop's part: which embedded chapter is the glossary, and the list built from it once,
//! off the UI thread when the warm-up gets there first. The dialog behind Help > Glossary
//! lists and filters it.

use super::{
    build_once::BuildOnce,
    manual::{self, ManualChapter},
    topics,
};
use pleochroma_editor::help::glossary::{GlossaryEntry, parse_glossary};

/// The entries of the glossary chapter among `chapters`, in the appendix's order; empty when
/// none of them is the glossary.
pub(super) fn entries_of(chapters: &[ManualChapter]) -> Vec<GlossaryEntry> {
    chapters
        .iter()
        .find(|chapter| chapter.stem == topics::GLOSSARY)
        .map_or_default(|chapter| parse_glossary(&chapter.parsed))
}

/// The glossary of the embedded manual, in the appendix's order.
#[must_use]
pub fn entries() -> &'static [GlossaryEntry] {
    ENTRIES.get_or_build(|| entries_of(manual::chapters()))
}

static ENTRIES: BuildOnce<Vec<GlossaryEntry>> = BuildOnce::new();

/// The glossary when it is built already; never builds it.
#[must_use]
pub fn entries_if_built() -> Option<&'static [GlossaryEntry]> {
    ENTRIES.get().map(Vec::as_slice)
}

/// Whether [`entries`] returns at once.
#[must_use]
pub fn is_built() -> bool {
    ENTRIES.get().is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_editor::help::{
        glossary::{filter, lookup_in},
        markdown::BlockKind,
    };

    /// No entry of the appendix is dropped by the reader of the dialog.
    #[test]
    fn every_entry_of_the_appendix_is_a_term_of_the_dialog() {
        let appendix = manual::chapters()
            .iter()
            .find(|chapter| chapter.stem == topics::GLOSSARY)
            .expect("the glossary chapter is embedded");
        let written: Vec<&str> = appendix
            .parsed
            .blocks
            .iter()
            .filter(|block| block.kind == BlockKind::Paragraph && block.indent == 0)
            .filter(|block| !block.text.starts_with("**A note on"))
            .filter_map(|block| block.text.strip_prefix("**")?.split_once("**"))
            .map(|(term, _)| term.trim())
            .collect();
        let read: Vec<&str> = entries().iter().map(|entry| entry.term.as_str()).collect();
        let dropped: Vec<&str> = written
            .iter()
            .copied()
            .filter(|term| !read.contains(term))
            .collect();
        assert_eq!(written, read, "paragraphs that are no entry: {dropped:?}");
        assert!(read.len() > 100, "{} entries", read.len());
    }

    /// The Design Paths entry answers to its short and its long name and to the search.
    #[test]
    fn design_paths_is_found_by_its_short_name() {
        for name in ["Paths", "design paths", "Design Paths (Paths)"] {
            assert_eq!(
                lookup_in(entries(), name).map(|entry| entry.term.as_str()),
                Some("Design Paths (Paths)"),
                "{name}"
            );
        }
        assert_eq!(
            filter(entries(), "paths")
                .first()
                .map(|entry| entry.term.as_str()),
            Some("Design Paths (Paths)")
        );
    }

    #[test]
    fn the_glossary_has_no_entry_for_a_retired_name() {
        let entries = entries();
        assert_eq!(lookup_in(entries, "Snapshot"), None);
        let baseline = lookup_in(entries, "Baseline").expect("the Baseline entry");
        for claim in [
            "**Set as Baseline** in the command bar's **Baseline** menu (Advanced interface)",
            "**Compare...**",
        ] {
            assert!(baseline.text.contains(claim), "{claim}: {}", baseline.text);
        }
        assert!(
            !baseline.text.contains(concat!("Set ", "Baseline")),
            "{}",
            baseline.text
        );
        let renames: Vec<&str> = entries
            .iter()
            .filter(|entry| entry.plain.contains("Former name"))
            .map(|entry| entry.term.as_str())
            .collect();
        assert_eq!(renames, [] as [&str; 0]);
    }

    /// The words of `term` in lower case, with every mark between them read as one space.
    fn sort_key(term: &str) -> String {
        term.to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
    }

    #[test]
    fn the_terms_of_the_glossary_are_in_alphabetical_order() {
        let keys: Vec<(String, &str)> = entries()
            .iter()
            .map(|entry| (sort_key(&entry.term), entry.term.as_str()))
            .collect();
        assert!(keys.len() > 100, "{} entries", keys.len());
        let misplaced: Vec<String> = keys
            .iter()
            .zip(keys.iter().skip(1))
            .filter(|(earlier, later)| later.0 <= earlier.0)
            .map(|(earlier, later)| format!("{} must not follow {}", later.1, earlier.1))
            .collect();
        assert_eq!(misplaced, [] as [String; 0]);
    }

    #[test]
    fn the_sort_key_reads_a_term_word_by_word() {
        for (term, key) in [
            ("B\u{2013}G dispersion", "b g dispersion"),
            ("Viewer's reflection", "viewer s reflection"),
            ("Preview As...", "preview as"),
            (
                "TIS (total integrated scatter)",
                "tis total integrated scatter",
            ),
            ("Detach / Reattach", "detach reattach"),
            ("", ""),
        ] {
            assert_eq!(sort_key(term), key, "{term}");
        }
        assert!(sort_key("Face-up tone") < sort_key("Facet"));
        assert!(sort_key("B\u{2013}G dispersion") < sort_key("Backdrop"));
        assert!(sort_key("Center Point") < sort_key("Centerpoint"));
    }

    #[test]
    fn the_real_glossary_has_the_known_terms() {
        let entries = entries();
        assert!(entries.len() > 20, "{} entries", entries.len());
        for term in [
            "Anchor",
            "Tier",
            "Mast",
            "Yield",
            "Culet",
            "Refractive index (RI)",
        ] {
            assert!(
                entries.iter().any(|entry| entry.term == term),
                "{term} is missing from the glossary"
            );
        }
        assert!(lookup_in(entries, "RI").is_some());
        assert!(lookup_in(entries, "masts").is_some());
        // The two introductory notes are not terms.
        assert!(!entries.iter().any(|entry| entry.term.starts_with("A note")));
    }
}
