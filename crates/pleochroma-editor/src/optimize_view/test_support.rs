//! Shared fixtures for the Optimize view-model tests: the tier builder, the geometry
//! stretch, the certified candidate and outcome, and a sample run result.

use super::*;
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::{
    AngleChange, ConstraintTier, MastChange, ObjectiveComponents, PreformSpec,
    design::ScheduleMeta,
    meet_preservation::{MeetPreservationBaseline, PreservationPolicy},
    optimize::{OptimizationProvenance, authoring_identity},
};
use std::sync::Arc;

/// One tier with a single facet at index position `0`, named `name`, at `angle_deg` and
/// constrained by `constraint`.
pub fn tier(name: &str, angle_deg: f64, constraint: MeetConstraint) -> ConstraintTier {
    ConstraintTier {
        angle_deg,
        name: name.to_string(),
        indices: vec![0.0],
        constraint,
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    }
}

/// `design` with every angle tangent scaled by `factor` (the stone stretched along y) and
/// every mast rescaled to match, then the authoring evaluator's follower angles applied.
pub fn stretched(design: &Design, factor: f64) -> Design {
    let mut stretched = design.clone();
    for tier in &mut stretched.tiers {
        let theta = tier.angle_deg.abs().to_radians();
        let length = theta.sin().hypot(theta.cos() / factor);
        tier.angle_deg = (theta.tan() * factor)
            .atan()
            .to_degrees()
            .copysign(tier.angle_deg);
        if let MeetConstraint::ScaleReference(mast) = &mut tier.constraint {
            *mast /= length;
        }
    }
    // The authoring evaluator, not an independent optimizer parameter, owns C1.
    for (index, angle) in stretched.evaluate_relations().unwrap() {
        stretched.tiers[index].angle_deg = angle;
    }
    stretched
}

fn source_design(with_relation: bool) -> Design {
    let tier = |name: String, angle_deg, indices| ConstraintTier {
        name,
        angle_deg,
        indices,
        constraint: MeetConstraint::ScaleReference(0.5),
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    };
    let mut tiers: Vec<_> = [0.0, 24.0, 48.0, 72.0]
        .into_iter()
        .enumerate()
        .map(|(i, index)| tier(format!("C{i}"), 45.0, vec![index]))
        .collect();
    tiers.push(tier("P".into(), -45.0, vec![0.0, 24.0, 48.0, 72.0]));
    let meta = ScheduleMeta {
        symmetry_order: 4,
        ..ScheduleMeta::standard_round_brilliant()
    };
    let mut original = Design::new(PreformSpec::block(4.0, 4.0, 4.0), meta, tiers);
    original.ensure_tier_ids();
    if with_relation {
        original
            .tier_relations
            .insert(original.tier_ids[1], original.parse_relation("C0").unwrap());
    }
    original
}

fn certify_stretch(original: Design, factor: f64) -> (Design, Design, OptimizeCandidate) {
    let accepted = if factor.to_bits() == 1.0_f64.to_bits() {
        original.clone()
    } else {
        stretched(&original, factor)
    };
    certify_change(original, accepted)
}

/// Two legacy walls the core can evaluate, including one just inside the girdle tolerance.
pub const GIRDLE_CASES: [(f64, &str); 2] = [
    (90.0, "[Pavilion Main] + 49"),
    (89.99995, "[Pavilion Main] + 48.99995"),
];

pub const GIRDLE_REFUSAL: &str = "Girdle would come out at 90.00°. A relation must give an angle \
    greater than 0° and less than 90°, outside the girdle tolerance.";

/// A closed brilliant with its ordinary Lower Girdle follower. Compare an independent
/// wall with the identical wall driven by a relation a legacy result could carry.
pub fn brilliant_with_wall(angle: f64, relation: Option<&str>) -> (Design, Design) {
    use crate::retarget::test_fixtures::{brilliant_with_a_follower, follow, tier_named};

    let (mut original, _, lower) = brilliant_with_a_follower();
    let wall = tier_named(&original, "Girdle");
    original.tiers[wall].angle_deg = angle;
    let mut expected = Vec::new();
    if let Some(text) = relation {
        follow(&mut original, wall, text);
        expected.push((wall, angle));
    }
    expected.push((lower, -42.5));
    assert_eq!(original.evaluate_relations().unwrap(), expected);

    let mut delivered = original.clone();
    let table = tier_named(&original, "Table");
    delivered.tiers[table].constraint = MeetConstraint::ScaleReference(0.32001);
    assert_ne!(original.tiers[table], delivered.tiers[table]);
    (original, delivered)
}

