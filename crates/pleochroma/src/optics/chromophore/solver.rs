//! Inverse solver: maps a target color (CIELAB) back to elements, fractions and treatments.
//!
//! Deterministic, staged, linear-model search:
//! - Stage `s` (1, 2, 3) enumerates every *independent* subset of `s` free items (never
//!   supersets of an earlier winner), crossed with the valid treatment combinations (none unless
//!   the request allows them), and keeps the best candidate by `cost = dE00^2 + kappa*|S|`
//!   (`kappa = 1`; garnet end members are exempt from the item count and constrained by
//!   `sum x <= 1`). The search stops after the first stage whose best `dE00 <= 1`.
//!   A request can ask for fewer or more stages ([`SolveRequest::max_items`], 1 to 8); the
//!   stages after the third use grids of 5, 4 and then 3 points per dimension.
//! - Per-item unit spectra are precomputed per subset, so one forward evaluation is
//!   `alpha_m(lambda) = base + sum_i c_i * S_i,m(lambda)` plus `exp` and the XYZ weighting (IVCT
//!   pairs are evaluated through their pairing law). Items start on a coarse log grid
//!   (24 / 8x8 / 6x6x6), then a Levenberg-Marquardt refinement in log space runs (cap 20).
//! - The amount bounds are those the resolver applies: an item's upper bound follows the treated
//!   valence split of its treatment combination, and the free items of a multi-element
//!   chromophore are scaled down together where they exceed its `conc_max` (locked partners use
//!   up part of it). A lock over its bound is infeasible ([`PhysicsSolveError::InfeasibleLocks`])
//!   in every model, treatment-bearing ones included.
//! - The winner is re-scored through the public forward resolver (WYSIWYG): the published recipe
//!   is the exactly resolved one, with the color it renders. If that color is more than 0.5 away
//!   from the linear model's, up to 5 further LM iterations use the exact resolver as the
//!   forward model; a refinement that fails (a non-finite result, an unresolved recipe, broken
//!   locks) leaves the verified recipe standing.
//! - With growth chemistry and the Fermi level following the dopants the search runs in rounds
//!   ([`FERMI_ROUNDS`] at most): amounts at a frozen Fermi level, then the Fermi level of those
//!   amounts. Every round has the evaluation budget of one search, and the round whose recipe
//!   renders closest (by the same cost) is the answer.
//! - A color those rounds do not reach gets one more search, with a co-dopant. A co-dopant has
//!   no color of its own: it moves the Fermi level, and with it the charge states of the
//!   dopants. So a candidate of that search has the Fermi level as one more unknown beside its
//!   amounts, and the co-dopant amount that holds the level there is worked out afterwards. The
//!   co-dopant is one of the candidate's items.
//! - Beside its answer a solve lists a few other recipes that come about as close
//!   ([`SolveResult::alternatives`], [`MAX_ALTERNATIVES`] at the most): the best candidates of its
//!   searches by the same cost, each of a different set of items and none of them a better one
//!   with something added. They are scored by the color they render, cost no evaluation and
//!   change nothing about the answer.
//! - Ties (`|dcost| < 1e-9`): fewer items, then lexicographic ids. No wall clock in the decision
//!   path; the result is bit-identical for identical input on one platform.
//! - A cancellation flag is polled between evaluations; a cancelled solve returns
//!   [`Cancelled`] and never a truncated result.
//! - A request can carry a [`SolveProgress`]: the search writes how far it is into it, and its
//!   caller can end the search there ([`SolveProgress::stop`]). A stopped solve answers with the
//!   closest recipe it has found, a cancelled one with nothing.

use std::sync::atomic::AtomicBool;

use super::{
    catalogue::{ChromophoreCatalogue, HostData},
    fermi::{self, FermiInput, FermiMode},
    recipe::ColorRecipe,
};
use crate::color::body_color::BodyColor;

mod body;
mod build;
mod candidate;
mod combos;
mod fantasy;
mod level;
mod lm;
mod model;
mod progress;
mod search;

pub use body::{BodyColorSolution, BodyColorTarget, solve_body_color};
pub use fantasy::{FantasySolution, solve_fantasy, solve_fantasy_lab};
pub use progress::{ProgressSnapshot, SolveProgress};

