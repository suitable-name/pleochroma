//! The pure rankings of stage 6.
//!
//! The probe pool, the kept set, the continuation budget and the span a refinement searches.

use super::Ranked;
use super::super::{score::ScreenKind, types::ExploreBudget};
use crate::{optics_hints::SAFE_MARGIN_DEG, optimize::MAX_SAFE_CANDIDATE_ANGLE_DEG};
use std::{
    cmp::Ordering as Compared,
    collections::{BTreeMap, BTreeSet},
};

/// How stage 6 picks the probe pool and the kept set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::explore) enum Picking {
    /// Step 1: the best of each family, dealt rank by rank ([`probe_pool`], [`kept_jobs`]).
    PerFamily {
        /// Probes per family.
        probes: usize,
        /// Kept seeds per family (never fewer than one).
        keep: usize,
        /// The most finalists the final scoring pays for.
        cap: usize,
        /// The refinement solves of the stage.
        solves: u32,
    },
    /// A later design: the best over every family ([`node_probe_pool`], [`node_kept_jobs`]).
    PerNode {
        /// Probes of the design.
        probes: usize,
        /// Children kept.
        keep: usize,
        /// The refinement solves of the design ([`node_solves`]).
        solves: u32,
    },
}

impl Picking {
    /// The probe pool of `refinable` at `evaluations` solves per probe.
    #[must_use]
    pub(in crate::explore) fn pool(self, refinable: &[Ranked], evaluations: usize) -> Vec<usize> {
        match self {
            Self::PerFamily { probes, solves, .. } => {
                probe_pool(refinable, probes, solves, evaluations)
            }
            Self::PerNode { probes, solves, .. } => {
                node_probe_pool(refinable, probes, solves, evaluations)
            }
        }
    }

    /// The kept jobs of `ranked`, best first.
    #[must_use]
    pub(in crate::explore) fn kept(self, ranked: &[Ranked]) -> Vec<usize> {
        match self {
            Self::PerFamily { keep, cap, .. } => kept_jobs(ranked, keep, cap),
            Self::PerNode { keep, .. } => node_kept_jobs(ranked, keep),
        }
    }

    /// The refinement solves of the stage.
    #[must_use]
    pub(in crate::explore) const fn solves(self) -> u32 {
        match self {
            Self::PerFamily { solves, .. } | Self::PerNode { solves, .. } => solves,
        }
    }
}

/// The jobs of `ranked` dealt rank by rank across the families, at most `per_family` of each, cut to
/// `cap`.
///
/// Within a family the order is utility descending, then the lower job number; the families deal in
/// the order of their index. The result is in dealing order.
#[must_use]
pub(in crate::explore) fn deal_by_family(
    ranked: &[Ranked],
    per_family: usize,
    cap: usize,
) -> Vec<usize> {
    let mut lists: BTreeMap<usize, Vec<&Ranked>> = BTreeMap::new();
    for entry in ranked {
        lists.entry(entry.family).or_default().push(entry);
    }
    for list in lists.values_mut() {
        list.sort_by(|a, b| {
            b.utility
                .total_cmp(&a.utility)
                .then_with(|| a.job.cmp(&b.job))
        });
    }
    let mut order: Vec<usize> = Vec::new();
    for rank in 0..per_family {
        order.extend(
            lists
                .values()
                .filter_map(|list| list.get(rank).map(|entry| entry.job)),
        );
    }
    order.truncate(cap);
    order
}

/// The probe pool: per family the best `per_family` screened jobs, dealt rank by rank, cut to what
/// `solves` pays for at `evaluations` solves each.
#[must_use]
pub(in crate::explore) fn probe_pool(
    ranked: &[Ranked],
    per_family: usize,
    solves: u32,
    evaluations: usize,
) -> Vec<usize> {
    let cap = usize::try_from(solves)
        .unwrap_or(usize::MAX)
        .checked_div(evaluations)
        .unwrap_or(0);
    deal_by_family(ranked, per_family, cap)
}

/// `seeds` ranked by the better of each job's seed utility and its probed utility in `probed`.
///
/// A job without a probe keeps its seed utility.
#[must_use]
pub(in crate::explore) fn probed_ranking(
    seeds: &[Ranked],
    probed: &BTreeMap<usize, f32>,
) -> Vec<Ranked> {
    seeds
        .iter()
        .map(|entry| Ranked {
            utility: probed
                .get(&entry.job)
                .map_or(entry.utility, |&probe| entry.utility.max(probe)),
            ..*entry
        })
        .collect()
}

/// The kept jobs of `ranked` in dealing order: the best `keep_per_family` of each family (never
/// fewer than one), dealt rank by rank and cut to the `finalist_cap` the final scoring pays for.
#[must_use]
pub(in crate::explore) fn kept_jobs(
    ranked: &[Ranked],
    keep_per_family: usize,
    finalist_cap: usize,
) -> Vec<usize> {
    deal_by_family(ranked, keep_per_family.max(1), finalist_cap)
}

