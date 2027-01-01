//! Scored candidates, the shortlist of a search and the other recipes of a solve.

use super::{
    ALTERNATIVE_MARGIN_DE, ALTERNATIVE_SHARE, Alternative, MAX_ALTERNATIVES, SHORTLIST, SolveResult,
};
use crate::optics::chromophore::recipe::ColorRecipe;

/// A scored candidate: an item subset with amounts and a treatment combination.
#[derive(Debug, Clone)]
pub(super) struct Candidate {
    pub(super) ids: Vec<String>,
    pub(super) amounts: Vec<f64>,
    pub(super) treatments: Vec<String>,
    /// Accept metric (`dE_D65` or the weighted combination).
    pub(super) metric: f64,
    /// `metric^2 + kappa*counted`.
    pub(super) cost: f64,
    /// `1e-6 * sum ln(c_i / c_max,i)` (smaller concentrations preferred within one size).
    pub(super) tiebreak: f64,
    /// The items the cost counts: the free ones that are not end members.
    pub(super) counted: usize,
}

impl Candidate {
    /// Whether `self` beats `other`: lower cost; ties (1e-9) fewer items, then lexicographic ids.
    pub(super) fn beats(&self, other: &Self) -> bool {
        self.beats_with_cost(other, self.cost, other.cost)
    }

    pub(super) fn beats_with_cost(&self, other: &Self, cost: f64, other_cost: f64) -> bool {
        if !cost.is_finite() || !other_cost.is_finite() {
            return cost.is_finite();
        }
        let same_size = self.ids.len() == other.ids.len();
        let (a, b) = if same_size {
            (cost + self.tiebreak, other_cost + other.tiebreak)
        } else {
            (cost, other_cost)
        };
        if (a - b).abs() >= 1e-9 {
            return a < b;
        }
        if !same_size {
            return self.ids.len() < other.ids.len();
        }
        (&self.ids, &self.treatments) < (&other.ids, &other.treatments)
    }
}

/// Bounded list of candidates that passed the exact forward resolver.
#[derive(Default)]
pub(super) struct Shortlist {
    pub(super) kept: Vec<(Candidate, Scored)>,
}

impl Shortlist {
    pub(super) fn offer(&mut self, candidate: Candidate, score: Scored) {
        let index = self
            .kept
            .iter()
            .position(|(held, exact)| candidate.beats_with_cost(held, score.cost, exact.cost))
            .unwrap_or(self.kept.len());
        let extends = |more: &Candidate, less: &Candidate| {
            more.treatments == less.treatments && less.ids.iter().all(|id| more.ids.contains(id))
        };
        if index >= SHORTLIST
            || self.kept[..index]
                .iter()
                .any(|(held, _)| extends(&candidate, held))
        {
            return;
        }
        let mut behind = self.kept.split_off(index);
        behind.retain(|(held, _)| !extends(held, &candidate));
        self.kept.push((candidate, score));
        self.kept.append(&mut behind);
        self.kept.truncate(SHORTLIST);
    }

    pub(super) fn best(&self) -> Option<&(Candidate, Scored)> {
        self.kept.first()
    }
}

/// What a search found.
pub(super) struct Found {
    /// Its answer.
    pub(super) result: SolveResult,
    /// The items the cost of the answer counts: its free items that are not end members.
    pub(super) counted: usize,
    /// Its best candidates, the answer's own first: what the other recipes are made of.
    pub(super) listed: Vec<Candidate>,
    /// Exact alternatives scored within this search's evaluation budget.
    pub(super) scored: Vec<Scored>,
}

/// A candidate as the recipe it stands for, scored by the color that recipe renders.
pub(super) struct Scored {
    pub(super) alternative: Alternative,
    /// The accept metric of the rendered color.
    pub(super) metric: f64,
    /// `metric^2 + kappa*counted`, the cost the searches rank by.
    pub(super) cost: f64,
}

/// The other recipes a solve lists beside its answer `best`, whose accept metric is
/// `best_metric`.
///
/// Out of `scored`, in the order of their cost: up to [`MAX_ALTERNATIVES`] recipes whose color
/// difference is near the answer's and that are not the answer, or a closer listed recipe, with
/// something added. That also leaves out the answer's own set of items where another round of a
/// growth-chemistry solve found it again.
pub(super) fn near_alternatives(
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
pub(super) fn recipe_adds_to(recipe: &ColorRecipe, other: &ColorRecipe) -> bool {
    recipe.treatments == other.treatments
        && other
            .entries
            .iter()
            .filter(|e| e.amount > 0.0)
            .all(|e| recipe.amount(&e.id) > 0.0)
}
