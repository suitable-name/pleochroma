//! The "manufacturability must not regress" gate: the baseline's warning counts and the
//! comparison every candidate passes before it is scored. Re-exported by [`super`].
//!
//! The gate covers the flat checks only (vanishing and undersized facets). The concave tool
//! warnings are outside it by decision: the candidate path never runs the tool checks. What
//! it does hold a concave design to is that the carved stone still closes when the start's
//! carve closed ([`BaselineWarningCounts::carve_regressed`]).

use crate::manufacturability::ManufacturabilityWarning;

/// Running counts of the two mesh-dependent [`ManufacturabilityWarning`] variants an
/// angle-only edit can actually change, and whether the starting design's concave carve
/// closes. `FractionalIndex`/`OutOfOrderMeet`/
/// `MeetNameNotAscSafe` are excluded: they depend on `indices`/`constraint`, which
/// this module never touches (it only ever rewrites a free tier's `angle_deg`, and
/// an anchored tier's mast), so their counts are invariant across every candidate by
/// construction.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(in crate::optimize) struct BaselineWarningCounts {
    vanishing: usize,
    undersized: usize,
    /// Whether the starting design's carved stone closes. `false` (the default) when it
    /// does not, or when nothing was measured: no candidate is then rejected for its carve.
    carve_closed: bool,
}

impl BaselineWarningCounts {
    /// These counts with the starting design's carve closure recorded.
    pub(in crate::optimize) const fn with_carve_closed(mut self, closed: bool) -> Self {
        self.carve_closed = closed;
        self
    }

    /// Whether a candidate whose carved stone closes (`carve_closes`) or not has lost what
    /// the starting design had: a carve that closed must keep closing.
    pub(in crate::optimize) const fn carve_regressed(&self, carve_closes: bool) -> bool {
        self.carve_closed && !carve_closes
    }

    pub(in crate::optimize) fn count(warnings: &[ManufacturabilityWarning]) -> Self {
        let mut counts = Self::default();
        for warning in warnings {
            match warning {
                ManufacturabilityWarning::VanishingFacet { .. } => counts.vanishing += 1,
                ManufacturabilityWarning::UndersizedFacet { .. } => counts.undersized += 1,
                ManufacturabilityWarning::FractionalIndex { .. }
                | ManufacturabilityWarning::OutOfOrderMeet { .. }
                | ManufacturabilityWarning::MeetNameNotAscSafe { .. }
                | ManufacturabilityWarning::ConcaveTiersOmittedFromExport { .. }
                | ManufacturabilityWarning::ToolMissesStone { .. }
                | ManufacturabilityWarning::ToolBreaksThrough { .. }
                | ManufacturabilityWarning::ToolRemovesMeet { .. }
                | ManufacturabilityWarning::ToolsOverlap { .. }
                | ManufacturabilityWarning::ConcaveSliver { .. }
                | ManufacturabilityWarning::ToolRemovesHullVertex { .. }
                | ManufacturabilityWarning::ToolEnclosed { .. } => {}
            }
        }
        counts
    }
}

/// `true` iff `candidate` has strictly more vanishing or undersized facets than `baseline`.
///
/// [`super::evaluate_candidate_controlled`] applies this gate to every candidate. Matching
/// the starting design is not a regression.
pub(in crate::optimize) fn manufacturability_regressed(
    baseline: &BaselineWarningCounts,
    candidate_warnings: &[ManufacturabilityWarning],
) -> bool {
    let candidate = BaselineWarningCounts::count(candidate_warnings);
    candidate.vanishing > baseline.vanishing || candidate.undersized > baseline.undersized
}
