//! The row search of a keep-look run ([`crate::optimize::OptimizeOptions::row_search`]).
//!
//! A keep-look run holds every facet to its share and every row to its order, so the
//! per-tier stages can only nudge one angle at a time inside a narrow corridor. Moving a whole
//! row together is a different kind of step: stretching every pavilion tier alike
//! (`tan a' = k * tan a`, the convention of `families::axial_preference`) keeps the pattern of
//! the stone and only changes its depth. This stage looks for such steps first, with a few
//! parameters instead of one angle per tier:
//!
//! - `k_crown` and `k_pavilion` scale the tangent of every free tier of that zone (the zone
//!   steeper or shallower as a whole), and
//! - `s_crown` and `s_pavilion` spread the zone's angles about the middle of its free rows, or
//!   close them up.
//!
//! A variable exists only where it can act: a `k` needs two free tiers in its zone, an `s` needs
//! three tiers with distinct angles. Only free tiers change their angle. The search's projection
//! resets every other angle anyway, so a point starts as a polish point does
//! ([`build_free_angle_candidate`], which also turns anchored tiers about their hinges and
//! checks safety and bounds).
//!
//! For the pattern to stay, a tangent factor has to stretch the stone, not only the angles: each
//! hinge moves along the axis with the stretch, and so do the table and the culet when the run
//! may move them ([`RowFrame::point`]). A spread is no stretch and does change the pattern. Every
//! point is scored through [`evaluate_in_context`], which applies the look gate. The parameters
//! start at one and are searched by [`polish::run_polish`].

use super::{Baseline, OptimizeConfig, SearchHooks, SearchStage};
use crate::{
    design::{Design, FacetSide, is_horizontal_angle},
    optimize::{
        candidate::{
            CandidateOutcome, SearchContext, build_free_angle_candidate, evaluate_in_context,
        },
        look::{EQUAL_ANGLE_DEG, RowSearch},
        polish,
        pool::CandidatePool,
        space::{SearchSpace, write_hinge_depth},
    },
};
use pleochroma::geometry::meet_solver::MeetConstraint;
use std::f64::consts::FRAC_PI_2;

/// The smallest value a row parameter may take.
const MIN_FACTOR: f64 = 0.8;
/// The largest value a row parameter may take.
const MAX_FACTOR: f64 = 1.25;
/// The simplex's first step on every parameter: one percent.
///
/// A step that stays inside what the keep-look policy allows: a spread moves junctions, which
/// the policy holds to a travel of 0.05, and a stretch changes the depth of its zone. The
/// simplex grows where a stone allows more (its expansion doubles a step that gains).
const START_STEP: f64 = 0.01;
/// The simplex's largest single-axis spread below which the stage stops.
const MIN_SPREAD: f64 = 0.002;
/// Tiers at or beyond this angle magnitude are girdle tiers: no row of a zone.
const GIRDLE_ANGLE_DEG: f64 = 89.999;
/// Distinct angles a zone needs before its spread parameter exists.
const MIN_DISTINCT_FOR_SPREAD: usize = 3;

/// The four row parameters: a tangent factor `k` and a spread factor `s` for each zone. A
/// parameter without a variable stays at one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct RowParams {
    pub(super) k_crown: f64,
    pub(super) k_pavilion: f64,
    pub(super) s_crown: f64,
    pub(super) s_pavilion: f64,
}

impl RowParams {
    /// Every parameter at one: the starting design's own angles.
    #[cfg(test)]
    pub(super) const IDENTITY: Self = Self {
        k_crown: 1.0,
        k_pavilion: 1.0,
        s_crown: 1.0,
        s_pavilion: 1.0,
    };

    const fn k(&self, side: FacetSide) -> f64 {
        match side {
            FacetSide::Crown => self.k_crown,
            FacetSide::Pavilion => self.k_pavilion,
        }
    }

