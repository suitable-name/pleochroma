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
//!   up part of it). The returned recipe is passed through [`ColorRecipe::clamp_amounts`].
//! - The winner is re-scored through [`resolve`] (WYSIWYG); if the band budget moved `dE00` by
//!   more than 0.5, up to 5 further LM iterations use the budgeted tensor as the forward model.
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

#![expect(
    clippy::suboptimal_flops,
    clippy::needless_range_loop,
    clippy::many_single_char_names,
    reason = "index-parallel spectra and the textbook normal equations read better than mul_add/iterator chains"
)]

use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
};

use super::{
    catalogue::{ChromophoreCatalogue, ChromophoreData, HostData},
    fermi::{self, FermiInput, FermiMode},
    recipe::{ColorRecipe, ResolvedBands},
    resolve::{Removal, apply_treatments, effective_concentration, resolve},
};
use crate::{
    color::{
        body_color::{BodyColor, Illuminant, body_colors, delta_e_2000_residual, xyz_to_lab},
        cie1931::cie_1931_cmf,
    },
    optics::absorption::{AbsorptionBand, legacy_rgb_bands},
};

/// A solver value (`f64`) as the `f32` the band and CMF types take.
#[expect(
    clippy::cast_possible_truncation,
    reason = "bands and CMF inputs are f32; wavelengths, widths and peaks are in the normal float range"
)]
const fn f32_of(value: f64) -> f32 {
    value as f32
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

/// How far a running solve is, and its caller's way to end it early: shared between the thread
/// that solves and the one that shows it.
///
/// The solver writes the counters as it goes and decides nothing by them, so a watched solve
/// gives the result of an unwatched one. [`Self::stop`] is the one thing that changes a solve:
/// the search ends where it is and answers with the closest recipe it has found.
#[derive(Debug)]
pub struct SolveProgress {
    search: AtomicUsize,
    with_co_dopant: AtomicBool,
    stage_items: AtomicUsize,
    stage_done: AtomicUsize,
    stage_total: AtomicUsize,
    evals: AtomicUsize,
    /// The bits of the smallest accept metric a search has held (infinite before the first).
    closest: AtomicU64,
    stop: AtomicBool,
}

/// What a [`SolveProgress`] held when it was read.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProgressSnapshot {
    /// The search the solve is in, counted from 1 (0: none has begun).
    ///
    /// A solve without growth chemistry is one search; one whose Fermi level follows the dopants
    /// runs a search a round and, for a color the rounds do not reach, one more with a co-dopant.
    pub search: usize,
    /// Whether that search is the one with a co-dopant.
    pub with_co_dopant: bool,
    /// The items one recipe of the running stage combines (0: no stage has begun).
    pub stage_items: usize,
    /// The combinations of the stage that are done.
    pub stage_done: usize,
    /// All combinations of the stage.
    pub stage_total: usize,
    /// The evaluations the solve has spent.
    pub evals: usize,
    /// The smallest color difference a search has held so far, `None` before the first.
    ///
    /// It is the accept metric: with a second target the weighted combination of the two.
    pub closest_delta_e: Option<f64>,
}

impl Default for SolveProgress {
    fn default() -> Self {
        Self::new()
    }
}

impl SolveProgress {
    /// The progress of a solve that has not begun.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            search: AtomicUsize::new(0),
            with_co_dopant: AtomicBool::new(false),
            stage_items: AtomicUsize::new(0),
            stage_done: AtomicUsize::new(0),
            stage_total: AtomicUsize::new(0),
            evals: AtomicUsize::new(0),
            closest: AtomicU64::new(f64::INFINITY.to_bits()),
            stop: AtomicBool::new(false),
        }
    }

    /// Asks the solve to end where it is and answer with the closest recipe it has found.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    /// Whether [`Self::stop`] was called.
    #[must_use]
    pub fn stop_requested(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    /// The counters as they are now.
    #[must_use]
    pub fn snapshot(&self) -> ProgressSnapshot {
        let closest = f64::from_bits(self.closest.load(Ordering::Relaxed));
        ProgressSnapshot {
            search: self.search.load(Ordering::Relaxed),
            with_co_dopant: self.with_co_dopant.load(Ordering::Relaxed),
            stage_items: self.stage_items.load(Ordering::Relaxed),
            stage_done: self.stage_done.load(Ordering::Relaxed),
            stage_total: self.stage_total.load(Ordering::Relaxed),
            evals: self.evals.load(Ordering::Relaxed),
            closest_delta_e: closest.is_finite().then_some(closest),
        }
    }

    /// A search begins: one more, with no stage yet.
    fn begin_search(&self, with_co_dopant: bool) {
        self.search.fetch_add(1, Ordering::Relaxed);
        self.with_co_dopant.store(with_co_dopant, Ordering::Relaxed);
        self.begin_stage(0, 0);
    }

    /// A stage begins: recipes of `items` items, `total` combinations of them.
    fn begin_stage(&self, items: usize, total: usize) {
        self.stage_items.store(items, Ordering::Relaxed);
        self.stage_done.store(0, Ordering::Relaxed);
        self.stage_total.store(total, Ordering::Relaxed);
    }

    /// One combination of the stage is done, after `evals` evaluations of the whole solve.
    fn combination_done(&self, evals: usize) {
        self.stage_done.fetch_add(1, Ordering::Relaxed);
        self.evals.store(evals, Ordering::Relaxed);
    }

    /// A search holds a recipe whose accept metric is `metric`.
    fn found(&self, metric: f64) {
        if metric < f64::from_bits(self.closest.load(Ordering::Relaxed)) {
            self.closest.store(metric.to_bits(), Ordering::Relaxed);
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
#[must_use]
pub fn solve_physics(
    catalogue: &ChromophoreCatalogue,
    host_id: &str,
    target_d65_lab: [f64; 3],
    target_a_lab: Option<[f64; 3]>,
    ref_path_mm: f32,
    locked_entries: &[(String, f64)],
) -> SolveResult {
    let request = SolveRequest {
        target_a_lab,
        locked: locked_entries,
        ..SolveRequest::new(host_id, target_d65_lab, ref_path_mm)
    };
    let never = AtomicBool::new(false);
    solve_physics_with(catalogue, &request, &never)
        .unwrap_or_else(|Cancelled| unreachable!("a flag that nobody sets cannot cancel"))
}

/// Staged inverse solve. `cancel` is polled between evaluations; when it is set the solve
/// returns `Err(Cancelled)` (latest request wins: the caller sets the flag of the superseded
/// solve).
///
/// # Errors
///
/// [`Cancelled`] if `cancel` was set during the solve.
pub fn solve_physics_with(
    catalogue: &ChromophoreCatalogue,
    req: &SolveRequest<'_>,
    cancel: &AtomicBool,
) -> Result<SolveResult, Cancelled> {
    // An unknown host, or a reference path that is not finite and positive (every residual would
    // be NaN, or the stone colorless or brighter than white): nothing to search.
    let host = catalogue
        .host(req.host_id)
        .filter(|_| req.ref_path_mm.is_finite() && req.ref_path_mm > 0.0);
    let Some(host) = host else {
        return Ok(SolveResult {
            recipe: ColorRecipe::new(req.host_id, catalogue.data_version),
            achieved: BodyColor {
                xyz: [0.0; 3],
                lab: [0.0; 3],
                srgb: [0; 3],
                out_of_gamut: false,
            },
            delta_e: 100.0,
            delta_e_a: req.target_a_lab.map(|_| 100.0),
            reachable: false,
            capped: false,
            evals: 0,
            alternatives: Vec::new(),
        });
    };
    let ctx = Ctx::new(
        cancel,
        req.target_d65_lab,
        req.target_a_lab,
        req.dual_weight,
        req.ref_path_mm,
    );
    if let (Some(input), Some(_)) = (req.fermi, &host.fermi)
        && matches!(input.mode, FermiMode::FromDopants)
    {
        return solve_following_the_fermi_level(catalogue, host, req, input, &ctx);
    }
    Search::new(catalogue, host, req, &ctx).run()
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
) -> Result<SolveResult, Cancelled> {
    let following = |mut recipe: ColorRecipe| {
        recipe.fermi = Some(input);
        recipe
    };
    let mut locked = ColorRecipe::new(&host.id, catalogue.data_version);
    for (id, v) in req.locked {
        locked.set_amount(id, *v);
    }
    let ef_of = |recipe: ColorRecipe| {
        fermi::recipe_state(catalogue, &following(recipe)).map(|s| s.natural_ef_ev)
    };
    let mut ef =
        ef_of(locked).unwrap_or_else(|| host.fermi.as_ref().map_or(0.0, |f| f.reference_ef_ev));
    // Scores the recipe of a search as it renders; it runs no search of its own.
    let judge = Search::new(catalogue, host, req, ctx);
    let stopped = || req.progress.is_some_and(SolveProgress::stop_requested);
    let mut best: Option<(SolveResult, f64)> = None;
    let mut capped = false;
    // The best candidates of every search, as the recipes they are with the level following.
    let mut pool: Vec<Scored> = Vec::new();
    for _ in 0..FERMI_ROUNDS {
        let frozen = SolveRequest {
            fermi: Some(FermiInput {
                mode: FermiMode::Fixed { ef_ev: ef },
                ..input
            }),
            ..*req
        };
        let found = Search::new(catalogue, host, &frozen, ctx).run_counted()?;
        pool.extend(found.listed.iter().filter_map(|cand| judge.scored(cand)));
        let (mut res, counted) = (found.result, found.counted);
        capped |= res.capped;
        let next = ef_of(res.recipe.clone()).unwrap_or(ef);
        let settled = (next - ef).abs() < FERMI_SETTLED_EV;
        res.recipe = following(res.recipe);
        let cost = judge.rescore(&mut res, counted);
        if best.as_ref().is_none_or(|(_, held)| cost <= *held) {
            best = Some((res, cost));
        }
        ef = next;
        if settled || stopped() {
            break;
        }
    }
    if best.as_ref().is_some_and(|(res, _)| !res.reachable)
        && !stopped()
        && let Some(levels) = judge.co_dopant_range(&input)
    {
        let with = Search::new(catalogue, host, req, ctx);
        let found = with.run_with_co_dopant(input, levels)?;
        pool.extend(found.listed.iter().filter_map(|cand| judge.scored(cand)));
        let (mut res, counted) = (found.result, found.counted);
        capped |= res.capped;
        let cost = judge.rescore(&mut res, counted);
        if best.as_ref().is_none_or(|(_, held)| cost < *held) {
            best = Some((res, cost));
        }
    }
    let Some((mut res, _)) = best else {
        return Search::new(catalogue, host, req, ctx).run();
    };
    if let Ok((tensor, _)) = resolve(&res.recipe, catalogue) {
        res.recipe.resolved_bands = ResolvedBands::from_tensor(&tensor);
    }
    res.capped = capped;
    res.evals = ctx.evals();
    res.alternatives = judge.alternatives(&res, pool);
    Ok(res)
}

// ---------------------------------------------------------------------------------------------
// Evaluation context and linear model
// ---------------------------------------------------------------------------------------------

/// Illuminant-weighted color-matching functions at 1 nm, normalised so a colorless stone has
/// `Y = 1` (identical to `body_color`'s integration).
struct Observer {
    w: [[f64; N]; 3],
    white: [f64; 3],
}

impl Observer {
    fn new(ill: Illuminant) -> Self {
        let mut w = [[0.0; N]; 3];
        let mut white_y = 0.0;
        for i in 0..N {
            let lambda = 380.0 + i as f64;
            let cmf = cie_1931_cmf(f32_of(lambda));
            let s = ill.spectral_power(lambda);
            for k in 0..3 {
                w[k][i] = s * f64::from(cmf[k]);
            }
            white_y += w[1][i];
        }
        let norm = if white_y > 1e-12 { white_y } else { 1.0 };
        let mut white = [0.0; 3];
        for k in 0..3 {
            for i in 0..N {
                w[k][i] /= norm;
                white[k] += w[k][i];
            }
        }
        white[1] = 1.0;
        Self { w, white }
    }

    fn lab(&self, xyz: [f64; 3]) -> [f64; 3] {
        xyz_to_lab(xyz, self.white)
    }
}

/// Targets, observers, evaluation counter and cancellation token of one solve.
struct Ctx<'a> {
    cancel: &'a AtomicBool,
    evals: Cell<usize>,
    d65: Observer,
    a: Option<Observer>,
    target_d65: [f64; 3],
    target_a: Option<[f64; 3]>,
    w_a: f64,
    path_mm: f64,
}

/// The residual vector of an evaluation: `|r|^2 = dE_D65^2 + w_A*dE_A^2`.
type Resid = [f64; 6];

impl<'a> Ctx<'a> {
    fn new(
        cancel: &'a AtomicBool,
        target_d65: [f64; 3],
        target_a: Option<[f64; 3]>,
        w_a: f64,
        path_mm: f32,
    ) -> Self {
        Self {
            cancel,
            evals: Cell::new(0),
            d65: Observer::new(Illuminant::D65),
            a: target_a.map(|_| Observer::new(Illuminant::Planckian(A_TEMP_K))),
            target_d65,
            target_a,
            w_a: if w_a.is_finite() { w_a.max(0.0) } else { 1.0 },
            path_mm: f64::from(path_mm),
        }
    }

    const fn evals(&self) -> usize {
        self.evals.get()
    }

    /// Counts one evaluation and polls the cancellation flag.
    fn tick(&self) -> Result<(), Cancelled> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err(Cancelled);
        }
        self.evals.set(self.evals.get() + 1);
        Ok(())
    }

    /// Residuals from the unpolarised Lab values under D65 (and 3200 K).
    fn residual(&self, lab_d65: [f64; 3], lab_a: Option<[f64; 3]>) -> Resid {
        let mut r = [0.0; 6];
        let d = delta_e_2000_residual(self.target_d65, lab_d65);
        r[..3].copy_from_slice(&d);
        if let (Some(t), Some(l)) = (self.target_a, lab_a) {
            let da = delta_e_2000_residual(t, l);
            let s = self.w_a.sqrt();
            for k in 0..3 {
                r[3 + k] = s * da[k];
            }
        }
        r
    }

    /// `(dE_D65, dE_A, accept metric)` of a residual.
    fn metrics(&self, r: &Resid) -> (f64, Option<f64>, f64) {
        let sq = |s: &[f64]| s.iter().map(|x| x * x).sum::<f64>();
        let de = sq(&r[..3]).sqrt();
        let de_a =
            (self.target_a.is_some() && self.w_a > 0.0).then(|| (sq(&r[3..]) / self.w_a).sqrt());
        let combined = sq(r).sqrt();
        (de, de_a.or_else(|| self.target_a.map(|_| 0.0)), combined)
    }

    /// Lab values (D65, optional 3200 K) of the unpolarised transmittance of `alpha`
    /// (`modes * N` absorption coefficients in mm^-1).
    fn labs(&self, alpha: &[f64], modes: usize) -> ([f64; 3], Option<[f64; 3]>) {
        let mut xd = [0.0; 3];
        let mut xa = [0.0; 3];
        let dual = self.a.is_some();
        let path = self.path_mm;
        for i in 0..N {
            let t0 = (-alpha[i] * path).exp();
            let t = match modes {
                1 => t0,
                2 => (2.0 * t0 + (-alpha[N + i] * path).exp()) / 3.0,
                _ => (t0 + (-alpha[N + i] * path).exp() + (-alpha[2 * N + i] * path).exp()) / 3.0,
            };
            for k in 0..3 {
                xd[k] += t * self.d65.w[k][i];
            }
            if let Some(obs) = &self.a
                && dual
            {
                for k in 0..3 {
                    xa[k] += t * obs.w[k][i];
                }
            }
        }
        (self.d65.lab(xd), self.a.as_ref().map(|obs| obs.lab(xa)))
    }
}