use candidate::Scored;
use model::Ctx;
use search::Search;

#[cfg(test)]
mod body_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
pub(crate) mod cost_tests;
#[cfg(test)]
mod fermi_tests;
#[cfg(test)]
mod remediation_tests;
#[cfg(test)]
mod tests;

/// A solver value (`f64`) as the `f32` the band and CMF types take.
fn f32_of(value: f64) -> f32 {
    crate::cast::f64_to_f32(value)
}

/// The evaluations one search may spend before it is cut short, unless the request asks for
/// another budget ([`SolveRequest::max_evals`]).
///
/// A growth-chemistry solve with the Fermi level following the dopants runs up to
/// [`FERMI_ROUNDS`] searches, and each of them has the budget of its own.
pub const MAX_EVALS: usize = 40_000;

/// Item-count penalty `kappa` of the cost `dE00^2 + kappa*|S|`.
const KAPPA: f64 = 1.0;
/// A stage is accepted (and the staging stops) at `dE00 <= ACCEPT_DE`.
const ACCEPT_DE: f64 = 1.0;
/// Levenberg-Marquardt iteration cap.
const LM_ITERS: usize = 20;
/// Further LM iterations on the budgeted forward model (the final re-score).
const RESCORE_ITERS: usize = 5;
/// Coarse log-grid points per dimension for subset sizes 1 to [`MAX_DEEP_SUBSET`]: fewer a
/// dimension as the dimensions grow (24, 64, 216, 625, 1024, 729, 2187 and 6561 points).
const GRID_POINTS: [usize; MAX_DEEP_SUBSET] = [24, 8, 6, 5, 4, 3, 3, 3];
/// Lower search bound relative to `conc_max`.
const C_MIN_FRAC: f64 = 1e-3;
/// Largest subset size of the usual search.
const MAX_SUBSET: usize = 3;
/// Largest subset size a request can ask for.
const MAX_DEEP_SUBSET: usize = 8;
/// The most free items one candidate combines unless the request says otherwise
/// ([`SolveRequest::max_items`]).
pub const DEFAULT_MAX_ITEMS: usize = MAX_SUBSET;
/// The most free items a request can ask one candidate to combine.
pub const MAX_ITEMS_LIMIT: usize = MAX_DEEP_SUBSET;
/// Wavelength samples, 380..=780 nm at 1 nm.
const N: usize = 401;
/// Treatments combined at once by the search.
const MAX_TREATMENTS: usize = 2;
/// Color temperature of the optional second target (the Incandescent preset).
const A_TEMP_K: f32 = 3200.0;
/// The most other recipes a solve lists beside its answer ([`SolveResult::alternatives`]).
pub const MAX_ALTERNATIVES: usize = 5;
/// Another recipe is listed while its color difference is at most this much above the answer's,
/// or [`ALTERNATIVE_SHARE`] of the answer's above it where that is more.
const ALTERNATIVE_MARGIN_DE: f64 = 2.0;
/// The share of the answer's color difference another recipe may lie above it.
const ALTERNATIVE_SHARE: f64 = 0.1;
/// The candidates a search keeps for the list of other recipes: its best and
/// [`MAX_ALTERNATIVES`] more.
const SHORTLIST: usize = MAX_ALTERNATIVES + 1;

/// The solve was cancelled through its cancellation flag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cancelled;

impl std::fmt::Display for Cancelled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("solve cancelled")
    }
}

impl std::error::Error for Cancelled {}

/// Why the physics inverse solve produced no verified recipe.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PhysicsSolveError {
    /// The caller set the cancellation flag.
    Cancelled,
    /// The catalogue does not contain the requested host.
    UnknownHost,
    /// The reference path must be positive and finite.
    InvalidReferencePath,
    /// The target, weight or a locked amount was non-finite.
    NonFiniteInput,
    /// The second target weight is negative.
    InvalidWeight,
    /// The locked inventory is unknown, negative, or exceeds a host or treatment bound.
    InfeasibleLocks,
    /// The search finished without an exact verified candidate.
    NoVerifiedRecipe {
        /// Whether the evaluation budget or an early stop curtailed the search.
        capped: bool,
        /// Why the solver could not report a verified result.
        reason: UnresolvedReason,
    },
    /// The candidate recipe could not be resolved against the catalogue.
    RecipeDidNotResolve,
    /// The resolved recipe produced a non-finite color or score.
    NonFiniteResult,
}