/// The evaluations each kept job still gets, by job, from the `solves_left` after the probes.
///
/// `order` is the kept jobs in dealing order. A job of the probe pool (`pooled`) continues for
/// `refine - probe` evaluations, any other job refines for `refine`. The first in line are paid for;
/// a job that no longer fits is skipped. A job with nothing to do has no entry.
#[must_use]
pub(in crate::explore) fn continuations(
    order: &[usize],
    pooled: &BTreeSet<usize>,
    solves_left: u32,
    refine: usize,
    probe: usize,
) -> BTreeMap<usize, usize> {
    let mut left = solves_left;
    let mut paid = BTreeMap::new();
    for &job in order {
        let evaluations = if pooled.contains(&job) {
            refine.saturating_sub(probe)
        } else {
            refine
        };
        let cost = u32::try_from(evaluations).unwrap_or(u32::MAX);
        if cost > 0 && cost <= left {
            left -= cost;
            paid.insert(job, evaluations);
        }
    }
    paid
}

/// The signed angle range a refinement may search a tier of `angle_deg` in: within `span_deg` of it
/// ([`REFINE_ANGLE_SPAN_DEG`] or [`REFINE_NEIGHBOUR_SPAN_DEG`]), a pavilion tier kept
/// `SAFE_MARGIN_DEG` above the critical angle.
///
/// [`REFINE_ANGLE_SPAN_DEG`]: super::REFINE_ANGLE_SPAN_DEG
/// [`REFINE_NEIGHBOUR_SPAN_DEG`]: super::REFINE_NEIGHBOUR_SPAN_DEG
#[must_use]
pub(in crate::explore) fn refine_bounds(
    angle_deg: f64,
    critical_deg: f64,
    span_deg: f64,
) -> (f64, f64) {
    let magnitude = angle_deg.abs();
    let mut low = magnitude - span_deg;
    let high = (magnitude + span_deg).min(MAX_SAFE_CANDIDATE_ANGLE_DEG - 0.5);
    if angle_deg < 0.0 {
        low = low.max(critical_deg + SAFE_MARGIN_DEG);
    }
    low = low.clamp(0.5, high);
    if angle_deg < 0.0 {
        (-high, -low)
    } else {
        (low, high)
    }
}

/// The best `count` jobs of `ranked` over every family: utility descending, then the lower job.
#[must_use]
fn best_jobs(ranked: &[Ranked], count: usize) -> Vec<usize> {
    let mut order: Vec<&Ranked> = ranked.iter().collect();
    order.sort_by(|a, b| {
        b.utility
            .total_cmp(&a.utility)
            .then_with(|| a.job.cmp(&b.job))
    });
    order
        .into_iter()
        .take(count)
        .map(|entry| entry.job)
        .collect()
}

/// The probe pool of a later design: the best `count` jobs over every family, cut to what `solves`
/// pays for at `evaluations` solves each.
#[must_use]
pub(in crate::explore) fn node_probe_pool(
    ranked: &[Ranked],
    count: usize,
    solves: u32,
    evaluations: usize,
) -> Vec<usize> {
    let cap = usize::try_from(solves)
        .unwrap_or(usize::MAX)
        .checked_div(evaluations)
        .unwrap_or(0);
    best_jobs(ranked, count.min(cap))
}

/// The kept jobs of a later design, best first: the best `keep` over every family, with no
/// one-per-family rule.
#[must_use]
pub(in crate::explore) fn node_kept_jobs(ranked: &[Ranked], keep: usize) -> Vec<usize> {
    best_jobs(ranked, keep)
}

/// The refinement solves of one later design: its probes, and the rest of the evaluations of every
/// kept child.
#[must_use]
pub(in crate::explore) fn node_solves(budget: &ExploreBudget) -> u32 {
    let probes = budget
        .later_probe_per_design
        .saturating_mul(budget.probe_evaluations);
    let rest = budget.later_keep_per_design.saturating_mul(
        budget
            .refine_evaluations
            .saturating_sub(budget.probe_evaluations),
    );
    u32::try_from(probes.saturating_add(rest)).unwrap_or(u32::MAX)
}

/// The jobs whose stone hash in `hashes` (`None`: no stone) is already in `visited`.
#[must_use]
pub(in crate::explore) fn seen_jobs(
    hashes: &[Option<u64>],
    visited: &BTreeSet<u64>,
) -> Vec<usize> {
    hashes
        .iter()
        .enumerate()
        .filter(|(_, hash)| hash.is_some_and(|value| visited.contains(&value)))
        .map(|(job, _)| job)
        .collect()
}

/// What a screening traces for both `a` and `b`: each trace either asks for.
#[must_use]
pub(super) const fn combined_kind(a: ScreenKind, b: ScreenKind) -> ScreenKind {
    ScreenKind {
        full_table_up: a.full_table_up || b.full_table_up,
        region_lightness: a.region_lightness || b.region_lightness,
    }
}

/// The sign of the change of the facet count from `base` to `now`: -1, 0 or 1.
#[must_use]
pub(in crate::explore) fn facet_sign(base: usize, now: usize) -> i32 {
    match now.cmp(&base) {
        Compared::Less => -1,
        Compared::Equal => 0,
        Compared::Greater => 1,
    }
}