/// An IVCT pair chromophore whose weight follows its pairing law (evaluated per call).
struct PairTerm<'h> {
    chromo: &'h ChromophoreData,
    /// The elements the pair needs in the recipe (`ChromophoreData::pair_elements`).
    elements: Vec<String>,
    spectrum: Vec<f64>,
}

/// One free item of a subset: its unit spectrum per mode and its bounds.
struct Item {
    id: String,
    end_member: bool,
    c_min: f64,
    c_max: f64,
    spectrum: Vec<f64>,
    /// Spectrum per unit of `c^2` (pair-enhanced `quadratic_coeff` bands), if any.
    quad: Option<Vec<f64>>,
}

/// The summed bound of one multi-element chromophore (`HostData::summed_caps`): its free items
/// may add up to `cap` at most, as the resolver scales them down together beyond that.
struct SumCap {
    /// `(index into Model::items, factor from the item's unit into the chromophore's unit)`.
    items: Vec<(usize, f64)>,
    /// The chromophore's `conc_max` minus the converted amounts of its locked elements (>= 0).
    cap: f64,
}

/// The linear forward model of one (subset, treatment combination).
struct Model<'h> {
    host: Option<&'h HostData>,
    modes: usize,
    base: Vec<f64>,
    items: Vec<Item>,
    pairs: Vec<PairTerm<'h>>,
    /// `split`/`created` for the pair law, from the treatment combination.
    treated: Option<super::resolve::Treated>,
    /// Amounts keyed by element id (locked entries fixed, free entries updated per call).
    amounts: BTreeMap<String, f64>,
    /// Sum of the locked end-member fractions.
    locked_em_sum: f64,
    /// Summed bounds of the multi-element chromophores that have a free item.
    sum_caps: Vec<SumCap>,
    /// The free amounts after the summed caps (allocated once, refilled per call).
    c_capped: Vec<f64>,
    scratch: Vec<f64>,
}

impl Model<'_> {
    /// Fills `c_capped` with `c`, scaled down where the free items of a multi-element chromophore
    /// add up to more than its cap (the same rule as `HostData::cap_summed_amounts`, which the
    /// resolver applies).
    fn capped(&mut self, c: &[f64]) {
        self.c_capped.clear();
        self.c_capped.extend_from_slice(c);
        for cap in &self.sum_caps {
            let sum: f64 = cap
                .items
                .iter()
                .map(|&(idx, factor)| self.c_capped[idx] * factor)
                .sum();
            if sum > cap.cap * (1.0 + 1e-9) {
                let scale = if cap.cap > 0.0 { cap.cap / sum } else { 0.0 };
                for &(idx, _) in &cap.items {
                    self.c_capped[idx] *= scale;
                }
            }
        }
    }

    /// Evaluates the model at free amounts `c`.
    fn eval(&mut self, ctx: &Ctx<'_>, c: &[f64]) -> Result<Resid, Cancelled> {
        ctx.tick()?;
        self.capped(c);
        self.scratch.clear();
        self.scratch.extend_from_slice(&self.base);
        for (item, &ci) in self.items.iter().zip(&self.c_capped) {
            for (a, s) in self.scratch.iter_mut().zip(&item.spectrum) {
                *a += ci * s;
            }
            if let Some(q) = &item.quad {
                for (a, s) in self.scratch.iter_mut().zip(q) {
                    *a += ci * ci * s;
                }
            }
            if !self.pairs.is_empty() {
                self.amounts.insert(item.id.clone(), ci);
            }
        }
        if let (Some(host), Some(treated)) = (self.host, &self.treated) {
            for pair in &self.pairs {
                let present = |id: &str| self.amounts.get(id).is_some_and(|v| *v > 0.0);
                if !pair.elements.iter().all(|e| present(e)) {
                    continue;
                }
                let w = effective_concentration(host, pair.chromo, &self.amounts, treated);
                if w.is_finite() && w > 0.0 {
                    for (a, s) in self.scratch.iter_mut().zip(&pair.spectrum) {
                        *a += w * s;
                    }
                }
            }
        }
        let (d, a) = ctx.labs(&self.scratch, self.modes);
        Ok(ctx.residual(d, a))
    }
}

fn dot(r: &Resid) -> f64 {
    r.iter().map(|x| x * x).sum()
}

// ---------------------------------------------------------------------------------------------
// Levenberg-Marquardt in log space
// ---------------------------------------------------------------------------------------------

/// The most free items of a candidate: the size the Levenberg-Marquardt arrays are made for.
const LM_DIM: usize = MAX_DEEP_SUBSET;

/// Solves the symmetric `n x n` system `a x = b` (`n <= LM_DIM`: the leading block of the
/// arrays) by Gaussian elimination with partial pivoting; `None` when singular.
fn solve_small(
    n: usize,
    matrix: &[[f64; LM_DIM]; LM_DIM],
    mut b: [f64; LM_DIM],
) -> Option<[f64; LM_DIM]> {
    let mut a = *matrix;
    for col in 0..n {
        let piv = (col..n).max_by(|&i, &j| a[i][col].abs().total_cmp(&a[j][col].abs()))?;
        if a[piv][col].abs() < 1e-300 {
            return None;
        }
        a.swap(col, piv);
        b.swap(col, piv);
        for row in (col + 1)..n {
            let f = a[row][col] / a[col][col];
            for k in col..n {
                a[row][k] -= f * a[col][k];
            }
            b[row] -= f * b[col];
        }
    }
    let mut x = [0.0; LM_DIM];
    for row in (0..n).rev() {
        let mut s = b[row];
        for k in (row + 1)..n {
            s -= a[row][k] * x[k];
        }
        x[row] = s / a[row][row];
    }
    x.iter().all(|v| v.is_finite()).then_some(x)
}

/// Projected Levenberg-Marquardt on `u` (log amounts) with box bounds, a finite-difference
/// Jacobian and Marquardt scaling; at most `iters` iterations. Returns the best point and its
/// squared residual.
fn lm_log<F>(
    mut u: Vec<f64>,
    lo: &[f64],
    hi: &[f64],
    iters: usize,
    project: &dyn Fn(&mut [f64]),
    f: &mut F,
) -> Result<(Vec<f64>, f64), Cancelled>
where
    F: FnMut(&[f64]) -> Result<Resid, Cancelled>,
{
    const H: f64 = 1e-3;
    const MAX_STEP: f64 = 2.0;
    let n = u.len();
    let mut r = f(&u)?;
    let mut cost = dot(&r);
    let mut lambda = 1e-2;
    for _ in 0..iters {
        if cost < 1e-10 {
            break;
        }
        let mut jac = [[0.0; 6]; LM_DIM];
        for j in 0..n {
            let mut up = u.clone();
            let h = if u[j] + H > hi[j] { -H } else { H };
            up[j] += h;
            let rp = f(&up)?;
            for k in 0..6 {
                jac[j][k] = (rp[k] - r[k]) / h;
            }
        }
        let mut jtj = [[0.0; LM_DIM]; LM_DIM];
        let mut jtr = [0.0; LM_DIM];
        for i in 0..n {
            for j in 0..n {
                jtj[i][j] = (0..6).map(|k| jac[i][k] * jac[j][k]).sum();
            }
            jtr[i] = (0..6).map(|k| jac[i][k] * r[k]).sum();
        }
        let mut accepted = false;
        let mut step_norm = 0.0;
        let mut gain = 0.0;
        for _ in 0..4 {
            let mut a = jtj;
            for i in 0..n {
                a[i][i] += lambda * jtj[i][i].max(1e-9);
            }
            let rhs = jtr.map(|v| -v);
            if let Some(delta) = solve_small(n, &a, rhs) {
                let mut un = u.clone();
                for j in 0..n {
                    un[j] = (u[j] + delta[j].clamp(-MAX_STEP, MAX_STEP)).clamp(lo[j], hi[j]);
                }
                project(&mut un);
                for j in 0..n {
                    un[j] = un[j].clamp(lo[j], hi[j]);
                }
                let rn = f(&un)?;
                let cn = dot(&rn);
                if cn < cost {
                    step_norm = (0..n).map(|j| (un[j] - u[j]).powi(2)).sum::<f64>().sqrt();
                    gain = cost - cn;
                    u = un;
                    r = rn;
                    cost = cn;
                    lambda = (lambda / 3.0).max(1e-7);
                    accepted = true;
                    break;
                }
            }
            lambda *= 5.0;
        }
        if !accepted || step_norm < 1e-6 || gain < 1e-9 * cost.max(1e-12) {
            break;
        }
    }
    Ok((u, cost))
}

// ---------------------------------------------------------------------------------------------
// Search
// ---------------------------------------------------------------------------------------------

/// A scored candidate: an item subset with amounts and a treatment combination.
#[derive(Debug, Clone)]
struct Candidate {
    ids: Vec<String>,
    amounts: Vec<f64>,
    treatments: Vec<String>,
    de: f64,
    de_a: Option<f64>,
    /// Accept metric (`dE_D65` or the weighted combination).
    metric: f64,
    /// `metric^2 + kappa*counted`.
    cost: f64,
    /// `1e-6 * sum ln(c_i / c_max,i)` (smaller concentrations preferred within one size).
    tiebreak: f64,
    /// The items the cost counts: the free ones that are not end members.
    counted: usize,
}

impl Candidate {
    /// Whether `self` beats `other`: lower cost; ties (1e-9) fewer items, then lexicographic ids.
    fn beats(&self, other: &Self) -> bool {
        let same_size = self.ids.len() == other.ids.len();
        let (a, b) = if same_size {
            (self.cost + self.tiebreak, other.cost + other.tiebreak)
        } else {
            (self.cost, other.cost)
        };
        if (a - b).abs() >= 1e-9 {
            return a < b;
        }
        if !same_size {
            return self.ids.len() < other.ids.len();
        }
        (&self.ids, &self.treatments) < (&other.ids, &other.treatments)
    }

    /// Whether `self` is `other` with something added: it holds every item of `other` (or the
    /// same items) under the same treatments.
    fn adds_to(&self, other: &Self) -> bool {
        self.treatments == other.treatments && other.ids.iter().all(|id| self.ids.contains(id))
    }
}

/// The best candidates of a search, the best first, each of a different set of items.
///
/// A candidate that only adds items to a better one of the list is not kept: it is that recipe
/// with something more in it, which nobody would choose over it.
#[derive(Debug, Default)]
struct Shortlist {
    kept: Vec<Candidate>,
}

impl Shortlist {
    /// Takes `cand` into the list where it ranks, if it ranks among the first [`SHORTLIST`].
    fn offer(&mut self, cand: &Candidate) {
        let at = self
            .kept
            .iter()
            .position(|held| cand.beats(held))
            .unwrap_or(self.kept.len());
        if at >= SHORTLIST || self.kept[..at].iter().any(|better| cand.adds_to(better)) {
            return;
        }
        let mut behind = self.kept.split_off(at);
        behind.retain(|worse| !worse.adds_to(cand));
        self.kept.push(cand.clone());
        self.kept.append(&mut behind);
        self.kept.truncate(SHORTLIST);
    }
}

/// What a search found.
struct Found {
    /// Its answer.
    result: SolveResult,
    /// The items the cost of the answer counts: its free items that are not end members.
    counted: usize,
    /// Its best candidates, the answer's own first: what the other recipes are made of.
    listed: Vec<Candidate>,
}

/// A candidate as the recipe it stands for, scored by the color that recipe renders.
struct Scored {
    alternative: Alternative,
    /// The accept metric of the rendered color.
    metric: f64,
    /// `metric^2 + kappa*counted`, the cost the searches rank by.
    cost: f64,
}

struct Search<'a> {
    cat: &'a ChromophoreCatalogue,
    host: &'a HostData,
    req: &'a SolveRequest<'a>,
    ctx: &'a Ctx<'a>,
    modes: usize,
    /// Unit spectra of single chromophores per (treatment key, chromophore index).
    unit_cache: RefCell<BTreeMap<(String, usize), Vec<f64>>>,
    locked: BTreeMap<String, f64>,
    /// The evaluations the context had counted when this search was made. Its budget (the
    /// request's `max_evals`) counts from there, so every round of a growth-chemistry solve
    /// has one.
    started: usize,
}

impl<'a> Search<'a> {
    fn new(
        cat: &'a ChromophoreCatalogue,
        host: &'a HostData,
        req: &'a SolveRequest<'a>,
        ctx: &'a Ctx<'a>,
    ) -> Self {
        let modes = match host.optical.as_str() {
            "biaxial" => 3,
            "uniaxial" => 2,
            _ => 1,
        };
        let mut locked = BTreeMap::new();
        for (id, amount) in req.locked {
            if amount.is_finite() {
                locked.insert(id.clone(), amount.clamp(0.0, host.element_conc_max(id)));
            }
        }
        // The resolver scales locked elements of a multi-element chromophore down together too.
        host.cap_summed_amounts(&mut locked);
        Self {
            cat,
            host,
            req,
            ctx,
            modes,
            unit_cache: RefCell::new(BTreeMap::new()),
            locked,
            started: ctx.evals(),
        }
    }

    /// Whether the search may add `id`: on a host with a Fermi model, a recipe without growth
    /// chemistry keeps to the elements of the fixed split and the compensators (the Fermi-only
    /// elements are dark there), and one with growth chemistry leaves the co-dopants out: they
    /// have no color and act through the Fermi level, which the search with a co-dopant covers
    /// ([`Self::run_with_co_dopant`]).
    fn searched(&self, id: &str) -> bool {
        let Some(fermi) = &self.host.fermi else {
            return true;
        };
        let Some(e) = fermi.element(id) else {
            return true;
        };
        if self.req.fermi.is_some() {
            return !e.co_dopant;
        }
        self.host.colors_without_growth_chemistry(id)
    }

    fn run(&self) -> Result<SolveResult, Cancelled> {
        let found = self.run_counted()?;
        let scored = found
            .listed
            .iter()
            .filter_map(|cand| self.scored(cand))
            .collect();
        let mut result = found.result;
        result.alternatives = self.alternatives(&result, scored);
        Ok(result)
    }

    /// The candidate as the recipe it stands for with this request, scored by the color that
    /// recipe renders ([`Self::exact_residual`]). `None` when the recipe does not resolve.
    fn scored(&self, cand: &Candidate) -> Option<Scored> {
        let mut recipe = self.make_recipe(&cand.ids, &cand.amounts, &cand.treatments);
        let (r, achieved) = self.exact_residual(&recipe)?;
        let (delta_e, delta_e_a, metric) = self.ctx.metrics(&r);
        if let Ok((tensor, _)) = resolve(&recipe, self.cat) {
            recipe.resolved_bands = ResolvedBands::from_tensor(&tensor);
        }
        Some(Scored {
            alternative: Alternative {
                recipe,
                achieved,
                delta_e,
                delta_e_a,
                reachable: metric <= ACCEPT_DE,
            },
            metric,
            cost: metric * metric + KAPPA * cand.counted as f64,
        })
    }

    /// The other recipes of a solve whose answer is `best`, chosen from the scored candidates of
    /// its searches ([`near_alternatives`]).
    fn alternatives(&self, best: &SolveResult, scored: Vec<Scored>) -> Vec<Alternative> {
        let second = best.delta_e_a.unwrap_or(0.0);
        let metric = (best.delta_e * best.delta_e + self.ctx.w_a * second * second).sqrt();
        near_alternatives(&best.recipe, metric, scored)
    }

