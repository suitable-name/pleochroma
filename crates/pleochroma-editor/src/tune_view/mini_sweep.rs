//! The Tune view's mini sweep, a one-tier coarse sweep of the picked tier's angle.
//!
//! It covers plus or minus two degrees in quarter-degree steps under the Grading tray, so a row
//! planned here and a row of the Angle Sweep dialog (or a figure of the strip) show the same
//! numbers for the same design. A front end keeps its own worker and window state and runs the
//! planned sweep through [`crate::sweep::sweep_tier_angle`].
//!
//! - [`Basis`] says what a drawn sweep is a sweep *of*: the design (every tier's angle but the
//!   picked tier's own, the material), so a nudge of the picked tier itself keeps the chart valid
//!   and an edit of another tier makes it stale.
//! - [`Cache`] keeps a few drawn sweeps by their basis.
//! - [`best_row`], [`plateau_rows`] and [`jump_target`] read a drawn sweep.
//! - [`Refusals`] keeps why the sweeps of some bases could not be drawn, and [`jump_reason`]
//!   says why Jump to Best cannot be pressed.

use super::text::{CHART_NOT_READY, NO_ANGLE_GIVES_STONE, TIER_AT_BEST};
use crate::{
    metric_deltas::{DeltaMetric, Tone, judge},
    sweep::{
        MAX_SWEEP_ANGLE_DEG, MIN_SWEEP_ANGLE_DEG, SweepError, SweepMetric, SweepOutcome, SweepPlan,
        SweepRange, SweepRow, plan_sweep,
    },
};
use pleochroma_cut_core::Design;

/// How far either side of the current angle the mini sweep reaches, degrees.
pub const HALF_RANGE_DEG: f64 = 2.0;

/// The distance between the angles of the mini sweep, degrees.
pub const STEP_DEG: f64 = 0.25;

/// How many drawn sweeps are kept.
pub const CACHE_SIZE: usize = 16;

/// The figures the chart can show, in the figure combo's order. The same five the strip's
/// deltas judge (`DeltaMetric::ALL`).
pub const FIGURES: [(SweepMetric, DeltaMetric); 5] = [
    (SweepMetric::Brilliance, DeltaMetric::Brilliance),
    (SweepMetric::Windowing, DeltaMetric::Windowing),
    (SweepMetric::Extinction, DeltaMetric::Extinction),
    (SweepMetric::Fire, DeltaMetric::Fire),
    (SweepMetric::Scintillation, DeltaMetric::Scintillation),
];

/// What a drawn sweep is a sweep of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Basis {
    /// The design epoch (another one is another design).
    pub epoch: u64,
    /// The tier swept.
    pub tier: usize,
    /// The angle of every tier as bit patterns, `u64::MAX` for the swept one.
    pub others: Vec<u64>,
    /// The design's material, written out.
    pub material: String,
    /// A digest of every other input of the design (preform, Crystal Axis and effects, masts,
    /// indices, relations, targets, surfaces, ...): the whole design with only the swept
    /// tier's own angle left out, so a geometry-only or effects change makes the chart stale.
    pub inputs: u64,
    /// The material as the front end's material catalogue stamps it: a custom material edited
    /// in place keeps its name and not its optics, so a chart drawn for its earlier optics is
    /// stale. Empty until [`Basis::with_optics`].
    pub optics: String,
}

/// Whether a chart drawn for `shown` is a sweep of the design as `now` finds it: the one rule
/// of Jump to Best, a chart click and the chart's own freshness.
#[must_use]
pub fn basis_is_current(shown: Option<&Basis>, now: &Basis) -> bool {
    shown == Some(now)
}

/// The digest of `design` with the angle of `tier` set aside.
///
/// It is a fixed FNV-1a 64 hash of the design's debug text with that angle zeroed, the same
/// value on every run and platform. The whole design is walked, so the caller keeps it per
/// design revision ([`InputsCache`]) and does not ask every tick.
#[must_use]
pub fn inputs_digest(design: &Design, tier: usize) -> u64 {
    let mut rest = design.clone();
    if let Some(swept) = rest.tiers.get_mut(tier) {
        swept.angle_deg = 0.0;
    }
    let text = format!("{rest:?}");
    pleochroma_solid::mesh_cache::fnv1a_64(text.bytes())
}

