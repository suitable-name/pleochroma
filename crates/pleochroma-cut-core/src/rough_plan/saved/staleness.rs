//! Staleness of the designs a saved plan uses.
//!
//! For every stored design: still in the library with the same shape (unchanged), in
//! the library with another shape (changed), gone (deleted), or gone but found again
//! under its title with the same shape (matched by title, which is how an imported file
//! finds the designs of another library).
//!
//! Entry ids are only trustworthy inside the library that wrote them. A plan records its
//! library's stamp. With a foreign or missing stamp, a unique title and shape match can
//! supply a local design. The original source ID remains the key for saved layouts and rules.
//!
//! "Same shape" is the ratio fingerprint and, when the plan recorded one, the absolute
//! width: a design drawn twice as large has the same ratios but cuts different stones.
//!
//! The library is read through [`LibraryView`], so the desktop queries its database and the
//! browser its own store; nothing here touches either.

use super::{
    dto::{DesignShape, SavedDesignDto},
    format::design_shape,
};
use pleochroma_vault::model::solid_extents::{SOLID_EXTENTS_VERSION, StoredSolidExtents};
use std::collections::{BTreeMap, BTreeSet};
use tracing::warn;

/// How far two fingerprint components (or two widths) may differ, relative to the larger.
const FINGERPRINT_TOLERANCE: f64 = 1e-6;

/// Most design names a warning lists before it says "and N more".
const LISTED_NAMES: usize = 5;

/// Whether a design of a loaded plan still is what the plan was saved with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DesignStatus {
    /// The design is in the library and unchanged.
    Unchanged,
    /// The design is in the library but its geometry changed since the plan was saved.
    Changed,
    /// The design is no longer in the library.
    Deleted,
    /// The saved entry is gone, but a design with the same title was found.
    MatchedByTitle {
        /// The entry the title resolved to.
        resolved_entry_id: i64,
    },
}

/// What the check found.
pub struct Staleness {
    /// The status of every stored design, keyed by the entry id stored in the plan.
    pub statuses: BTreeMap<i64, DesignStatus>,
    /// Things that did not stop the check but made an answer less certain: a title
    /// search that failed (each design concerned is reported as deleted), designs the
    /// library has not measured (their shape could not be compared), designs measured by
    /// another version of the measuring rule.
    pub warnings: Vec<String>,
}

/// What the check reads from the library. Every method is one query; the implementation
/// for the shared database handle locks it per call, so a long check never holds the
/// library.
pub trait LibraryView {
    /// The title of each design of `ids` that exists (ignored designs included).
    ///
    /// # Errors
    ///
    /// Returns the database's message.
    fn titles_of(&self, ids: &[i64]) -> Result<BTreeMap<i64, String>, String>;

    /// The current cached extents row of each of `ids` that has one.
    ///
    /// # Errors
    ///
    /// Returns the database's message.
    fn extents_of(&self, ids: &[i64]) -> Result<BTreeMap<i64, StoredSolidExtents>, String>;

    /// The designs titled like each of `titles` (outer spaces and ASCII case ignored,
    /// ignored designs included), keyed by the trimmed lowercase title.
    ///
    /// # Errors
    ///
    /// Returns the database's message.
    fn ids_titled(&self, titles: &[String]) -> Result<BTreeMap<String, Vec<i64>>, String>;

    /// This library's identity stamp, if it has one or can make one.
    fn stamp(&self) -> Option<u32>;
}

/// A current design that shares a stored design's title.
struct TitleCandidate {
    entry_id: i64,
    shape: DesignShape,
}

/// The designs the library holds under one title that have usable cached extents, in id
/// order (a namesake that was never measured cannot be told from the stored design).
struct Namesakes {
    candidates: Vec<TitleCandidate>,
}

/// Whether a fingerprint is the "unknown" all-zero one.
fn is_unknown(fingerprint: [f64; 3]) -> bool {
    fingerprint
        .iter()
        .all(|component| component.abs() < f64::MIN_POSITIVE)
}

/// Whether `a` and `b` agree within [`FINGERPRINT_TOLERANCE`] of the larger.
fn close(a: f64, b: f64) -> bool {
    (a - b).abs() / a.abs().max(b.abs()).max(1e-12) <= FINGERPRINT_TOLERANCE
}

/// Whether two fingerprints agree within [`FINGERPRINT_TOLERANCE`] on every component.
#[must_use]
pub fn fingerprints_match(a: [f64; 3], b: [f64; 3]) -> bool {
    a.iter().zip(b).all(|(&left, right)| close(left, right))
}

