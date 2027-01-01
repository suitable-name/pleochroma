//! Choosing the final set for diversity.
//!
//! Input: every finalist, fully scored, as a [`Contender`]. Output: at most N paths, by index into
//! the input, in the order shown. The selection is a pure function of figures, so it is tested
//! without a search. The steps are:
//!
//! 1. **Admission.** A finalist is admitted when its utility is positive. When nothing fired (a
//!    "what else could this be" run) one that is not worse than the base, utility 0 or more, is
//!    admitted too. When nothing is admitted, at most the control with the best utility is, when it
//!    is not worse than the base: the app labels it "Angles only".
//! 2. **Identical stones.** Of two finalists with the same planes hash only the better one stays.
//! 3. **Each extra step must pay.** A finalist of more than one step is dropped when one of its
//!    shorter prefixes is still admitted (it survived step 2) and the finalist does not beat it by
//!    [`MIN_STEP_GAIN`] for every step it adds. Prefixes dropped by an earlier step do not count.
//! 4. **Dominance.** A finalist is dropped when another with the same lead family (the family of
//!    the first step) is at least as good on the target gain and on every guarded figure.
//! 5. **Descriptor and greedy pick.** First the highest utility; then repeatedly the finalist that
//!    maximises `utility - lambda * max similarity to the picked set`, cosine similarity on the
//!    [`descriptor`].
//! 6. **Caps.** At most [`MAX_PER_FAMILY`] paths per lead family, and at most half of `max_paths`
//!    that address the same weakness.
//! 7. **Order shown.** By the weakness addressed (the base's most severe first), then by utility.
//!
//! Ties are broken by the lower index everywhere, so the result does not depend on anything but the
//! figures and their order.
//!
//! Every constant is a start value until the owner's calibration sessions.

use super::{
    types::{GuardedFigure, MoveFamily, PathFigures, WeaknessKind},
    utility::{
        RATED_TILT_BRILLIANCE_SCALE, TABLE_UP_BRILLIANCE_SCALE, TABLE_UP_WINDOWING_SCALE,
        YIELD_SCALE_PCT,
    },
};
use std::collections::{BTreeMap, BTreeSet};

/// Each structural step past the first must add at least this much utility to be shown.
///
/// Start value until the calibration.
pub const MIN_STEP_GAIN: f32 = 0.05;

/// The weight of the similarity penalty in the greedy pick.
///
/// Start value until the calibration (0.5).
pub const DIVERSITY_LAMBDA: f32 = 0.5;

/// The most paths of one family a result holds.
///
/// Start value until the calibration (2).
pub const MAX_PER_FAMILY: usize = 2;

/// The weight of the family one-hot in the descriptor.
///
/// Start value until the calibration (1.0).
pub const DESCRIPTOR_FAMILY_WEIGHT: f32 = 1.0;

/// The change of the center's share of the viewer's reflection that counts as one unit in the
/// descriptor, in percentage points.
///
/// Start value until the calibration.
pub const DESCRIPTOR_OBSERVER_SCALE_PCT: f32 = 10.0;

/// The change of the center's light mix (0 to 1) that counts as one unit in the descriptor.
///
/// Start value until the calibration.
pub const DESCRIPTOR_LIGHT_MIX_SCALE: f32 = 0.15;

/// The change of the face's lit-edge share that counts as one unit in the descriptor, in
/// percentage points.
///
/// Start value until the calibration.
pub const DESCRIPTOR_SPARKLE_SCALE_PCT: f32 = 5.0;

/// The change of the face's static area that counts as one unit in the descriptor, in percentage
/// points.
///
/// Start value until the calibration.
pub const DESCRIPTOR_STATIC_SCALE_PCT: f32 = 10.0;

/// How many figure deltas the descriptor holds.
pub const DELTA_COUNT: usize = 8;

/// The length of a descriptor: the family one-hot, the three blocks, the facet-count sign and the
/// figure deltas.
pub const DESCRIPTOR_LEN: usize = MoveFamily::ALL.len() + BLOCK_SLOTS + SIGN_SLOTS + DELTA_COUNT;

/// The blocks a path may touch, in the order of a block mask: crown 0, pavilion 1, girdle 2.
pub const BLOCK_SLOTS: usize = 3;

