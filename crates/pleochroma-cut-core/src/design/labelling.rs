//! Canonical facet and tier labelling according to international faceting standards.
//!
//! The PF-P-G-C tier labelling, which replaces the legacy 123-ABC system (digits for
//! pavilion, letters for crown):
//! - `PF`: Pavilion Foundation / Preform (`PF1`, `PF2`, ...); only a tier whose own name
//!   starts with "PF" or says "preform" or "foundation" gets one
//! - `P`: Pavilion (`P1`, `P2`, `P3`, ...)
//! - `G`: Girdle (`G1`, `G2`, ...)
//! - `C`: Crown (`C1`, `C2`, `C3`, ...)
//! - `T`: the flat table facet, a tier at `+0.0` degrees (shown as "Table" in names); a
//!   second one is `T2`, so no two tiers share a code
//! - `Culet`: the flat culet facet, a tier at `-0.0` degrees (`Culet`; a second one is `Culet2`)
//!
//! A tier is the table or the culet by its angle alone, as it is for the cutting order; a
//! facet that is only named "Table" or "Culet" is numbered like the others of its block.
//!
//! The tier table and picker show a single word or name ([`Design::shown_tier_name`]).
//! Sentences identifying a tier by position put the number first, as in `tier 5 (Girdle)`
//! or `tier 5 (G1)` ([`Design::flat_tier_in_sentence`]). Display codes never replace
//! the stored names used to resolve meets.
//!
//! # Numbered in cutting order
//!
//! The codes are numbered per letter in the order the tiers are CUT
//! ([`Design::cutting_order`](super::Design::cutting_order)), the way the fantasy-cut
//! template does: `P` and `G` count independently, even when they interleave (`P1`, `P2`,
//! `G1`, `G2`, `P3`), and a concave pavilion tier continues the `P` count while a concave
//! crown tier continues the `C` count. [`compute_tier_labels`] numbers a plain tier list;
//! [`Design::tier_codes`] also returns the concave tiers' codes. Concave tiers come after
//! every flat tier of their section, so the flat codes do not depend on them.

use super::{
    ConcaveTier, ConstraintTier, Design, TierRef,
    cutting_order::{flat_cutting_order, meet_inputs},
    is_horizontal_angle,
};
use pleochroma::geometry::meet_solver::{Block, classify_blocks};

/// Canonical tier labelling information for display and diagram annotation.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TierLabelInfo {
    /// Canonical short code for diagrams, index-wheel references, and compact displays
    /// (e.g. "PF1", "P1", "G1", "C1", "T", "Culet").
    pub code: String,
    /// Canonical display name for cutting sheets and tables (e.g. "P1", "C1", or
    /// "P1 (Pavilion Main)" / "Table" if the tier has a distinct descriptive name).
    pub display_name: String,
}

/// The codes of every tier of a design, flat and concave, in the tiers' stored order.
///
/// Built by [`Design::tier_codes`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DesignTierCodes {
    /// One entry per [`Design::tiers`] tier, as [`compute_tier_labels`] gives them.
    pub flat: Vec<TierLabelInfo>,
    /// One entry per [`Design::concave_tiers`] tier. A pavilion-side tier continues the
    /// `P` count after the flat pavilion tiers, a crown-side one the `C` count.
    pub concave: Vec<TierLabelInfo>,
}

/// Whether `name` represents a legacy 123-ABC facet label (e.g. "1", "2", "A", "B", "G", "T").
#[must_use]
pub fn is_legacy_123_abc(name: &str) -> bool {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return false;
    }
    // Pure digits e.g. "1", "2", "12"
    if trimmed.chars().all(|c| c.is_ascii_digit()) {
        return true;
    }
    // Digits with single trailing letter e.g. "1A", "2B"
    if let Some(last) = trimmed.chars().next_back()
        && last.is_ascii_alphabetic()
    {
        let prefix = &trimmed[..trimmed.len() - last.len_utf8()];
        if !prefix.is_empty() && prefix.chars().all(|c| c.is_ascii_digit()) {
            return true;
        }
    }
    // Single letter e.g. "A", "B", "G", "T"
    trimmed.len() == 1
        && trimmed
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic())
}

/// Whether `name` indicates a pavilion-side facet (e.g. starts with "PF", "P", or "pavilion").
#[must_use]
pub fn name_indicates_pavilion(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    if lower.starts_with("pf") || lower.starts_with("pavilion") {
        return true;
    }
    if let Some(rest) = lower.strip_prefix('p') {
        return rest.is_empty()
            || rest.starts_with(|c: char| c.is_ascii_digit() || c == '_' || c == '-');
    }
    false
}

