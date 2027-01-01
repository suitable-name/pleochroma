//! How a concave check can end without its warnings, and what it is given to build its solids.

use super::super::{tool_cull::Plane, warning::ManufacturabilityWarning};
use pleochroma::geometry::stone_metrics::{SolidIncompleteReason, SolidStatus};

/// Why a concave check ended without its warnings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::manufacturability) enum CheckEnd {
    /// The reconstruction of a solid cannot finish.
    Incomplete(SolidIncompleteReason),
    /// The caller no longer wants the answer.
    Stopped,
}

impl From<SolidIncompleteReason> for CheckEnd {
    fn from(reason: SolidIncompleteReason) -> Self {
        Self::Incomplete(reason)
    }
}

/// The warnings, or the one that names why a solid could not be finished. A stopped check
/// gives none: only a caller that asked for the stop gets one.
pub(in crate::manufacturability) fn warnings_or_incomplete(
    warnings: Result<Vec<ManufacturabilityWarning>, CheckEnd>,
) -> Vec<ManufacturabilityWarning> {
    warnings.unwrap_or_else(|end| match end {
        CheckEnd::Incomplete(reason) => {
            vec![ManufacturabilityWarning::GeometryIncomplete { reason }]
        }
        CheckEnd::Stopped => Vec::new(),
    })
}

/// How the tool checks build their solids, and when they give up.
#[derive(Clone, Copy)]
pub(super) struct Solids<'a> {
    /// Meshes one arrangement of planes.
    pub(super) probe: fn(&[Plane]) -> SolidStatus,
    /// Asked before each solid; `true` ends the check.
    pub(super) stopped: &'a dyn Fn() -> bool,
}