/// The slots of the sign pattern of the facet-count change: fewer, equal, more.
const SIGN_SLOTS: usize = 3;

/// One fully scored finalist, as the selection sees it.
#[derive(Debug, Clone, PartialEq)]
pub struct Contender {
    /// The family of the move that made it.
    pub family: MoveFamily,
    /// The family of the path's first step in this run (for a one-step path, `family`).
    pub lead_family: MoveFamily,
    /// Every family of the path's steps in this run (for a one-step path, `{family}`).
    pub chain_families: BTreeSet<MoveFamily>,
    /// The steps of the path in this run (1 for a one-step path).
    pub steps: usize,
    /// When the path has more than one step, the contenders among its shorter prefixes:
    /// `(index into the contender list, steps of that prefix)`.
    pub prefixes: Vec<(usize, usize)>,
    /// The weakness it addresses.
    pub target: WeaknessKind,
    /// Its utility.
    pub utility: f32,
    /// Its gain on the target (counted on both grids).
    pub gain: f32,
    /// Every guarded figure's signed worsening, as [`super::utility::Utility::guards`] holds it.
    pub guards: Vec<(GuardedFigure, f32)>,
    /// Its descriptor, see [`descriptor`].
    pub descriptor: [f32; DESCRIPTOR_LEN],
    /// The hash of its planes: two finalists with one hash are one stone.
    pub planes_hash: u64,
}

/// What the selection is asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SelectionRules<'a> {
    /// The most paths to return.
    pub max_paths: usize,
    /// Whether no weakness fired on the base: not-worse finalists are admitted too.
    pub nothing_fired: bool,
    /// The weaknesses of the base, most severe first: the order paths are shown in.
    pub weakness_order: &'a [WeaknessKind],
}

/// The normalised changes of eight figures from `base` to `candidate`.
///
/// The figures are table-up brilliance, table-up windowing, rated tilt brilliance, the center's viewer's reflection,
/// the center's light mix, the face's sparkle, the face's static area and the yield, each divided
/// by its scale.
#[must_use]
pub fn figure_deltas(base: &PathFigures, candidate: &PathFigures) -> [f32; DELTA_COUNT] {
    let (before, after) = (base, candidate);
    let yield_change = match (before.shape.volumetric_yield, after.shape.volumetric_yield) {
        (Some(was), Some(now)) if was > 0.0 => relative_percent(was, now),
        _ => 0.0,
    };
    // Placeholder figures of a stone with no geometry are not compared: no change.
    let comparable = before.table_up.measured && after.table_up.measured;
    let table_up_change = |after_pct: f32, before_pct: f32, scale: f32| {
        if comparable {
            (after_pct - before_pct) / scale
        } else {
            0.0
        }
    };
    [
        table_up_change(
            after.table_up.brilliance_pct,
            before.table_up.brilliance_pct,
            TABLE_UP_BRILLIANCE_SCALE,
        ),
        table_up_change(
            after.table_up.windowing_pct,
            before.table_up.windowing_pct,
            TABLE_UP_WINDOWING_SCALE,
        ),
        // The tilt means of a stone with no geometry hold no reading (see `trace_small_tilts`).
        table_up_change(
            after.tilt_means.brilliance,
            before.tilt_means.brilliance,
            RATED_TILT_BRILLIANCE_SCALE,
        ),
        (after.pattern.center.observer_pct - before.pattern.center.observer_pct)
            / DESCRIPTOR_OBSERVER_SCALE_PCT,
        (after.pattern.center.zone_evenness - before.pattern.center.zone_evenness)
            / DESCRIPTOR_LIGHT_MIX_SCALE,
        (after.pattern.face.edge_pct - before.pattern.face.edge_pct) / DESCRIPTOR_SPARKLE_SCALE_PCT,
        (after.pattern.face.static_pct - before.pattern.face.static_pct)
            / DESCRIPTOR_STATIC_SCALE_PCT,
        yield_change / YIELD_SCALE_PCT,
    ]
}

/// The relative change from `was` to `now`, in percent.
fn relative_percent(was: f64, now: f64) -> f32 {
    pleochroma::cast::f64_to_f32(100.0 * (now - was) / was)
}

