//! The plan of a run: which move families are tried for which weakness, and how many seeds each may
//! emit (blueprint 3.6 and 4.5).
//!
//! The plan is a pure function of the weaknesses the base design shows, the run's options and its
//! budget, so the CLI can print it and the app can show it before any seed is built. A run follows
//! it: [`ExplorePlan::build_for`] decides every family's fate once, and the search records the same
//! reason in the tried summary.
//!
//! # The table
//!
//! [`moves_for`] is the fixed table of blueprint 3.6: for each weakness the families tried first.
//! Fired weaknesses are taken most severe first, each asks for its families in table order, and the
//! union in that order is the priority list. The three controls (M5, M6 and M11) are always tried,
//! because they are cheap and show what angles alone can do; they take slots of their own out of the
//! budget's family limit. When nothing fired, every family is tried with
//! [`NOTHING_FIRED_SEEDS_PER_FAMILY`] seeds each: a pure "what else could this be" run.
//!
//! # Start values
//!
//! Every number here is a start value until the owner's calibration sessions.

use super::{
    base::BaseAnalysis,
    moves::{Move, builtin_moves},
    types::{
        ExploreBudget, ExploreOptions, MoveFamily, NotTried, TILT_RATING_WIDE_DEG, Weakness,
        WeaknessKind,
    },
};
use pleochroma::geometry::meet_solver::Block;

/// Seeds per family when no weakness fired ("two seeds each", blueprint 3.6).
pub const NOTHING_FIRED_SEEDS_PER_FAMILY: usize = 2;

/// What one screening score costs, in units: the table-up core pass (1), the screening stack (5) and
/// eight small-tilt poses (8).
pub const SCREEN_UNITS: u32 = 14;

/// What one refinement evaluation costs, in units (blueprint 4.5: 14 U per evaluation).
pub const REFINE_EVALUATION_UNITS: u32 = SCREEN_UNITS;

/// What the full score of one finalist costs at the default rating range, in units.
pub const FINAL_SCORE_UNITS: u32 = 338;

/// What the full score of one finalist costs when the tilt is rated over the wide range, in units.
pub const FINAL_SCORE_UNITS_WIDE: u32 = 821;

/// What sensing the base design costs at the default rating range, in units.
pub const BASE_SENSE_UNITS: u32 = 310;

/// What sensing the base design costs when the tilt is rated over the wide range, in units.
pub const BASE_SENSE_UNITS_WIDE: u32 = 793;

/// The three controls: angle-only families every run includes.
pub const CONTROL_FAMILIES: [MoveFamily; 3] =
    [MoveFamily::Crown, MoveFamily::Pavilion, MoveFamily::Pair];

/// The families tried first for a weakness, in order (blueprint 3.6).
///
/// S2, S4 and S12 share a row, and so do S3 and S9. No row names M8 (girdle facets): it is tried only
/// in a run where nothing fired and the outline may change.
#[must_use]
pub const fn moves_for(kind: WeaknessKind) -> &'static [MoveFamily] {
    match kind {
        WeaknessKind::ViewerReflection => &[
            MoveFamily::Culet,
            MoveFamily::Table,
            MoveFamily::Split,
            MoveFamily::Pavilion,
        ],
        WeaknessKind::OneNoteCenter | WeaknessKind::CoarseCenter | WeaknessKind::DarkCenter => &[
            MoveFamily::Culet,
            MoveFamily::Split,
            MoveFamily::Turn,
            MoveFamily::Pavilion,
        ],
        WeaknessKind::Static | WeaknessKind::WeakSparkle => &[
            MoveFamily::Split,
            MoveFamily::Culet,
            MoveFamily::Star,
            MoveFamily::BreakFacets,
        ],
        WeaknessKind::SmallTiltWindow => &[
            MoveFamily::Pavilion,
            MoveFamily::BreakFacets,
            MoveFamily::Pair,
        ],
        WeaknessKind::DarkPocket => &[
            MoveFamily::BreakFacets,
            MoveFamily::Crown,
            MoveFamily::Pair,
            MoveFamily::Remove,
        ],
        WeaknessKind::LowContrast => &[MoveFamily::Star, MoveFamily::Table, MoveFamily::Split],
        WeaknessKind::WeakFire => &[MoveFamily::Crown, MoveFamily::Table, MoveFamily::Star],
        WeaknessKind::YieldOrDepth => &[MoveFamily::Pavilion, MoveFamily::Crown, MoveFamily::Table],
        WeaknessKind::Cuttability => &[MoveFamily::Merge, MoveFamily::Remove, MoveFamily::Turn],
    }
}