    const fn s(&self, side: FacetSide) -> f64 {
        match side {
            FacetSide::Crown => self.s_crown,
            FacetSide::Pavilion => self.s_pavilion,
        }
    }

    /// Whether every parameter lies in `[0.8, 1.25]` (a value that is not a number does not).
    fn in_range(&self) -> bool {
        [self.k_crown, self.k_pavilion, self.s_crown, self.s_pavilion]
            .iter()
            .all(|factor| (MIN_FACTOR..=MAX_FACTOR).contains(factor))
    }
}

/// The tiers' angles after the row parameters act, as absolute radians.
///
/// `start_abs_rad` holds the magnitude of each moved tier's starting angle and `zone_of` its
/// zone. Per tier, with `c` the middle of the zone's smallest and largest angle:
///
/// - `b = c + s * (a - c)`, with the zone's spread factor `s`;
/// - `a' = atan(k * tan b)`, with the zone's tangent factor `k`.
///
/// A tier whose spread leaves `(0, 90)` degrees comes back as `NaN`, which the candidate
/// builder refuses like any other unsafe angle. The caller restores each tier's sign.
pub(super) fn row_angles(
    start_abs_rad: &[f64],
    zone_of: &[FacetSide],
    params: &RowParams,
) -> Vec<f64> {
    debug_assert_eq!(start_abs_rad.len(), zone_of.len());
    let centre = |side: FacetSide| {
        let (low, high) = start_abs_rad
            .iter()
            .zip(zone_of)
            .filter(|&(_, &zone)| zone == side)
            .fold(
                (f64::INFINITY, f64::NEG_INFINITY),
                |(low, high), (&a, _)| (low.min(a), high.max(a)),
            );
        f64::midpoint(low, high)
    };
    let centres = [centre(FacetSide::Crown), centre(FacetSide::Pavilion)];
    start_abs_rad
        .iter()
        .zip(zone_of)
        .map(|(&a, &side)| {
            let c = match side {
                FacetSide::Crown => centres[0],
                FacetSide::Pavilion => centres[1],
            };
            let b = params.s(side).mul_add(a - c, c);
            if b > 0.0 && b < FRAC_PI_2 {
                (params.k(side) * b.tan()).atan()
            } else {
                f64::NAN
            }
        })
        .collect()
}

/// Which of the four row parameters exist for a design, in the order of the search vector:
/// `[k_crown, k_pavilion, s_crown, s_pavilion]`, each only when its condition holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct RowVars {
    k: [bool; 2],
    s: [bool; 2],
}

impl RowVars {
    /// How many variables the search vector has.
    pub(super) fn len(self) -> usize {
        self.k
            .iter()
            .chain(&self.s)
            .filter(|&&active| active)
            .count()
    }

    /// The parameters a search vector `x` stands for; a parameter without a variable is one.
    pub(super) fn params(self, x: &[f64]) -> RowParams {
        let mut values = x.iter().copied();
        let mut next = |active: bool| {
            if active {
                values.next().unwrap_or(1.0)
            } else {
                1.0
            }
        };
        RowParams {
            k_crown: next(self.k[0]),
            k_pavilion: next(self.k[1]),
            s_crown: next(self.s[0]),
            s_pavilion: next(self.s[1]),
        }
    }
}

/// The free tiers the row stage moves, with what is needed to turn parameters into a
/// free-angle vector.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct RowFrame {
    /// The angle of every free tier of the run, in free-tier order: the reference every point
    /// is safety-checked against, and the value a tier the stage does not move keeps.
    pub(super) start_free: Vec<f64>,
    /// For each moved tier, its position in `start_free`.
    slots: Vec<usize>,
    /// For each moved tier, its zone.
    zone_of: Vec<FacetSide>,
    /// For each moved tier, the magnitude of its starting angle in radians.
    start_abs_rad: Vec<f64>,
}

