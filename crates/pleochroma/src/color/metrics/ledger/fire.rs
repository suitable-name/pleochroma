//! Fire: how much of the light that comes back through the stone can show a spectral color.
//!
//! The spread of a leaf, the angle between its directions at the two wavelengths of the figure,
//! is a property of the stone and does not depend on the light. [`leaf_spreads`] computes it
//! once for every strong leaf of a ledger, and [`fire_figures`] sums it under a sky and a head.
//! A caller that keeps a ledger keeps its spreads beside it.

use super::{
    super::{
        model::{FIRE_LEAF_MIN, FIRE_SPREAD_HI_MM, FIRE_SPREAD_LO_MM, REFERENCE_DISTANCE_MM},
        prepared::PreparedEval,
        stone_arena::StoneArena,
        tone::sink::read_lights,
    },
    Head, Leaf, LeafKind, LeafLight, Ledger, Sky,
    dispersion::leaf_dispersion,
    record::cell_is_finite,
};
use crate::cast::f64_to_f32;

/// The angle in degrees of a fan that is `width_mm` wide at the eye.
fn angle_at_eye_deg(width_mm: f32) -> f32 {
    let ratio = f64::from(width_mm) / f64::from(REFERENCE_DISTANCE_MM);
    f64_to_f32(ratio.atan().to_degrees())
}

/// The spread in degrees from which a flash starts to show a color.
pub(in crate::color::metrics) fn fire_spread_lo_deg() -> f32 {
    angle_at_eye_deg(FIRE_SPREAD_LO_MM)
}

/// The spread in degrees from which a flash is one color.
pub(in crate::color::metrics) fn fire_spread_hi_deg() -> f32 {
    angle_at_eye_deg(FIRE_SPREAD_HI_MM)
}

/// The color fill of a leaf of the spread `delta_deg`: 0 up to [`fire_spread_lo_deg`], 1 from
/// [`fire_spread_hi_deg`] on, linear between them.
pub(in crate::color::metrics) fn color_fill(delta_deg: f32) -> f32 {
    let (low, high) = (fire_spread_lo_deg(), fire_spread_hi_deg());
    ((delta_deg - low) / (high - low)).clamp(0.0, 1.0)
}

/// Whether the spread of `leaf` is read: light that was inside the stone and carries at least
/// [`FIRE_LEAF_MIN`] of its cell's.
fn is_strong(leaf: &Leaf) -> bool {
    leaf.kind == LeafKind::Refracted && leaf.weight >= FIRE_LEAF_MIN
}

/// What is known of the spread of one leaf.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Spread {
    /// Not read: a leaf that is not strong, or one of a cell that is no sample.
    NotRead,
    /// The path cannot be followed at both wavelengths.
    Unpaired,
    /// The angle in degrees between the two directions.
    Paired(f32),
}

/// The spreads of the leaves of one ledger, which no lighting changes.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::color::metrics) struct LeafSpreads {
    /// One entry per leaf of the ledger, in its order: the bits of the leaf's weight, by which
    /// another ledger is told apart, and its spread.
    leaves: Vec<(u32, Spread)>,
}

/// The spread of every strong leaf of `ledger`, a ledger of the stone of `eval`, whose
/// geometry `stone` is.
pub(in crate::color::metrics) fn leaf_spreads(
    stone: StoneArena<'_>,
    eval: &PreparedEval<'_>,
    ledger: &Ledger,
) -> LeafSpreads {
    leaf_spreads_while(stone, eval, ledger, || false)
        .expect("an uncancellable dispersion calculation runs to completion")
}

