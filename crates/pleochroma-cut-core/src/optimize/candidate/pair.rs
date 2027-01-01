//! The `+step`/`-step` pair of a free tier: building the surviving candidate designs and
//! evaluating them.

use super::{CandidateOutcome, SearchContext, candidate_angle_is_safe, evaluate_in_context};
#[cfg(not(target_arch = "wasm32"))]
use crate::meet_preservation::telemetry::Telemetry;
use crate::{design::Design, optimize::space::SearchSpace};
#[cfg(not(target_arch = "wasm32"))]
use pleochroma::share_out::start_helper;

/// Builds the candidate [`Design`]s for the directions [`candidate_angle_is_safe`] allows.
///
/// Each is paired with the absolute angle it represents. This needs no solve (a clone and a
/// field write), so a pair with no survivor starts no threads in [`evaluate_candidate_pair`].
/// Order is `[+step_deg, -step_deg]` with rejected directions absent.
///
/// A tier with angle bounds never proposes outside them: a step that overshoots is
/// clamped to the bound, and dropped when the clamp leaves the tier where it is. If
/// both directions clamp to the same angle only the first is kept.
pub(in crate::optimize) fn select_candidate_directions(
    current: &Design,
    tier_index: usize,
    original_deg: f64,
    step_deg: f64,
    space: &SearchSpace,
) -> Vec<(f64, Design)> {
    let mut survivors: Vec<(f64, Design)> = Vec::with_capacity(2);
    for delta in [step_deg, -step_deg] {
        let proposed_deg = original_deg + delta;
        let candidate_deg = space.clamp(tier_index, proposed_deg);
        let clamped_in_place = candidate_deg.to_bits() != proposed_deg.to_bits()
            && candidate_deg.to_bits() == original_deg.to_bits();
        if clamped_in_place
            || !candidate_angle_is_safe(original_deg, candidate_deg)
            || survivors
                .iter()
                .any(|(deg, _)| is_same_angle(*deg, candidate_deg))
        {
            continue;
        }
        let mut candidate = current.clone();
        if space.write_angle(&mut candidate, tier_index, candidate_deg) {
            survivors.push((candidate_deg, candidate));
        }
    }
    survivors
}

/// Whether two candidate angles are the identical value, as when both directions clamp to
/// one bound.
const fn is_same_angle(a_deg: f64, b_deg: f64) -> bool {
    a_deg == b_deg
}

/// Evaluates both surviving candidates from [`select_candidate_directions`] at the same time
/// natively: the calling thread evaluates the first and one scoped thread
/// (`std::thread::scope`) the second, or the calling thread both when the system refuses it.
///
/// `wasm32` cannot spawn OS threads, so its build has a sequential definition below that
/// evaluates `design_a` then `design_b`. Each candidate depends only on its own `Design`,
/// so the result is the same either way.
#[cfg(not(target_arch = "wasm32"))]
fn evaluate_two_survivors(
    design_a: &Design,
    design_b: &Design,
    ctx: &SearchContext,
) -> (CandidateOutcome, CandidateOutcome) {
    #[cfg(test)]
    {
        if crate::optimize::tests::timing_axial::serial_pairs() {
            let outcome_a = evaluate_in_context(design_a, ctx);
            let outcome_b = evaluate_in_context(design_b, ctx);
            return (outcome_a, outcome_b);
        }
    }
    // The calling thread would only wait: it evaluates the first candidate itself while one
    // thread takes the second. That thread counts where this one counts (a decision made ahead
    // of time counts into a telemetry of its own).
    let sink = Telemetry::sink();
    std::thread::scope(|scope| {
        let helper = start_helper(scope, move || {
            Telemetry::counting_into(sink, || evaluate_in_context(design_b, ctx))
        });
        let outcome_a = evaluate_in_context(design_a, ctx);
        // Without the thread the counts go where this thread counts, as with it.
        let outcome_b = helper.map_or_else(
            |_| evaluate_in_context(design_b, ctx),
            |handle| {
                handle
                    .join()
                    .expect("candidate evaluation thread must not panic")
            },
        );
        (outcome_a, outcome_b)
    })
}