/// The weakness a family is named for when no fired weakness asks for it: the first row of the
/// table that lists it, and the cuttability weakness for M8, which no row lists.
#[must_use]
pub fn default_target(family: MoveFamily) -> WeaknessKind {
    WeaknessKind::ALL
        .into_iter()
        .find(|&kind| moves_for(kind).contains(&family))
        .unwrap_or(WeaknessKind::Cuttability)
}

/// What the plan says of one family.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FamilyPlan {
    /// The family.
    pub family: MoveFamily,
    /// Why the family is not tried, or `None` when it is.
    pub skipped: Option<NotTried>,
    /// The place among the tried families in priority order, from 0; `None` when not tried.
    pub rank: Option<usize>,
    /// The fired weaknesses whose table row lists the family, most severe first.
    pub asked_by: Vec<WeaknessKind>,
    /// The weakness the family's paths address: the most severe that asks for it; for a control the
    /// most severe fired weakness; else [`default_target`].
    pub target: WeaknessKind,
    /// Whether the family is one of the three controls.
    pub control: bool,
    /// The most seeds the family may emit; 0 when it is not tried.
    pub max_seeds: usize,
}

impl FamilyPlan {
    /// Whether the family is tried.
    #[must_use]
    pub const fn is_tried(&self) -> bool {
        self.skipped.is_none()
    }
}

/// How much work a plan allows, the figures a front end estimates from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlanCounts {
    /// The families tried.
    pub families_tried: usize,
    /// The seeds that may be emitted, at most.
    pub seeds: usize,
    /// The gate checks that may be spent: one per seed and one per refined candidate.
    pub gate_checks: usize,
    /// The screening scores that may be spent.
    pub screenings: usize,
    /// The finalists that may be scored in full, at most.
    pub finalists: usize,
    /// The finalists that may be refined, at most.
    pub refinements: usize,
    /// The refinement evaluations that may be spent, at most.
    pub evaluations: usize,
}

/// Which families a run tries, for which weakness, with how many seeds each (blueprint 3.6, 4.5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExplorePlan {
    /// One entry per family, in the order of [`MoveFamily::ALL`].
    pub families: Vec<FamilyPlan>,
    /// Whether no weakness fired: a "what else could this be" run.
    pub nothing_fired: bool,
    /// What the plan allows.
    pub counts: PlanCounts,
}

impl ExplorePlan {
    /// The plan for the fired `weaknesses` under `options` and `budget`, every family applicable.
    #[must_use]
    pub fn build(
        weaknesses: &[Weakness],
        options: &ExploreOptions,
        budget: &ExploreBudget,
    ) -> Self {
        Self::build_for(weaknesses, options, budget, &|_| true)
    }

    /// The plan of a run on `base`: the families whose move applies to the design, and the base's
    /// own weaknesses (none when the base has not been sensed).
    #[must_use]
    pub fn for_base(base: &BaseAnalysis, options: &ExploreOptions, budget: &ExploreBudget) -> Self {
        let moves = builtin_moves();
        let weaknesses = base
            .sense
            .as_ref()
            .map_or(&[][..], |sense| sense.weaknesses.as_slice());
        Self::build_for(weaknesses, options, budget, &|family| {
            applies(&moves, family, base)
        })
    }