/// The reason a search exhausted its supply of verified recipes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UnresolvedReason {
    /// No tested treatment and inventory met the constraints.
    NoEligibleCandidate,
    /// The forward resolver refused a candidate.
    ResolutionFailed,
    /// The resolved candidate produced a non-finite color.
    NonFiniteColor,
    /// The forward evaluation budget was exhausted first.
    BudgetExhausted,
}

impl std::fmt::Display for UnresolvedReason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::NoEligibleCandidate => "no candidate met the constraints",
            Self::ResolutionFailed => "a candidate did not resolve",
            Self::NonFiniteColor => "a candidate gave a color that is not a number",
            Self::BudgetExhausted => "the evaluation budget was used up",
        })
    }
}

impl From<Cancelled> for PhysicsSolveError {
    fn from(_: Cancelled) -> Self {
        Self::Cancelled
    }
}

impl std::fmt::Display for PhysicsSolveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Cancelled => "solve cancelled",
            Self::UnknownHost => "unknown chromophore host",
            Self::InvalidReferencePath => "reference path must be positive and finite",
            Self::NonFiniteInput => "color target, weight or locked amount is non-finite",
            Self::InvalidWeight => "the second color target weight must be nonnegative",
            Self::InfeasibleLocks => "locked amounts exceed the active recipe constraints",
            Self::NoVerifiedRecipe { capped, reason } => {
                let cut_short = if *capped { " (search cut short)" } else { "" };
                return write!(f, "no verified recipe: {reason}{cut_short}");
            }
            Self::RecipeDidNotResolve => "candidate recipe could not be resolved",
            Self::NonFiniteResult => "resolved recipe produced a non-finite color or score",
        })
    }
}

impl std::error::Error for PhysicsSolveError {}

/// Which treatments the solver may combine with the elements.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TreatmentPolicy<'a> {
    /// Natural stones only: no treatment is ever added (the default).
    #[default]
    NaturalOnly,
    /// The solver may add any combination (up to two) of these catalogue treatment ids whose
    /// required elements are present.
    Allow(&'a [String]),
}

/// A full solve request (see [`solve_physics_with`]).
#[derive(Debug, Clone, Copy)]
pub struct SolveRequest<'a> {
    /// Host identifier (`"corundum"`).
    pub host_id: &'a str,
    /// Target CIELAB under D65 (Lab relative to the illuminant's own white).
    pub target_d65_lab: [f64; 3],
    /// Optional second target under Planckian 3200 K (color-change gems).
    pub target_a_lab: Option<[f64; 3]>,
    /// Weight `w_A` of the second target in `dE_D65^2 + w_A*dE_A^2` (default 1).
    pub dual_weight: f64,
    /// Reference path in mm.
    pub ref_path_mm: f32,
    /// Locked entries (id, amount in the item's unit): fixed, exempt from `kappa`.
    pub locked: &'a [(String, f64)],
    /// Treatment policy.
    pub treatments: TreatmentPolicy<'a>,
    /// Growth chemistry of the solved recipe (a host with a Fermi model). With the Fermi level
    /// following the dopants the solve alternates between amounts at a frozen Fermi level and the
    /// Fermi level of those amounts ([`FERMI_ROUNDS`] rounds at most); a fixed Fermi level is
    /// solved in one pass. `None`: the fixed valence split, as for every other host.
    pub fermi: Option<FermiInput>,
    /// The evaluations one search may spend before it is cut short: [`MAX_EVALS`] unless the
    /// caller sets another budget, `usize::MAX` for no limit. With growth chemistry and the
    /// Fermi level following the dopants every round is a search with this budget.
    pub max_evals: usize,
    /// The most free items one candidate combines, which is the last stage of the search:
    /// [`DEFAULT_MAX_ITEMS`] unless the caller asks for fewer or more, kept between 1 and
    /// [`MAX_ITEMS_LIMIT`]. Every further item multiplies the candidates, so the later stages
    /// are reached only with a budget to match.
    pub max_items: usize,
    /// Where the solve reports how far it is, and where its caller can end it early
    /// ([`SolveProgress`]); `None` for a solve nobody watches.
    pub progress: Option<&'a SolveProgress>,
}

