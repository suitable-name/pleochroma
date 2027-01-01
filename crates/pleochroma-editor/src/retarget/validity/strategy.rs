//! Geometry outcomes for the Retarget dialog and reports.

use super::{InvalidReason, StoneAnalysis};
use crate::retarget::anchors::mast_differences;
use pleochroma_cut_core::design::is_horizontal_angle;

/// What a checked retarget delivers. A failure can still have a preview.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RetargetStrategy {
    /// A valid identity, including a change of material alone.
    Unchanged,
    /// The check could not supply a valid candidate.
    Failed,
    /// At least one angle changed and every explicit depth stayed fixed.
    AnglesOnly,
    /// At least one explicit depth changed.
    Anchored,
    /// A refit changed a pinned table or culet depth.
    AnchoredRefit,
    /// The Optimize search delivered a changed design.
    Optimized,
}

impl RetargetStrategy {
    /// Projection and meet repair can add or undo moves. Use the same signed pin
    /// differences as Apply, and include relation followers in the angle comparison.
    pub(super) fn delivered(
        self,
        original: &StoneAnalysis,
        candidate: &StoneAnalysis,
    ) -> Result<Self, InvalidReason> {
        let Some((before, after)) = original
            .authored()
            .zip(candidate.authored())
            .filter(|(before, after)| before.tier_ids_eq(after))
        else {
            return Err(InvalidReason::IncomparableDesigns);
        };
        let pins = mast_differences(before, after);
        let turned = before
            .tiers
            .iter()
            .zip(&after.tiers)
            .any(|(old, new)| old.angle_deg.to_bits() != new.angle_deg.to_bits());
        if pins.is_empty() && !turned {
            return Ok(Self::Unchanged);
        }
        if self == Self::Optimized {
            return Ok(Self::Optimized);
        }
        if pins.is_empty() {
            return Ok(Self::AnglesOnly);
        }
        if self == Self::AnchoredRefit
            && pins
                .iter()
                .any(|change| is_horizontal_angle(before.tiers[change.tier_index].angle_deg))
        {
            return Ok(Self::AnchoredRefit);
        }
        Ok(Self::Anchored)
    }

    /// The description shown next to the verdict.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Unchanged => "The angles and pinned depths are unchanged.",
            Self::Failed => "No retargeted design is available to apply.",
            Self::AnglesOnly => "Only the angles change. Pinned depths stay the same.",
            Self::Anchored => "The retarget adjusts pinned depths to follow the new geometry.",
            Self::AnchoredRefit => {
                "The retarget adjusts pinned depths and refits the table or culet."
            }
            Self::Optimized => {
                "The optimizer searched within your angle range for a change that preserves the original meets."
            }
        }
    }
}