/// How many tiers of each letter have been numbered so far.
#[derive(Debug, Clone, Copy, Default)]
struct LetterCounts {
    pf: usize,
    p: usize,
    g: usize,
    c: usize,
    table: usize,
    culet: usize,
}

/// Whether `name` starts with `code` (ASCII case-insensitively) and goes on with something
/// that is not a letter or a digit, so it already shows the code: `P1 Main` and `P1-Main`
/// do for the code `P1`, `P10` does not.
fn names_the_code(name: &str, code: &str) -> bool {
    name.len() > code.len()
        && name.is_char_boundary(code.len())
        && name[..code.len()].eq_ignore_ascii_case(code)
        && !name[code.len()..].starts_with(char::is_alphanumeric)
}

/// What a tier is shown as next to its `code`.
///
/// The code alone when the tier is unnamed, has an old-style name or is named like its code,
/// the name when it already starts with the code ([`names_the_code`]), else
/// `"<code> (<name>)"`.
#[must_use]
pub fn display_name_for(code: &str, name: &str) -> String {
    if name.is_empty() || is_legacy_123_abc(name) || name.eq_ignore_ascii_case(code) {
        code.to_string()
    } else if names_the_code(name, code) {
        name.to_string()
    } else {
        format!("{code} ({name})")
    }
}

/// The label of the table or culet that is the `ordinal`th of its kind (counted from 1): the
/// first has `code` and `display` as they are, a later one has its number after both, so no
/// two tiers share a code (`T`, `T2`; `Culet`, `Culet2`).
fn flat_end_label(code: &str, display: &str, ordinal: usize) -> TierLabelInfo {
    if ordinal <= 1 {
        TierLabelInfo {
            code: code.to_string(),
            display_name: display.to_string(),
        }
    } else {
        TierLabelInfo {
            code: format!("{code}{ordinal}"),
            display_name: format!("{display} {ordinal}"),
        }
    }
}

/// The label of one flat tier of block `block`, advancing `counts` for its letter.
///
/// A tier is the table or the culet by its angle alone, the way the cutting order reads it
/// ([`super::cutting_order::flat_cutting_sections`]): a horizontal tier ([`is_horizontal_angle`])
/// is the table at `+0.0` and the culet at `-0.0`. A tier that is merely named `table` or
/// `culet` is numbered like any other facet of its block.
fn label_of(tier: &ConstraintTier, block: Block, counts: &mut LetterCounts) -> TierLabelInfo {
    let name_trimmed = tier.name.trim();

    if is_horizontal_angle(tier.angle_deg) {
        return if tier.angle_deg.is_sign_negative() {
            counts.culet += 1;
            flat_end_label("Culet", "Culet", counts.culet)
        } else {
            counts.table += 1;
            flat_end_label("T", "Table", counts.table)
        };
    }

    let code = match block {
        Block::Pavilion => {
            let upper = name_trimmed.to_ascii_uppercase();
            let lower = name_trimmed.to_ascii_lowercase();
            let is_pf = upper.starts_with("PF")
                || lower.contains("preform")
                || lower.contains("foundation");
            if is_pf {
                counts.pf += 1;
                format!("PF{}", counts.pf)
            } else {
                counts.p += 1;
                format!("P{}", counts.p)
            }
        }
        Block::Girdle => {
            counts.g += 1;
            format!("G{}", counts.g)
        }
        Block::Crown => {
            counts.c += 1;
            format!("C{}", counts.c)
        }
    };

    TierLabelInfo {
        display_name: display_name_for(&code, name_trimmed),
        code,
    }
}

/// The labels of `tiers`, numbering them in the order `cut_order` lists their indices, and
/// the letter counts that leaves for a caller that goes on to number concave tiers.
fn label_flat_tiers(
    tiers: &[ConstraintTier],
    cut_order: impl IntoIterator<Item = usize>,
) -> (Vec<TierLabelInfo>, LetterCounts) {
    let blocks = classify_blocks(&meet_inputs(tiers));
    let mut labels = vec![TierLabelInfo::default(); tiers.len()];
    let mut counts = LetterCounts::default();
    for index in cut_order {
        let block = blocks.get(index).copied().unwrap_or(Block::Crown);
        labels[index] = label_of(&tiers[index], block, &mut counts);
    }
    (labels, counts)
}