/// Whether two shapes agree: the ratios, and the width when both know it (a shape from an
/// older file has no width, which leaves the size out of the comparison).
#[must_use]
pub fn shapes_match(saved: &DesignShape, current: &DesignShape) -> bool {
    fingerprints_match(saved.fingerprint, current.fingerprint)
        && match (saved.width_caliper, current.width_caliper) {
            (Some(left), Some(right)) => close(left, right),
            _ => true,
        }
}

/// Whether the saved figures came from the measuring rule the library uses now. Version 0, which
/// the file does not name, counts as the current rule. Figures of another rule may differ without
/// the design having changed, so they are not compared and count as unchanged.
const fn comparable(saved: &DesignShape) -> bool {
    saved.extents_version == 0 || saved.extents_version == SOLID_EXTENTS_VERSION
}

/// Whether the saved shape can tell a changed design from an unchanged one.
fn usable(saved: &DesignShape) -> bool {
    comparable(saved) && !is_unknown(saved.fingerprint)
}

/// The status of a design that is still in the library and is the stored one.
///
/// `current` is its shape from the extents cache. A design without cached extents (never
/// measured, or measured as unusable) cannot be compared; it counts as unchanged. So does
/// a stored fingerprint of all zeros, which the save writes when the design had no
/// extents then, and a stored shape of another measuring rule version.
#[must_use]
pub fn status_for_existing(saved: &DesignShape, current: Option<&DesignShape>) -> DesignStatus {
    match current {
        Some(current) if usable(saved) && !shapes_match(saved, current) => DesignStatus::Changed,
        _ => DesignStatus::Unchanged,
    }
}

/// The ids of the candidates whose shape matches the stored one. Empty when the stored shape
/// cannot confirm a match.
fn matching_ids(candidates: &[TitleCandidate], saved: &DesignShape) -> Vec<i64> {
    if !usable(saved) {
        return Vec::new();
    }
    candidates
        .iter()
        .filter(|candidate| shapes_match(saved, &candidate.shape))
        .map(|candidate| candidate.entry_id)
        .collect()
}

/// The one candidate whose shape matches the stored one, if there is exactly one.
#[cfg(test)]
fn unique_match(candidates: &[TitleCandidate], saved: &DesignShape) -> Option<i64> {
    match matching_ids(candidates, saved).as_slice() {
        [only] => Some(*only),
        _ => None,
    }
}

/// The key a title is looked up under: outer spaces and ASCII case ignored.
fn title_key(title: &str) -> String {
    title.trim().to_ascii_lowercase()
}

/// An existing ID is authoritative only in the library that supplied it.
const fn trusted_id(local_title: Option<&String>, same_library: bool) -> bool {
    local_title.is_some() && same_library
}

/// Resolve through one and only one namesake with comparable, matching geometry.
fn status_by_title(design: &SavedDesignDto, found: Option<&Namesakes>) -> DesignStatus {
    let candidates = found.map_or(&[][..], |found| found.candidates.as_slice());
    match matching_ids(candidates, &design.shape()).as_slice() {
        [resolved_entry_id] => DesignStatus::MatchedByTitle {
            resolved_entry_id: *resolved_entry_id,
        },
        _ => DesignStatus::Deleted,
    }
}

/// What the check could not settle, for the warnings.
#[derive(Default)]
struct Notes {
    /// Titles of the designs whose shape could not be compared for want of a measurement.
    unverified: Vec<String>,
    /// Titles of the designs saved under another measuring rule version.
    incomparable: Vec<String>,
    /// The line for a failed title search.
    search: Option<String>,
}

/// The names of `titles` for a warning: quoted, at most [`LISTED_NAMES`] of them.
fn name_list(titles: &[String]) -> String {
    let shown: Vec<String> = titles
        .iter()
        .take(LISTED_NAMES)
        .map(|title| format!("\"{title}\""))
        .collect();
    match titles.len().saturating_sub(LISTED_NAMES) {
        0 => shown.join(", "),
        more => format!("{} and {more} more", shown.join(", ")),
    }
}

impl Notes {
    /// The warning lines, in a fixed order.
    fn into_warnings(self) -> Vec<String> {
        let mut lines = Vec::new();
        lines.extend(self.search);
        if !self.unverified.is_empty() {
            let (count, names) = (self.unverified.len(), name_list(&self.unverified));
            lines.push(if count == 1 {
                format!(
                    "The design {names} has not been re-measured in this library, so its shape could not be checked against the saved plan. Running the plan re-measures it."
                )
            } else {
                format!(
                    "{count} designs have not been re-measured in this library, so their shapes could not be checked against the saved plan: {names}. Running the plan re-measures them."
                )
            });
        }
        if !self.incomparable.is_empty() {
            lines.push(format!(
                "The plan measured {} with an earlier version of the measuring rule (designs with concave tiers used to be measured on their flat outline, and now are on their carved one), so {} could not be compared with the library now. The saved placements stay valid; plan again to use the carved outline.",
                name_list(&self.incomparable),
                if self.incomparable.len() == 1 { "it" } else { "they" }
            ));
        }
        lines
    }
}

