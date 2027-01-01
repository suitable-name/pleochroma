//! The refusals of the manual commands: one sentence per gate failure.

use pleochroma_cut_core::{
    Design,
    explore::{BuildRefusal, GateFailure, GateFailureKind},
};

/// " (P4, P5)" for the tiers a failure names, "" when it names none.
///
/// `design` is the design the positions refer to: the candidate. A position past its last tier is
/// a new tier and reads "new tier".
fn tiers_text(design: &Design, tiers: &[usize]) -> String {
    if tiers.is_empty() {
        return String::new();
    }
    let codes = design.tier_codes();
    let names: Vec<String> = tiers
        .iter()
        .map(|&tier| {
            codes
                .flat
                .get(tier)
                .map_or_else(|| "new tier".to_owned(), |info| info.code.clone())
        })
        .collect();
    format!(" ({})", names.join(", "))
}

/// The sentence for one failure of the gate, with the tier codes it names.
///
/// `design` is the design the failure's tier positions refer to.
#[must_use]
pub fn gate_failure_sentence(failure: &GateFailure, design: &Design) -> String {
    let reason = match failure.kind {
        GateFailureKind::Solve => "The design does not solve with these facets",
        GateFailureKind::NotClosed => "The stone does not close with these facets",
        GateFailureKind::MoreFloatingTiers => "No meet point for these facets on the stone as cut",
        GateFailureKind::GirdleNotLevel => "The girdle would not stay level",
        GateFailureKind::GirdleBandThinner => "The girdle would get too thin",
        GateFailureKind::GirdleThinnestPoint => {
            "The girdle would be too thin at its thinnest point"
        }
        GateFailureKind::GirdleWallLost => "The girdle would lose a wall",
        GateFailureKind::OutlineChanged => "The outline of the girdle would change",
        GateFailureKind::UndersizedFacet => "A facet would be too small to polish",
        GateFailureKind::VanishedFacet => "A facet would vanish",
        GateFailureKind::OffGear => "An index would be off the gear",
        GateFailureKind::IncompleteOrbit => {
            "The index set would not repeat evenly around the stone"
        }
        GateFailureKind::UnsafeAngle => "This angle is not safe for the stone",
        GateFailureKind::BelowCriticalAngle => {
            "A pavilion facet must be at least 2\u{b0} above the critical angle"
        }
        GateFailureKind::OutOfOrder => "A tier would meet a tier that is cut later",
        GateFailureKind::Relations => "The tier relations would not hold",
        GateFailureKind::DuplicateName => "Two tiers would have the same name",
    };
    format!("{reason}{}", tiers_text(design, &failure.tiers))
}

/// The sentence for a refused manual command, for the popover and the toast.
///
/// `design` is the design the refusal's tier positions refer to (the candidate when the caller has
/// it, else the open design; a position past its last tier reads "new tier").
#[must_use]
pub fn refusal_sentence(refusal: &BuildRefusal, design: &Design) -> String {
    match refusal {
        BuildRefusal::Gate(failure) => gate_failure_sentence(failure, design),
        BuildRefusal::NotApplicable => "This move does not apply to this design".to_owned(),
        BuildRefusal::NoIndexSet => "The gear offers no index set for these facets".to_owned(),
        BuildRefusal::NoCorner => "No corner on the stone as cut".to_owned(),
        BuildRefusal::AngleNotAllowed => "This angle is not allowed for this tier".to_owned(),
        BuildRefusal::NoMergePartner => {
            "No neighboring tier of this block is within 2.5\u{b0} on interleaving indices"
                .to_owned()
        }
        BuildRefusal::EditRefused => "The design cannot take this change".to_owned(),
    }
}
