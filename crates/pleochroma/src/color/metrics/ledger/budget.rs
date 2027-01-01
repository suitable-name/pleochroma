//! The energy figures of one pose: the leaves of its ledger summed under named skies.
//!
//! [`BudgetSink`] reads every leaf once for each of its pairs of sky and head, so one trace or
//! one replay gives every pair. A pair always gives an [`EnergyRecord`]. Under a sky that
//! splits the light into shares, and lights no direction above the white of the model, the
//! record also holds the [`LightBudget`], whose six shares add up to 100. [`HeadLadder`] is
//! read from the records of [`ladder_pairs`].
//!
//! Every sum runs in `f64`, over the cells in row order and the leaves of each in ledger
//! order, and is narrowed to `f32` once. No figure is clamped. A pose without a cell on the
//! stone has no records: each figure is a mean over those cells.

use glam::Vec3;
use serde::{Deserialize, Serialize};

use super::{
    super::model::HEAD_LADDER_DEG, Head, Leaf, LeafKind, LeafLight, LeafPaths, LedgerSink, Sky,
    record::cell_is_finite,
};
use crate::cast::f64_to_f32;

/// The half-angle of the hard head the comparison skies are read with.
const COMPARISON_HEAD_DEG: f32 = 10.0;

/// The hard head of the comparison skies, those of the ladder and those of a sweep.
pub(in crate::color::metrics) fn comparison_head() -> Head {
    Head::hard(COMPARISON_HEAD_DEG)
}

/// The rungs of the head ladder, then the comparison skies.
const LADDER_PAIRS: usize = 8;

/// Where all the light of a pose goes, in percent of the light on its cells.
///
/// Brilliance, Glare, head shadow, leak, dark sky and unresolved add up to 100.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct LightBudget {
    /// Through the stone and into the eye.
    pub brilliance_pct: f32,
    /// Off the surface and into the eye.
    pub glare_pct: f32,
    /// Blocked by the viewer's head.
    pub head_shadow_pct: f32,
    /// Through the stone and out of its back.
    pub leak_pct: f32,
    /// Out through the front toward the dark part of the sky.
    pub dark_sky_pct: f32,
    /// Not followed further.
    pub unresolved_pct: f32,
    /// The number of cells on the stone the shares are a mean of.
    pub samples: u32,
}

/// The figures of one pose at the head angles of [`HEAD_LADDER_DEG`], and under the three
/// comparison skies.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct HeadLadder {
    /// Brilliance under the sky of the pose at each rung.
    pub brilliance: [f32; 5],
    /// Glare under the sky of the pose at each rung.
    pub glare: [f32; 5],
    /// Brightness under `EvenDome`, `FadingDome` and `MidDome` with a hard head of 10
    /// degrees.
    pub sky_brightness: [f32; 3],
}

impl HeadLadder {
    /// The ladder of the records of [`ladder_pairs`], in that order; `None` when `records`
    /// are not as many as those pairs.
    pub(in crate::color::metrics) fn from_records(records: &[EnergyRecord]) -> Option<Self> {
        let records: &[EnergyRecord; LADDER_PAIRS] = records.try_into().ok()?;
        let [r0, r1, r2, r3, r4, even, fading, mid] = records;
        let rungs = [r0, r1, r2, r3, r4];
        Some(Self {
            brilliance: rungs.map(|record| record.brilliance_pct),
            glare: rungs.map(|record| record.glare_pct),
            sky_brightness: [even, fading, mid].map(|record| record.brightness_pct),
        })
    }
}

/// The pairs whose records make the [`HeadLadder`] of a pose under `sky`: `sky` with the head
/// of each rung, then the comparison skies with their hard head.
///
/// A dome takes the soft head of the rung. A rig takes the rung as the head angle of its own
/// picture; `None` for a rig whose picture has no head, which has no ladder.
pub(in crate::color::metrics) fn ladder_pairs(sky: &Sky) -> Option<[(Sky, Head); LADDER_PAIRS]> {
    let [first, second, third, fourth, fifth] = match sky {
        Sky::Dome(_) => HEAD_LADDER_DEG.map(|deg| (sky.clone(), Head::soft(deg))),
        Sky::Rig(rig) if rig.has_head() => {
            HEAD_LADDER_DEG.map(|deg| (Sky::Rig(rig.with_head(deg)), Head::none()))
        }
        Sky::Rig(_) => return None,
    };
    let hard = comparison_head();
    Some([
        first,
        second,
        third,
        fourth,
        fifth,
        (Sky::even_dome(), hard),
        (Sky::fading_dome(), hard),
        (Sky::mid_dome(), hard),
    ])
}