/// Rounds of the alternating growth-chemistry solve (plan D9).
pub const FERMI_ROUNDS: usize = 5;
/// Fermi-level change (eV) below which the alternating solve has settled.
const FERMI_SETTLED_EV: f64 = 0.01;

impl<'a> SolveRequest<'a> {
    /// A natural-only, single-target request without locks.
    #[must_use]
    pub const fn new(host_id: &'a str, target_d65_lab: [f64; 3], ref_path_mm: f32) -> Self {
        Self {
            host_id,
            target_d65_lab,
            target_a_lab: None,
            dual_weight: 1.0,
            ref_path_mm,
            locked: &[],
            treatments: TreatmentPolicy::NaturalOnly,
            fermi: None,
            max_evals: MAX_EVALS,
            max_items: DEFAULT_MAX_ITEMS,
            progress: None,
        }
    }
}

/// Output of the inverse solver.
#[derive(Debug, Clone, PartialEq)]
pub struct SolveResult {
    /// Solved recipe with amounts (strength = 1.0).
    pub recipe: ColorRecipe,
    /// Achieved body color (D65, unpolarised) computed from the budgeted tensor.
    pub achieved: BodyColor,
    /// Final color difference Delta E 2000 under D65 from the target pick (budgeted tensor).
    pub delta_e: f64,
    /// Delta E 2000 under 3200 K from the second target, when one was given.
    pub delta_e_a: Option<f64>,
    /// Whether the target was reachable: the accept metric (`dE_D65`, or
    /// `sqrt(dE_D65^2 + w_A*dE_A^2)` with a second target) is `<= 1.0`.
    pub reachable: bool,
    /// Whether the search (any round of a growth-chemistry solve) was truncated by the
    /// evaluation cap.
    pub capped: bool,
    /// Forward evaluations spent.
    pub evals: usize,
    /// Other recipes that come about as close, each of a different set of items, in the order
    /// of the search's cost ([`Alternative`]); [`MAX_ALTERNATIVES`] at the most.
    pub alternatives: Vec<Alternative>,
}

/// Another recipe of a solve: a different set of items that comes about as close to the target.
///
/// A solve lists the best candidates of its searches beside its answer: each of another set of
/// items, none of them the answer or a better-ranked recipe with something added, and only while
/// the color difference stays near the answer's (within 2, or within a tenth of the answer's own
/// where that is more). The numbers are those of the color the recipe renders.
#[derive(Debug, Clone, PartialEq)]
pub struct Alternative {
    /// The recipe (strength = 1.0), with its resolved bands.
    pub recipe: ColorRecipe,
    /// The body color it renders (D65, unpolarised).
    pub achieved: BodyColor,
    /// Its color difference Delta E 2000 under D65 from the target.
    pub delta_e: f64,
    /// Its Delta E 2000 under 3200 K from the second target, when one was given.
    pub delta_e_a: Option<f64>,
    /// Whether it reaches the target: the accept metric is `<= 1.0`.
    pub reachable: bool,
}

/// Solves for element amounts in `host_id` matching `target_d65_lab` (natural stones only, not
/// cancellable). See [`solve_physics_with`] for the full interface.
///
/// # Errors
///
/// Returns a [`PhysicsSolveError`] if the request or the result is invalid.
pub fn solve_physics(
    catalogue: &ChromophoreCatalogue,
    host_id: &str,
    target_d65_lab: [f64; 3],
    target_a_lab: Option<[f64; 3]>,
    ref_path_mm: f32,
    locked_entries: &[(String, f64)],
) -> Result<SolveResult, PhysicsSolveError> {
    let request = SolveRequest {
        target_a_lab,
        locked: locked_entries,
        ..SolveRequest::new(host_id, target_d65_lab, ref_path_mm)
    };
    let never = AtomicBool::new(false);
    solve_physics_with(catalogue, &request, &never)
}