/// The digest of the design's inputs, kept for the design revision it was made for: the walk
/// over the whole design happens when the design moved, not at every tick.
#[derive(Debug, Default)]
pub struct InputsCache {
    kept: Option<((u64, u64, usize), u64)>,
    /// How many times the design was walked (tests).
    #[cfg(test)]
    walks: u64,
}

impl InputsCache {
    /// The digest of `design` without the angle of `tier`, for the design epoch and generation
    /// the caller read together with it.
    #[must_use]
    pub fn digest(&mut self, design: &Design, epoch: u64, generation: u64, tier: usize) -> u64 {
        let key = (epoch, generation, tier);
        if let Some((kept, digest)) = self.kept
            && kept == key
        {
            return digest;
        }
        #[cfg(test)]
        {
            self.walks += 1;
        }
        let digest = inputs_digest(design, tier);
        self.kept = Some((key, digest));
        digest
    }

    /// How many times the design was walked.
    #[cfg(test)]
    #[must_use]
    pub const fn walks(&self) -> u64 {
        self.walks
    }
}

impl Basis {
    /// The basis of a sweep of `tier` of `design`. Walks the whole design; a tick that already
    /// has the digest uses [`Basis::with_inputs`] and the [`InputsCache`].
    #[must_use]
    pub fn of(design: &Design, epoch: u64, tier: usize) -> Self {
        Self::with_inputs(design, epoch, tier, inputs_digest(design, tier))
    }

    /// The basis of a sweep of `tier` of `design`; `inputs` is [`inputs_digest`] of it.
    #[must_use]
    pub fn with_inputs(design: &Design, epoch: u64, tier: usize, inputs: u64) -> Self {
        Self {
            epoch,
            tier,
            others: design
                .tiers
                .iter()
                .enumerate()
                .map(|(index, other)| {
                    if index == tier {
                        u64::MAX
                    } else {
                        other.angle_deg.to_bits()
                    }
                })
                .collect(),
            material: format!("{:?}", design.material),
            inputs,
            optics: String::new(),
        }
    }

    /// The basis with the optics stamp of the effective material, as the front end's material
    /// catalogue gives it.
    #[must_use]
    pub fn with_optics(mut self, optics: String) -> Self {
        self.optics = optics;
        self
    }
}

/// The plan of the mini sweep of `tier`: plus or minus [`HALF_RANGE_DEG`] around its angle in
/// [`STEP_DEG`] steps, kept inside what a sweep takes; the current angle is always one of the
/// angles.
///
/// # Errors
///
/// Why the tier cannot be swept (for example a tier that follows a relation).
pub fn plan(design: &Design, tier: usize) -> Result<SweepPlan, SweepError> {
    let magnitude = design
        .tiers
        .get(tier)
        .map_or(0.0, |found| found.angle_deg.abs());
    plan_sweep(
        design,
        tier,
        SweepRange {
            from_deg: (magnitude - HALF_RANGE_DEG).max(MIN_SWEEP_ANGLE_DEG),
            to_deg: (magnitude + HALF_RANGE_DEG).min(MAX_SWEEP_ANGLE_DEG - 0.4),
            step_deg: STEP_DEG,
        },
    )
}

/// A few drawn sweeps, the newest last.
#[derive(Debug, Default)]
pub struct Cache {
    entries: Vec<(Basis, SweepOutcome)>,
}

impl Cache {
    /// The sweep drawn for `basis`, if one is kept.
    #[must_use]
    pub fn get(&self, basis: &Basis) -> Option<&SweepOutcome> {
        self.entries
            .iter()
            .find(|(kept, _)| kept == basis)
            .map(|(_, outcome)| outcome)
    }

    /// Keeps `outcome` for `basis`, replacing an older sweep of the same basis and dropping the
    /// oldest one when the cache is full.
    pub fn put(&mut self, basis: Basis, outcome: SweepOutcome) {
        self.entries.retain(|(kept, _)| *kept != basis);
        if self.entries.len() >= CACHE_SIZE {
            self.entries.remove(0);
        }
        self.entries.push((basis, outcome));
    }