/// The descriptor of a finalist.
///
/// It holds the families (multi-hot: every family of the chain sets its slot to
/// [`DESCRIPTOR_FAMILY_WEIGHT`]), the blocks touched (crown, pavilion, girdle), the sign of the
/// facet-count change and the normalised `deltas` of [`figure_deltas`].
#[must_use]
pub fn descriptor(
    families: &BTreeSet<MoveFamily>,
    blocks: [bool; BLOCK_SLOTS],
    facet_change: i32,
    deltas: [f32; DELTA_COUNT],
) -> [f32; DESCRIPTOR_LEN] {
    let mut vector = [0.0_f32; DESCRIPTOR_LEN];
    for family in families {
        vector[family.index()] = DESCRIPTOR_FAMILY_WEIGHT;
    }
    let family_end = MoveFamily::ALL.len();
    for (slot, touched) in blocks.into_iter().enumerate() {
        if touched {
            vector[family_end + slot] = 1.0;
        }
    }
    let sign_at = match facet_change.signum() {
        -1 => 0,
        0 => 1,
        _ => 2,
    };
    vector[family_end + BLOCK_SLOTS + sign_at] = 1.0;
    let delta_start = family_end + BLOCK_SLOTS + SIGN_SLOTS;
    vector[delta_start..].copy_from_slice(&deltas);
    vector
}

/// The cosine similarity of two descriptors; 0 when either is the zero vector.
#[must_use]
pub fn cosine(a: &[f32; DESCRIPTOR_LEN], b: &[f32; DESCRIPTOR_LEN]) -> f32 {
    let dot: f32 = a.iter().zip(b).map(|(x, y)| x * y).sum();
    let norm_a = a.iter().map(|x| x * x).sum::<f32>().sqrt();
    let norm_b = b.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm_a <= 0.0 || norm_b <= 0.0 {
        0.0
    } else {
        dot / (norm_a * norm_b)
    }
}

/// Step 1: the indices admitted, ascending.
#[must_use]
pub fn admitted(contenders: &[Contender], nothing_fired: bool) -> Vec<usize> {
    let passes = |contender: &Contender| {
        if nothing_fired {
            contender.utility >= 0.0
        } else {
            contender.utility > 0.0
        }
    };
    let positive: Vec<usize> = contenders
        .iter()
        .enumerate()
        .filter(|(_, contender)| passes(contender))
        .map(|(at, _)| at)
        .collect();
    if !positive.is_empty() {
        return positive;
    }
    contenders
        .iter()
        .enumerate()
        .filter(|(_, contender)| contender.family.is_control() && contender.utility >= 0.0)
        .max_by(|(at_a, a), (at_b, b)| a.utility.total_cmp(&b.utility).then_with(|| at_b.cmp(at_a)))
        .map(|(at, _)| at)
        .into_iter()
        .collect()
}

/// Step 2: of the admitted finalists with one planes hash, the best (highest utility, then lowest
/// index) stays. The result is ascending.
fn one_per_stone(contenders: &[Contender], indices: &[usize]) -> Vec<usize> {
    let mut best: BTreeMap<u64, usize> = BTreeMap::new();
    for &at in indices {
        best.entry(contenders[at].planes_hash)
            .and_modify(|held| {
                if contenders[at].utility > contenders[*held].utility {
                    *held = at;
                }
            })
            .or_insert(at);
    }
    let mut kept: Vec<usize> = best.into_values().collect();
    kept.sort_unstable();
    kept
}

/// Step 3: drops every finalist of several steps that does not beat an admitted prefix of its own
/// by [`MIN_STEP_GAIN`] for each step it adds.
///
/// A prefix counts when it is in `indices` (the set that reached this step), whatever this step
/// drops from it.
fn paying_steps(contenders: &[Contender], indices: &[usize]) -> Vec<usize> {
    indices
        .iter()
        .copied()
        .filter(|&at| {
            let contender = &contenders[at];
            contender.steps <= 1
                || !contender.prefixes.iter().any(|&(prefix, steps)| {
                    indices.contains(&prefix)
                        && contender.utility
                            < MIN_STEP_GAIN.mul_add(
                                contender.steps.saturating_sub(steps) as f32,
                                contenders[prefix].utility,
                            )
                })
        })
        .collect()
}