    /// The plan for the fired `weaknesses`, where `applicable` says whether a family's structure fits
    /// the design.
    ///
    /// A family is not tried when the options or the family list leave it out
    /// ([`NotTried::OptionOff`], [`NotTried::NotRequested`]), when it is not applicable, when no
    /// fired weakness asks for it ([`NotTried::NotRequested`]), or when the budget's family limit is
    /// used up ([`NotTried::OverBudget`]). The controls are exempt from the limit.
    #[must_use]
    pub fn build_for(
        weaknesses: &[Weakness],
        options: &ExploreOptions,
        budget: &ExploreBudget,
        applicable: &dyn Fn(MoveFamily) -> bool,
    ) -> Self {
        let mut ordered: Vec<&Weakness> = weaknesses.iter().collect();
        ordered.sort_by(|a, b| {
            b.severity
                .total_cmp(&a.severity)
                .then_with(|| a.kind.cmp(&b.kind))
        });
        let nothing_fired = ordered.is_empty();
        let (asked, order) = priority_order(&ordered);
        let status = statuses(&order, options, budget, applicable);
        let lead = ordered.first().map(|weakness| weakness.kind);
        let mut families: Vec<FamilyPlan> = MoveFamily::ALL
            .iter()
            .map(|&family| {
                let asked_by = asked[family.index()].clone();
                let target = asked_by
                    .first()
                    .copied()
                    .or_else(|| lead.filter(|_| family.is_control()))
                    .unwrap_or_else(|| default_target(family));
                FamilyPlan {
                    family,
                    skipped: status[family.index()],
                    rank: None,
                    asked_by,
                    target,
                    control: family.is_control(),
                    max_seeds: 0,
                }
            })
            .collect();
        let tried: Vec<MoveFamily> = order
            .iter()
            .copied()
            .filter(|family| status[family.index()].is_none())
            .collect();
        let per_family = if nothing_fired {
            budget.seeds_per_family.min(NOTHING_FIRED_SEEDS_PER_FAMILY)
        } else {
            budget.seeds_per_family
        };
        let reserve = if budget.refine_evaluations > 0 {
            tried.len() * budget.keep_per_family.max(1)
        } else {
            0
        };
        let available = budget.gate_checks.saturating_sub(reserve);
        let allotted = seed_counts(tried.len(), per_family, available);
        for (rank, (&family, &seeds)) in tried.iter().zip(&allotted).enumerate() {
            let entry = &mut families[family.index()];
            entry.rank = Some(rank);
            entry.max_seeds = seeds;
        }
        let counts = plan_counts(&families, budget);
        Self {
            families,
            nothing_fired,
            counts,
        }
    }

    /// The plan entry of `family`.
    ///
    /// # Panics
    ///
    /// Never: the plan holds one entry per family.
    #[must_use]
    pub fn family(&self, family: MoveFamily) -> &FamilyPlan {
        &self.families[family.index()]
    }

    /// The tried families in the order of [`MoveFamily::ALL`].
    pub fn tried(&self) -> impl Iterator<Item = &FamilyPlan> + '_ {
        self.families.iter().filter(|entry| entry.is_tried())
    }

    /// The tried families in priority order, the family limit's order.
    #[must_use]
    pub fn priority(&self) -> Vec<MoveFamily> {
        let mut tried: Vec<&FamilyPlan> = self.tried().collect();
        tried.sort_by_key(|entry| entry.rank);
        tried.into_iter().map(|entry| entry.family).collect()
    }

    /// The units of optics a run of this plan may spend, base sensing included, when the tilt is
    /// rated over `tilt_rating_range_deg` (blueprint 4.5).
    #[must_use]
    pub fn estimated_units(&self, tilt_rating_range_deg: u16) -> u32 {
        let wide = tilt_rating_range_deg >= TILT_RATING_WIDE_DEG;
        let (base, final_each) = if wide {
            (BASE_SENSE_UNITS_WIDE, FINAL_SCORE_UNITS_WIDE)
        } else {
            (BASE_SENSE_UNITS, FINAL_SCORE_UNITS)
        };
        let counts = &self.counts;
        let screening = units_of(counts.screenings, SCREEN_UNITS);
        let refining = units_of(counts.evaluations, REFINE_EVALUATION_UNITS);
        let scoring = units_of(counts.finalists, final_each);
        base.saturating_add(screening)
            .saturating_add(refining)
            .saturating_add(scoring)
    }
}

/// `count` times `each` units, saturating.
fn units_of(count: usize, each: u32) -> u32 {
    u32::try_from(count)
        .unwrap_or(u32::MAX)
        .saturating_mul(each)
}

/// How many `each`-unit items `units` pay for.
fn count_for(units: u32, each: u32) -> usize {
    usize::try_from(units / each.max(1)).unwrap_or(usize::MAX)
}

/// Whether the move of `family` in `moves` applies to `base`.
fn applies(moves: &[Box<dyn Move>], family: MoveFamily, base: &BaseAnalysis) -> bool {
    moves
        .iter()
        .find(|candidate| candidate.family() == family)
        .is_some_and(|candidate| candidate.applies(base).is_some())
}

/// Per family the weaknesses that ask for it, and the families in priority order.
///
/// Fired weaknesses most severe first, each with its row of the table; then the controls not named
/// yet. When nothing fired the order is the order of [`MoveFamily::ALL`].
fn priority_order(ordered: &[&Weakness]) -> (Vec<Vec<WeaknessKind>>, Vec<MoveFamily>) {
    let mut asked: Vec<Vec<WeaknessKind>> = vec![Vec::new(); MoveFamily::ALL.len()];
    let mut order: Vec<MoveFamily> = Vec::new();
    if ordered.is_empty() {
        order.extend(MoveFamily::ALL);
        return (asked, order);
    }
    for weakness in ordered {
        for &family in moves_for(weakness.kind) {
            asked[family.index()].push(weakness.kind);
            if !order.contains(&family) {
                order.push(family);
            }
        }
    }
    for family in CONTROL_FAMILIES {
        if !order.contains(&family) {
            order.push(family);
        }
    }
    (asked, order)
}