impl RowFrame {
    /// The frame of `design`'s free tiers `free`: the girdle tiers (angle magnitude at or past
    /// `89.999` degrees) are left out, every other free tier is a row of its zone.
    pub(super) fn new(design: &Design, free: &[usize]) -> Self {
        let start_free: Vec<f64> = free.iter().map(|&i| design.tiers[i].angle_deg).collect();
        let mut slots = Vec::new();
        let mut zone_of = Vec::new();
        let mut start_abs_rad = Vec::new();
        for (slot, &angle) in start_free.iter().enumerate() {
            if angle.abs() >= GIRDLE_ANGLE_DEG {
                continue;
            }
            slots.push(slot);
            zone_of.push(FacetSide::of_angle_deg(angle));
            start_abs_rad.push(angle.abs().to_radians());
        }
        Self {
            start_free,
            slots,
            zone_of,
            start_abs_rad,
        }
    }

    /// The row parameters that exist: a `k` for a zone with at least two free tiers, an `s`
    /// for a zone with at least three free tiers whose angles differ by more than
    /// [`EQUAL_ANGLE_DEG`].
    pub(super) fn vars(&self) -> RowVars {
        let zone = |side: FacetSide| {
            let mut angles: Vec<f64> = self
                .start_abs_rad
                .iter()
                .zip(&self.zone_of)
                .filter(|&(_, &zone)| zone == side)
                .map(|(&a, _)| a.to_degrees())
                .collect();
            angles.sort_by(f64::total_cmp);
            let distinct = usize::from(!angles.is_empty())
                + angles
                    .windows(2)
                    .filter(|pair| pair[1] - pair[0] > EQUAL_ANGLE_DEG)
                    .count();
            (angles.len() >= 2, distinct >= MIN_DISTINCT_FOR_SPREAD)
        };
        let (k_crown, s_crown) = zone(FacetSide::Crown);
        let (k_pavilion, s_pavilion) = zone(FacetSide::Pavilion);
        RowVars {
            k: [k_crown, k_pavilion],
            s: [s_crown, s_pavilion],
        }
    }

    /// The free-angle vector (degrees, free-tier order) the parameters stand for: each moved
    /// tier at its mapped angle with its starting sign, every other free tier unchanged.
    pub(super) fn angles(&self, params: &RowParams) -> Vec<f64> {
        let moved = row_angles(&self.start_abs_rad, &self.zone_of, params);
        let mut angles = self.start_free.clone();
        for (&slot, radians) in self.slots.iter().zip(moved) {
            angles[slot] = radians.to_degrees().copysign(self.start_free[slot]);
        }
        angles
    }

    /// The design the parameters stand for, or `None` when it cannot be built.
    ///
    /// The free tiers `free` of `design` take the angles of [`Self::angles`] as a polish point
    /// takes its own ([`build_free_angle_candidate`]: safety, bounds, every anchored tier
    /// turned about its hinge). Each zone's tangent factor is then made a true stretch along
    /// the axis ([`Self::stretch_zone`]), which moves the flat tiers `flat` (see
    /// [`flat_tiers`]) with it.
    pub(super) fn point(
        &self,
        design: &Design,
        free: &[usize],
        params: &RowParams,
        space: &SearchSpace,
        flat: &[usize],
    ) -> Option<Design> {
        let mut point = build_free_angle_candidate(
            design,
            free,
            &self.start_free,
            &self.angles(params),
            space,
        )?;
        let stretched = [FacetSide::Crown, FacetSide::Pavilion]
            .into_iter()
            .all(|side| self.stretch_zone(&mut point, free, side, params.k(side), space, flat));
        stretched.then_some(point)
    }