/// A lighting as the energy sums read it.
pub(in crate::color::metrics) trait LeafSource {
    /// The two numbers of `leaf`, as [`Sky::light`].
    fn light_of(&self, leaf: &Leaf, axis: Vec3, eye: Vec3, head: Head) -> LeafLight;

    /// Whether `L` reads "this direction is lit", so that light can be split into shares.
    fn splits_into_shares(&self) -> bool;

    /// Whether no direction has a light above 1, the white of the model.
    fn at_most_one(&self) -> bool;
}

impl LeafSource for Sky {
    fn light_of(&self, leaf: &Leaf, axis: Vec3, eye: Vec3, head: Head) -> LeafLight {
        self.light(leaf, axis, eye, head)
    }

    fn splits_into_shares(&self) -> bool {
        self.has_budget()
    }

    fn at_most_one(&self) -> bool {
        // A rig can be brighter than white paper.
        matches!(self, Self::Dome(_))
    }
}

/// The figures of one pose under one sky and head, in percent of the light on its cells.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::color::metrics) struct EnergyRecord<S = Sky> {
    /// The sky the figures were read under.
    pub(in crate::color::metrics) sky: S,
    /// The head they were read with.
    pub(in crate::color::metrics) head: Head,
    pub(in crate::color::metrics) brilliance_pct: f32,
    pub(in crate::color::metrics) glare_pct: f32,
    /// [`Self::brilliance_pct`] plus [`Self::glare_pct`].
    pub(in crate::color::metrics) brightness_pct: f32,
    pub(in crate::color::metrics) head_shadow_pct: f32,
    /// The share of the light that was not followed to where it leaves the stone.
    pub(in crate::color::metrics) unresolved_pct: f32,
    /// The number of cells on the stone the figures are a mean of.
    pub(in crate::color::metrics) samples: u32,
    /// The six shares; `None` under a sky that has none.
    pub(in crate::color::metrics) budget: Option<LightBudget>,
    /// How far the cutoff can have moved any energy figure, in points: the unresolved share
    /// where no direction has a light above 1, else `None`, because the missing light could
    /// count many times over.
    pub(in crate::color::metrics) error_bound_pct: Option<f32>,
}

/// What a [`BudgetSink`] has read.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::color::metrics) struct EnergyReading<S = Sky> {
    /// The cells whose ray meets the stone.
    pub(in crate::color::metrics) on_stone: u32,
    /// Those among them whose light is finite: the cells the figures are a mean of.
    pub(in crate::color::metrics) samples: u32,
    /// One record per pair, in the order of the pairs; `None` when there is no sample.
    pub(in crate::color::metrics) records: Option<Vec<EnergyRecord<S>>>,
}

/// The two shares only a budget has.
#[derive(Default)]
struct Shares {
    leak: f64,
    dark_sky: f64,
}

/// One pair of sky and head and its sums.
struct Pair<S> {
    sky: S,
    head: Head,
    brilliance: f64,
    glare: f64,
    head_shadow: f64,
    /// `None` under a sky without a budget.
    shares: Option<Shares>,
}

impl<S: LeafSource> Pair<S> {
    fn new(sky: S, head: Head) -> Self {
        let shares = (sky.splits_into_shares() && sky.at_most_one()).then(Shares::default);
        Self {
            sky,
            head,
            brilliance: 0.0,
            glare: 0.0,
            head_shadow: 0.0,
            shares,
        }
    }

    /// Adds `leaf`, whose two numbers under this pair are `light`.
    fn add(&mut self, leaf: &Leaf, light: LeafLight) {
        let weight = f64::from(leaf.weight);
        let (open, seen) = (f64::from(light.open), f64::from(light.seen));
        // Product and sum stay two steps: a fused multiply-add is software in the browser.
        let seen_light = weight * seen;
        match leaf.kind {
            LeafKind::Refracted => self.brilliance += seen_light,
            LeafKind::Glare => self.glare += seen_light,
        }
        let held_back = weight * (open - seen);
        self.head_shadow += held_back;
        if let Some(shares) = &mut self.shares {
            if leaf.kind == LeafKind::Refracted && leaf.down_facing {
                shares.leak += weight;
            } else {
                let unlit = weight * (1.0 - open);
                shares.dark_sky += unlit;
            }
        }
    }

