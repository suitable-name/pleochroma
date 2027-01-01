//! The provenance stamp a saved or exported `.asc` carries in its footnotes.
//!
//! The first line is the original `Pleochroma-Source-Entry-Id: <id>` footnote, unchanged, so
//! every reader of the old format keeps working. Two further footnotes are additive:
//! `Pleochroma-Source-Catalogue: <id>` names the catalogue the row lives in, and
//! `Pleochroma-Source-Design: <uuid>` the stable design identity
//! ([`crate::model::design_key::catalogue_design_uuid`]) of that row. A file with only the
//! entry id is an older stamp: it parses, and its [`SourceStamp::verdict`] is
//! [`StampVerdict::Unverified`], never a match.

use super::{
    SOURCE_ENTRY_FOOTNOTE_PREFIX, format_source_entry_footnote, parse_source_entry_footnote,
};

/// The footnote prefix naming the catalogue the source row lives in.
pub const SOURCE_CATALOGUE_FOOTNOTE_PREFIX: &str = "Pleochroma-Source-Catalogue: ";
/// The footnote prefix holding the source row's stable design identity.
pub const SOURCE_DESIGN_FOOTNOTE_PREFIX: &str = "Pleochroma-Source-Design: ";

/// What a file's footnotes say about the row it was derived from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceStamp {
    /// The `diagram_entries.id` of the source row.
    pub entry_id: i64,
    /// The catalogue the row lived in; `None` on an older stamp.
    pub catalogue_id: Option<String>,
    /// The row's stable design identity; `None` on an older stamp.
    pub design_uuid: Option<String>,
}

/// What a stamp proves about a candidate row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StampVerdict {
    /// Catalogue and design identity both agree with the candidate row.
    Verified,
    /// An older stamp (no identity) cannot be checked; the entry id alone is a claim.
    Unverified,
    /// The stamp names another catalogue or another design than the candidate row.
    Mismatch,
}

impl SourceStamp {
    /// Checks the stamp against the identity of the row it points at in this catalogue.
    #[must_use]
    pub fn verdict(&self, catalogue_id: &str, design_uuid: &str) -> StampVerdict {
        match (&self.catalogue_id, &self.design_uuid) {
            (Some(catalogue), Some(design)) => {
                if catalogue == catalogue_id && design == design_uuid {
                    StampVerdict::Verified
                } else {
                    StampVerdict::Mismatch
                }
            }
            (Some(catalogue), None) if catalogue != catalogue_id => StampVerdict::Mismatch,
            (None, Some(design)) if design != design_uuid => StampVerdict::Mismatch,
            _ => StampVerdict::Unverified,
        }
    }
}

/// The footnote lines of a stamp: the old entry-id line first, then the identity lines.
#[must_use]
pub fn format_source_stamp(stamp: &SourceStamp) -> Vec<String> {
    let mut lines = vec![format_source_entry_footnote(stamp.entry_id)];
    if let Some(catalogue) = &stamp.catalogue_id {
        lines.push(format!("{SOURCE_CATALOGUE_FOOTNOTE_PREFIX}{catalogue}"));
    }
    if let Some(design) = &stamp.design_uuid {
        lines.push(format!("{SOURCE_DESIGN_FOOTNOTE_PREFIX}{design}"));
    }
    lines
}

/// Reads a stamp from `footnotes`. `None` when there is no readable entry-id footnote.
#[must_use]
pub fn parse_source_stamp(footnotes: &[String]) -> Option<SourceStamp> {
    let entry_id = parse_source_entry_footnote(footnotes)?;
    let find = |prefix: &str| {
        footnotes
            .iter()
            .find_map(|f| f.strip_prefix(prefix))
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
    };
    Some(SourceStamp {
        entry_id,
        catalogue_id: find(SOURCE_CATALOGUE_FOOTNOTE_PREFIX),
        design_uuid: find(SOURCE_DESIGN_FOOTNOTE_PREFIX),
    })
}

/// Whether `footnote` is any line of the provenance stamp, so a re-stamp can replace them all.
#[must_use]
pub fn is_source_stamp_footnote(footnote: &str) -> bool {
    [
        SOURCE_ENTRY_FOOTNOTE_PREFIX,
        SOURCE_CATALOGUE_FOOTNOTE_PREFIX,
        SOURCE_DESIGN_FOOTNOTE_PREFIX,
    ]
    .iter()
    .any(|prefix| footnote.starts_with(prefix))
}

#[cfg(test)]
mod tests;