/// Whether the block restriction of a run leaves `family` in.
///
/// The pavilion leaves out the crown families and M8, the crown the pavilion families and M8, the
/// girdle only M8; the families that work on either side are left to their own moves.
const fn block_allows(family: MoveFamily, block: Option<Block>) -> bool {
    match block {
        None => true,
        Some(Block::Pavilion) => !matches!(
            family,
            MoveFamily::Table | MoveFamily::Star | MoveFamily::Crown | MoveFamily::Girdle
        ),
        Some(Block::Crown) => !matches!(
            family,
            MoveFamily::Culet | MoveFamily::Split | MoveFamily::Pavilion | MoveFamily::Girdle
        ),
        Some(Block::Girdle) => matches!(family, MoveFamily::Girdle),
    }
}

/// Why the options or the structure leave `family` out, before the plan and the budget decide.
fn skip_reason(
    options: &ExploreOptions,
    family: MoveFamily,
    applicable: &dyn Fn(MoveFamily) -> bool,
) -> Option<NotTried> {
    if !options.allows(family) {
        let listed_out = options
            .families
            .as_ref()
            .is_some_and(|only| !only.contains(&family));
        return Some(if listed_out {
            NotTried::NotRequested
        } else {
            NotTried::OptionOff
        });
    }
    if !block_allows(family, options.block) {
        return Some(NotTried::NotRequested);
    }
    if !applicable(family) {
        return Some(NotTried::NotApplicable);
    }
    None
}

/// The fate of every family, indexed by [`MoveFamily::index`]: `None` is tried.
fn statuses(
    order: &[MoveFamily],
    options: &ExploreOptions,
    budget: &ExploreBudget,
    applicable: &dyn Fn(MoveFamily) -> bool,
) -> Vec<Option<NotTried>> {
    let mut status: Vec<Option<NotTried>> = MoveFamily::ALL
        .iter()
        .map(|&family| skip_reason(options, family, applicable))
        .collect();
    let controls_open = CONTROL_FAMILIES
        .iter()
        .filter(|family| status[family.index()].is_none())
        .count();
    let mut slots = budget.families.saturating_sub(controls_open);
    let mut planned = vec![false; MoveFamily::ALL.len()];
    for &family in order {
        let at = family.index();
        if status[at].is_some() {
            continue;
        }
        if family.is_control() {
            planned[at] = true;
        } else if slots > 0 {
            slots -= 1;
            planned[at] = true;
        } else {
            status[at] = Some(NotTried::OverBudget);
        }
    }
    for (at, held) in status.iter_mut().enumerate() {
        if held.is_none() && !planned[at] {
            *held = Some(NotTried::NotRequested);
        }
    }
    status
}

/// The seeds each of `count` families may emit, in priority order.
///
/// Every family gets `per_family` when `available` gate checks pay for it; else `available` is dealt
/// out evenly, the first families taking the remainder, and every family keeps at least one.
fn seed_counts(count: usize, per_family: usize, available: usize) -> Vec<usize> {
    if count == 0 {
        return Vec::new();
    }
    let available = available.max(count);
    if per_family.saturating_mul(count) <= available {
        return vec![per_family; count];
    }
    let share = available / count;
    let extra = available % count;
    (0..count)
        .map(|at| (share + usize::from(at < extra)).min(per_family))
        .collect()
}

/// What the finished family list allows.
fn plan_counts(families: &[FamilyPlan], budget: &ExploreBudget) -> PlanCounts {
    let tried = families.iter().filter(|entry| entry.is_tried()).count();
    let seeds: usize = families.iter().map(|entry| entry.max_seeds).sum();
    let screenings = seeds.min(count_for(budget.screening_units, SCREEN_UNITS));
    let finalists = (tried * budget.keep_per_family.max(1))
        .min(screenings)
        .min(count_for(budget.final_scoring_units, FINAL_SCORE_UNITS));
    let solves = usize::try_from(budget.refinement_solves).unwrap_or(usize::MAX);
    let refinements = solves
        .checked_div(budget.refine_evaluations)
        .map_or(0, |affordable| finalists.min(affordable));
    PlanCounts {
        families_tried: tried,
        seeds,
        gate_checks: seeds + refinements,
        screenings,
        finalists,
        refinements,
        evaluations: refinements * budget.refine_evaluations,
    }
}
