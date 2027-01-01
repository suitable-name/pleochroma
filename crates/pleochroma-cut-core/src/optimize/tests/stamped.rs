//! A small result stamped by the production stamping code, for the provenance and apply
//! tests: a square bipyramid whose states keep every meet, with one tier following another.

use super::super::{
    AngleChange, CANONICAL_LIGHTING_PRESET, MastChange, ObjectiveComponents, OptimizeCandidate,
    OptimizeConfig, OptimizeOptions, OptimizeOutcome, OptimizeResult,
    provenance::{StampBasis, stamp_result_since},
};
use crate::{
    design::{ConstraintTier, Design, ScheduleMeta},
    meet_preservation::{MeetPreservationBaseline, PreservationFacts, PreservationPolicy},
    preform::PreformSpec,
};
use pleochroma::{geometry::meet_solver::MeetConstraint, optics::materials::GemMaterial};

/// The tier that follows tier 0 (`B = A`).
pub(super) const FOLLOWER: usize = 1;
/// The pavilion tier: four facets under one mast.
pub(super) const PAVILION: usize = 4;

/// Crown tiers `A` to `D` at 45 degrees and a four-facet pavilion `P` at -45, all masts 0.5.
/// `B` follows the relation `A`.
pub(super) fn bipyramid() -> Design {
    let tier = |name: &str, angle_deg: f64, indices: Vec<f64>| ConstraintTier {
        angle_deg,
        name: name.to_string(),
        indices,
        constraint: MeetConstraint::ScaleReference(0.5),
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    };
    let tiers = vec![
        tier("A", 45.0, vec![0.0]),
        tier("B", 45.0, vec![24.0]),
        tier("C", 45.0, vec![48.0]),
        tier("D", 45.0, vec![72.0]),
        tier("P", -45.0, vec![0.0, 24.0, 48.0, 72.0]),
    ];
    let meta = ScheduleMeta {
        symmetry_order: 4,
        ..ScheduleMeta::standard_round_brilliant()
    };
    let mut design = Design::new(PreformSpec::block(4.0, 4.0, 4.0), meta, tiers);
    design.ensure_tier_ids();
    let relation = design.parse_relation("A").expect("the relation reads");
    let id = design.tier_ids[FOLLOWER];
    design.tier_relations.insert(id, relation);
    design
}

/// `design` with the tiers `turns` picks stretched along the axis by `axial`: angle
/// `atan(axial tan t)`, mast divided by `hypot(sin t, cos t / axial)`. The girdle outline and
/// every meet stay.
pub(super) fn stretched(design: &Design, axial: f64, turns: impl Fn(f64) -> bool) -> Design {
    let mut state = design.clone();
    for tier in &mut state.tiers {
        if !turns(tier.angle_deg) {
            continue;
        }
        let theta = tier.angle_deg.abs().to_radians();
        let length = theta.sin().hypot(theta.cos() / axial);
        tier.angle_deg = (theta.tan() * axial)
            .atan()
            .to_degrees()
            .copysign(tier.angle_deg);
        if let MeetConstraint::ScaleReference(mast) = &mut tier.constraint {
            *mast /= length;
        }
    }
    for (index, angle_deg) in state.evaluate_relations().expect("the relation evaluates") {
        state.tiers[index].angle_deg = angle_deg;
    }
    state
}

pub(super) fn mast_of(design: &Design, index: usize) -> f64 {
    super::fixtures::pinned_mast(design, index)
}

/// The angle changes from `before` to `after` a search would list: none for a follower.
pub(super) fn angle_changes(before: &Design, after: &Design) -> Vec<AngleChange> {
    (0..before.tiers.len())
        .filter(|&index| !before.is_tier_driven(index))
        .filter(|&index| {
            before.tiers[index].angle_deg.to_bits() != after.tiers[index].angle_deg.to_bits()
        })
        .map(|index| AngleChange {
            index,
            from_deg: before.tiers[index].angle_deg,
            to_deg: after.tiers[index].angle_deg,
        })
        .collect()
}