/// The status of a design whose id is trusted.
fn status_by_id(
    design: &SavedDesignDto,
    current: Option<&DesignShape>,
    notes: &mut Notes,
) -> DesignStatus {
    let saved = design.shape();
    if current.is_none() {
        notes.unverified.push(design.title.clone());
    } else if !comparable(&saved) && !is_unknown(saved.fingerprint) {
        notes.incomparable.push(design.title.clone());
    }
    status_for_existing(&saved, current)
}

/// Looks up the designs titled like the designs the title decides about, with their
/// cached extents (two queries however many designs there are). `None` when there is
/// nothing to look up or the search failed (a line for `notes` then says so).
fn find_namesakes(
    library: &impl LibraryView,
    wanted: &[&SavedDesignDto],
    notes: &mut Notes,
) -> Option<BTreeMap<String, Namesakes>> {
    if wanted.is_empty() {
        return None;
    }
    let titles: Vec<String> = wanted
        .iter()
        .map(|design| title_key(&design.title))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let searched = library.ids_titled(&titles).and_then(|by_title| {
        let ids: Vec<i64> = by_title.values().flatten().copied().collect();
        library.extents_of(&ids).map(|stored| (by_title, stored))
    });
    let (by_title, stored) = match searched {
        Ok(found) => found,
        Err(error) => {
            warn!("Rough planner: title search for saved designs failed: {error}");
            notes.search = Some(format!(
                "Could not search the library for the titles of {} design{}: {error}",
                wanted.len(),
                if wanted.len() == 1 { "" } else { "s" }
            ));
            return None;
        }
    };
    let namesakes = by_title
        .into_iter()
        .map(|(title, ids)| {
            let candidates = ids
                .iter()
                .filter_map(|&entry_id| {
                    let extents = stored.get(&entry_id)?.extents?;
                    Some(TitleCandidate {
                        entry_id,
                        shape: design_shape(&extents),
                    })
                })
                .collect();
            (title, Namesakes { candidates })
        })
        .collect();
    Some(namesakes)
}

/// Checks every stored design against the library.
///
/// `plan_library` is the stamp the plan recorded for its library; when it equals the
/// library's own, every existing ID identifies the stored design. Otherwise the title and
/// a comparable shape must resolve uniquely. The library is queried in batches.
///
/// # Errors
///
/// Returns a message when the library cannot be read at all (the titles or the extents
/// cache); a failed title search only adds a warning.
pub fn resolve_designs(
    library: &impl LibraryView,
    designs: &[SavedDesignDto],
    plan_library: Option<u32>,
) -> Result<Staleness, String> {
    let ids: Vec<i64> = designs.iter().map(|design| design.entry_id).collect();
    let titles = library
        .titles_of(&ids)
        .map_err(|e| format!("Could not read the library: {e}"))?;
    let present: Vec<i64> = titles.keys().copied().collect();
    let stored = library
        .extents_of(&present)
        .map_err(|e| format!("Could not read the design measurements: {e}"))?;
    let same_library = plan_library.is_some() && plan_library == library.stamp();
    let trusted: Vec<bool> = designs
        .iter()
        .map(|design| trusted_id(titles.get(&design.entry_id), same_library))
        .collect();

    let mut notes = Notes::default();
    let by_title: Vec<&SavedDesignDto> = designs
        .iter()
        .zip(&trusted)
        .filter_map(|(design, &trusted)| (!trusted).then_some(design))
        .collect();
    let namesakes = find_namesakes(library, &by_title, &mut notes);

    let mut statuses = BTreeMap::new();
    for (design, trusted) in designs.iter().zip(trusted) {
        let status = if trusted {
            let current = stored
                .get(&design.entry_id)
                .and_then(|row| row.extents)
                .map(|extents| design_shape(&extents));
            status_by_id(design, current.as_ref(), &mut notes)
        } else {
            status_by_title(
                design,
                namesakes
                    .as_ref()
                    .and_then(|found| found.get(&title_key(&design.title))),
            )
        };
        statuses.insert(design.entry_id, status);
    }
    Ok(Staleness {
        statuses,
        warnings: notes.into_warnings(),
    })
}

#[cfg(test)]
mod tests;
