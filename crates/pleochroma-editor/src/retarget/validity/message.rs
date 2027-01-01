//! The sentence an [`InvalidReason`] reads as, for the design it speaks of.

use super::{InvalidReason, KNIFE_EDGE_PERCENT};
use pleochroma::geometry::meet_solver::{NonFiniteField, SolveError};
use pleochroma_cut_core::design::hinge::FacetSide;

/// Whose design a reason's sentence speaks of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Subject {
    /// The design as it is now, before any change: the verdict's fixes and an unchecked
    /// Retarget check.
    Current,
    /// The design a retarget or Optimize run proposes.
    Retargeted,
}

/// A sentence quoted inside parentheses, without a closing period of its own.
fn clause(why: &str) -> &str {
    why.trim_end_matches('.')
}

fn solve_message(subject: Subject, why: &str) -> String {
    match subject {
        Subject::Current => format!("The design does not solve ({}).", clause(why)),
        Subject::Retargeted => {
            format!("The retargeted design cannot be solved ({}).", clause(why))
        }
    }
}

impl InvalidReason {
    /// The reason as one sentence about `subject`: the retargeted design
    /// ([`Subject::Retargeted`]) or the design as it is now ([`Subject::Current`], the
    /// verdict's fixes and the Unchecked headline).
    #[must_use]
    pub fn message_for(&self, subject: Subject) -> String {
        match self {
            Self::Preservation(violation)
            | Self::ProjectionFailed(violation)
            | Self::BaselineUnavailable(violation) => violation.to_string(),
            Self::MissingBaseline => "The design's meet points were not recorded, so this change cannot be applied. Run the check again.".into(),
            Self::MissingValidation => "The result lacks validation for this retarget.".into(),
            Self::DeliveryFailed { message, .. } | Self::Optics(message) => message.clone(),
            Self::IncomparableDesigns => "The designs could not be compared. Recompute this candidate.".into(),
            Self::PlaneLimit | Self::Solve(SolveError::TooManyPlanes { .. }) => {
                "The design exceeds the solver's plane limit. Reduce symmetry or split the design.".into()
            }
            Self::Incomplete(reason) => format!(
                "The stone could not be measured ({reason}). Reduce symmetry or split the design."
            ),
            Self::Solve(SolveError::NonFiniteInput { tier, field }) => {
                let field = match field {
                    NonFiniteField::AngleDeg => "angle",
                    NonFiniteField::Index => "index",
                    NonFiniteField::Mast => "depth",
                };
                format!("Enter a finite {field} for tier {} and check again.", tier + 1)
            }
            Self::Solve(SolveError::InvalidGear { tier, source }) => tier.map_or_else(
                || format!("Check the gear's tooth count ({source})."),
                |index| format!("Check the index for tier {} ({source}).", index + 1),
            ),
            Self::Solve(error) => solve_message(subject, &error.to_string()),
            Self::DoesNotSolve(why) => solve_message(subject, why),
            Self::NotClosed => match subject {
                Subject::Current => "The facets do not enclose a stone.".to_string(),
                Subject::Retargeted => {
                    "The retargeted facets no longer enclose a stone.".to_string()
                }
            },
            Self::GirdleGone => "The girdle disappears.".to_string(),
            Self::GirdleTooThin {
                was_percent,
                now_percent,
            } => format!(
                "The girdle gets much thinner: {now_percent:.1} % of the width, was {was_percent:.1} %."
            ),
            Self::GirdleThinAtCorners {
                was_percent,
                now_percent,
            } if *now_percent <= KNIFE_EDGE_PERCENT => format!(
                "The girdle runs to a knife edge at its corners (was {was_percent:.2} % of the width at its thinnest point)."
            ),
            Self::GirdleThinAtCorners {
                was_percent,
                now_percent,
            } => format!(
                "The girdle gets too thin at its corners: {now_percent:.2} % of the width at its thinnest point, was {was_percent:.2} %."
            ),
            Self::FlatOffGirdle {
                side: FacetSide::Crown, ..
            } => "The table would sit below the top of the girdle.".to_string(),
            Self::FlatOffGirdle {
                side: FacetSide::Pavilion, ..
            } => "The culet would sit above the bottom of the girdle.".to_string(),
            Self::TierLost { name, .. } => format!("{name}: all its facets disappear."),
            Self::TierPartlyLost { name, lost, total, .. } => {
                format!("{name}: {lost} of {total} facets disappear.")
            }
            Self::FacetsTooSmall { name, .. } => {
                format!("{name}: its facets become too small to cut.")
            }
            Self::RelationFails(why) => format!(
                "A tier that follows a relation cannot follow it after this change ({}).",
                clause(why)
            ),
        }
    }
}
