//! Typed causes retained through Retarget and Optimize until the verdict is shown.

use super::Subject;
use pleochroma::geometry::{meet_solver::SolveError, stone_metrics::SolidIncompleteReason};
use pleochroma_cut_core::{
    design::{TierId, hinge::FacetSide},
    meet_preservation::PreservationViolation,
};

/// Why a retargeted design is not acceptable.
#[derive(Debug, Clone, PartialEq)]
pub enum InvalidReason {
    /// The candidate does not keep a meet or shape constraint of the original stone.
    Preservation(PreservationViolation),
    /// The meet-preserving projection gave no design for the request.
    ProjectionFailed(PreservationViolation),
    /// The original stone's meet network cannot be captured.
    BaselineUnavailable(PreservationViolation),
    /// The original was analyzed without its meet network.
    MissingBaseline,
    /// The candidate has no validation for this operation.
    MissingValidation,
    /// The exact proposed edits could not be delivered.
    DeliveryFailed {
        /// Zero-based tier position, if the edit identifies one.
        tier: Option<usize>,
        /// Authored identity at that position, when available.
        tier_id: Option<TierId>,
        /// The edit's explanation, including how to correct it.
        message: String,
    },
    /// The authored designs cannot be compared tier for tier.
    IncomparableDesigns,
    /// The solver refused the inputs, retaining its counts or offending tier.
    Solve(SolveError),
    /// The supplied masts belong to a design above the solver's plane cap.
    PlaneLimit,
    /// The geometry walk stopped before the solid could be classified.
    Incomplete(SolidIncompleteReason),
    /// The design does not solve.
    DoesNotSolve(String),
    /// A search cannot rate the complete finished stone.
    Optics(String),
    /// The facets no longer enclose a finite stone.
    NotClosed,
    /// The girdle has no facet left.
    GirdleGone,
    /// The girdle is much thinner than before.
    GirdleTooThin {
        /// The original thickness, percent of the stone's width.
        was_percent: f64,
        /// The new thickness, percent of the stone's width.
        now_percent: f64,
    },
    /// The girdle gets too thin at its corners: its thinnest point is much thinner than
    /// before, or runs to a knife edge. The overall girdle figure can stay exactly as it was.
    GirdleThinAtCorners {
        /// The original thinnest point, percent of the stone's width.
        was_percent: f64,
        /// The new thinnest point, percent of the stone's width.
        now_percent: f64,
    },
    /// A table or culet moved into the girdle band (deeper than the stone resolves and
    /// deeper than it sat before).
    FlatOffGirdle {
        /// Zero-based position in the design.
        tier_index: usize,
        /// Authored identity, when assigned.
        tier_id: Option<TierId>,
        /// The side the flat facet should be on.
        side: FacetSide,
    },
    /// A tier lost every facet.
    TierLost {
        /// Zero-based position in the design.
        tier_index: usize,
        /// Authored identity, when assigned.
        tier_id: Option<TierId>,
        /// The tier's name.
        name: String,
    },
    /// A tier lost some of its facets.
    TierPartlyLost {
        /// Zero-based position in the design.
        tier_index: usize,
        /// Authored identity, when assigned.
        tier_id: Option<TierId>,
        /// The tier's name.
        name: String,
        /// How many facets disappear.
        lost: usize,
        /// How many facets the tier has.
        total: usize,
    },
    /// A tier's facets became too small to cut.
    FacetsTooSmall {
        /// Zero-based position in the design.
        tier_index: usize,
        /// Authored identity, when assigned.
        tier_id: Option<TierId>,
        /// The tier's name.
        name: String,
    },
    /// A tier that follows a relation cannot follow it once the tiers it reads have moved
    /// (the result is not a facet angle, or the relations read each other in a loop).
    RelationFails(String),
}

impl InvalidReason {
    /// The reason as one sentence about the retargeted design.
    #[must_use]
    pub fn message(&self) -> String {
        self.message_for(Subject::Retargeted)
    }
}