    /// The search: its answer, the number of items the cost of the answer counts (its free items
    /// that are not end members) and its best candidates ([`Found`]).
    fn run_counted(&self) -> Result<Found, Cancelled> {
        let free = self.free_ids();
        let progress = self.req.progress;
        if let Some(progress) = progress {
            progress.begin_search(false);
        }

        let mut best = self.baseline()?;
        let mut listed = Shortlist::default();
        listed.offer(&best);
        if let Some(progress) = progress {
            progress.found(best.metric);
        }
        let mut capped = false;
        let budget = self.req.max_evals;
        // The last stage: the most items the request lets one candidate combine.
        let deepest = self.req.max_items.clamp(1, MAX_DEEP_SUBSET);
        let reserve = finalise_reserve(deepest);
        if best.metric > ACCEPT_DE {
            'stages: for size in 1..=deepest.min(free.len()) {
                if let Some(progress) = progress {
                    progress.begin_stage(size, binomial(free.len(), size));
                }
                // The usual stages list their subsets as they always did; a stage of more
                // items can have too many to hold at once.
                let all: Box<dyn Iterator<Item = Vec<usize>>> = if size <= MAX_SUBSET {
                    Box::new(subsets(free.len(), size).into_iter())
                } else {
                    Box::new(Combinations::new(free.len(), size))
                };
                for subset in all {
                    let ids: Vec<&String> = subset.iter().map(|&i| &free[i]).collect();
                    for combo in self.treatment_combos(&ids) {
                        // The caller ended the search: the best so far is the answer.
                        if self.stop_requested() {
                            capped = true;
                            break 'stages;
                        }
                        // Never start a candidate that could overrun the cap (the worst case of
                        // one candidate plus the final re-scoring is bounded). The budget is
                        // this search's own: it counts from where the search began.
                        let spent = self.ctx.evals() - self.started;
                        if spent + candidate_bound(size) + reserve > budget {
                            capped = true;
                            break 'stages;
                        }
                        let cand = self.optimise(&ids, &combo)?;
                        listed.offer(&cand);
                        if cand.beats(&best) {
                            best = cand;
                        }
                    }
                    if let Some(progress) = progress {
                        progress.found(best.metric);
                        progress.combination_done(self.ctx.evals());
                    }
                }
                if best.metric <= ACCEPT_DE {
                    break;
                }
            }
        }
        Ok(Found {
            result: self.finalise(&best, capped)?,
            counted: best.counted,
            listed: listed.kept,
        })
    }

    /// The ids the search may add, in the catalogue's order: selectable, not locked, with room
    /// in the host, and searched ([`Self::searched`]).
    fn free_ids(&self) -> Vec<String> {
        self.cat
            .selectable_elements(&self.host.id)
            .into_iter()
            .filter(|id| !self.locked.contains_key(id) && self.host.element_conc_max(id) > 0.0)
            .filter(|id| self.searched(id))
            .collect()
    }

    /// Whether the caller asked the solve to end with what it has ([`SolveProgress::stop`]).
    fn stop_requested(&self) -> bool {
        self.req.progress.is_some_and(SolveProgress::stop_requested)
    }

    /// Whether the search may add the co-dopant `id` or raise its amount: it is not a locked
    /// entry, and the host gives it room.
    fn addable_co_dopant(&self, id: &str) -> bool {
        !self.locked.contains_key(id) && self.host.element_conc_max(id) > 0.0
    }

    /// The Fermi levels a co-dopant can hold a recipe of this request at: from the lowest (an
    /// acceptor at its bound) to the highest (a donor at its bound), worked out for the locked
    /// entries alone.
    ///
    /// `None` on a host without a Fermi model, and where no co-dopant may be added or none moves
    /// the level.
    fn co_dopant_range(&self, input: &FermiInput) -> Option<(f64, f64)> {
        let gap = self.host.fermi.as_ref()?.band_gap_ev;
        let addable = |id: &str| self.addable_co_dopant(id);
        let towards = |target: f64| {
            fermi::co_dopant_towards(self.host, &self.locked, input, &[], target, &addable)
                .map(|moved| moved.ef_ev)
        };
        let (lowest, highest) = (towards(0.0)?, towards(gap)?);
        (highest - lowest > FERMI_SETTLED_EV).then_some((lowest, highest))
    }

    /// The search with a co-dopant, for a recipe whose Fermi level follows its dopants.
    ///
    /// A co-dopant has no color of its own: it moves the Fermi level, and with it the charge
    /// states of the dopants. So a candidate here has the Fermi level as one more unknown beside
    /// its amounts, searched between `levels` ([`Self::co_dopant_range`]), and the co-dopant that
    /// holds the level there is worked out afterwards ([`Self::realise`]). The co-dopant is one
    /// of the candidate's items: the stage of `size` items tries the subsets of `size - 1`
    /// dopants. Budget, staging and the answer are those of [`Self::run_counted`].
    fn run_with_co_dopant(
        &self,
        input: FermiInput,
        levels: (f64, f64),
    ) -> Result<Found, Cancelled> {
        let free = self.free_ids();
        let progress = self.req.progress;
        if let Some(progress) = progress {
            progress.begin_search(true);
        }
        // The locks alone, at the Fermi level they give.
        let own = fermi::natural_ef(self.host, &self.locked, &input, &[]).unwrap_or(levels.0);
        let mut best = {
            let mut model = self.build_model_at(&[], &[], Some(fixed_at(input, own)));
            let r = model.eval(self.ctx, &[])?;
            self.candidate(&model, &r, &[], Vec::new())
        };
        let mut listed = Shortlist::default();
        listed.offer(&best);
        if let Some(progress) = progress {
            progress.found(best.metric);
        }
        let mut capped = false;
        let budget = self.req.max_evals;
        let deepest = self.req.max_items.clamp(1, MAX_DEEP_SUBSET);
        let reserve = finalise_reserve(deepest) + REALISE_EVALS;
        if best.metric > ACCEPT_DE {
            'stages: for size in 1..=deepest.min(free.len() + 1) {
                let dopants = size - 1;
                if let Some(progress) = progress {
                    progress.begin_stage(size, binomial(free.len(), dopants));
                }
                let all: Box<dyn Iterator<Item = Vec<usize>>> = if dopants <= MAX_SUBSET {
                    Box::new(subsets(free.len(), dopants).into_iter())
                } else {
                    Box::new(Combinations::new(free.len(), dopants))
                };
                for subset in all {
                    let ids: Vec<&String> = subset.iter().map(|&i| &free[i]).collect();
                    for combo in self.treatment_combos(&ids) {
                        if self.stop_requested() {
                            capped = true;
                            break 'stages;
                        }
                        let spent = self.ctx.evals() - self.started;
                        if spent + candidate_bound(size) + reserve > budget {
                            capped = true;
                            break 'stages;
                        }
                        let found = self.optimise_with_level(&ids, &combo, input, levels, &best)?;
                        if let Some(cand) = found {
                            listed.offer(&cand);
                            if cand.beats(&best) {
                                best = cand;
                            }
                        }
                    }
                    if let Some(progress) = progress {
                        progress.found(best.metric);
                        progress.combination_done(self.ctx.evals());
                    }
                }
                if best.metric <= ACCEPT_DE {
                    break;
                }
            }
        }
        Ok(Found {
            result: self.finalise(&best, capped)?,
            counted: best.counted,
            listed: listed.kept,
        })
    }

    /// Coarse grid, then LM, over the amounts of `ids` and the Fermi level between `levels`, for
    /// one (subset, treatments) of the search with a co-dopant.
    ///
    /// The optimum becomes a recipe through [`Self::realise`]. `None` when even the optimum,
    /// counted without a co-dopant, costs more than `best` (a recipe whose own dopants put it
    /// outside `levels` is the business of the rounds, not of this search).
    fn optimise_with_level(
        &self,
        ids: &[&String],
        combo: &[String],
        input: FermiInput,
        levels: (f64, f64),
        best: &Candidate,
    ) -> Result<Option<Candidate>, Cancelled> {
        let n = ids.len();
        let points = GRID_POINTS[n];
        let mut model = LevelModel {
            search: self,
            ids,
            combo,
            input,
            held: None,
        };
        // The bounds do not move with the Fermi level: its split leaves no species empty.
        let (lo, hi, end_members, allowed) = {
            let first = model.at(levels.0);
            let lo: Vec<f64> = first.items.iter().map(|i| i.c_min.ln()).collect();
            let hi: Vec<f64> = first.items.iter().map(|i| i.c_max.ln()).collect();
            let end_members: Vec<bool> = first.items.iter().map(|i| i.end_member).collect();
            (lo, hi, end_members, (1.0 - first.locked_em_sum).max(0.0))
        };

        // Coarse grid over the Fermi level and the log amounts: the best cell is the LM start.
        let mut start = lo.clone();
        start.push(levels.0 / LEVEL_UNIT_EV);
        let mut start_cost = f64::INFINITY;
        for step in 0..points {
            let level = levels.0 + (levels.1 - levels.0) * step as f64 / (points - 1) as f64;
            let at_level = model.at(level);
            let mut idx = vec![0usize; n];
            'grid: loop {
                let u: Vec<f64> = (0..n)
                    .map(|j| lo[j] + (hi[j] - lo[j]) * idx[j] as f64 / (points - 1) as f64)
                    .collect();
                let em_sum: f64 = end_members
                    .iter()
                    .zip(&u)
                    .filter(|(e, _)| **e)
                    .map(|(_, x)| x.exp())
                    .sum();
                if em_sum <= allowed + 1e-12 {
                    let c: Vec<f64> = u.iter().map(|x| x.exp()).collect();
                    let cost = dot(&at_level.eval(self.ctx, &c)?);
                    if cost < start_cost {
                        start_cost = cost;
                        start = u;
                        start.push(level / LEVEL_UNIT_EV);
                    }
                }
                for j in (0..n).rev() {
                    idx[j] += 1;
                    if idx[j] < points {
                        continue 'grid;
                    }
                    idx[j] = 0;
                }
                break;
            }
        }

        // The refinement takes the Fermi level as its last unknown.
        let mut lo_x = lo;
        lo_x.push(levels.0 / LEVEL_UNIT_EV);
        let mut hi_x = hi;
        hi_x.push(levels.1 / LEVEL_UNIT_EV);
        let ctx = self.ctx;
        let (x, _) = {
            let project = |x: &mut [f64]| project_end_members(&end_members, allowed, x);
            let mut f = |x: &[f64]| {
                let c: Vec<f64> = x[..n].iter().map(|v| v.exp()).collect();
                model.at(x[n] * LEVEL_UNIT_EV).eval(ctx, &c)
            };
            lm_log(start, &lo_x, &hi_x, LM_ITERS, &project, &mut f)?
        };
        let c: Vec<f64> = x[..n].iter().map(|v| v.exp()).collect();
        let level = x[n] * LEVEL_UNIT_EV;
        let r = model.at(level).eval(self.ctx, &c)?;
        let metric = self.ctx.metrics(&r).2;
        let counted = end_members.iter().filter(|e| !**e).count();
        if metric * metric + KAPPA * counted as f64 > best.cost + 1e-6 {
            return Ok(None);
        }
        self.realise(&mut model, &c, level).map(Some)
    }

    /// The recipes that can have the amounts `c` of the model's items near the Fermi level
    /// `level`, as candidates, and the better of the two.
    ///
    /// Without a co-dopant the recipe sits at the level its amounts give. With the co-dopant that
    /// moves the level towards `level` it sits there, or as near as the co-dopant's bound brings
    /// it. Each is scored at the level it really has, and the co-dopant is one more item.
    fn realise(
        &self,
        model: &mut LevelModel<'_, 'a>,
        c: &[f64],
        level: f64,
    ) -> Result<Candidate, Cancelled> {
        let (ids, combo, input) = (model.ids, model.combo, model.input);
        let mut amounts = self.locked.clone();
        for (id, &amount) in ids.iter().zip(c) {
            amounts.insert((*id).clone(), amount);
        }
        let addable = |id: &str| self.addable_co_dopant(id);
        let moved = fermi::co_dopant_towards(self.host, &amounts, &input, combo, level, &addable);
        let own = moved.as_ref().map_or(level, |m| m.natural_ef_ev);
        let plain = {
            let at_own = model.at(own);
            let r = at_own.eval(self.ctx, c)?;
            self.candidate(at_own, &r, c, combo.to_vec())
        };
        let Some((co, held)) = moved.and_then(|m| m.co_dopant.map(|co| (co, m.ef_ev))) else {
            return Ok(plain);
        };
        let with = {
            let at_held = model.at(held);
            let r = at_held.eval(self.ctx, c)?;
            let mut cand = self.candidate(at_held, &r, c, combo.to_vec());
            let bound = self.host.element_conc_max(&co.element).max(co.amount);
            cand.tiebreak += 1e-6 * (co.amount / bound).max(1e-300).ln();
            cand.ids.push(co.element);
            cand.amounts.push(co.amount);
            cand.counted += 1;
            cand.cost += KAPPA;
            cand
        };
        Ok(if with.beats(&plain) { with } else { plain })
    }

    /// The locks alone (size 0).
    fn baseline(&self) -> Result<Candidate, Cancelled> {
        let mut model = self.build_model(&[], &[]);
        let r = model.eval(self.ctx, &[])?;
        Ok(self.candidate(&model, &r, &[], Vec::new()))
    }

    fn candidate(
        &self,
        model: &Model<'_>,
        r: &Resid,
        c: &[f64],
        treatments: Vec<String>,
    ) -> Candidate {
        let (de, de_a, metric) = self.ctx.metrics(r);
        let counted = model.items.iter().filter(|i| !i.end_member).count();
        Candidate {
            ids: model.items.iter().map(|i| i.id.clone()).collect(),
            amounts: c.to_vec(),
            treatments,
            de,
            de_a,
            metric,
            cost: metric * metric + KAPPA * counted as f64,
            counted,
            tiebreak: 1e-6
                * model
                    .items
                    .iter()
                    .zip(c)
                    .map(|(i, &x)| (x / i.c_max).max(1e-300).ln())
                    .sum::<f64>(),
        }
    }

    /// Valid treatment combinations for a subset: the empty one, plus (when allowed) every
    /// combination of up to [`MAX_TREATMENTS`] allowed treatments whose required elements are
    /// present (free subset or non-zero locks).
    fn treatment_combos(&self, ids: &[&String]) -> Vec<Vec<String>> {
        let mut combos = vec![Vec::new()];
        let TreatmentPolicy::Allow(allowed) = self.req.treatments else {
            return combos;
        };
        let mut present: Vec<&str> = ids.iter().map(|s| s.as_str()).collect();
        present.extend(
            self.locked
                .iter()
                .filter(|(_, v)| **v > 0.0)
                .map(|(k, _)| k.as_str()),
        );
        let valid: Vec<String> = self
            .cat
            .selectable_treatments(&self.host.id, &present)
            .into_iter()
            .filter(|t| allowed.contains(&t.id))
            .map(|t| t.id.clone())
            .collect();
        for size in 1..=MAX_TREATMENTS.min(valid.len()) {
            for sub in subsets(valid.len(), size) {
                combos.push(sub.into_iter().map(|i| valid[i].clone()).collect());
            }
        }
        combos
    }

    /// Unit spectrum (`modes * N`, mm^-1 per unit of effective concentration) of one chromophore.
    fn unit_spectrum(&self, key: &str, idx: usize, removals: Option<&Vec<Removal>>) -> Vec<f64> {
        let cache_key = (key.to_string(), idx);
        if let Some(v) = self.unit_cache.borrow().get(&cache_key) {
            return v.clone();
        }
        let v = unit_spectrum_of(
            &self.host.chromophores[idx],
            removals,
            &self.host.optical,
            self.modes,
            false,
        );
        self.unit_cache.borrow_mut().insert(cache_key, v.clone());
        v
    }

    /// Builds the linear model of `ids` under the treatment combination `combo`, with the
    /// request's growth chemistry.
    fn build_model(&self, ids: &[&String], combo: &[String]) -> Model<'a> {
        self.build_model_at(ids, combo, self.req.fermi)
    }

    /// Builds the linear model of `ids` under the treatment combination `combo` and the growth
    /// chemistry `fermi`.
    ///
    /// The model is linear in the amounts where `fermi` holds the Fermi level fixed (or is
    /// `None`): a level that follows the amounts would move with them.
    #[expect(
        clippy::too_many_lines,
        reason = "one pass assembling the base, pair and per-element spectra of a model"
    )]
    fn build_model_at(
        &self,
        ids: &[&String],
        combo: &[String],
        fermi: Option<FermiInput>,
    ) -> Model<'a> {
        let host = self.host;
        let key = combo.join("+");
        let mut stub = ColorRecipe::new(&host.id, self.cat.data_version);
        stub.treatments = combo.to_vec();
        stub.fermi = fermi;
        let len = self.modes * N;

        // Elements present: free subset and non-zero locks.
        let mut present: Vec<(&str, bool)> = ids.iter().map(|s| (s.as_str(), true)).collect();
        present.extend(
            self.locked
                .iter()
                .filter(|(_, v)| **v > 0.0)
                .map(|(k, _)| (k.as_str(), false)),
        );

        // Treatment state with every present element at an epsilon amount (gates `requires`).
        let eps: BTreeMap<String, f64> = present
            .iter()
            .map(|(id, _)| ((*id).to_string(), 1e-100))
            .collect();
        let mut warnings = Vec::new();
        let treated0 = apply_treatments(host, &stub, &eps, &mut warnings);

        let mut base = vec![0.0; len];
        let mut pairs = Vec::new();
        for (idx, chromo) in host.chromophores.iter().enumerate() {
            if !chromo.is_offered() {
                continue;
            }
            match chromo.kind.as_str() {
                "intrinsic" => {
                    let u = self.unit_spectrum(&key, idx, treated0.removals.get(&chromo.id));
                    add_scaled(&mut base, &u, 1.0);
                }
                "ivct_pair" if chromo.partners.len() == 2 => {
                    let elements: Vec<String> = chromo
                        .pair_elements()
                        .into_iter()
                        .map(str::to_string)
                        .collect();
                    if elements.iter().all(|e| present.iter().any(|(p, _)| p == e)) {
                        let spectrum =
                            self.unit_spectrum(&key, idx, treated0.removals.get(&chromo.id));
                        pairs.push(PairTerm {
                            chromo,
                            elements,
                            spectrum,
                        });
                    }
                }
                _ => {}
            }
        }

        // Per-element unit spectra by probing the (linear) effective concentrations.
        let mut element_spectrum: BTreeMap<&str, Vec<f64>> = BTreeMap::new();
        let mut element_quad: BTreeMap<&str, Vec<f64>> = BTreeMap::new();
        for (el, _) in &present {
            let mut probe = eps.clone();
            probe.insert((*el).to_string(), 1.0);
            let treated = apply_treatments(host, &stub, &probe, &mut warnings);
            let mut spectrum = vec![0.0; len];
            let mut quad = vec![0.0; len];
            let mut has_quad = false;
            for (idx, chromo) in host.chromophores.iter().enumerate() {
                if !chromo.is_offered() || matches!(chromo.kind.as_str(), "intrinsic" | "ivct_pair")
                {
                    continue;
                }
                let k = effective_concentration(host, chromo, &probe, &treated);
                if k.is_finite() && k > 1e-12 {
                    let u = self.unit_spectrum(&key, idx, treated.removals.get(&chromo.id));
                    add_scaled(&mut spectrum, &u, k);
                    if chromo.usable_bands().any(|b| b.quadratic_coeff.is_some()) {
                        // c_eff = k * c, so the quadratic term is k^2 * c^2 * unit_quad.
                        let uq = unit_spectrum_of(
                            chromo,
                            treated.removals.get(&chromo.id),
                            &host.optical,
                            self.modes,
                            true,
                        );
                        add_scaled(&mut quad, &uq, k * k);
                        has_quad = true;
                    }
                }
            }
            element_spectrum.insert(el, spectrum);
            if has_quad {
                element_quad.insert(el, quad);
            }
        }

        let mut amounts = BTreeMap::new();
        let mut locked_em_sum = 0.0;
        for (id, &v) in &self.locked {
            if v > 0.0 {
                if let Some(s) = element_spectrum.get(id.as_str()) {
                    add_scaled(&mut base, s, v);
                }
                if let Some(q) = element_quad.get(id.as_str()) {
                    add_scaled(&mut base, q, v * v);
                }
                if host.end_members.iter().any(|m| &m.id == id && !m.colorless) {
                    locked_em_sum += v;
                }
                amounts.insert(id.clone(), v);
            }
        }

        let mut items = Vec::new();
        for id in ids {
            // The bound under the combination's treated split (the strike lowers the copper bound
            // of a glass to the colloid's), as the resolver clamps. A free id always has a positive
            // untreated bound, and the log grid needs `c_min > 0`, so a zero falls back to it.
            let mut c_max = host.element_conc_max_split(id, &treated0.split);
            if c_max <= 0.0 {
                c_max = host.element_conc_max(id);
            }
            items.push(Item {
                id: (*id).clone(),
                end_member: host.end_members.iter().any(|m| &m.id == *id),
                c_min: C_MIN_FRAC * c_max,
                c_max,
                spectrum: element_spectrum
                    .remove(id.as_str())
                    .unwrap_or_else(|| vec![0.0; len]),
                quad: element_quad.remove(id.as_str()),
            });
        }

        let sum_caps = self.sum_caps(&items);
        let c_capped = Vec::with_capacity(items.len());
        Model {
            host: Some(host),
            modes: self.modes,
            base,
            items,
            pairs,
            treated: Some(treated0),
            amounts,
            locked_em_sum,
            sum_caps,
            c_capped,
            scratch: Vec::with_capacity(len),
        }
    }

    /// The summed caps of the multi-element chromophores (`HostData::summed_caps`) that have at
    /// least one free item: the free items with their factor into the chromophore's unit, and
    /// the chromophore's `conc_max` minus what its locked elements already use.
    fn sum_caps(&self, items: &[Item]) -> Vec<SumCap> {
        let host = self.host;
        let mut out = Vec::new();
        for (chromo, n_own) in host.summed_caps() {
            let Some(max) = chromo.conc_max else { continue };
            let mut free = Vec::new();
            let mut cap = max;
            for (pos, element) in chromo.elements.iter().enumerate() {
                if chromo.elements[..pos].contains(element) {
                    continue;
                }
                let Some(factor) = host.to_unit_factor(element, n_own) else {
                    continue;
                };
                if let Some(idx) = items.iter().position(|item| &item.id == element) {
                    free.push((idx, factor));
                } else if let Some(&locked) = self.locked.get(element) {
                    cap -= locked.max(0.0) * factor;
                }
            }
            if !free.is_empty() {
                out.push(SumCap {
                    items: free,
                    cap: cap.max(0.0),
                });
            }
        }
        out
    }

    /// Coarse log grid, then LM, for one (subset, treatments).
    fn optimise(&self, ids: &[&String], combo: &[String]) -> Result<Candidate, Cancelled> {
        let mut model = self.build_model(ids, combo);
        let n = model.items.len();
        let lo: Vec<f64> = model.items.iter().map(|i| i.c_min.ln()).collect();
        let hi: Vec<f64> = model.items.iter().map(|i| i.c_max.ln()).collect();
        let points = GRID_POINTS[n - 1];
        let allowed = (1.0 - model.locked_em_sum).max(0.0);

        // Coarse log grid: best cell is the single LM start.
        let mut best_u = lo.clone();
        let mut best_cost = f64::INFINITY;
        let mut idx = vec![0usize; n];
        'grid: loop {
            let u: Vec<f64> = (0..n)
                .map(|j| lo[j] + (hi[j] - lo[j]) * idx[j] as f64 / (points - 1) as f64)
                .collect();
            let em_sum: f64 = model
                .items
                .iter()
                .zip(&u)
                .filter(|(i, _)| i.end_member)
                .map(|(_, x)| x.exp())
                .sum();
            if em_sum <= allowed + 1e-12 {
                let c: Vec<f64> = u.iter().map(|x| x.exp()).collect();
                let cost = dot(&model.eval(self.ctx, &c)?);
                if cost < best_cost {
                    best_cost = cost;
                    best_u = u;
                }
            }
            for j in (0..n).rev() {
                idx[j] += 1;
                if idx[j] < points {
                    continue 'grid;
                }
                idx[j] = 0;
            }
            break;
        }

        let ctx = self.ctx;
        let (u, _) = {
            let proj_items: Vec<bool> = model.items.iter().map(|i| i.end_member).collect();
            let project = |u: &mut [f64]| {
                let sum: f64 = proj_items
                    .iter()
                    .zip(u.iter())
                    .filter(|(e, _)| **e)
                    .map(|(_, &x)| x.exp())
                    .sum();
                if sum > allowed && sum > 0.0 {
                    let shift = (allowed.max(1e-12) / sum).ln();
                    for (e, x) in proj_items.iter().zip(u.iter_mut()) {
                        if *e {
                            *x += shift;
                        }
                    }
                }
            };
            let mut f = |u: &[f64]| {
                let c: Vec<f64> = u.iter().map(|x| x.exp()).collect();
                model.eval(ctx, &c)
            };
            lm_log(best_u, &lo, &hi, LM_ITERS, &project, &mut f)?
        };
        let c: Vec<f64> = u.iter().map(|x| x.exp()).collect();
        let r = model.eval(self.ctx, &c)?;
        Ok(self.candidate(&model, &r, &c, combo.to_vec()))
    }

    /// The recipe of the locks and the free amounts `c` under `treatments`. It ends with
    /// [`ColorRecipe::clamp_amounts`], so the reported amounts are the ones the resolver uses (the
    /// bounds under the treated split and the summed caps of multi-element chromophores), which
    /// the linear model applied to its free amounts the same way.
    fn make_recipe(&self, ids: &[String], c: &[f64], treatments: &[String]) -> ColorRecipe {
        let mut recipe = ColorRecipe::new(&self.host.id, self.cat.data_version);
        recipe.reference_path_mm = self.req.ref_path_mm;
        recipe.treatments = treatments.to_vec();
        recipe.fermi = self.req.fermi;
        for (id, v) in &self.locked {
            recipe.set_amount(id, *v);
        }
        for (id, &v) in ids.iter().zip(c) {
            if v > 1e-9 {
                recipe.set_amount(id, v);
            }
        }
        recipe.clamp_amounts(self.cat);
        recipe
    }

    /// Exact residual of a recipe through `resolve` and the budgeted tensor.
    fn exact_residual(&self, recipe: &ColorRecipe) -> Option<(Resid, BodyColor)> {
        let (tensor, _) = resolve(recipe, self.cat).ok()?;
        let path = f64::from(recipe.reference_path_mm);
        let d65 = body_colors(&tensor, path, Illuminant::D65).unpolarised;
        let lab_a = self.ctx.target_a.map(|_| {
            body_colors(&tensor, path, Illuminant::Planckian(A_TEMP_K))
                .unpolarised
                .lab
        });
        Some((self.ctx.residual(d65.lab, lab_a), d65))
    }

    /// Scores `res` by the color its recipe renders ([`Self::exact_residual`]) and writes that
    /// color and its distances into it.
    ///
    /// Returns the cost the search ranks candidates by, for `counted` items; infinite when the
    /// recipe does not resolve (`res` then keeps the score it came with).
    fn rescore(&self, res: &mut SolveResult, counted: usize) -> f64 {
        let Some((r, d65)) = self.exact_residual(&res.recipe) else {
            return f64::INFINITY;
        };
        let (de, de_a, metric) = self.ctx.metrics(&r);
        res.delta_e = de;
        res.delta_e_a = de_a;
        res.reachable = metric <= ACCEPT_DE;
        res.achieved = d65;
        metric * metric + KAPPA * counted as f64
    }

    /// Re-scores the best candidate through [`resolve`] (what is rendered) and assembles the
    /// result.
    fn finalise(&self, best: &Candidate, capped: bool) -> Result<SolveResult, Cancelled> {
        let ids = best.ids.clone();
        let c = best.amounts.clone();
        let mut recipe = self.make_recipe(&ids, &c, &best.treatments);
        let mut exact = self.exact_residual(&recipe);

        // The band budget moved the color: refine on the budgeted forward model.
        if let Some((r, _)) = &exact
            && (self.ctx.metrics(r).2 - best.metric).abs() > 0.5
            && !ids.is_empty()
        {
            let model = self.build_model(&ids.iter().collect::<Vec<_>>(), &best.treatments);
            let lo: Vec<f64> = model.items.iter().map(|i| i.c_min.ln()).collect();
            let hi: Vec<f64> = model.items.iter().map(|i| i.c_max.ln()).collect();
            let allowed = (1.0 - model.locked_em_sum).max(0.0);
            let em: Vec<bool> = model.items.iter().map(|i| i.end_member).collect();
            let project = |u: &mut [f64]| {
                let sum: f64 = em
                    .iter()
                    .zip(u.iter())
                    .filter(|(e, _)| **e)
                    .map(|(_, &x)| x.exp())
                    .sum();
                if sum > allowed && sum > 0.0 {
                    let shift = (allowed.max(1e-12) / sum).ln();
                    for (e, x) in em.iter().zip(u.iter_mut()) {
                        if *e {
                            *x += shift;
                        }
                    }
                }
            };
            let mut f = |u: &[f64]| {
                self.ctx.tick()?;
                let c: Vec<f64> = u.iter().map(|x| x.exp()).collect();
                let rec = self.make_recipe(&ids, &c, &best.treatments);
                Ok(self.exact_residual(&rec).map_or([1e3; 6], |(r, _)| r))
            };
            let u0: Vec<f64> = c
                .iter()
                .zip(lo.iter().zip(&hi))
                .map(|(x, (l, h))| x.ln().clamp(*l, *h))
                .collect();
            let (u, _) = lm_log(u0, &lo, &hi, RESCORE_ITERS, &project, &mut f)?;
            let c2: Vec<f64> = u.iter().map(|x| x.exp()).collect();
            let rec2 = self.make_recipe(&ids, &c2, &best.treatments);
            if let Some(e2) = self.exact_residual(&rec2)
                && exact.as_ref().is_none_or(|e1| dot(&e2.0) < dot(&e1.0))
            {
                recipe = rec2;
                exact = Some(e2);
            }
        }

        let (delta_e, delta_e_a, metric, achieved) = match exact {
            Some((r, d65)) => {
                let (de, de_a, m) = self.ctx.metrics(&r);
                (de, de_a, m, d65)
            }
            None => (
                best.de,
                best.de_a,
                best.metric,
                BodyColor {
                    xyz: [0.0; 3],
                    lab: [0.0; 3],
                    srgb: [0; 3],
                    out_of_gamut: false,
                },
            ),
        };
        if let Ok((tensor, _)) = resolve(&recipe, self.cat) {
            recipe.resolved_bands = ResolvedBands::from_tensor(&tensor);
        }
        Ok(SolveResult {
            recipe,
            achieved,
            delta_e,
            delta_e_a,
            reachable: metric <= ACCEPT_DE,
            capped,
            evals: self.ctx.evals(),
            alternatives: Vec::new(),
        })
    }
}