/// The guarded worsening of `figure` in `contender`; a figure it does not list reads 0.
fn guard_of(contender: &Contender, figure: GuardedFigure) -> f32 {
    contender
        .guards
        .iter()
        .find(|(held, _)| *held == figure)
        .map_or(0.0, |&(_, worsening)| worsening)
}

/// Whether `better` is at least as good as `worse` on the gain and on every guarded figure, and
/// better on one (or equal on all, with the lower index).
fn dominates(better: (usize, &Contender), worse: (usize, &Contender)) -> bool {
    let (at_better, first) = better;
    let (at_worse, second) = worse;
    if first.lead_family != second.lead_family || first.gain < second.gain {
        return false;
    }
    let mut strictly = first.gain > second.gain;
    let mut figures: Vec<GuardedFigure> = first.guards.iter().map(|&(figure, _)| figure).collect();
    figures.extend(second.guards.iter().map(|&(figure, _)| figure));
    figures.sort_unstable();
    figures.dedup();
    for figure in figures {
        let (a, b) = (guard_of(first, figure), guard_of(second, figure));
        if a > b {
            return false;
        }
        strictly |= a < b;
    }
    strictly || at_better < at_worse
}

/// Step 4: drops every finalist some other of its lead family dominates.
fn undominated(contenders: &[Contender], indices: &[usize]) -> Vec<usize> {
    indices
        .iter()
        .copied()
        .filter(|&at| {
            !indices.iter().any(|&other| {
                other != at && dominates((other, &contenders[other]), (at, &contenders[at]))
            })
        })
        .collect()
}

/// The most paths addressing one weakness for a result of `max_paths`: half, never fewer than one.
const fn weakness_cap(max_paths: usize) -> usize {
    let half = max_paths / 2;
    if half == 0 { 1 } else { half }
}

/// Whether adding `at` to `picked` would break a cap.
fn breaks_cap(contenders: &[Contender], picked: &[usize], at: usize, max_paths: usize) -> bool {
    let candidate = &contenders[at];
    let same_family = picked
        .iter()
        .filter(|&&held| contenders[held].lead_family == candidate.lead_family)
        .count();
    let same_target = picked
        .iter()
        .filter(|&&held| contenders[held].target == candidate.target)
        .count();
    same_family >= MAX_PER_FAMILY || same_target >= weakness_cap(max_paths)
}

/// The greedy pick of step 5 under the caps of step 6, in the order picked.
fn greedy(contenders: &[Contender], alive: &[usize], max_paths: usize) -> Vec<usize> {
    let mut picked: Vec<usize> = Vec::new();
    let mut remaining: Vec<usize> = alive.to_vec();
    while picked.len() < max_paths {
        let mut best: Option<(usize, f32)> = None;
        for &at in &remaining {
            if breaks_cap(contenders, &picked, at, max_paths) {
                continue;
            }
            let crowding = picked
                .iter()
                .map(|&held| cosine(&contenders[at].descriptor, &contenders[held].descriptor))
                .fold(0.0_f32, f32::max);
            let score = DIVERSITY_LAMBDA.mul_add(-crowding, contenders[at].utility);
            if best.is_none_or(|(_, held)| score > held) {
                best = Some((at, score));
            }
        }
        let Some((chosen, _)) = best else { break };
        picked.push(chosen);
        remaining.retain(|&at| at != chosen);
    }
    picked
}

/// The paths of a result, as indices into `contenders`, in the order shown (step 7).
#[must_use]
pub fn select_paths(contenders: &[Contender], rules: &SelectionRules<'_>) -> Vec<usize> {
    let passing = admitted(contenders, rules.nothing_fired);
    let unique = one_per_stone(contenders, &passing);
    let paying = paying_steps(contenders, &unique);
    let alive = undominated(contenders, &paying);
    let mut picked = greedy(contenders, &alive, rules.max_paths);
    let place = |kind: WeaknessKind| {
        rules
            .weakness_order
            .iter()
            .position(|&held| held == kind)
            .unwrap_or_else(|| rules.weakness_order.len() + kind.index())
    };
    picked.sort_by(|&a, &b| {
        place(contenders[a].target)
            .cmp(&place(contenders[b].target))
            .then_with(|| contenders[b].utility.total_cmp(&contenders[a].utility))
            .then_with(|| a.cmp(&b))
    });
    picked
}