/// The `wasm32` arm of [`evaluate_two_survivors`] -- see that function's doc comment.
#[cfg(target_arch = "wasm32")]
fn evaluate_two_survivors(
    design_a: &Design,
    design_b: &Design,
    ctx: &SearchContext,
) -> (CandidateOutcome, CandidateOutcome) {
    let outcome_a = evaluate_in_context(design_a, ctx);
    let outcome_b = evaluate_in_context(design_b, ctx);
    (outcome_a, outcome_b)
}

/// What [`evaluate_survivors`] (and so [`evaluate_candidate_pair`]) found.
pub(in crate::optimize) struct SurvivorEvaluation {
    /// The index into [`Self::accepted`] of the best accepted direction that also beats the
    /// score it was compared against (the first of equal scores); `None` if no direction does.
    pub(in crate::optimize) best: Option<usize>,
    /// How many directions were actually solved (0, 1 or 2).
    pub(in crate::optimize) evaluations: usize,
    /// Every accepted direction with its score, whether or not it beat the comparison
    /// score -- what a run that keeps several candidates feeds its pool.
    pub(in crate::optimize) accepted: Vec<(Design, f32)>,
}

/// Evaluates every surviving `(candidate_deg, Design)` from
/// [`select_candidate_directions`] and reduces them to the [`SurvivorEvaluation`]
/// [`evaluate_candidate_pair`] documents. Threading is
/// shaped by how many survivors there are: two are solved concurrently via
/// `std::thread::scope` natively (`wasm32` solves them sequentially instead, in the
/// same `[a, b]` order -- see [`evaluate_two_survivors`]); exactly one is solved
/// inline, no scope, no spawn; zero (both directions rejected before either was
/// solved) returns an empty evaluation immediately, starting no threads at all.
pub(in crate::optimize) fn evaluate_survivors(
    survivors: Vec<(f64, Design)>,
    ctx: &SearchContext,
    current_score: f32,
) -> SurvivorEvaluation {
    let outcomes: Vec<(f64, CandidateOutcome)> =
        if let [(deg_a, design_a), (deg_b, design_b)] = survivors.as_slice() {
            let (outcome_a, outcome_b) = evaluate_two_survivors(design_a, design_b, ctx);
            vec![(*deg_a, outcome_a), (*deg_b, outcome_b)]
        } else {
            survivors
                .into_iter()
                .map(|(deg, design)| (deg, evaluate_in_context(&design, ctx)))
                .collect()
        };

    let mut evaluations = 0usize;
    let mut best: Option<usize> = None;
    let mut accepted: Vec<(Design, f32)> = Vec::new();
    for (_candidate_deg, outcome) in outcomes {
        evaluations += 1;
        if let CandidateOutcome::Accepted { score, design } = outcome {
            if score < current_score && best.is_none_or(|index| score < accepted[index].1) {
                best = Some(accepted.len());
            }
            accepted.push((*design, score));
        }
    }
    SurvivorEvaluation {
        best,
        evaluations,
        accepted,
    }
}

/// Evaluates a free tier's two candidate directions, `original_deg ± step_deg`.
///
/// [`select_candidate_directions`] drops the unsafe ones and [`evaluate_survivors`] solves the
/// rest: concurrently on two OS threads when both survive, natively (see the module doc
/// comment's "Where the compute runs" section), and in the same order on `wasm32`.
///
/// [`SurvivorEvaluation::best`] indexes [`SurvivorEvaluation::accepted`] at the accepted
/// direction that scores below `current_score`, preferring the lower score when both qualify;
/// `None` if neither does. [`SurvivorEvaluation::evaluations`] counts every direction actually solved
/// (0, 1 or 2); a direction rejected by [`candidate_angle_is_safe`] before a
/// [`Design::solve`] is not counted.
pub(in crate::optimize) fn evaluate_candidate_pair(
    current: &Design,
    tier_index: usize,
    original_deg: f64,
    step_deg: f64,
    ctx: &SearchContext,
    current_score: f32,
) -> SurvivorEvaluation {
    let survivors =
        select_candidate_directions(current, tier_index, original_deg, step_deg, ctx.space);
    evaluate_survivors(survivors, ctx, current_score)
}