/// The other recipes a solve lists beside its answer `best`, whose accept metric is
/// `best_metric`.
///
/// Out of `scored`, in the order of their cost: up to [`MAX_ALTERNATIVES`] recipes whose color
/// difference is near the answer's and that are not the answer, or a closer listed recipe, with
/// something added. That also leaves out the answer's own set of items where another round of a
/// growth-chemistry solve found it again.
fn near_alternatives(
    best: &ColorRecipe,
    best_metric: f64,
    mut scored: Vec<Scored>,
) -> Vec<Alternative> {
    if !best_metric.is_finite() {
        return Vec::new();
    }
    scored.sort_by(|a, b| a.cost.total_cmp(&b.cost));
    let near = best_metric + ALTERNATIVE_MARGIN_DE.max(ALTERNATIVE_SHARE * best_metric);
    let mut kept: Vec<Alternative> = Vec::new();
    for entry in scored {
        if kept.len() == MAX_ALTERNATIVES {
            break;
        }
        let recipe = &entry.alternative.recipe;
        if entry.metric.is_nan()
            || entry.metric > near
            || recipe_adds_to(recipe, best)
            || kept
                .iter()
                .any(|closer| recipe_adds_to(recipe, &closer.recipe))
        {
            continue;
        }
        kept.push(entry.alternative);
    }
    kept
}

