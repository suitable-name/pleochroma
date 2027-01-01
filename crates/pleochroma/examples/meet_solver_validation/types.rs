//! Shared record types for the meet-solver validation harness: the `AscRow` input record,
//! the `ConstraintKind`/`TierResult` per-tier classification, and the `DesignResult`
//! per-design accumulator.

use pleochroma::{
    geometry::meet_solver::{SolveError, SolveStrategy},
    observation::{Observation, ObservationReason},
};

/// Worker count for the parallel solve: the machine's parallelism. Results are re-slotted by
/// row index, so the statistics do not depend on it.
pub fn thread_count() -> usize {
    std::thread::available_parallelism().map_or(16, std::num::NonZero::get)
}

/// One `.asc` schedule row loaded from the database (defined with the catalogue reader).
pub use pleochroma_example_support::meet_solver_db::AscRow;

/// The kind of information that determined a tier's constraint, before any bootstrap
/// fallback. Used only for reporting: separates what the schedule stated from what the
/// solver inferred.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConstraintKind {
    /// The schedule states the tier's scale reference.
    ScaleReference,
    /// The tier meets named references.
    MeetNamed,
    /// The tier meets existing geometry without names.
    MeetExisting,
}

/// Outcome of solving one tier.
#[derive(Clone)]
pub struct TierResult {
    /// Strategy the solver used for this tier.
    pub strategy: SolveStrategy,
    /// Relative mast error against the recorded mast.
    pub rel_err: Observation<f64>,
    /// Kind of information that determined the constraint.
    pub kind: ConstraintKind,
    /// Only for `kind == ConstraintKind::MeetNamed`: `Some(true)` if every name in the
    /// stated `"Meet <names>"` resolves to a known tier (via the same `resolve_names` logic
    /// the solver uses; see `classify_named_resolution`), `Some(false)` if any does not,
    /// `None` otherwise. Meet text is free prose and most names do not resolve, so the
    /// resolved and unresolved buckets are reported separately.
    pub named_resolved: Option<bool>,
    /// Whether the solver settled this tier through its resolved named references, from the
    /// solver's `SolvedTierFacts`.
    pub used_named: bool,
    /// For a rank-1 fallback on a tier with resolved refs, from the solver's `SolvedTierFacts`:
    /// 'u' = refs not settled at release, 'n' = no incident feasible level, ' ' = not a
    /// named fallback.
    pub fallback_cause: char,
}

/// Which [`ConstraintKind`]s appear anywhere in a design's tiers, for the per-design bucket counts
/// (a design can and often does mix kinds).
#[derive(Default, Clone, Copy)]
pub struct KindsPresent {
    /// Some tier is `MeetNamed`.
    pub meet_named: bool,
    /// Some tier is `MeetExisting`.
    pub meet_existing: bool,
    /// Some tier is `ScaleReference`.
    pub scale_reference: bool,
}

impl KindsPresent {
    /// The kinds that occur in `kinds`.
    pub fn of(kinds: &[ConstraintKind]) -> Self {
        Self {
            meet_named: kinds.contains(&ConstraintKind::MeetNamed),
            meet_existing: kinds.contains(&ConstraintKind::MeetExisting),
            scale_reference: kinds.contains(&ConstraintKind::ScaleReference),
        }
    }
}

/// How a design's blocks got their anchors.
#[derive(Clone, Copy, Default)]
pub struct Anchoring {
    /// True iff at least one block (crown, pavilion or girdle) had no stated scale-reference
    /// tier, so the harness had to bootstrap one from that block's first tier's real mast (see
    /// `solve_one`).
    pub no_scale_reference: bool,
    /// Only for [`solve_one_ratio_anchored`]'s results: true iff every block that needed an
    /// anchor got it from a printed `C/W` or `P/W` ratio or a stated scale reference. False
    /// when any block fell back to its tier-0 recorded mast.
    pub fully_ratio_anchored: bool,
}

/// Everything one design's solve contributes to the aggregate report.
///
/// Produced by [`solve_one`], which is the unit of work parallelized across `thread_count()`
/// workers.
pub struct DesignResult {
    /// The schedule parsed successfully.
    pub parse_ok: bool,
    /// The solve thread unwound before it returned an observation.
    pub panicked: bool,
    /// How the blocks got their anchors. Only meaningful when `parse_ok`.
    pub anchoring: Anchoring,
    /// Per-tier outcomes.
    pub tier_results: Vec<TierResult>,
    /// Worst observed meet-derived tier's error and coverage of the design.
    pub worst_err: Observation<f64>,
    /// Whether the solver refused the request before producing any tiers.
    pub solve_error: Option<SolveError>,
    /// Which kinds appear anywhere in this design's tiers.
    pub kinds: KindsPresent,
    /// Verified reports only ([`solve_one_verified`], [`solve_one_ratio_anchored_verified`]):
    /// the repair search's accounting. `None` for the other reports.
    pub verify: Option<pleochroma::geometry::meet_solver::VerifiedSolveReport>,
}

impl Default for DesignResult {
    fn default() -> Self {
        Self {
            parse_ok: false,
            panicked: false,
            anchoring: Anchoring::default(),
            tier_results: Vec::new(),
            worst_err: Observation::unavailable(ObservationReason::NoSamples, 0),
            solve_error: None,
            kinds: KindsPresent::default(),
            verify: None,
        }
    }
}