/// Staged inverse solve. `cancel` is polled between evaluations; when it is set the solve
/// returns [`PhysicsSolveError::Cancelled`] (the caller sets the flag of the superseded
/// solve).
///
/// # Errors
///
/// Returns a [`PhysicsSolveError`] on cancellation, invalid input or an invalid exact result.
pub fn solve_physics_with(
    catalogue: &ChromophoreCatalogue,
    req: &SolveRequest<'_>,
    cancel: &AtomicBool,
) -> Result<SolveResult, PhysicsSolveError> {
    if cancel.load(std::sync::atomic::Ordering::Relaxed) {
        return Err(PhysicsSolveError::Cancelled);
    }
    let host = catalogue
        .host(req.host_id)
        .ok_or(PhysicsSolveError::UnknownHost)?;
    if !req.ref_path_mm.is_finite() || req.ref_path_mm <= 0.0 {
        return Err(PhysicsSolveError::InvalidReferencePath);
    }
    if !req.target_d65_lab.iter().copied().all(f64::is_finite)
        || req
            .target_a_lab
            .is_some_and(|target| !target.into_iter().all(f64::is_finite))
        || !req.dual_weight.is_finite()
        || req.fermi.is_some_and(
            |input| matches!(input.mode, FermiMode::Fixed { ef_ev } if !ef_ev.is_finite()),
        )
        || req.locked.iter().any(|(_, amount)| !amount.is_finite())
    {
        return Err(PhysicsSolveError::NonFiniteInput);
    }
    if req.dual_weight < 0.0 {
        return Err(PhysicsSolveError::InvalidWeight);
    }
    let selectable = catalogue.selectable_elements(req.host_id);
    if req
        .locked
        .iter()
        .any(|(id, amount)| *amount < 0.0 || selectable.binary_search(id).is_err())
    {
        return Err(PhysicsSolveError::InfeasibleLocks);
    }
    let ctx = Ctx::new(
        cancel,
        req.target_d65_lab,
        req.target_a_lab,
        req.dual_weight,
        req.ref_path_mm,
    );
    let outcome = if let (Some(input), Some(_)) = (req.fermi, &host.fermi)
        && matches!(input.mode, FermiMode::FromDopants)
    {
        solve_following_the_fermi_level(catalogue, host, req, input, &ctx)
    } else {
        Search::new(catalogue, host, req, &ctx).run()
    };
    if cancel.load(std::sync::atomic::Ordering::Relaxed) {
        return Err(PhysicsSolveError::Cancelled);
    }
    outcome
}