/// Whether `recipe` is `other` with something added: it holds every item of `other` (or the same
/// items) under the same treatments.
fn recipe_adds_to(recipe: &ColorRecipe, other: &ColorRecipe) -> bool {
    recipe.treatments == other.treatments
        && other
            .entries
            .iter()
            .filter(|e| e.amount > 0.0)
            .all(|e| recipe.amount(&e.id) > 0.0)
}

/// The Fermi level is searched in units of this many eV, so that a step of the refinement and
/// its finite difference have the size they have for a log amount.
const LEVEL_UNIT_EV: f64 = 0.1;
/// Evaluations [`Search::realise`] adds to a candidate of the search with a co-dopant.
const REALISE_EVALS: usize = 2;

/// The growth chemistry `input` with its Fermi level held at `ef_ev`.
const fn fixed_at(input: FermiInput, ef_ev: f64) -> FermiInput {
    FermiInput {
        mode: FermiMode::Fixed { ef_ev },
        ..input
    }
}

/// Scales the end-member fractions among the log amounts `u` down together where they add up to
/// more than `allowed` (the projection of the refinement).
fn project_end_members(end_members: &[bool], allowed: f64, u: &mut [f64]) {
    let sum: f64 = end_members
        .iter()
        .zip(u.iter())
        .filter(|(e, _)| **e)
        .map(|(_, &x)| x.exp())
        .sum();
    if sum > allowed && sum > 0.0 {
        let shift = (allowed.max(1e-12) / sum).ln();
        for (e, x) in end_members.iter().zip(u.iter_mut()) {
            if *e {
                *x += shift;
            }
        }
    }
}

/// `n` choose `k`: the subsets of `k` a stage over `n` ids has.
fn binomial(n: usize, k: usize) -> usize {
    if k > n {
        return 0;
    }
    (0..k).fold(1, |acc: usize, i| acc.saturating_mul(n - i) / (i + 1))
}

/// The linear model of one subset at the Fermi level it was last asked for.
struct LevelModel<'s, 'a> {
    search: &'s Search<'a>,
    ids: &'s [&'s String],
    combo: &'s [String],
    input: FermiInput,
    /// The bits of the level, and the model built for it.
    held: Option<(u64, Model<'a>)>,
}

impl<'a> LevelModel<'_, 'a> {
    /// The model at the Fermi level `ef_ev`, built again only when the level changed.
    fn at(&mut self, ef_ev: f64) -> &mut Model<'a> {
        let key = ef_ev.to_bits();
        if self.held.as_ref().is_some_and(|(held, _)| *held != key) {
            self.held = None;
        }
        let (search, ids, combo, input) = (self.search, self.ids, self.combo, self.input);
        let (_, model) = self.held.get_or_insert_with(|| {
            let fermi = Some(fixed_at(input, ef_ev));
            (key, search.build_model_at(ids, combo, fermi))
        });
        model
    }
}

/// Upper bound on the evaluations of one grid + LM candidate of `size` items.
#[expect(
    clippy::cast_possible_truncation,
    reason = "size indexes the GRID_POINTS array, so it is a tiny item count"
)]
const fn candidate_bound(size: usize) -> usize {
    GRID_POINTS[size - 1].pow(size as u32) + 2 + LM_ITERS * (size + 4)
}

/// Evaluations reserved for the final re-scoring (WYSIWYG) after the last candidate, when a
/// candidate has `deepest` items at the most.
const fn finalise_reserve(deepest: usize) -> usize {
    1 + RESCORE_ITERS * (deepest + 4) + 8
}

/// `dst += k * src`.
fn add_scaled(dst: &mut [f64], src: &[f64], k: f64) {
    for (d, s) in dst.iter_mut().zip(src) {
        *d += k * s;
    }
}

/// Unit spectrum of a chromophore (`modes * N`, mm^-1 per unit effective concentration), the
/// per-band expression of `resolve::collect_bands` at `c_eff = 1`, `strength = 1`.
fn unit_spectrum_of(
    chromo: &ChromophoreData,
    removals: Option<&Vec<Removal>>,
    optical: &str,
    modes: usize,
    quad: bool,
) -> Vec<f64> {
    let mut out = vec![0.0; modes * N];
    for band in chromo.usable_bands() {
        let (Some(fwhm), Some(linear)) = (band.fwhm_cm1, band.peak_coeff) else {
            continue;
        };
        let peak_coeff = if quad {
            band.quadratic_coeff.unwrap_or(0.0)
        } else {
            linear
        };
        let mut factor = 1.0;
        if let Some(rs) = removals {
            for (bands_nm, f) in rs {
                if bands_nm.is_empty() || bands_nm.iter().any(|c| (c - band.centre_nm).abs() < 1.0)
                {
                    factor *= f;
                }
            }
        }
        let coeff = peak_coeff * factor / 10.0;
        let weight = |keys: &[&str], default: f64| -> f64 {
            keys.iter()
                .find_map(|k| band.pol.get(*k).copied())
                .unwrap_or(default)
                .max(0.0)
        };
        // (mode index, weight) pairs, in the same eigenmode order as `resolve`.
        let targets: Vec<(usize, f64)> = match optical {
            "biaxial" => vec![
                (0, weight(&["a"], 0.0)),
                (2, weight(&["b"], 0.0)),
                (1, weight(&["g"], 0.0)),
            ],
            "uniaxial" => vec![(0, weight(&["o"], 0.0)), (1, weight(&["e"], 0.0))],
            _ => vec![(0, weight(&["o"], 1.0))],
        };
        let shape = AbsorptionBand::energy(f32_of(band.centre_nm), f32_of(fwhm), 1.0);
        for (mode, w) in targets {
            if w <= 0.0 || mode >= modes {
                continue;
            }
            for i in 0..N {
                out[mode * N + i] += coeff * w * f64::from(shape.evaluate((380 + i) as f32));
            }
        }
    }
    out
}

/// All `size`-element index subsets of `0..n` in lexicographic order.
fn subsets(n: usize, size: usize) -> Vec<Vec<usize>> {
    fn rec(start: usize, n: usize, size: usize, cur: &mut Vec<usize>, out: &mut Vec<Vec<usize>>) {
        if cur.len() == size {
            out.push(cur.clone());
            return;
        }
        for i in start..n {
            cur.push(i);
            rec(i + 1, n, size, cur, out);
            cur.pop();
        }
    }
    let mut out = Vec::new();
    rec(0, n, size, &mut Vec::new(), &mut out);
    out
}

/// The `size`-element index subsets of `0..n` in the order of [`subsets`], made one at a time: a
/// stage of many items can have too many to hold at once.
struct Combinations {
    n: usize,
    following: Option<Vec<usize>>,
}

impl Combinations {
    fn new(n: usize, size: usize) -> Self {
        Self {
            n,
            following: (size > 0 && size <= n).then(|| (0..size).collect()),
        }
    }
}

impl Iterator for Combinations {
    type Item = Vec<usize>;

    fn next(&mut self) -> Option<Vec<usize>> {
        let current = self.following.take()?;
        let size = current.len();
        // The rightmost index that can still move right, with the ones after it close behind.
        let mut at = size;
        while at > 0 {
            at -= 1;
            if current[at] < self.n - (size - at) {
                let mut moved = current.clone();
                moved[at] += 1;
                for later in at + 1..size {
                    moved[later] = moved[later - 1] + 1;
                }
                self.following = Some(moved);
                break;
            }
        }
        Some(current)
    }
}

// ---------------------------------------------------------------------------------------------
// Fantasy mode
// ---------------------------------------------------------------------------------------------

/// Result of [`solve_fantasy_lab`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FantasySolution {
    /// Band peaks for [`legacy_rgb_bands`] (the `absorption_rgb` triple).
    pub peaks: [f32; 3],
    /// color difference Delta E 2000 (D65) of the swatch at L = 1.0 from the target.
    pub delta_e: f64,
}

/// Largest legacy band peak the fantasy solver uses.
const FANTASY_PEAK_MAX: f64 = 20.0;
/// Smallest non-zero legacy band peak (smaller values are returned as exactly 0).
const FANTASY_PEAK_MIN: f64 = 1e-4;

/// Solves the three `absorption_rgb` band peaks for the D65 color `target_lab`.
///
/// The peaks are the amplitudes of [`legacy_rgb_bands`] per model unit (swatch path L = 1.0),
/// found with the same grid + Levenberg-Marquardt machinery as [`solve_physics`]. Three fixed
/// Gaussians reach a thin set of colors: `delta_e` reports the remainder.
///
/// # Errors
///
/// [`Cancelled`] if `cancel` was set during the solve.
pub fn solve_fantasy_lab(
    target_lab: [f64; 3],
    cancel: &AtomicBool,
) -> Result<FantasySolution, Cancelled> {
    let ctx = Ctx::new(cancel, target_lab, None, 1.0, 1.0);
    let bands = legacy_rgb_bands([1.0; 3]);
    let items: Vec<Item> = bands
        .iter()
        .zip(["b0", "b1", "b2"])
        .map(|(band, id)| {
            let mut spectrum = vec![0.0; N];
            for (i, s) in spectrum.iter_mut().enumerate() {
                *s = f64::from(band.evaluate((380 + i) as f32));
            }
            Item {
                id: id.to_string(),
                end_member: false,
                c_min: FANTASY_PEAK_MIN,
                c_max: FANTASY_PEAK_MAX,
                spectrum,
                quad: None,
            }
        })
        .collect();
    let mut model = Model {
        host: None,
        modes: 1,
        base: vec![0.0; N],
        items,
        pairs: Vec::new(),
        treated: None,
        amounts: BTreeMap::new(),
        locked_em_sum: 0.0,
        sum_caps: Vec::new(),
        c_capped: Vec::with_capacity(3),
        scratch: Vec::with_capacity(N),
    };
    let n = 3;
    let lo = vec![FANTASY_PEAK_MIN.ln(); n];
    let hi = vec![FANTASY_PEAK_MAX.ln(); n];
    let points: usize = 7;
    let mut best_u = lo.clone();
    let mut best_cost = f64::INFINITY;
    for a in 0..points {
        for b in 0..points {
            for c in 0..points {
                let u: Vec<f64> = [a, b, c]
                    .iter()
                    .map(|&k| lo[0] + (hi[0] - lo[0]) * k as f64 / (points - 1) as f64)
                    .collect();
                let amounts: Vec<f64> = u.iter().map(|x| x.exp()).collect();
                let cost = dot(&model.eval(&ctx, &amounts)?);
                if cost < best_cost {
                    best_cost = cost;
                    best_u = u;
                }
            }
        }
    }
    let mut f = |u: &[f64]| {
        let c: Vec<f64> = u.iter().map(|x| x.exp()).collect();
        model.eval(&ctx, &c)
    };
    let (u, _) = lm_log(best_u, &lo, &hi, LM_ITERS, &|_| {}, &mut f)?;
    let peaks: Vec<f64> = u
        .iter()
        .map(|x| {
            let p = x.exp();
            if p < 2.0 * FANTASY_PEAK_MIN { 0.0 } else { p }
        })
        .collect();
    let r = model.eval(&ctx, &peaks)?;
    Ok(FantasySolution {
        peaks: [f32_of(peaks[0]), f32_of(peaks[1]), f32_of(peaks[2])],
        delta_e: ctx.metrics(&r).0,
    })
}

/// Solves the legacy `absorption_rgb` triple for a target sRGB color in `[0, 1]`.
///
/// See [`solve_fantasy_lab`]. The result keeps the legacy fantasy-material format: it is
/// the amplitude triple of [`legacy_rgb_bands`], not a transmittance.
#[must_use]
pub fn solve_fantasy(target_rgb: [f32; 3]) -> [f32; 3] {
    let lab = crate::color::body_color::srgb_to_lab(target_rgb.map(f64::from));
    let never = AtomicBool::new(false);
    solve_fantasy_lab(lab, &never)
        .unwrap_or_else(|Cancelled| unreachable!("a flag that nobody sets cannot cancel"))
        .peaks
}

// ---------------------------------------------------------------------------------------------
// Path-aware L*C*h body color (seven-band basis)
// ---------------------------------------------------------------------------------------------

/// The color that a path-aware body-color solve aims at.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BodyColorTarget {
    /// CIE L*C*h(ab) under D65: `[L*, C*, h in degrees]`.
    pub lch: [f64; 3],
    /// The light path (mm) the color is seen through: the stone's size.
    pub path_mm: f64,
}

/// Result of [`solve_body_color`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BodyColorSolution {
    /// Peak absorption coefficient per millimetre of each `BODY_COLOR_BASIS_NM` band
    /// (zero for a band the solution does not use), for `body_color_bands`.
    pub amplitudes_per_mm: [f32; 7],
    /// Delta E 2000 (D65) of the solution at `path_mm` from the target.
    pub delta_e: f64,
    /// `delta_e <= 1`: the target is reachable with this basis at this path.
    pub reachable: bool,
    /// Forward evaluations spent.
    pub evals: usize,
}

const BODY_BANDS: usize = 7;
/// Optical-density bounds (amplitude x path) of one basis band in the solve.
const BODY_OD_MIN: f64 = 1e-3;
const BODY_OD_MAX: f64 = 8.0;
/// Weight of the smoothness residual (`0.01 x` the optical-density step between neighbouring
/// bands): picks the smoothest of the many spectra that make the same color, with a
/// negligible effect on the color itself.
const BODY_REG: f64 = 0.01;
const BODY_LM_ITERS: usize = 60;
/// Grid points kept as Levenberg-Marquardt starts.
const BODY_SEEDS: usize = 3;

type BodyResid = [f64; 9];

/// The seven-band forward model in optical-density space `od_b = amplitude_b x path`, so the
/// solve does not depend on the path at all: only the final conversion to per-millimetre
/// amplitudes does (Beer-Lambert depends on the product).
struct BodyModel<'a, 'c> {
    ctx: &'a Ctx<'c>,
    /// `BODY_BANDS` rows of `N` samples (on the heap: the table is too big for the stack).
    spectra: Vec<[f64; N]>,
}

