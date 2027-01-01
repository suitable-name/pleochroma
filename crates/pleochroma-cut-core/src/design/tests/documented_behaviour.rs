//! Tests that pin what a doc comment or a user-facing sentence of the design module states about
//! behaviour.

use super::targets::standard_round_brilliant_6_5mm_girdle;
use crate::{
    design::{ConstraintTier, Design, DesignSolveError, TargetResolveError, TierTarget},
    preform::PreformSpec,
};
use pleochroma::geometry::meet_solver::{MeetConstraint, SolveError};
use std::error::Error;

/// Every error of the chain that starts at `error`, written out, the error itself first.
fn chain(error: &(dyn Error + 'static)) -> Vec<String> {
    let mut texts = vec![error.to_string()];
    let mut next = error.source();
    while let Some(cause) = next {
        texts.push(cause.to_string());
        next = cause.source();
    }
    texts
}

/// The wrapped cause of a solve or target error is reachable through `source()`, so a
/// caller that walks the chain reaches the solver's own error, and an error that wraps nothing
/// ends the chain.
#[test]
fn the_solve_errors_keep_their_cause_in_the_source_chain() {
    let cap = SolveError::TooManyPlanes {
        planes: 401,
        max: 400,
    };
    let wrapped = DesignSolveError::Target(TargetResolveError::Anchor(Box::new(
        DesignSolveError::Solve(cap),
    )));
    let texts = chain(&wrapped);
    assert_eq!(texts.len(), 4, "{texts:?}");
    assert_eq!(texts[3], cap.to_string());

    let own_cause = DesignSolveError::Target(TargetResolveError::InvalidTarget { tier_index: 2 });
    assert_eq!(chain(&own_cause).len(), 2, "the target error wraps nothing");
    assert!(TargetResolveError::MissingGirdleDiameter.source().is_none());
    assert!(
        DesignSolveError::Solve(SolveError::Cancelled)
            .source()
            .is_some()
    );
}

/// The facet-plane normal of the one tier of a design with this index offset, as the plane
/// builder makes it: the last plane of the arrangement (the preform's planes come first).
fn tier_normal(indices: Vec<f64>, gear_index_offset: f64) -> [f64; 3] {
    let mut design = Design::fresh(PreformSpec::block(2.0, 1.0, 2.0), 96, 4, 1.62);
    design.meta.gear_index_offset = gear_index_offset;
    design.tiers.push(ConstraintTier {
        angle_deg: 30.0,
        name: "A".to_string(),
        indices,
        constraint: MeetConstraint::ScaleReference(0.5),
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    });
    let planes = design.planes().expect("one pinned tier solves");
    let (normal, _) = planes.last().expect("the tier adds a plane");
    normal.to_array()
}

/// A tier without indices is a single facet whose normal leans toward +Z (azimuth 90
/// degrees), whatever the gear's index offset is. The offset turns the facets of a tier that
/// has indices, so the claim is not the same as "the offset does nothing".
#[test]
fn a_tier_without_indices_leans_toward_plus_z_whatever_the_index_offset() {
    let bare = tier_normal(Vec::new(), 0.0);
    assert!(bare[0].abs() < 1e-5, "no sideways lean: {bare:?}");
    assert!(
        (bare[2].abs() - 0.5).abs() < 1e-5,
        "sin of the 30 degree angle toward Z: {bare:?}"
    );
    assert_eq!(
        tier_normal(Vec::new(), 3.0).map(f64::to_bits),
        bare.map(f64::to_bits),
        "the offset does not turn a tier without indices"
    );
    assert_ne!(
        tier_normal(vec![0.0], 3.0).map(f64::to_bits),
        tier_normal(vec![0.0], 0.0).map(f64::to_bits),
        "the offset does turn a tier with an index"
    );
}

/// The sentence of a millimeter target that has no girdle width names the girdle width
/// whatever kind the target is (it is not a cut-to-depth sentence) and never calls it a
/// diameter.
#[test]
fn a_millimeter_target_without_a_girdle_width_says_so_for_every_kind() {
    for (tier, target) in [
        (5, TierTarget::DepthMm(2.8)),
        (4, TierTarget::GirdleThicknessMm(0.3)),
        (0, TierTarget::TableWidthMm(3.5)),
    ] {
        let mut design = standard_round_brilliant_6_5mm_girdle();
        design.girdle_diameter_mm = None;
        let id = design.tier_id_at(tier).expect("tier must exist");
        design.tier_targets.insert(id, target);
        let error = design
            .resolved_meet_tier_inputs()
            .expect_err("a millimeter target needs the girdle width");
        assert_eq!(error, TargetResolveError::MissingGirdleDiameter);
        let text = error.to_string();
        assert!(
            text.contains("a millimeter target needs a girdle width"),
            "{text}"
        );
        assert!(!text.contains("cut-to-depth"), "{text}");
        assert!(!text.to_lowercase().contains("diameter"), "{text}");
    }
}