/// The growth-chemistry solve with the Fermi level following the dopants: solve the amounts
/// at a frozen Fermi level (a linear problem, as without growth chemistry), move the Fermi level
/// to the one those amounts give, and repeat until it settles or [`FERMI_ROUNDS`] are spent.
///
/// Every round is a search of its own with its own evaluation budget, and every round's recipe is
/// scored with the Fermi level following its own amounts, which is the color the stone renders.
/// The answer is the round with the lowest cost by that score (the later one on a tie), so a round
/// that the cap cut short, or that the moved Fermi level made worse, never replaces a better one.
///
/// A color the rounds do not reach gets one more search, with a co-dopant
/// ([`Search::run_with_co_dopant`]). Its recipe is scored like a round's and is the answer only
/// where it costs less: the co-dopant is one more item.
fn solve_following_the_fermi_level(
    catalogue: &ChromophoreCatalogue,
    host: &HostData,
    req: &SolveRequest<'_>,
    input: FermiInput,
    ctx: &Ctx<'_>,
) -> Result<SolveResult, PhysicsSolveError> {
    let base = Search::new(catalogue, host, req, ctx);
    if req.max_evals < 2 * SHORTLIST + 3 {
        return base.run();
    }
    let adjudication = SHORTLIST + 1;
    let budget = req.max_evals - adjudication;
    let round_request = SolveRequest {
        max_evals: budget,
        ..*req
    };
    let judge_request = SolveRequest {
        max_evals: adjudication,
        ..*req
    };
    let mut initial = ColorRecipe::new(&host.id, catalogue.data_version);
    for (id, amount) in &base.locked {
        if !initial.set_amount(id, *amount) {
            return Err(PhysicsSolveError::NonFiniteInput);
        }
    }
    initial.fermi = Some(input);
    let mut ef = fermi::recipe_state(catalogue, &initial)
        .ok_or(PhysicsSolveError::RecipeDidNotResolve)?
        .natural_ef_ev;
    let stopped = || req.progress.is_some_and(SolveProgress::stop_requested);
    let mut best: Option<(SolveResult, f64)> = None;
    let mut last_failure = PhysicsSolveError::InfeasibleLocks;
    let mut capped = false;
    let mut pool: Vec<Scored> = Vec::new();

    for _ in 0..FERMI_ROUNDS {
        let frozen = SolveRequest {
            fermi: Some(FermiInput {
                mode: FermiMode::Fixed { ef_ev: ef },
                ..input
            }),
            ..round_request
        };
        let found = match Search::new(catalogue, host, &frozen, ctx).run_counted() {
            Ok(found) => found,
            Err(PhysicsSolveError::Cancelled) => return Err(PhysicsSolveError::Cancelled),
            Err(error) => {
                capped |= matches!(
                    error,
                    PhysicsSolveError::NoVerifiedRecipe { capped: true, .. }
                );
                last_failure = error;
                break;
            }
        };
        let judge = Search::new(catalogue, host, &judge_request, ctx);
        let mut next_recipe = found.result.recipe.clone();
        next_recipe.fermi = Some(input);
        let next = fermi::recipe_state(catalogue, &next_recipe)
            .ok_or(PhysicsSolveError::RecipeDidNotResolve)?
            .natural_ef_ev;
        let settled = (next - ef).abs() < FERMI_SETTLED_EV;
        accept_growth_result(&judge, found, &mut best, &mut pool, &mut capped)?;
        ef = next;
        if settled || stopped() {
            break;
        }
    }
    if best.as_ref().is_none_or(|(res, _)| !res.reachable)
        && !stopped()
        && let Some(levels) = base.co_dopant_range(&input)
    {
        let with = Search::new(catalogue, host, &round_request, ctx);
        match with.run_with_co_dopant(input, levels) {
            Ok(found) => {
                let judge = Search::new(catalogue, host, &judge_request, ctx);
                accept_growth_result(&judge, found, &mut best, &mut pool, &mut capped)?;
            }
            Err(PhysicsSolveError::Cancelled) => return Err(PhysicsSolveError::Cancelled),
            Err(error) => {
                capped |= matches!(
                    error,
                    PhysicsSolveError::NoVerifiedRecipe { capped: true, .. }
                );
                last_failure = error;
            }
        }
    }
    let Some((mut result, _)) = best else {
        return Search::new(catalogue, host, req, ctx)
            .run()
            .map_err(|error| {
                if matches!(error, PhysicsSolveError::InfeasibleLocks) {
                    last_failure
                } else {
                    error
                }
            });
    };
    result.capped = capped || stopped();
    result.evals = ctx.evals();
    result.alternatives = base.alternatives(&result, pool);
    Ok(result)
}

fn accept_growth_result(
    judge: &Search<'_>,
    found: candidate::Found,
    best: &mut Option<(SolveResult, f64)>,
    pool: &mut Vec<Scored>,
    capped: &mut bool,
) -> Result<(), PhysicsSolveError> {
    let (mut verified, counted) = (found.result, found.counted);
    *capped |= verified.capped;
    verified.recipe.fermi = judge.req.fermi;
    match judge.rescore(&mut verified, counted) {
        Ok(cost) if best.as_ref().is_none_or(|(_, held)| cost <= *held) => {
            *best = Some((verified, cost));
        }
        Err(PhysicsSolveError::Cancelled) => return Err(PhysicsSolveError::Cancelled),
        Err(PhysicsSolveError::NoVerifiedRecipe { capped: true, .. }) => *capped = true,
        _ => {}
    }
    for candidate in found.listed {
        if let Some(scored) = judge.scored(&candidate) {
            if best.as_ref().is_none_or(|(_, held)| scored.cost < *held) {
                let a = &scored.alternative;
                *best = Some((
                    SolveResult {
                        recipe: a.recipe.clone(),
                        achieved: a.achieved,
                        delta_e: a.delta_e,
                        delta_e_a: a.delta_e_a,
                        reachable: a.reachable,
                        capped: *capped,
                        evals: judge.ctx.evals(),
                        alternatives: Vec::new(),
                    },
                    scored.cost,
                ));
            }
            pool.push(scored);
        }
    }
    Ok(())
}
