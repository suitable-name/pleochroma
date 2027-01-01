//! The zones (ASET-style) of the cells, taken from the main leaf of each.
//!
//! A cell's zones are those of the refracted leaf with the most weight, weighed with the
//! Contrast view's own amplitudes about the line of sight. The glare leaf takes no part: it is
//! the reflection of the surface and says nothing about where the returned light comes from.

use glam::Vec3;

use super::super::{
    Leaf, LeafPaths, LedgerSink,
    record::{cell_is_finite, main_leaf_of},
};
use crate::{
    cast::f64_to_f32, color::metrics::AsetAreaShares,
    optics::raytracer::environment::rig::aset_zone_amplitudes_about,
};

/// What a cell without a main leaf to read adds: all of it to lost.
const LOST: [f32; 5] = [0.0, 0.0, 0.0, 0.0, 1.0];
/// What a cell whose main leaf leaves through the back adds: all of it to leak.
const LEAK: [f32; 5] = [0.0, 0.0, 0.0, 1.0, 0.0];

/// What the cell with `leaves` and the unfollowed share `unresolved` adds to the zones, seen
/// from the unit direction `eye`: red, green, blue, leak and lost, which add up to 1.
///
/// The cell is lost without a refracted leaf, or when more of its light is unresolved than its
/// main leaf carries (a tie is not lost). Elevation is measured from the plane perpendicular to
/// the line of sight, and light below that horizon is leak.
#[must_use]
pub(in crate::color::metrics) fn zone_shares_of(
    leaves: &[Leaf],
    unresolved: f32,
    eye: Vec3,
) -> [f32; 5] {
    let Some(main) = main_leaf_of(leaves).filter(|main| unresolved <= main.weight) else {
        return LOST;
    };
    if main.down_facing {
        return LEAK;
    }
    let [red, green, blue, below] = aset_zone_amplitudes_about(main.dir, eye);
    [red, green, blue, below, 0.0]
}

/// What a [`ZoneSink`] has summed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::color::metrics) struct ZoneReading {
    /// The cells whose ray meets the stone.
    pub(in crate::color::metrics) on_stone: u32,
    /// Those among them that hold only finite numbers: the cells the shares are a mean of.
    pub(in crate::color::metrics) samples: u32,
    /// The zone shares in percent of the samples; `None` without a sample.
    pub(in crate::color::metrics) shares: Option<AsetAreaShares>,
}

/// The sink of the zone shares of one pose.
pub(in crate::color::metrics) struct ZoneSink {
    eye: Vec3,
    on_stone: u32,
    samples: u32,
    sums: [f64; 5],
}

impl ZoneSink {
    /// An empty sink of a pose seen from the unit direction `eye`.
    pub(in crate::color::metrics) const fn new(eye: Vec3) -> Self {
        Self {
            eye,
            on_stone: 0,
            samples: 0,
            sums: [0.0; 5],
        }
    }

    /// The shares of the cells the sink was handed, with `contrast` as their Contrast figure,
    /// which is measured on the lightness of the cells and not on their zones.
    #[must_use]
    pub(in crate::color::metrics) fn finish(self, contrast: f32) -> ZoneReading {
        let samples = self.samples;
        let percent = |sum: f64| f64_to_f32(100.0 * sum / f64::from(samples));
        let [red, green, blue, leak, lost] = self.sums;
        ZoneReading {
            on_stone: self.on_stone,
            samples,
            shares: (samples > 0).then(|| AsetAreaShares {
                red_pct: percent(red),
                green_pct: percent(green),
                blue_pct: percent(blue),
                leak_pct: percent(leak),
                lost_pct: percent(lost),
                contrast,
            }),
        }
    }
}

impl LedgerSink for ZoneSink {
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
        if !cell_is_finite(leaves, unresolved) {
            return;
        }
        self.samples += 1;
        let added = zone_shares_of(leaves, unresolved, self.eye);
        for (sum, share) in self.sums.iter_mut().zip(added) {
            *sum += f64::from(share);
        }
    }

    fn miss(&mut self, _i: u16, _j: u16) {}
}