impl<'a, 'c> BodyModel<'a, 'c> {
    fn new(ctx: &'a Ctx<'c>) -> Self {
        let mut spectra = vec![[0.0; N]; BODY_BANDS];
        let bands = crate::optics::absorption::body_color_bands([1.0; 7]);
        for (row, band) in spectra.iter_mut().zip(bands.iter()) {
            for (i, s) in row.iter_mut().enumerate() {
                *s = f64::from(band.evaluate((380 + i) as f32));
            }
        }
        Self { ctx, spectra }
    }

    fn lab(&self, od: &[f64; BODY_BANDS]) -> [f64; 3] {
        let mut xyz = [0.0; 3];
        for i in 0..N {
            let mut a = 0.0;
            for b in 0..BODY_BANDS {
                a += od[b] * self.spectra[b][i];
            }
            let t = (-a).exp();
            for k in 0..3 {
                xyz[k] += t * self.ctx.d65.w[k][i];
            }
        }
        self.ctx.d65.lab(xyz)
    }

    fn resid(&self, od: &[f64; BODY_BANDS]) -> Result<BodyResid, Cancelled> {
        self.ctx.tick()?;
        let d = delta_e_2000_residual(self.ctx.target_d65, self.lab(od));
        let mut r = [0.0; 9];
        r[..3].copy_from_slice(&d);
        for i in 0..BODY_BANDS - 1 {
            r[3 + i] = BODY_REG * (od[i] - od[i + 1]);
        }
        Ok(r)
    }
}

fn body_od(u: &[f64; BODY_BANDS]) -> [f64; BODY_BANDS] {
    u.map(f64::exp)
}

/// Solves the dense `M x M` system `a x = b` by Gaussian elimination with partial pivoting;
/// `None` when singular.
fn solve_dense<const M: usize>(mut a: [[f64; M]; M], mut b: [f64; M]) -> Option<[f64; M]> {
    for col in 0..M {
        let piv = (col..M).max_by(|&i, &j| a[i][col].abs().total_cmp(&a[j][col].abs()))?;
        if a[piv][col].abs() < 1e-300 {
            return None;
        }
        a.swap(col, piv);
        b.swap(col, piv);
        for row in (col + 1)..M {
            let f = a[row][col] / a[col][col];
            for k in col..M {
                a[row][k] -= f * a[col][k];
            }
            b[row] -= f * b[col];
        }
    }
    let mut x = [0.0; M];
    for row in (0..M).rev() {
        let mut s = b[row];
        for k in (row + 1)..M {
            s -= a[row][k] * x[k];
        }
        x[row] = s / a[row][row];
    }
    x.iter().all(|v| v.is_finite()).then_some(x)
}

/// Projected Levenberg-Marquardt on the log optical densities `u` (the seven-band twin of
/// [`lm_log`], which is limited to three parameters). Returns the best point and its squared
/// residual.
fn lm_body(
    mut u: [f64; BODY_BANDS],
    lo: f64,
    hi: f64,
    model: &BodyModel<'_, '_>,
) -> Result<([f64; BODY_BANDS], f64), Cancelled> {
    const H: f64 = 1e-3;
    const MAX_STEP: f64 = 2.0;
    let sumsq = |r: &BodyResid| r.iter().map(|x| x * x).sum::<f64>();
    let mut r = model.resid(&body_od(&u))?;
    let mut cost = sumsq(&r);
    let mut lambda = 1e-2;
    for _ in 0..BODY_LM_ITERS {
        if cost < 1e-10 {
            break;
        }
        let mut jac = [[0.0; 9]; BODY_BANDS];
        for j in 0..BODY_BANDS {
            let mut up = u;
            let h = if u[j] + H > hi { -H } else { H };
            up[j] += h;
            let rp = model.resid(&body_od(&up))?;
            for k in 0..9 {
                jac[j][k] = (rp[k] - r[k]) / h;
            }
        }
        let mut jtj = [[0.0; BODY_BANDS]; BODY_BANDS];
        let mut jtr = [0.0; BODY_BANDS];
        for i in 0..BODY_BANDS {
            for j in 0..BODY_BANDS {
                jtj[i][j] = (0..9).map(|k| jac[i][k] * jac[j][k]).sum();
            }
            jtr[i] = (0..9).map(|k| jac[i][k] * r[k]).sum();
        }
        let mut accepted = false;
        let mut step_norm = 0.0;
        let mut gain = 0.0;
        for _ in 0..4 {
            let mut a = jtj;
            for i in 0..BODY_BANDS {
                a[i][i] += lambda * jtj[i][i].max(1e-9);
            }
            let rhs = jtr.map(|v| -v);
            if let Some(delta) = solve_dense(a, rhs) {
                let mut un = u;
                for j in 0..BODY_BANDS {
                    un[j] = (u[j] + delta[j].clamp(-MAX_STEP, MAX_STEP)).clamp(lo, hi);
                }
                let rn = model.resid(&body_od(&un))?;
                let cn = sumsq(&rn);
                if cn < cost {
                    step_norm = (0..BODY_BANDS)
                        .map(|j| (un[j] - u[j]).powi(2))
                        .sum::<f64>()
                        .sqrt();
                    gain = cost - cn;
                    u = un;
                    r = rn;
                    cost = cn;
                    lambda = (lambda / 3.0).max(1e-7);
                    accepted = true;
                    break;
                }
            }
            lambda *= 5.0;
        }
        if !accepted || step_norm < 1e-6 || gain < 1e-9 * cost.max(1e-12) {
            break;
        }
    }
    Ok((u, cost))
}