/// Certify the exact geometry and parameter differences under the Optimize policy.
pub fn certify_change(original: Design, accepted: Design) -> (Design, Design, OptimizeCandidate) {
    let baseline = Arc::new(MeetPreservationBaseline::capture(&original).unwrap());
    let facts = baseline
        .validate(&accepted, PreservationPolicy::OPTIMIZE)
        .unwrap();
    let changes = original
        .tiers
        .iter()
        .zip(&accepted.tiers)
        .enumerate()
        .filter(|(i, (a, b))| {
            !original.is_tier_driven(*i) && a.angle_deg.to_bits() != b.angle_deg.to_bits()
        })
        .map(|(index, (a, b))| AngleChange {
            index,
            from_deg: a.angle_deg,
            to_deg: b.angle_deg,
        })
        .collect();
    let mast_changes: Vec<_> = original
        .tiers
        .iter()
        .zip(&accepted.tiers)
        .enumerate()
        .filter(|(_, (a, b))| a.constraint != b.constraint)
        .map(|(index, (a, b))| {
            let (
                MeetConstraint::ScaleReference(from_mast),
                MeetConstraint::ScaleReference(to_mast),
            ) = (&a.constraint, &b.constraint)
            else {
                unreachable!()
            };
            MastChange {
                index,
                from_mast: *from_mast,
                to_mast: *to_mast,
            }
        })
        .collect();
    let provenance = OptimizationProvenance {
        source: authoring_identity(&original).unwrap().into(),
        candidate: authoring_identity(&accepted).unwrap(),
        scoring: "geometry-only fixture".into(),
        policy: PreservationPolicy::OPTIMIZE,
        masts: mast_changes
            .iter()
            .map(|m| (m.index, m.from_mast, m.to_mast))
            .collect(),
        diagnostics: baseline.diagnostics(),
        preservation: facts,
    };
    let candidate = OptimizeCandidate {
        provenance: Some(provenance),
        preservation_baseline: Some(baseline),
        changes,
        mast_changes,
        after: ObjectiveComponents {
            windowing_pct: 0.0,
            extinction_pct: 0.0,
            tilt_brilliance_pct: 0.0,
        },
        score: 0.0,
        tone: None,
        yield_loss_pct: 0.0,
        look: None,
    };
    (original, accepted, candidate)
}

/// Source, exact accepted design and certified changes. A unit stretch leaves both
/// parameter lists empty, so the geometry gate still runs for a no-change result.
pub fn certified_candidate(
    with_relation: bool,
    factor: f64,
) -> (Design, Design, OptimizeCandidate) {
    let original = source_design(with_relation);
    certify_stretch(original, factor)
}

/// The certified candidate with the relation follower and a 3 % stretch: the source, its
/// accepted state and the candidate.
pub fn certified_fixture() -> (Design, Design, OptimizeCandidate) {
    certified_candidate(true, 1.03)
}

/// The outcome the [`certified_fixture`] candidate stands for: its changes, figures and
/// provenance in a sample run's place.
pub fn certified_outcome() -> (Design, Design, OptimizeOutcome) {
    let (source, accepted, candidate) = certified_fixture();
    let base = sample_result();
    let outcome = super::candidate_outcome(&base.outcome, &candidate);
    (source, accepted, outcome)
}

/// One triple of objective components.
pub fn components(windowing: f32, extinction: f32, brilliance: f32) -> ObjectiveComponents {
    ObjectiveComponents {
        windowing_pct: windowing,
        extinction_pct: extinction,
        tilt_brilliance_pct: brilliance,
    }
}

/// One angle change from `from_deg` to `to_deg` on tier `index`.
pub fn change(index: usize, from_deg: f64, to_deg: f64) -> AngleChange {
    AngleChange {
        index,
        from_deg,
        to_deg,
    }
}

/// A candidate with no provenance, the given components, score, yield loss and changes.
pub fn sample_candidate(
    after: ObjectiveComponents,
    score: f32,
    yield_loss_pct: f32,
    changes: Vec<AngleChange>,
) -> OptimizeCandidate {
    OptimizeCandidate {
        provenance: None,
        preservation_baseline: None,
        changes,
        mast_changes: Vec::new(),
        after,
        score,
        yield_loss_pct,
        tone: None,
        look: None,
    }
}

/// A start of 12.5 / 8 / 60 (score 20, yield loss 30) and two candidates: the first
/// trades extinction for windowing and brilliance, the second changes nothing but yield.
pub fn sample_result() -> OptimizeResult {
    let best = sample_candidate(
        components(9.3, 11.0, 65.0),
        15.0,
        25.0,
        vec![change(3, -40.0, -41.5), change(5, 38.0, 39.0)],
    );
    let second = sample_candidate(
        components(12.5, 8.0, 60.0),
        19.0,
        28.0,
        vec![change(3, -40.0, -40.5)],
    );
    OptimizeResult {
        outcome: OptimizeOutcome {
            provenance: None,
            before: components(12.5, 8.0, 60.0),
            before_score: 20.0,
            before_yield_loss_pct: 30.0,
            after: best.after,
            after_score: best.score,
            after_yield_loss_pct: best.yield_loss_pct,
            evaluations: 42,
            changes: best.changes.clone(),
            cancelled: false,
            polish_evaluations: 0,
            polish_improvement: 0.0,
        },
        mast_changes: Vec::new(),
        candidates: vec![best, second],
        tone_before: None,
        tone_goal: None,
        lighting: pleochroma_cut_core::CANONICAL_LIGHTING_PRESET,
        starts_run: 1,
        best_start: 0,
        keep_look: false,
    }
}