    fn record(self, unresolved_pct: f32, samples: u32) -> EnergyRecord<S> {
        let brilliance_pct = percent(self.brilliance, samples);
        let glare_pct = percent(self.glare, samples);
        let head_shadow_pct = percent(self.head_shadow, samples);
        let budget = self.shares.map(|shares| LightBudget {
            brilliance_pct,
            glare_pct,
            head_shadow_pct,
            leak_pct: percent(shares.leak, samples),
            dark_sky_pct: percent(shares.dark_sky, samples),
            unresolved_pct,
            samples,
        });
        let error_bound_pct = self.sky.at_most_one().then_some(unresolved_pct);
        EnergyRecord {
            sky: self.sky,
            head: self.head,
            brilliance_pct,
            glare_pct,
            brightness_pct: brilliance_pct + glare_pct,
            head_shadow_pct,
            unresolved_pct,
            samples,
            budget,
            error_bound_pct,
        }
    }
}

/// `sum`, a sum of shares of cells, as the mean share of `samples` cells in percent.
fn percent(sum: f64, samples: u32) -> f32 {
    f64_to_f32(100.0 * sum / f64::from(samples))
}

/// The sink of the energy figures: every leaf read once per pair of sky and head.
///
/// A cell that holds a weight, a direction or an unresolved share that is not finite, or a leaf
/// whose light under one of the pairs is not finite, is left out of every sum and only counted
/// as on the stone, so that all pairs are means over the same cells.
pub(in crate::color::metrics) struct BudgetSink<S = Sky> {
    eye: Vec3,
    pairs: Vec<Pair<S>>,
    unresolved: f64,
    on_stone: u32,
    samples: u32,
    /// The light of every leaf of the cell in hand under every pair, pair after pair; kept to
    /// reuse its memory.
    lights: Vec<LeafLight>,
}

impl<S: LeafSource> BudgetSink<S> {
    /// An empty sink of a pose seen from the unit direction `eye`, for these pairs.
    pub(in crate::color::metrics) fn new(
        eye: Vec3,
        pairs: impl IntoIterator<Item = (S, Head)>,
    ) -> Self {
        Self {
            eye,
            pairs: pairs
                .into_iter()
                .map(|(sky, head)| Pair::new(sky, head))
                .collect(),
            unresolved: 0.0,
            on_stone: 0,
            samples: 0,
            lights: Vec::new(),
        }
    }

    /// Reads the light of `leaves` under every pair; `false` when one is not finite.
    fn read_lights(&mut self, leaves: &[Leaf]) -> bool {
        self.lights.clear();
        for pair in &self.pairs {
            for leaf in leaves {
                // A figure's viewer-anchored sky is built about the line of sight of its pose.
                let light = pair.sky.light_of(leaf, self.eye, self.eye, pair.head);
                if !(light.open.is_finite() && light.seen.is_finite()) {
                    return false;
                }
                self.lights.push(light);
            }
        }
        true
    }

    /// The figures of the cells the sink was handed.
    pub(in crate::color::metrics) fn finish(self) -> EnergyReading<S> {
        let (on_stone, samples) = (self.on_stone, self.samples);
        let records = (samples > 0).then(|| {
            let unresolved_pct = percent(self.unresolved, samples);
            self.pairs
                .into_iter()
                .map(|pair| pair.record(unresolved_pct, samples))
                .collect()
        });
        EnergyReading {
            on_stone,
            samples,
            records,
        }
    }
}

impl<S: LeafSource> LedgerSink for BudgetSink<S> {
    fn cell(
        &mut self,
        _i: u16,
        _j: u16,
        leaves: &[Leaf],
        _paths: &[LeafPaths],
        _facets: &[u16],
        unresolved: f32,
    ) {
        self.on_stone += 1;
        // Every light is read before the first sum changes.
        if !cell_is_finite(leaves, unresolved) || !self.read_lights(leaves) {
            return;
        }
        self.samples += 1;
        self.unresolved += f64::from(unresolved);
        // Without a leaf there is no light and no chunk.
        let per_pair = self.lights.chunks(leaves.len().max(1));
        for (pair, lights) in self.pairs.iter_mut().zip(per_pair) {
            for (leaf, &light) in leaves.iter().zip(lights) {
                pair.add(leaf, light);
            }
        }
    }

    fn miss(&mut self, _i: u16, _j: u16) {}
}

#[cfg(test)]
mod tests;