/// Computes canonical PF-P-G-C labels for all tiers in `tiers`, numbered per letter in the
/// order the tiers are cut ([`flat_cutting_order`]), one entry per tier in stored order.
///
/// Takes a plain tier list, with no concave tiers. For a design that has them, whose codes
/// continue the count, use [`Design::tier_codes`].
#[must_use]
pub fn compute_tier_labels(tiers: &[ConstraintTier]) -> Vec<TierLabelInfo> {
    label_flat_tiers(tiers, flat_cutting_order(tiers)).0
}

/// Whether a flat tier uses its code in the Name column.
#[must_use]
pub fn shows_code(tier: &ConstraintTier) -> bool {
    tier.name.trim().is_empty() || is_legacy_123_abc(&tier.name)
}

/// A one-based tier number and its shown name. Only a missing tier lacks a name.
#[must_use]
pub fn tier_in_sentence(number: usize, shown: &str) -> String {
    if shown.is_empty() {
        format!("tier {number}")
    } else {
        format!("tier {number} ({shown})")
    }
}

impl Design {
    /// Borrow the flat tier's display name, if the tier and any required code are available.
    #[must_use]
    pub fn flat_name_with<'a>(
        &'a self,
        labels: &'a [TierLabelInfo],
        index: usize,
    ) -> Option<&'a str> {
        let tier = self.tiers.get(index)?;
        if shows_code(tier) {
            Some(&labels.get(index)?.code)
        } else {
            Some(&tier.name)
        }
    }

    /// The Name column with precomputed flat codes. Preserve an ordinary name verbatim.
    /// A missing tier or missing required code falls back to its one-based position.
    #[must_use]
    pub fn shown_tier_name_in(&self, labels: &[TierLabelInfo], index: usize) -> String {
        self.flat_name_with(labels, index).map_or_else(
            || tier_in_sentence(index.saturating_add(1), ""),
            str::to_owned,
        )
    }

    /// The Name column of one flat tier. Use [`Self::shown_tier_names`] for a list.
    #[must_use]
    pub fn shown_tier_name(&self, index: usize) -> String {
        self.shown_tier_name_in(&compute_tier_labels(&self.tiers), index)
    }

    /// The Name column in stored order, with codes computed once.
    #[must_use]
    pub fn shown_tier_names(&self) -> Vec<String> {
        let labels = compute_tier_labels(&self.tiers);
        (0..self.tiers.len())
            .map(|index| self.shown_tier_name_in(&labels, index))
            .collect()
    }

    /// A numbered flat tier in a sentence using an existing list of flat codes.
    #[must_use]
    pub fn flat_tier_in_sentence_with(&self, labels: &[TierLabelInfo], index: usize) -> String {
        let shown = self.flat_name_with(labels, index).unwrap_or_default();
        tier_in_sentence(index.saturating_add(1), shown)
    }

    /// A numbered flat tier, or just `tier N` if the design lacks the position.
    #[must_use]
    pub fn flat_tier_in_sentence(&self, index: usize) -> String {
        self.flat_tier_in_sentence_with(&compute_tier_labels(&self.tiers), index)
    }

    /// The code of every tier, flat and concave: the flat tiers as [`compute_tier_labels`]
    /// numbers them, then each concave tier continuing its letter (`P` for a pavilion-side
    /// tier, `C` for a crown-side one) in [`Self::cutting_order`].
    ///
    /// A flat code never depends on the concave tiers, because every concave tier is cut
    /// after all flat tiers of its section.
    #[must_use]
    pub fn tier_codes(&self) -> DesignTierCodes {
        let order = self.cutting_order();
        let flat_order = order.iter().filter_map(|tier| match tier {
            TierRef::Flat(index) => Some(*index),
            TierRef::Concave(_) => None,
        });
        let (flat, mut counts) = label_flat_tiers(&self.tiers, flat_order);
        let mut concave = vec![TierLabelInfo::default(); self.concave_tiers.len()];
        for tier in &order {
            let TierRef::Concave(index) = tier else {
                continue;
            };
            let concave_tier: &ConcaveTier = &self.concave_tiers[*index];
            let code = if concave_tier.is_crown_side() {
                counts.c += 1;
                format!("C{}", counts.c)
            } else {
                counts.p += 1;
                format!("P{}", counts.p)
            };
            concave[*index] = TierLabelInfo {
                display_name: display_name_for(&code, concave_tier.name.trim()),
                code,
            };
        }
        DesignTierCodes { flat, concave }
    }
}

#[cfg(test)]
mod tests;