    /// Makes the tangent factor `k` of the zone `side` a true stretch of that zone along the
    /// axis.
    ///
    /// Turning every tier about its own hinge is not one: the hinges of a zone lie at
    /// different heights (a pavilion main of a brilliant hinges a fifth of the stone's width
    /// below its lower girdle facets), and the zone's flat tier (table or culet) does not turn
    /// at all. The planes then slide against each other and the facet pattern changes, far
    /// more than the depth does. A stretch by `k` about the height `y0` moves a point at height
    /// `y` to `y0 + k (y - y0)` and keeps its place seen along the axis. So every anchored row
    /// of the zone is pinned through its hinge moved that way, and every flat tier of `flat`
    /// on that side moves with it. `y0` is the height of the zone's hinge nearest the girdle,
    /// which therefore stays where it is. Seen along the axis the zone's facets keep their
    /// outlines; only the zone's depth changes.
    ///
    /// Nothing is done for a factor of one or a zone without an anchored row. `false` when a
    /// moved tier gets no usable mast.
    fn stretch_zone(
        &self,
        point: &mut Design,
        free: &[usize],
        side: FacetSide,
        k: f64,
        space: &SearchSpace,
        flat: &[usize],
    ) -> bool {
        if k.to_bits() == 1.0_f64.to_bits() {
            return true;
        }
        let rows: Vec<(usize, f64)> = self
            .slots
            .iter()
            .zip(&self.zone_of)
            .filter(|&(_, &zone)| zone == side)
            .filter_map(|(&slot, _)| {
                let tier = *free.get(slot)?;
                Some((tier, space.hinge_height(tier)?))
            })
            .collect();
        let heights = rows.iter().map(|&(_, height)| height);
        let (fixed, sign): (f64, f64) = match side {
            FacetSide::Crown => (heights.fold(f64::INFINITY, f64::min), 1.0),
            FacetSide::Pavilion => (heights.fold(f64::NEG_INFINITY, f64::max), -1.0),
        };
        if !fixed.is_finite() {
            return true;
        }
        for &(tier, height) in &rows {
            let moved = (k - 1.0).mul_add(height - fixed, height);
            if !space.pin_at_hinge_height(point, tier, moved) {
                return false;
            }
        }
        for &tier in flat {
            let Some(flat_tier) = point.tiers.get_mut(tier) else {
                continue;
            };
            if FacetSide::of_angle_deg(flat_tier.angle_deg) != side {
                continue;
            }
            let MeetConstraint::ScaleReference(mast) = flat_tier.constraint else {
                continue;
            };
            // A flat tier's plane lies at the height `sign * depth`.
            let depth = mast.abs();
            let moved = (k - 1.0).mul_add(sign.mul_add(-fixed, depth), depth);
            if !write_hinge_depth(&mut flat_tier.constraint, moved) {
                return false;
            }
        }
        true
    }
}

/// The flat tiers (table, culet) a row stretch may move: the horizontal tiers among `masts`,
/// the depths the run's projection may change.
pub(super) fn flat_tiers(design: &Design, masts: &[usize]) -> Vec<usize> {
    masts
        .iter()
        .copied()
        .filter(|&tier| {
            design
                .tiers
                .get(tier)
                .is_some_and(|flat| is_horizontal_angle(flat.angle_deg))
        })
        .collect()
}

/// [`run_rows_stage`]'s return: the design and `Fast` score it ended on (the starting design
/// and the baseline score when no point improved on it), how many evaluations it spent, whether
/// cancellation cut it short, and the candidate pool as it ended.
pub(super) struct RowsStageOutcome {
    pub(super) design: Design,
    pub(super) score: f32,
    pub(super) evaluations: usize,
    pub(super) cancelled: bool,
    pub(super) pool: CandidatePool,
}

impl RowsStageOutcome {
    /// The outcome of a stage that did not run: `design` itself at `score`, no evaluations.
    pub(super) fn skipped(design: &Design, score: f32, pool: CandidatePool) -> Self {
        Self {
            design: design.clone(),
            score,
            evaluations: 0,
            cancelled: false,
            pool,
        }
    }
}