/// Solves the seven per-millimetre amplitudes of the `BODY_COLOR_BASIS_NM` bands that make a
/// stone with light path `target.path_mm` show the L*C*h color `target.lch` under D65.
///
/// Optical density is `amplitude x path`, so the same color at twice the path needs half the
/// amplitudes (the solve runs in density space and only the last step divides by the path).
/// Seven Gaussians against a three-number target leave many equivalent spectra: a small
/// smoothness term ([`BODY_REG`]) picks the smoothest. The search is a fixed 3^7 grid whose
/// three best points each start a Levenberg-Marquardt refinement in log space; the best refined
/// point wins, ties to the earlier one. Deterministic: no threads, fixed iteration order,
/// bit-identical for identical input on one platform. A band below twice the minimum density
/// comes back as exactly 0 (a colorless target gives seven zeros).
///
/// # Errors
///
/// [`Cancelled`] if `cancel` was set during the solve.
///
/// # Panics
///
/// Never in practice: it panics only if the small constant `BODY_BANDS` exceeded `u32::MAX`.
pub fn solve_body_color(
    target: &BodyColorTarget,
    cancel: &AtomicBool,
) -> Result<BodyColorSolution, Cancelled> {
    let path = if target.path_mm.is_finite() && target.path_mm > 0.0 {
        target.path_mm
    } else {
        1.0
    };
    let lab = crate::color::body_color::lch_to_lab(target.lch);
    let ctx = Ctx::new(cancel, lab, None, 1.0, f32_of(path));
    let model = BodyModel::new(&ctx);
    let lo = BODY_OD_MIN.ln();
    let hi = BODY_OD_MAX.ln();
    let levels = [lo, 0.5_f64.ln(), 4.0_f64.ln()];

    // Coarse grid, first digit slowest; the best BODY_SEEDS points (earlier wins ties).
    let mut seeds: Vec<(f64, [f64; BODY_BANDS])> = Vec::with_capacity(BODY_SEEDS + 1);
    let total = 3_usize.pow(u32::try_from(BODY_BANDS).expect("BODY_BANDS is a small constant"));
    for code in 0..total {
        let mut u = [0.0; BODY_BANDS];
        let mut rest = code;
        for slot in u.iter_mut().rev() {
            *slot = levels[rest % 3];
            rest /= 3;
        }
        let r = model.resid(&body_od(&u))?;
        let cost = r.iter().map(|x| x * x).sum::<f64>();
        if seeds.len() < BODY_SEEDS || cost < seeds[seeds.len() - 1].0 {
            let at = seeds.iter().position(|s| cost < s.0).unwrap_or(seeds.len());
            seeds.insert(at, (cost, u));
            seeds.truncate(BODY_SEEDS);
        }
    }

    let mut best: Option<(f64, [f64; BODY_BANDS])> = None;
    for (_, start) in seeds {
        let (u, _) = lm_body(start, lo, hi, &model)?;
        let mut od = body_od(&u);
        for o in &mut od {
            if *o < 2.0 * BODY_OD_MIN {
                *o = 0.0;
            }
        }
        let de = crate::color::body_color::delta_e_2000(lab, model.lab(&od));
        if best.as_ref().is_none_or(|b| de < b.0) {
            best = Some((de, od));
        }
    }
    let (delta_e, od) = best.unwrap_or((f64::INFINITY, [0.0; BODY_BANDS]));
    Ok(BodyColorSolution {
        amplitudes_per_mm: od.map(|o| f32_of(o / path)),
        delta_e,
        reachable: delta_e <= 1.0,
        evals: ctx.evals(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::body_color::{body_color, delta_e_2000};

    fn cat() -> &'static ChromophoreCatalogue {
        ChromophoreCatalogue::global()
    }

    fn forward(recipe: &ColorRecipe) -> [f64; 3] {
        let (t, _) = resolve(recipe, cat()).expect("resolves");
        body_colors(&t, f64::from(recipe.reference_path_mm), Illuminant::D65)
            .unpolarised
            .lab
    }

    #[test]
    fn subsets_are_lexicographic_and_independent() {
        assert_eq!(subsets(3, 2), vec![vec![0, 1], vec![0, 2], vec![1, 2]]);
        assert_eq!(subsets(4, 1).len(), 4);
        assert_eq!(subsets(5, 3).len(), 10);
    }

    #[test]
    fn linear_model_matches_resolve_for_ions_and_pairs() {
        // Fe + Ti (pair law) + Cr + V in corundum at several amounts.
        let ctx_cancel = AtomicBool::new(false);
        let lab_target = [60.0, 10.0, -10.0];
        let req = SolveRequest::new("corundum", lab_target, 5.0);
        let ctx = Ctx::new(&ctx_cancel, lab_target, None, 1.0, 5.0);
        let host = cat().host("corundum").expect("corundum");
        let search = Search::new(cat(), host, &req, &ctx);
        let names = ["Cr", "Fe", "Ti", "V"].map(String::from);
        let ids: Vec<&String> = names.iter().collect();
        let mut model = search.build_model(&ids, &[]);
        let amounts = [0.2, 800.0, 150.0, 120.0];
        let r = model.eval(&ctx, &amounts).expect("eval");
        let mut recipe = ColorRecipe::new("corundum", cat().data_version);
        for (n, a) in names.iter().zip(amounts) {
            recipe.set_amount(n, a);
        }
        // The linear model is the pre-budget spectrum; the budgeted (merged) tensor differs by
        // the merge dE00 that `resolve` reports and the solver's final re-score absorbs.
        let t = super::super::resolve::resolve_unbudgeted(&recipe, cat()).expect("resolves");
        let exact = body_colors(&t, 5.0, Illuminant::D65).unpolarised.lab;
        let de_model = ctx.metrics(&r).0;
        let de_exact = delta_e_2000(lab_target, exact);
        assert!(
            (de_model - de_exact).abs() < 0.01,
            "linear model {de_model} vs resolve {de_exact}"
        );
    }

    #[test]
    fn linear_model_scales_summed_amounts_down_like_resolve() {
        // Andalusite V3+ / Cr3+ bounds V + Cr together at 0.5 wt% V2O3.
        let cancel = AtomicBool::new(false);
        let lab_target = [60.0, 10.0, -10.0];
        let ctx = Ctx::new(&cancel, lab_target, None, 1.0, 5.0);
        let host = cat().host("andalusite").expect("andalusite");
        let names = ["Cr", "V"].map(String::from);
        let ids: Vec<&String> = names.iter().collect();

        let req = SolveRequest::new("andalusite", lab_target, 5.0);
        let search = Search::new(cat(), host, &req, &ctx);
        let mut model = search.build_model(&ids, &[]);
        assert_eq!(model.sum_caps.len(), 1, "one multi-element chromophore");
        let over = model.eval(&ctx, &[0.4, 0.4]).expect("eval");
        assert!(
            model.c_capped.iter().all(|c| (c - 0.25).abs() < 1e-9),
            "{:?}",
            model.c_capped
        );
        let at_cap = model.eval(&ctx, &[0.25, 0.25]).expect("eval");
        assert!(over.iter().zip(&at_cap).all(|(a, b)| (a - b).abs() < 1e-6));

        // A locked partner uses up part of the cap: V locked at 0.3 leaves 0.2 for Cr.
        let locked = [("V".to_string(), 0.3)];
        let req = SolveRequest {
            locked: &locked,
            ..SolveRequest::new("andalusite", lab_target, 5.0)
        };
        let search = Search::new(cat(), host, &req, &ctx);
        let cr = [names[0].clone()];
        let mut model = search.build_model(&[&cr[0]], &[]);
        model.eval(&ctx, &[0.4]).expect("eval");
        assert!(
            (model.c_capped[0] - 0.2).abs() < 1e-9,
            "{:?}",
            model.c_capped
        );
    }

    #[test]
    fn cr_only_target_selects_exactly_cr() {
        let mut r = ColorRecipe::new("corundum", cat().data_version);
        r.set_amount("Cr", 0.3);
        let res = solve_physics(cat(), "corundum", forward(&r), None, 5.0, &[]);
        assert!(res.reachable, "dE {}", res.delta_e);
        let ids: Vec<&str> = res.recipe.entries.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, ["Cr"]);
        assert!(!res.capped);
    }

    #[test]
    fn solve_is_deterministic_and_cancellable() {
        let mut r = ColorRecipe::new("corundum", cat().data_version);
        r.set_amount("Cr", 0.1);
        r.set_amount("V", 300.0);
        let lab = forward(&r);
        let a = solve_physics(cat(), "corundum", lab, None, 5.0, &[]);
        let b = solve_physics(cat(), "corundum", lab, None, 5.0, &[]);
        assert_eq!(a, b);

        let flag = AtomicBool::new(true);
        let req = SolveRequest::new("corundum", lab, 5.0);
        assert_eq!(solve_physics_with(cat(), &req, &flag), Err(Cancelled));
    }

    #[test]
    fn locks_are_kept_exactly() {
        let lab = [45.0, 40.0, 20.0];
        let locked = [("Cr".to_string(), 0.05)];
        let res = solve_physics(cat(), "corundum", lab, None, 5.0, &locked);
        assert!((res.recipe.amount("Cr") - 0.05).abs() < 1e-12);
    }

    #[test]
    fn colorless_target_returns_the_empty_recipe() {
        let res = solve_physics(cat(), "corundum", [100.0, 0.0, 0.0], None, 5.0, &[]);
        assert!(res.reachable);
        assert_eq!(res.recipe.entries.len(), 0, "no entries");
        assert_eq!(res.evals, 1);
    }

    #[test]
    fn garnet_end_members_are_found_and_constrained() {
        let mut r = ColorRecipe::new("garnet_pyralspite", cat().data_version);
        r.set_amount("almandine", 0.4);
        let res = solve_physics(cat(), "garnet_pyralspite", forward(&r), None, 5.0, &[]);
        assert!(res.reachable, "dE {}", res.delta_e);
        let sum: f64 = res.recipe.entries.iter().map(|e| e.amount).sum();
        assert!(sum <= 1.0 + 1e-9, "end-member sum {sum}");
    }

    /// The growth chemistry of a new corundum recipe set to Flux: the Fermi level follows the
    /// dopants.
    fn following_the_dopants() -> FermiInput {
        FermiInput {
            mode: FermiMode::FromDopants,
            atmosphere: fermi::Atmosphere::Neutral,
            growth: fermi::Growth::Flux,
        }
    }

    #[test]
    fn every_search_has_an_evaluation_budget_of_its_own() {
        // The rounds of a growth-chemistry solve share one context. A search that starts after an
        // earlier one has spent a whole budget must still search, not return the locks alone.
        let mut r = ColorRecipe::new("corundum", cat().data_version);
        r.set_amount("Cr", 0.3);
        let lab = forward(&r);
        let cancel = AtomicBool::new(false);
        let req = SolveRequest::new("corundum", lab, 5.0);
        let ctx = Ctx::new(&cancel, lab, None, 1.0, 5.0);
        ctx.evals.set(MAX_EVALS);
        let host = cat().host("corundum").expect("corundum");
        let res = Search::new(cat(), host, &req, &ctx)
            .run()
            .expect("not cancelled");
        assert!(res.reachable && !res.capped, "dE {}", res.delta_e);
        let ids: Vec<&str> = res.recipe.entries.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, ["Cr"]);
        assert!(res.evals > MAX_EVALS, "the count goes on: {}", res.evals);
    }

    #[test]
    fn the_budget_of_a_search_is_the_one_the_request_asks_for() {
        // A color no corundum recipe reaches makes every stage run, so the budget decides where
        // the search ends.
        let hard = [60.0, -70.0, 70.0];
        let never = AtomicBool::new(false);
        let small = SolveRequest {
            max_evals: 1_500,
            ..SolveRequest::new("corundum", hard, 5.0)
        };
        let cut = solve_physics_with(cat(), &small, &never).expect("not cancelled");
        assert!(cut.capped, "{} evaluations", cut.evals);
        assert!(cut.evals <= 1_500, "{} evaluations", cut.evals);
        let open = SolveRequest {
            max_evals: usize::MAX,
            ..SolveRequest::new("corundum", hard, 5.0)
        };
        let whole = solve_physics_with(cat(), &open, &never).expect("not cancelled");
        assert!(!whole.capped, "{} evaluations", whole.evals);
        assert!(whole.evals > cut.evals, "{} vs {}", whole.evals, cut.evals);
        // The usual budget is enough for the five elements of the fixed split.
        let usual = solve_physics(cat(), "corundum", hard, None, 5.0, &[]);
        assert_eq!(usual.evals, whole.evals);
    }

    #[test]
    fn the_lazy_subsets_come_in_the_same_order() {
        for (n, size) in [(1, 1), (4, 2), (5, 3), (6, 4), (8, 8), (9, 5), (3, 4)] {
            let lazy: Vec<Vec<usize>> = Combinations::new(n, size).collect();
            assert_eq!(lazy, subsets(n, size), "{size} of {n}");
        }
        assert_eq!(Combinations::new(11, 4).count(), binomial(11, 4));
    }

    #[test]
    fn the_small_system_solver_takes_more_than_three_unknowns() {
        // A symmetric, diagonally dominant 5 x 5 system with a known answer.
        let n = 5;
        let x = [1.0, -2.0, 0.5, 3.0, -1.5];
        let mut a = [[0.0; LM_DIM]; LM_DIM];
        let mut b = [0.0; LM_DIM];
        for i in 0..n {
            for j in 0..n {
                a[i][j] = if i == j {
                    4.0 + i as f64
                } else {
                    1.0 / (1.0 + (i + j) as f64)
                };
            }
        }
        for i in 0..n {
            b[i] = (0..n).map(|j| a[i][j] * x[j]).sum();
        }
        let got = solve_small(n, &a, b).expect("not singular");
        for i in 0..n {
            assert!((got[i] - x[i]).abs() < 1e-12, "{i}: {} vs {}", got[i], x[i]);
        }
    }

    #[test]
    fn a_candidate_of_eight_items_is_searched_and_refined() {
        // The deepest stage: a grid of 3^8 points and the refinement in eight dimensions.
        let cancel = AtomicBool::new(false);
        let lab_target = [45.0, 30.0, -40.0];
        let fixed = FermiInput {
            mode: FermiMode::Fixed { ef_ev: 4.0 },
            ..following_the_dopants()
        };
        let req = SolveRequest {
            fermi: Some(fixed),
            ..SolveRequest::new("corundum", lab_target, 5.0)
        };
        let ctx = Ctx::new(&cancel, lab_target, None, 1.0, 5.0);
        let host = cat().host("corundum").expect("corundum");
        let search = Search::new(cat(), host, &req, &ctx);
        let names = ["Co", "Cr", "Cu", "Fe", "Mn", "Ni", "Ti", "V"].map(String::from);
        let ids: Vec<&String> = names.iter().collect();
        let found = search.optimise(&ids, &[]).expect("not cancelled");
        assert_eq!(found.ids.len(), MAX_DEEP_SUBSET);
        assert_eq!(found.counted, MAX_DEEP_SUBSET);
        assert!(found.metric.is_finite() && found.cost.is_finite());
        assert!(ctx.evals() > 6_561, "the whole grid: {}", ctx.evals());
        assert!(
            ctx.evals() <= candidate_bound(MAX_DEEP_SUBSET),
            "{} evaluations",
            ctx.evals()
        );
    }

    #[test]
    fn a_request_can_ask_for_fewer_or_more_items_a_recipe() {
        // A color no corundum recipe reaches makes every stage the request allows run.
        let hard = [60.0, -70.0, 70.0];
        let never = AtomicBool::new(false);
        let usual = solve_physics(cat(), "corundum", hard, None, 5.0, &[]);
        assert!(!usual.capped && !usual.reachable, "dE {}", usual.delta_e);
        let solve = |max_items: usize| {
            let req = SolveRequest {
                max_items,
                max_evals: usize::MAX,
                ..SolveRequest::new("corundum", hard, 5.0)
            };
            solve_physics_with(cat(), &req, &never).expect("not cancelled")
        };
        // One item: the first stage alone.
        let single = solve(1);
        assert!(
            single.recipe.entries.len() <= 1,
            "{:?}",
            single.recipe.entries
        );
        assert!(single.evals < usual.evals);
        // The usual three, asked for by number, are the usual search.
        assert_eq!(solve(MAX_SUBSET).evals, usual.evals);
        // Eight: the same three stages first, then every subset of four and more.
        let deep = solve(MAX_DEEP_SUBSET);
        assert!(!deep.capped);
        let n = cat().fixed_split_elements("corundum").len();
        let more: usize = (MAX_SUBSET + 1..=MAX_DEEP_SUBSET.min(n))
            .map(|size| binomial(n, size) * candidate_bound(size))
            .sum();
        assert!(
            deep.evals > usual.evals,
            "{} vs {}",
            deep.evals,
            usual.evals
        );
        assert!(
            deep.evals <= usual.evals + more + finalise_reserve(MAX_DEEP_SUBSET),
            "{} evaluations, {} of them in the first three stages",
            deep.evals,
            usual.evals
        );
        // A request beyond the limit is the limit, and one for nothing is one item.
        assert_eq!(solve(100).evals, deep.evals);
        assert_eq!(solve(0).evals, single.evals);
    }

    #[test]
    fn a_pick_out_of_reach_keeps_its_dopants_with_growth_chemistry() {
        // A saturated purple over 15 mm, which corundum does not reach: every stage runs, so the
        // first round of the alternating solve spends its whole budget. The rounds after it used
        // to find that budget spent and return the pure host, and the last round was the answer.
        let target = crate::color::body_color::srgb_to_lab([106.0, 27.0, 154.0].map(|c| c / 255.0));
        let never = AtomicBool::new(false);
        let req = SolveRequest {
            fermi: Some(following_the_dopants()),
            ..SolveRequest::new("corundum", target, 15.0)
        };
        let res = solve_physics_with(cat(), &req, &never).expect("not cancelled");
        let mut pure = ColorRecipe::new("corundum", cat().data_version);
        pure.reference_path_mm = 15.0;
        pure.fermi = Some(following_the_dopants());
        let pure_de = delta_e_2000(target, forward(&pure));
        assert!(
            !res.recipe.entries.is_empty(),
            "the pure host, dE {}",
            res.delta_e
        );
        assert!(
            res.delta_e + 5.0 < pure_de,
            "dE {} against the pure host's {pure_de}",
            res.delta_e
        );
        // The answer is the color the recipe renders with the Fermi level following its dopants.
        assert_eq!(res.recipe.fermi, Some(following_the_dopants()));
        let rendered = delta_e_2000(target, forward(&res.recipe));
        assert!(
            (rendered - res.delta_e).abs() < 1e-6,
            "{rendered} vs {}",
            res.delta_e
        );
        // Every round has a budget, and so has the search with a co-dopant after them.
        assert!(
            res.evals <= (FERMI_ROUNDS + 1) * MAX_EVALS,
            "{} evaluations",
            res.evals
        );
    }

    #[test]
    fn a_watched_solve_reports_its_stages_and_changes_nothing() {
        // A color no corundum recipe reaches: every stage runs.
        let hard = [60.0, -70.0, 70.0];
        let never = AtomicBool::new(false);
        let unwatched = solve_physics(cat(), "corundum", hard, None, 5.0, &[]);
        let progress = SolveProgress::new();
        assert_eq!(progress.snapshot().search, 0);
        assert_eq!(progress.snapshot().closest_delta_e, None);
        assert!(!progress.stop_requested());
        let req = SolveRequest {
            progress: Some(&progress),
            ..SolveRequest::new("corundum", hard, 5.0)
        };
        let watched = solve_physics_with(cat(), &req, &never).expect("not cancelled");
        assert_eq!(watched, unwatched);
        let seen = progress.snapshot();
        assert_eq!(seen.search, 1);
        assert!(!seen.with_co_dopant);
        assert_eq!(seen.stage_items, MAX_SUBSET);
        assert!(seen.stage_total >= 1, "{seen:?}");
        assert_eq!(seen.stage_done, seen.stage_total);
        assert!(seen.evals > 0 && seen.evals <= watched.evals, "{seen:?}");
        let closest = seen.closest_delta_e.expect("a search ran");
        assert!(closest.is_finite() && closest > 0.0, "{closest}");
        assert_eq!(binomial(5, 3), 10);
        assert_eq!(binomial(11, 0), 1);
        assert_eq!(binomial(3, 4), 0);
    }

    #[test]
    fn a_stopped_solve_answers_with_the_closest_recipe_so_far() {
        let hard = [60.0, -70.0, 70.0];
        let never = AtomicBool::new(false);
        let progress = SolveProgress::new();
        progress.stop();
        assert!(progress.stop_requested());
        // Stopped before its first candidate, the search holds the pure host and says that it
        // was cut short. That is an answer, not a cancellation.
        let req = SolveRequest {
            progress: Some(&progress),
            ..SolveRequest::new("corundum", hard, 5.0)
        };
        let res = solve_physics_with(cat(), &req, &never).expect("stopped, not cancelled");
        assert!(res.capped);
        assert!(res.recipe.entries.is_empty(), "{:?}", res.recipe.entries);
        assert_eq!(progress.snapshot().stage_done, 0);
        // With growth chemistry the first round ends the solve: no further round, and no search
        // with a co-dopant.
        let growing = SolveRequest {
            fermi: Some(following_the_dopants()),
            ..req
        };
        let res = solve_physics_with(cat(), &growing, &never).expect("stopped, not cancelled");
        assert!(res.capped);
        assert!(res.recipe.entries.is_empty(), "{:?}", res.recipe.entries);
        let seen = progress.snapshot();
        assert_eq!(seen.search, 2, "one search for each solve");
        assert!(!seen.with_co_dopant);
    }

    /// Grown from the melt in air, the Fermi level following the dopants.
    fn from_the_melt_in_air() -> FermiInput {
        FermiInput {
            mode: FermiMode::FromDopants,
            atmosphere: fermi::Atmosphere::Oxidizing,
            growth: fermi::Growth::Melt,
        }
    }

    /// Nickel with magnesium from the melt in air, and its color through 5 mm.
    ///
    /// The magnesium takes the Fermi level from 3.40 eV down to 3.17 eV and with it more of the
    /// nickel to Ni3+: a deeper yellow than nickel alone (the twin: dE00 8.9 apart).
    fn nickel_with_magnesium() -> [f64; 3] {
        let mut stone = ColorRecipe::new("corundum", cat().data_version);
        stone.reference_path_mm = 5.0;
        stone.set_amount("Ni", 5.0);
        stone.set_amount("Mg", 100.0);
        stone.fermi = Some(from_the_melt_in_air());
        forward(&stone)
    }

    #[test]
    fn a_co_dopant_holds_the_fermi_level_where_the_color_is() {
        let input = from_the_melt_in_air();
        let target = nickel_with_magnesium();
        let cancel = AtomicBool::new(false);
        let req = SolveRequest {
            fermi: Some(input),
            ..SolveRequest::new("corundum", target, 5.0)
        };
        let ctx = Ctx::new(&cancel, target, None, 1.0, 5.0);
        let host = cat().host("corundum").expect("corundum");
        let search = Search::new(cat(), host, &req, &ctx);
        // The twin: 2.79 eV with magnesium at its bound, 4.98 eV with silicon at its.
        let levels = search
            .co_dopant_range(&input)
            .expect("co-dopants move the level");
        assert!(
            (levels.0 - 2.79).abs() < 0.05 && (levels.1 - 4.98).abs() < 0.05,
            "{levels:?}"
        );
        let pure = search.baseline().expect("not cancelled");
        let nickel = "Ni".to_string();
        let found = search
            .optimise_with_level(&[&nickel], &[], input, levels, &pure)
            .expect("not cancelled")
            .expect("closer than the pure host");
        // The twin: the refinement ends on the stone itself (5.0009 ppma Ni at 3.168 eV), and
        // nickel alone at the level it gives is dE00 8.9 away, so the co-dopant is worth its item.
        assert_eq!(found.ids.len(), 2, "{:?}", found.ids);
        assert_eq!(found.ids[0], "Ni");
        assert!(
            matches!(found.ids[1].as_str(), "Mg" | "Be"),
            "{:?}",
            found.ids
        );
        assert_eq!(found.counted, 2);
        assert_eq!(found.amounts.len(), 2);
        assert!(found.metric < 1.0, "dE {}", found.metric);
        assert!((found.amounts[0] - 5.0).abs() < 0.5, "{:?}", found.amounts);
        assert!(
            ctx.evals() <= 1 + candidate_bound(2) + REALISE_EVALS,
            "{} evaluations",
            ctx.evals()
        );
        // The recipe renders as the search says: its Fermi level follows its amounts there.
        let res = search.finalise(&found, false).expect("not cancelled");
        assert!(res.delta_e < 1.0, "dE {}", res.delta_e);
        assert_eq!(res.recipe.fermi, Some(input));
        assert!(res.recipe.amount(&found.ids[1]) > 0.0);
        let state = fermi::recipe_state(cat(), &res.recipe).expect("growth chemistry");
        assert!(
            (state.natural_ef_ev - 3.17).abs() < 0.05,
            "{}",
            state.natural_ef_ev
        );
    }

    #[test]
    fn a_pick_that_takes_a_co_dopant_is_solved_with_growth_chemistry() {
        let input = from_the_melt_in_air();
        let target = nickel_with_magnesium();
        let never = AtomicBool::new(false);
        let progress = SolveProgress::new();
        let req = SolveRequest {
            fermi: Some(input),
            progress: Some(&progress),
            ..SolveRequest::new("corundum", target, 5.0)
        };
        let res = solve_physics_with(cat(), &req, &never).expect("not cancelled");
        // Either the rounds reach the color with dopants alone (dE00 1 at most), or the search
        // with a co-dopant runs and finds nickel with an acceptor, which costs 2 items and next
        // to no color difference; whatever is the answer costs no more than that.
        assert!(res.delta_e < 2.0, "dE {}", res.delta_e);
        assert_ne!(
            res.recipe.entries,
            [] as [crate::optics::chromophore::recipe::RecipeEntry; 0]
        );
        assert_eq!(res.recipe.fermi, Some(input));
        let rendered = delta_e_2000(target, forward(&res.recipe));
        assert!(
            (rendered - res.delta_e).abs() < 1e-6,
            "{rendered} vs {}",
            res.delta_e
        );
        let seen = progress.snapshot();
        assert!(
            seen.search >= 1 && seen.search <= FERMI_ROUNDS + 1,
            "{seen:?}"
        );
        // The search with a co-dopant is the last one, and it runs only for a color the rounds
        // did not reach.
        if seen.with_co_dopant {
            assert!(seen.search >= 2, "{seen:?}");
        }
    }

    #[test]
    fn locked_co_dopants_leave_nothing_to_add() {
        let input = from_the_melt_in_air();
        let lab = [60.0, 10.0, 30.0];
        let cancel = AtomicBool::new(false);
        let ctx = Ctx::new(&cancel, lab, None, 1.0, 5.0);
        let host = cat().host("corundum").expect("corundum");
        let locked: Vec<(String, f64)> = ["Mg", "Be", "Si", "Ge"]
            .iter()
            .map(|id| ((*id).to_string(), 1.0))
            .collect();
        let req = SolveRequest {
            fermi: Some(input),
            locked: &locked,
            ..SolveRequest::new("corundum", lab, 5.0)
        };
        let search = Search::new(cat(), host, &req, &ctx);
        assert_eq!(search.co_dopant_range(&input), None);
        // One free acceptor is a range again, downwards only.
        let req = SolveRequest {
            locked: &locked[1..],
            ..req
        };
        let search = Search::new(cat(), host, &req, &ctx);
        let (lowest, highest) = search
            .co_dopant_range(&input)
            .expect("magnesium may be added");
        let own = fermi::natural_ef(host, &search.locked, &input, &[]).expect("a Fermi model");
        assert!(lowest < own, "{lowest} against {own}");
        assert!((highest - own).abs() < 1e-12, "{highest} against {own}");
    }

    /// A candidate of the items `ids` whose accept metric is `metric`.
    fn candidate_of(ids: &[&str], metric: f64) -> Candidate {
        Candidate {
            ids: ids.iter().map(|id| (*id).to_string()).collect(),
            amounts: vec![1.0; ids.len()],
            treatments: Vec::new(),
            de: metric,
            de_a: None,
            metric,
            cost: metric * metric + KAPPA * ids.len() as f64,
            tiebreak: 0.0,
            counted: ids.len(),
        }
    }

    #[test]
    fn the_shortlist_keeps_the_best_candidates_of_different_item_sets() {
        let sets = |list: &Shortlist| -> Vec<String> {
            list.kept.iter().map(|held| held.ids.join("+")).collect()
        };
        let mut list = Shortlist::default();
        // The costs: 900 for the locks alone, 145 for chromium, 170 for iron.
        list.offer(&candidate_of(&[], 30.0));
        list.offer(&candidate_of(&["Cr"], 12.0));
        list.offer(&candidate_of(&["Fe"], 13.0));
        // Closer by enough to be worth its second item (143.61): it leads, and chromium stays.
        list.offer(&candidate_of(&["Cr", "Fe"], 11.9));
        // Chromium with something that does not pay for itself (146) is not kept.
        list.offer(&candidate_of(&["Cr", "Ti"], 12.0));
        list.offer(&candidate_of(&["V"], 12.5));
        assert_eq!(sets(&list), ["Cr+Fe", "Cr", "V", "Fe", ""]);
        list.offer(&candidate_of(&["Fe", "Ti"], 12.9));
        assert_eq!(sets(&list), ["Cr+Fe", "Cr", "V", "Fe+Ti", "Fe", ""]);
        // Titanium alone ranks before iron with titanium, which is then titanium with
        // something added and goes.
        list.offer(&candidate_of(&["Ti"], 12.6));
        assert_eq!(sets(&list), ["Cr+Fe", "Cr", "V", "Ti", "Fe", ""]);
        // The list is full: one more pushes the last one out.
        list.offer(&candidate_of(&["Mn"], 12.55));
        assert_eq!(sets(&list), ["Cr+Fe", "Cr", "V", "Mn", "Ti", "Fe"]);
        // One that ranks behind all of them is not taken.
        list.offer(&candidate_of(&["Ni"], 20.0));
        assert_eq!(sets(&list), ["Cr+Fe", "Cr", "V", "Mn", "Ti", "Fe"]);
        assert_eq!(list.kept.len(), SHORTLIST);
    }

    /// A scored corundum recipe of `items`, whose accept metric is `metric`.
    fn scored_of(items: &[&str], metric: f64) -> Scored {
        let mut recipe = ColorRecipe::new("corundum", cat().data_version);
        for id in items {
            recipe.set_amount(id, 1.0);
        }
        Scored {
            alternative: Alternative {
                recipe,
                achieved: BodyColor {
                    xyz: [0.0; 3],
                    lab: [0.0; 3],
                    srgb: [0; 3],
                    out_of_gamut: false,
                },
                delta_e: metric,
                delta_e_a: None,
                reachable: metric <= ACCEPT_DE,
            },
            metric,
            cost: metric * metric + KAPPA * items.len() as f64,
        }
    }

    #[test]
    fn the_other_recipes_are_near_the_answer_and_nothing_with_something_added() {
        let sets = |list: &[Alternative]| -> Vec<String> {
            list.iter()
                .map(|alt| {
                    let ids: Vec<&str> = alt.recipe.entries.iter().map(|e| e.id.as_str()).collect();
                    ids.join("+")
                })
                .collect()
        };
        // The answer: chromium with iron at dE00 12, so what is listed lies within 14.
        let best = scored_of(&["Cr", "Fe"], 12.0).alternative.recipe;
        let pool = vec![
            scored_of(&["Cr"], 13.0),
            // The answer's own items, found again in another round.
            scored_of(&["Cr", "Fe"], 12.0),
            // The answer with something added.
            scored_of(&["Cr", "Fe", "Ti"], 11.99),
            scored_of(&["V"], 12.5),
            // Too far.
            scored_of(&["Mn"], 14.5),
            // Vanadium, which is listed before it, with something added.
            scored_of(&["Ti", "V"], 12.6),
            scored_of(&["Cr", "V"], 12.4),
        ];
        // In the order of the cost: 155.76, 157.25, 170.
        assert_eq!(
            sets(&near_alternatives(&best, 12.0, pool)),
            ["Cr+V", "V", "Cr"]
        );
        // A far answer takes a wider margin, a tenth of its own: 33 for dE00 30.
        let far = vec![scored_of(&["Mn"], 32.9), scored_of(&["V"], 33.1)];
        assert_eq!(sets(&near_alternatives(&best, 30.0, far)), ["Mn"]);
        // No more than the list holds.
        let many: Vec<Scored> = ["Co", "Cu", "Mn", "Mo", "Ni", "Pd", "Ru"]
            .iter()
            .enumerate()
            .map(|(at, id)| scored_of(&[*id], 12.1 + 0.1 * at as f64))
            .collect();
        assert_eq!(
            sets(&near_alternatives(&best, 12.0, many)),
            ["Co", "Cu", "Mn", "Mo", "Ni"]
        );
        // A recipe without a number is not listed.
        let blank = vec![scored_of(&["V"], f64::NAN)];
        assert_eq!(
            near_alternatives(&best, 12.0, blank),
            [] as [Alternative; 0]
        );
    }

    #[test]
    fn a_recipe_nearly_as_close_is_listed_beside_the_answer() {
        // A faint pink: chromium just above its smallest amount. The twin: the pure host misses
        // it by dE00 1.74, which is no match and yet nearly as close. Every other element alone
        // stays farther away than the pure host (1.74 to 2.05), so it is the pure host with
        // something added and is not listed.
        let mut stone = ColorRecipe::new("corundum", cat().data_version);
        stone.set_amount("Cr", 0.0022);
        let target = forward(&stone);
        let res = solve_physics(cat(), "corundum", target, None, 5.0, &[]);
        assert!(res.reachable, "dE {}", res.delta_e);
        let ids: Vec<&str> = res.recipe.entries.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, ["Cr"]);
        assert_eq!(res.alternatives.len(), 1, "{:?}", res.alternatives);
        let pure = &res.alternatives[0];
        assert!(pure.recipe.entries.is_empty(), "{:?}", pure.recipe.entries);
        assert!(!pure.reachable);
        assert!((pure.delta_e - 1.74).abs() < 0.05, "dE {}", pure.delta_e);
        let rendered = delta_e_2000(target, forward(&pure.recipe));
        assert!(
            (rendered - pure.delta_e).abs() < 1e-6,
            "{rendered} vs {}",
            pure.delta_e
        );
    }

    /// What every list of other recipes holds, whatever is in it.
    fn check_alternatives(res: &SolveResult, target: [f64; 3]) {
        assert!(res.alternatives.len() <= MAX_ALTERNATIVES);
        let near = res.delta_e + ALTERNATIVE_MARGIN_DE.max(ALTERNATIVE_SHARE * res.delta_e);
        for (at, alt) in res.alternatives.iter().enumerate() {
            let rendered = delta_e_2000(target, forward(&alt.recipe));
            assert!(
                (rendered - alt.delta_e).abs() < 1e-6,
                "{rendered} vs {}",
                alt.delta_e
            );
            assert!(alt.delta_e <= near + 1e-9, "{} beyond {near}", alt.delta_e);
            assert_eq!(alt.reachable, alt.delta_e <= ACCEPT_DE);
            assert_eq!(alt.recipe.fermi, res.recipe.fermi);
            assert!(
                !recipe_adds_to(&alt.recipe, &res.recipe),
                "{:?}",
                alt.recipe.entries
            );
            assert!(
                res.alternatives[..at]
                    .iter()
                    .all(|closer| !recipe_adds_to(&alt.recipe, &closer.recipe)),
                "{:?}",
                alt.recipe.entries
            );
        }
    }

    #[test]
    fn the_other_recipes_of_a_solve_are_what_they_say() {
        // Without growth chemistry, a color out of reach: every stage runs.
        let hard = [60.0, -70.0, 70.0];
        let res = solve_physics(cat(), "corundum", hard, None, 5.0, &[]);
        check_alternatives(&res, hard);
        // With it and the Fermi level following the dopants: the candidates of every round and
        // of the search with a co-dopant, each as the recipe it is with the level following.
        let purple = crate::color::body_color::srgb_to_lab([106.0, 27.0, 154.0].map(|c| c / 255.0));
        let never = AtomicBool::new(false);
        let req = SolveRequest {
            fermi: Some(following_the_dopants()),
            ..SolveRequest::new("corundum", purple, 15.0)
        };
        let res = solve_physics_with(cat(), &req, &never).expect("not cancelled");
        assert_eq!(res.recipe.fermi, Some(following_the_dopants()));
        check_alternatives(&res, purple);
    }

    #[test]
    fn fantasy_solver_reproduces_a_legacy_band_color() {
        let peaks = [0.4_f32, 1.8, 0.9];
        let bands = legacy_rgb_bands(peaks);
        let col = body_color(
            |l| bands.iter().map(|b| f64::from(b.evaluate(f32_of(l)))).sum(),
            1.0,
            Illuminant::D65,
        );
        let never = AtomicBool::new(false);
        let sol = solve_fantasy_lab(col.lab, &never).expect("not cancelled");
        assert!(sol.delta_e <= 1.0, "dE {}", sol.delta_e);
        // A colorless target needs no absorption at all.
        assert_eq!(solve_fantasy([1.0, 1.0, 1.0]), [0.0, 0.0, 0.0]);
        // A red pick absorbs green/blue much more than red.
        let red = solve_fantasy([0.8, 0.1, 0.1]);
        assert!(red[0] < red[1] && red[0] < red[2], "{red:?}");
    }

    fn body_target(lch: [f64; 3], path_mm: f64) -> BodyColorTarget {
        BodyColorTarget { lch, path_mm }
    }

    fn solve_body(lch: [f64; 3], path_mm: f64) -> BodyColorSolution {
        let never = AtomicBool::new(false);
        solve_body_color(&body_target(lch, path_mm), &never).expect("not cancelled")
    }

    /// The Lab of `amplitudes` at `path_mm` through the public forward model.
    fn body_lab(amplitudes: [f32; 7], path_mm: f64) -> [f64; 3] {
        let bands = crate::optics::absorption::body_color_bands(amplitudes);
        body_color(
            |l| bands.iter().map(|b| f64::from(b.evaluate(f32_of(l)))).sum(),
            path_mm,
            Illuminant::D65,
        )
        .lab
    }

    #[test]
    fn body_color_round_trips_a_blue_at_5_mm() {
        // A known blue: absorbs yellow through red.
        let lab = body_lab([0.0, 0.0, 0.0, 0.05, 0.15, 0.3, 0.2], 5.0);
        let lch = crate::color::body_color::lab_to_lch(lab);
        let sol = solve_body(lch, 5.0);
        assert!(sol.reachable && sol.delta_e < 1.0, "dE {}", sol.delta_e);
        // The solution, rebuilt through the public bands, lands on the target.
        let back = body_lab(sol.amplitudes_per_mm, 5.0);
        assert!(delta_e_2000(lab, back) < 1.0, "{back:?} vs {lab:?}");
        // A directly typed mid-saturation blue is reachable too.
        let typed = solve_body([50.0, 30.0, 265.0], 5.0);
        assert!(typed.reachable, "dE {}", typed.delta_e);
    }

    #[test]
    fn body_color_clear_is_all_zero() {
        let sol = solve_body([100.0, 0.0, 0.0], 5.0);
        assert_eq!(sol.amplitudes_per_mm, [0.0; 7]);
        assert!(sol.reachable);
    }

    #[test]
    fn body_color_doubling_the_path_halves_the_amplitudes() {
        let a = solve_body([55.0, 35.0, 140.0], 5.0);
        let b = solve_body([55.0, 35.0, 140.0], 10.0);
        for (x, y) in a.amplitudes_per_mm.iter().zip(b.amplitudes_per_mm) {
            assert!(
                (x - 2.0 * y).abs() <= 1e-4 * x.abs().max(1e-3),
                "{x} vs 2*{y}"
            );
        }
        assert!((a.delta_e - b.delta_e).abs() < 1e-6);
    }

    #[test]
    fn body_color_solve_is_deterministic() {
        let a = solve_body([60.0, 45.0, 30.0], 7.5);
        let b = solve_body([60.0, 45.0, 30.0], 7.5);
        assert_eq!(
            a.amplitudes_per_mm.map(f32::to_bits),
            b.amplitudes_per_mm.map(f32::to_bits)
        );
        assert_eq!(a.delta_e.to_bits(), b.delta_e.to_bits());
        assert_eq!(a.evals, b.evals);
    }

    #[test]
    fn body_color_solve_honours_cancellation() {
        let stop = AtomicBool::new(true);
        assert_eq!(
            solve_body_color(&body_target([50.0, 20.0, 90.0], 5.0), &stop),
            Err(Cancelled)
        );
    }
}