/// Computes spreads only for a complete, uncancelled pass.
pub(in crate::color::metrics) fn leaf_spreads_while(
    stone: StoneArena<'_>,
    eval: &PreparedEval<'_>,
    ledger: &Ledger,
    cancelled: impl Fn() -> bool,
) -> Option<LeafSpreads> {
    let grid = ledger.grid;
    let positions = (0..grid).flat_map(|j| (0..grid).map(move |i| (i, j)));
    let mut leaves = Vec::with_capacity(ledger.leaves.len());
    for ((i, j), cell) in positions.zip(&ledger.cells) {
        if cancelled() {
            return None;
        }
        let of_cell = ledger.leaves_of(cell);
        let ray = ledger
            .cell_ray(i, j)
            .filter(|_| cell_is_finite(of_cell, cell.unresolved));
        leaves.extend(of_cell.iter().map(|leaf| {
            let spread = match ray {
                Some(ray) if is_strong(leaf) => {
                    let path = ledger.path(cell, leaf);
                    leaf_dispersion(stone, eval, ray, leaf, path)
                        .map_or(Spread::Unpaired, Spread::Paired)
                }
                _ => Spread::NotRead,
            };
            (leaf.weight.to_bits(), spread)
        }));
    }
    (!cancelled()).then_some(LeafSpreads { leaves })
}

/// The figures of Fire of one pose under one sky and head.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::color::metrics) struct FireFigures {
    /// Of 100 parts of light on the face, those that come back able to show a color.
    pub(in crate::color::metrics) fire: f32,
    /// Of 100 parts of light on the face, those of strong leaves without a spread.
    pub(in crate::color::metrics) unpaired_pct: f32,
    /// The mean spread in degrees of the returned light; `None` without returned light that
    /// has a spread.
    pub(in crate::color::metrics) spread_deg: Option<f32>,
}

/// The sums behind [`FireFigures`].
#[derive(Default)]
struct FireSums {
    /// The cells that are a sample.
    samples: u32,
    /// `sum w f L V` over the paired leaves.
    colored: f64,
    /// `sum w` over the unpaired leaves.
    unpaired: f64,
    /// `sum w L V` over the paired leaves.
    paired_light: f64,
    /// `sum w L V delta` over the paired leaves.
    weighted_spread: f64,
}

impl FireSums {
    fn add(&mut self, leaves: &[Leaf], spreads: &[(u32, Spread)], lights: &[LeafLight]) {
        self.samples += 1;
        for ((leaf, &(_, spread)), light) in leaves.iter().zip(spreads).zip(lights) {
            let weight = f64::from(leaf.weight);
            match spread {
                Spread::NotRead => {}
                Spread::Unpaired => self.unpaired += weight,
                Spread::Paired(delta) => {
                    let returned = weight * f64::from(light.seen);
                    self.paired_light += returned;
                    let colored = returned * f64::from(color_fill(delta));
                    self.colored += colored;
                    let spread = returned * f64::from(delta);
                    self.weighted_spread += spread;
                }
            }
        }
    }

    fn figures(&self) -> Option<FireFigures> {
        let percent = |sum: f64| f64_to_f32(100.0 * sum / f64::from(self.samples));
        (self.samples > 0).then(|| FireFigures {
            fire: percent(self.colored),
            unpaired_pct: percent(self.unpaired),
            spread_deg: (self.paired_light > 0.0)
                .then(|| f64_to_f32(self.weighted_spread / self.paired_light)),
        })
    }
}

/// Fire of `ledger`, whose spreads are `spreads`, under `sky` and `head`: means over the cells
/// on the stone whose leaves and light are finite; `None` without such a cell, which is no
/// figure of zero.
///
/// Panics when `spreads` are those of another ledger.
pub(in crate::color::metrics) fn fire_figures(
    ledger: &Ledger,
    spreads: &LeafSpreads,
    sky: &Sky,
    head: Head,
) -> Option<FireFigures> {
    let of_these_leaves = spreads.leaves.len() == ledger.leaves.len()
        && spreads
            .leaves
            .iter()
            .zip(&ledger.leaves)
            .all(|(&(bits, _), leaf)| bits == leaf.weight.to_bits());
    assert!(of_these_leaves, "the spreads are those of another ledger");
    let mut sums = FireSums::default();
    let mut lights = Vec::new();
    let mut rest = spreads.leaves.as_slice();
    for cell in &ledger.cells {
        let leaves = ledger.leaves_of(cell);
        let (of_cell, later) = rest.split_at(leaves.len());
        rest = later;
        if cell.on_stone
            && cell_is_finite(leaves, cell.unresolved)
            && read_lights(sky, leaves, ledger.eye, head, &mut lights)
        {
            sums.add(leaves, of_cell, &lights);
        }
    }
    sums.figures()
}

#[cfg(test)]
mod tests;