/// The evaluations the row stage may spend: `share` of `max_evaluations`, rounded down and
/// never above it. A share that is not a number or is not positive gives none.
fn row_budget(max_evaluations: usize, share: f64) -> usize {
    // An evaluation budget is far below 2^52, and the product is non-negative and rounded
    // down before it is converted back.
    let budget =
        pleochroma::cast::f64_to_usize((max_evaluations as f64 * share.clamp(0.0, 1.0)).floor());
    budget.min(max_evaluations)
}

/// The smallest turn, in degrees, that tells a row point from the design the run started with.
const TURNED_DEG: f64 = 1e-9;

/// Whether `state` turns a free tier of `start`, beyond the rounding of a point that comes back
/// to it.
fn turns_a_tier(start: &Design, state: &Design, free: &[usize]) -> bool {
    free.iter()
        .any(|&i| (state.tiers[i].angle_deg - start.tiers[i].angle_deg).abs() > TURNED_DEG)
}

/// The row stage: coordinated row moves from `design`, before the per-tier stages.
///
/// The budget is [`RowSearch::budget_share`] of [`OptimizeConfig::max_evaluations`]; the stage
/// does not run (zero evaluations) when no row variable exists or the budget is below the
/// number of variables plus two (the simplex and one step). It reports
/// [`SearchStage::Rows`] after every evaluation with a count that starts at zero, and never
/// evaluates more often than its budget. Every accepted point is offered to the candidate pool,
/// and the best one that scores below the starting design's `Fast` score is the stage's design.
pub(super) fn run_rows_stage(
    design: &Design,
    config: &OptimizeConfig,
    ctx: &SearchContext,
    baseline: &Baseline,
    mut pool: CandidatePool,
    hooks: &SearchHooks<'_>,
    row_search: RowSearch,
) -> RowsStageOutcome {
    let free = &baseline.free;
    let start_score = baseline.before_score_fast;
    let frame = RowFrame::new(design, free);
    let vars = frame.vars();
    let variables = vars.len();
    let budget = row_budget(config.max_evaluations, row_search.budget_share);
    if variables == 0 || budget < variables + 2 {
        return RowsStageOutcome::skipped(design, start_score, pool);
    }

    // The table and the culet follow a stretch of their zone when the run may move them.
    let flat = flat_tiers(
        design,
        ctx.space
            .feasible
            .as_ref()
            .map_or(&[][..], |feasible| feasible.masts.as_slice()),
    );
    let mut done = 0usize;
    let mut best: Option<(Design, f32)> = None;
    let evaluate = |x: &[f64]| -> f32 {
        let params = vars.params(x);
        let score = if params.in_range() {
            frame.point(design, free, &params, ctx.space, &flat).map_or(
                f32::INFINITY,
                |candidate| match evaluate_in_context(&candidate, ctx) {
                    CandidateOutcome::Rejected => f32::INFINITY,
                    CandidateOutcome::Accepted {
                        score,
                        design: accepted,
                    } => {
                        // Whatever its score says against the start's: the `Full` ratings
                        // decide that. The start itself, which a row point can come back to,
                        // is no state to offer.
                        if score < start_score || turns_a_tier(design, &accepted, free) {
                            pool.offer_design(&accepted, free, score);
                        }
                        let best_so_far = best.as_ref().map_or(start_score, |&(_, s)| s);
                        if score < best_so_far {
                            best = Some((*accepted, score));
                        }
                        score
                    }
                },
            )
        } else {
            f32::INFINITY
        };
        done += 1;
        hooks.report(done, SearchStage::Rows);
        score
    };

    let result = polish::run_polish(
        &vec![1.0; variables],
        start_score,
        START_STEP,
        budget,
        MIN_SPREAD,
        &|| hooks.is_cancelled(),
        evaluate,
    );

    let (design, score) = best.unwrap_or_else(|| (design.clone(), start_score));
    RowsStageOutcome {
        design,
        score,
        evaluations: result.evaluations,
        cancelled: result.cancelled,
        pool,
    }
}

#[cfg(test)]
mod map_tests;
#[cfg(test)]
mod stage_tests;
#[cfg(test)]
mod tests;
