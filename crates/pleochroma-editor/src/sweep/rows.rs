//! The small helpers behind one row or cell of an angle sweep: writing the swept angles
//! (with their relations), counting the facets that vanish or come out very small (and
//! noting a concave tool that misses the stone or sits inside it), and noting a lost
//! girdle band on a row or a cell.

use super::{RowMetrics, Sweep2dCell, SweepRow};
use pleochroma_cut_core::{Design, ManufacturabilityWarning};

/// Stage the driver changes together so a follower sees the full pair. Restore
/// both drivers on refusal before the caller can reuse the scratch design.
pub(super) fn set_angles(scratch: &mut Design, angles: &[(usize, f64)]) -> Result<(), String> {
    let old: Vec<Option<f64>> = angles
        .iter()
        .map(|&(index, _)| scratch.tiers.get(index).map(|tier| tier.angle_deg))
        .collect();
    for &(index, angle) in angles {
        if let Some(tier) = scratch.tiers.get_mut(index) {
            tier.angle_deg = angle;
        }
    }
    let updates = crate::session::checked_relations(scratch).map_err(|error| {
        for (&(index, _), previous) in angles.iter().zip(old) {
            if let Some(angle) = previous {
                scratch.tiers[index].angle_deg = angle;
            }
        }
        crate::session::relation_message(&error)
    })?;
    for (index, angle) in updates {
        scratch.tiers[index].angle_deg = angle;
    }
    Ok(())
}

/// Counts the problem facets of a row: vanishing and undersized facets, the sum of
/// [`ManufacturabilityWarning::problem_facets`]. A vanishing finding covers all of a
/// tier's cut-away facets, so it counts `vanished` facets, not one. The notes say what to
/// watch: the vanishing and tiny facets, a concave tool that misses the stone and one
/// that sits wholly inside it, each concave remark once however many placements it
/// covers. `place` names where the figures were taken ("at this angle" or "at this pair
/// of angles").
pub(super) fn count_warnings(
    warnings: &[ManufacturabilityWarning],
    place: &str,
    notes: &mut Vec<String>,
) -> usize {
    let vanishing: usize = warnings
        .iter()
        .filter(|warning| matches!(warning, ManufacturabilityWarning::VanishingFacet { .. }))
        .map(ManufacturabilityWarning::problem_facets)
        .sum();
    let undersized = warnings
        .iter()
        .filter(|warning| matches!(warning, ManufacturabilityWarning::UndersizedFacet { .. }))
        .count();
    if vanishing > 0 {
        notes.push(format!(
            "{vanishing} facet{} vanish{}.",
            if vanishing == 1 { "" } else { "s" },
            if vanishing == 1 { "es" } else { "" }
        ));
    }
    if undersized > 0 {
        notes.push(format!(
            "{undersized} facet{} very small.",
            if undersized == 1 { " is" } else { "s are" }
        ));
    }
    if warnings
        .iter()
        .any(|warning| matches!(warning, ManufacturabilityWarning::ToolMissesStone { .. }))
    {
        notes.push(format!("A concave tool misses the stone {place}."));
    }
    if warnings
        .iter()
        .any(|warning| matches!(warning, ManufacturabilityWarning::ToolEnclosed { .. }))
    {
        notes.push(format!("A concave tool sits inside the stone {place}."));
    }
    warnings
        .iter()
        .map(ManufacturabilityWarning::problem_facets)
        .sum()
}

/// One finished entry of a sweep: a row of the one-tier sweep or a cell of the grid.
pub(super) trait SweepEntry {
    /// Whether this is the design's own angle, or pair of angles.
    fn is_current(&self) -> bool;
    /// The figures; `None` for an entry that did not give a stone.
    fn metrics(&self) -> Option<RowMetrics>;
    /// The remarks to add a note to.
    fn notes_mut(&mut self) -> &mut Vec<String>;
    /// The remark of a valid entry that lost the girdle band the current entry has.
    const LOST_GIRDLE: &'static str;
}

impl SweepEntry for SweepRow {
    fn is_current(&self) -> bool {
        self.is_current
    }

    fn metrics(&self) -> Option<RowMetrics> {
        self.metrics
    }

    fn notes_mut(&mut self) -> &mut Vec<String> {
        &mut self.notes
    }

    const LOST_GIRDLE: &'static str = "The girdle band is gone at this angle.";
}

impl SweepEntry for Sweep2dCell {
    fn is_current(&self) -> bool {
        self.is_current
    }

    fn metrics(&self) -> Option<RowMetrics> {
        self.metrics
    }

    fn notes_mut(&mut self) -> &mut Vec<String> {
        &mut self.notes
    }

    const LOST_GIRDLE: &'static str = "The girdle band is gone at this pair of angles.";
}

/// Says "the girdle band is gone" on every valid entry that lost the band the current
/// entry has, in the entry's own words (an angle, or a pair of angles).
pub(super) fn note_lost_girdles<E: SweepEntry>(entries: &mut [E]) {
    let mut had_girdle = false;
    for entry in entries.iter() {
        if entry.is_current() {
            had_girdle = entry.metrics().is_some_and(|metrics| metrics.has_girdle);
            break;
        }
    }
    if !had_girdle {
        return;
    }
    for entry in entries.iter_mut() {
        if !entry.is_current() && entry.metrics().is_some_and(|metrics| !metrics.has_girdle) {
            entry.notes_mut().push(E::LOST_GIRDLE.to_owned());
        }
    }
}