    /// Forgets everything (another design opened).
    pub fn clear(&mut self) {
        self.entries.clear();
    }
}

/// Why the sweeps of some bases could not be drawn: none of them is tried again, and the view
/// says why when its tier is picked.
#[derive(Debug, Default)]
pub struct Refusals {
    kept: Vec<(Basis, String)>,
}

impl Refusals {
    /// Keeps `reason` for `basis`, replacing its older entry and dropping the oldest one when
    /// [`CACHE_SIZE`] are kept.
    pub fn note(&mut self, basis: Basis, reason: String) {
        self.kept.retain(|(kept, _)| *kept != basis);
        if self.kept.len() >= CACHE_SIZE {
            self.kept.remove(0);
        }
        self.kept.push((basis, reason));
    }

    /// Why the sweep of `basis` could not be drawn, if that is kept.
    #[must_use]
    pub fn reason(&self, basis: &Basis) -> Option<&str> {
        self.kept
            .iter()
            .find(|(kept, _)| kept == basis)
            .map(|(_, reason)| reason.as_str())
    }

    /// Forgets every reason (another design opened, or the sweeps are drawn again).
    pub fn clear(&mut self) {
        self.kept.clear();
    }

    /// How many reasons are kept.
    #[cfg(test)]
    #[must_use]
    pub const fn held(&self) -> usize {
        self.kept.len()
    }
}

/// Why Jump to Best cannot be pressed; empty when it can.
///
/// The first that applies: `note` (why no sweep is drawn), a chart that is not `fresh`, a sweep
/// of which no row gives a stone, and a tier that already has the best angle.
#[must_use]
pub const fn jump_reason(note: &str, fresh: bool, gives_stone: bool, has_target: bool) -> &str {
    if !note.is_empty() {
        note
    } else if !fresh {
        CHART_NOT_READY
    } else if !gives_stone {
        NO_ANGLE_GIVES_STONE
    } else if !has_target {
        TIER_AT_BEST
    } else {
        ""
    }
}

/// The row with the best `figure` (the highest or the lowest, whichever is better), the first of
/// equals; `None` when no row has the figure.
#[must_use]
pub fn best_row(rows: &[SweepRow], figure: usize) -> Option<usize> {
    let (metric, _) = FIGURES.get(figure)?;
    let mut best: Option<(usize, f64)> = None;
    for (index, row) in rows.iter().enumerate() {
        let Some(value) = metric.value(row) else {
            continue;
        };
        let better = best.is_none_or(|(_, held)| {
            if metric.higher_is_better() {
                value > held
            } else {
                value < held
            }
        });
        if better {
            best = Some((index, value));
        }
    }
    best.map(|(index, _)| index)
}

/// The rows whose `figure` is as good as the best row's within the figure's noise threshold
/// (`metric_deltas::judge` calls the difference "same"), the best row included, in order.
#[must_use]
pub fn plateau_rows(rows: &[SweepRow], figure: usize) -> Vec<usize> {
    let (Some(best), Some(&(metric, delta))) = (best_row(rows, figure), FIGURES.get(figure)) else {
        return Vec::new();
    };
    let Some(best_value) = metric.value(&rows[best]) else {
        return Vec::new();
    };
    rows.iter()
        .enumerate()
        .filter(|(_, row)| {
            metric.value(row).is_some_and(|value| {
                let tone = judge(
                    delta,
                    pleochroma::cast::f64_to_f32(best_value),
                    pleochroma::cast::f64_to_f32(value),
                    false,
                )
                .map(|change| change.tone);
                tone == Some(Tone::Same)
            })
        })
        .map(|(index, _)| index)
        .collect()
}

/// The angle Jump to Best sets: the best row's (signed, as the tier stores it), unless that is
/// the angle the tier has now, `current_deg` (`None`).
#[must_use]
pub fn jump_target(rows: &[SweepRow], figure: usize, current_deg: f64) -> Option<f64> {
    let best = best_row(rows, figure)?;
    let row = rows.get(best)?;
    ((row.angle_deg - current_deg).abs() > ANGLE_EPSILON_DEG).then_some(row.angle_deg)
}

/// Two angles closer than this are the same angle, degrees.
pub const ANGLE_EPSILON_DEG: f64 = 1e-6;
