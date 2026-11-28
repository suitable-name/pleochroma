//! Scoring and name-resolution classification shared by both solving strategies
//! (real-mast bootstrap and ratio-anchored): scores a solved design's meet-derived
//! tiers against the schedule's own recorded masts, and classifies each tier's
//! named-meet resolution via the solver's own resolver.

use pleochroma::geometry::{
    meet_solver::{
        MeetTierInput, NamedFallback, SolveControl, SolvedTier, SolvedTierFacts,
        VerifiedSolveReport, solve_meet_points, solve_meet_points_verified,
        solve_meet_points_verified_with_facts, solve_meet_points_with_facts,
    },
    stone_metrics::ExternalProportions,
};
use pleochroma_formats::asc;

use crate::types::{ConstraintKind, DesignResult, TierResult};

/// [`solve_meet_points`] with each tier's facts as data. A refused solve (too many planes, a
/// non-finite input) gives the plain entry point's failed tiers and default facts.
pub fn solve_plain(
    gear_teeth_abs: u32,
    tiers: &[MeetTierInput],
) -> (Vec<SolvedTier>, Vec<SolvedTierFacts>) {
    solve_meet_points_with_facts(gear_teeth_abs, tiers, &SolveControl::default()).unwrap_or_else(
        |_| {
            let solved = solve_meet_points(gear_teeth_abs, tiers);
            let facts = vec![SolvedTierFacts::default(); solved.len()];
            (solved, facts)
        },
    )
}

/// [`solve_meet_points_verified`] with each tier's facts as data. A refused solve gives the plain
/// entry point's result and default facts.
pub fn solve_verified(
    gear_teeth_abs: u32,
    tiers: &[MeetTierInput],
    targets: &ExternalProportions,
    adjustable_anchors: &[usize],
) -> (Vec<SolvedTier>, Vec<SolvedTierFacts>, VerifiedSolveReport) {
    solve_meet_points_verified_with_facts(
        gear_teeth_abs,
        tiers,
        targets,
        adjustable_anchors,
        &SolveControl::default(),
    )
    .unwrap_or_else(|_| {
        let (solved, report) =
            solve_meet_points_verified(gear_teeth_abs, tiers, targets, adjustable_anchors);
        let facts = vec![SolvedTierFacts::default(); solved.len()];
        (solved, facts, report)
    })
}

/// The one-letter code the fallback-cause table prints for `fallback`: `u` for references that
/// had not settled, `n` for no incident level, a space for no fallback.
const fn fallback_code(fallback: Option<NamedFallback>) -> char {
    match fallback {
        Some(NamedFallback::RefsNotSettled) => 'u',
        Some(NamedFallback::NoIncidentLevel) => 'n',
        None => ' ',
    }
}

/// Scores every meet-derived tier of one solved design against the schedule's own
/// real recorded masts, filling `out.tier_results` and `out.worst_err`. Tiers for
/// which `is_given` returns true (stated scale references, bootstrap or ratio
/// anchors) are excluded -- an anchor is *given*, not *solved*, so counting it
/// would flatter the numbers -- as are near-zero-mast tiers (relative error is
/// undefined there). `facts` are the solver's own record of how each tier was reached.
pub fn score_solved_tiers(
    schedule: &asc::AscSchedule,
    (solved, facts): (&[SolvedTier], &[SolvedTierFacts]),
    original_kinds: &[ConstraintKind],
    named_resolution: &[Option<bool>],
    is_given: impl Fn(usize) -> bool,
    out: &mut DesignResult,
) {
    let mut worst: Option<f64> = None;
    for (i, (sol, fact)) in solved.iter().zip(facts).enumerate() {
        let real = schedule.tiers[i].mast.abs();
        if is_given(i) || real < 1e-6 {
            continue;
        }
        let rel_err = (sol.mast - real).abs() / real;
        out.tier_results.push(TierResult {
            strategy: sol.strategy,
            rel_err,
            kind: original_kinds[i],
            named_resolved: named_resolution[i],
            used_named: fact.used_named,
            fallback_cause: fallback_code(fact.named_fallback),
        });
        worst = Some(worst.map_or(rel_err, |w: f64| w.max(rel_err)));
    }
    out.worst_err = worst;
}

/// Classifies each tier's name resolution via the *same* [`MeetNameResolver`] the
/// solver itself uses at solve time (no mirrored logic to drift out of sync).
/// `tiers` must be in the same state (post scale-reference bootstrap) passed to
/// `solve_meet_points`; `original_names` supplies each tier's stated name list
/// from *before* that bootstrap could have overwritten a `MeetNamed` tier 0's
/// constraint.
///
/// Returns `None` for any tier that wasn't originally `MeetNamed`; `Some(true)`
/// iff the stated list fully resolved (every token resolved to a tier or was a
/// recognized non-facet word, and at least one token actually named a tier --
/// see [`pleochroma::geometry::meet_solver::ResolvedNames::fully`]).
pub fn classify_named_resolution(
    tiers: &[pleochroma::geometry::meet_solver::MeetTierInput],
    original_names: &[Option<Vec<String>>],
) -> Vec<Option<bool>> {
    let resolver = pleochroma::geometry::meet_solver::MeetNameResolver::new(tiers);
    original_names
        .iter()
        .map(|names| {
            names
                .as_ref()
                .map(|names| resolver.resolve_names(names).fully)
        })
        .collect()
}