/// The mast changes from `before` to `after`.
pub(super) fn mast_changes(before: &Design, after: &Design) -> Vec<MastChange> {
    (0..before.tiers.len())
        .filter(|&index| mast_of(before, index).to_bits() != mast_of(after, index).to_bits())
        .map(|index| MastChange {
            index,
            from_mast: mast_of(before, index),
            to_mast: mast_of(after, index),
        })
        .collect()
}

pub(super) const fn components(windowing_pct: f32) -> ObjectiveComponents {
    ObjectiveComponents {
        windowing_pct,
        extinction_pct: windowing_pct + 1.0,
        tilt_brilliance_pct: windowing_pct + 2.0,
    }
}

/// An unstamped candidate that reaches `state` from `original`, with its own score.
pub(super) fn candidate(original: &Design, state: &Design, score: f32) -> OptimizeCandidate {
    OptimizeCandidate {
        provenance: None,
        preservation_baseline: None,
        changes: angle_changes(original, state),
        mast_changes: mast_changes(original, state),
        after: components(score),
        score,
        yield_loss_pct: score + 0.5,
        tone: None,
        look: None,
    }
}

/// The unstamped result of a search that ranked `candidates`: its outcome and masts are the
/// first candidate's.
pub(super) fn unstamped(candidates: Vec<OptimizeCandidate>) -> OptimizeResult {
    let best = candidates.first().cloned();
    let before = components(50.0);
    OptimizeResult {
        outcome: OptimizeOutcome {
            provenance: None,
            before,
            before_score: 50.0,
            before_yield_loss_pct: 40.0,
            after: best.as_ref().map_or(before, |c| c.after),
            after_score: best.as_ref().map_or(50.0, |c| c.score),
            after_yield_loss_pct: best.as_ref().map_or(40.0, |c| c.yield_loss_pct),
            evaluations: 3,
            changes: best.as_ref().map_or_else(Vec::new, |c| c.changes.clone()),
            cancelled: false,
            polish_evaluations: 0,
            polish_improvement: 0.25,
        },
        mast_changes: best.map_or_else(Vec::new, |c| c.mast_changes),
        candidates,
        tone_before: None,
        tone_goal: None,
        lighting: CANONICAL_LIGHTING_PRESET,
        starts_run: 3,
        best_start: 9,
        keep_look: false,
    }
}

/// The captured network of `original`.
pub(super) fn baseline_of(original: &Design) -> MeetPreservationBaseline {
    MeetPreservationBaseline::capture(original).expect("the bipyramid captures")
}

/// The facts of `state` against a network captured from `original` for this call alone.
pub(super) fn facts_of(original: &Design, state: &Design) -> PreservationFacts {
    baseline_of(original)
        .validate(state, PreservationPolicy::OPTIMIZE)
        .expect("the state keeps every meet")
}

/// Runs the production stamping on `result` under the default request.
pub(super) fn stamp(
    original: &Design,
    baseline: &MeetPreservationBaseline,
    basis: &StampBasis,
    result: &mut OptimizeResult,
) {
    stamp_result_since(
        original,
        &GemMaterial::diamond(),
        &OptimizeConfig::default(),
        &OptimizeOptions::default(),
        baseline,
        basis,
        result,
    )
    .expect("the result stamps");
}

/// A result over `states` as the production code stamps it, every state validated here.
pub(super) fn stamped_result(original: &Design, states: &[Design]) -> OptimizeResult {
    let candidates = states
        .iter()
        .zip([1.0_f32, 2.0, 3.0])
        .map(|(state, score)| candidate(original, state, score))
        .collect();
    let mut result = unstamped(candidates);
    let baseline = baseline_of(original);
    let basis = StampBasis {
        diagnostics_start: baseline.diagnostics(),
        original_facts: facts_of(original, original),
        scored: Vec::new(),
    };
    stamp(original, &baseline, &basis, &mut result);
    assert_eq!(
        result.candidates.len(),
        states.len(),
        "no state was dropped"
    );
    result
}
