//! Zones (ASET-style) shares of one face-up pose and the weights of one exit direction.
//!
//! Light that leaves a stone falls into five weights that sum to one: red, green and blue by
//! the direction it leaves the stone (the amplitudes of the Contrast view's rig,
//! [`aset_zone_amplitudes`]), leak when it leaves through the pavilion or below the horizon,
//! and lost when it never leaves upward within the bounce budget. The figures of the ledger
//! decide Leak by the exit facet of a cell's main leaf and Windowing by the cell's leak share,
//! so the two are separate figures.

use crate::{observation::ObservationValue, optics::raytracer::environment::aset_zone_amplitudes};
use glam::Vec3;

/// The ASET zone weights of one traced ray; they sum to one.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct AsetZoneWeights {
    /// Weight of the red zone, 45 to 75 degrees above the girdle plane.
    pub red: f32,
    /// Weight of the green zone, 0 to 45 degrees above the girdle plane.
    pub green: f32,
    /// Weight of the blue zone, 75 to 90 degrees above the girdle plane.
    pub blue: f32,
    /// Weight of light that left through a pavilion facet (the Windowing rays).
    pub leak: f32,
    /// Weight of light that did not leave upward within the bounce budget.
    pub lost: f32,
}

impl AsetZoneWeights {
    /// A ray that left through a pavilion facet: all weight in leak.
    pub const LEAK: Self = Self {
        red: 0.0,
        green: 0.0,
        blue: 0.0,
        leak: 1.0,
        lost: 0.0,
    };

    /// A ray that found no exit within the bounce budget, or left sideways: all weight in lost.
    pub const LOST: Self = Self {
        red: 0.0,
        green: 0.0,
        blue: 0.0,
        leak: 0.0,
        lost: 1.0,
    };

    /// The weights of a ray that left the stone along unit `exit_dir`: the rig's amplitudes
    /// ([`aset_zone_amplitudes`]), with the part below the horizon counted as leak.
    #[must_use]
    pub fn from_exit(exit_dir: Vec3) -> Self {
        let [red, green, blue, below] = aset_zone_amplitudes(exit_dir);
        Self {
            red,
            green,
            blue,
            leak: below,
            lost: 0.0,
        }
    }
}

/// ASET-style area shares of one pose, in percent of the rays that hit the stone, and Contrast.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AsetAreaShares {
    /// Red zone, 45 to 75 degrees above the plane across the line of sight.
    pub red_pct: f32,
    /// Green zone, 0 to 45 degrees above the plane across the line of sight.
    pub green_pct: f32,
    /// Blue zone, 75 to 90 degrees above the plane across the line of sight.
    pub blue_pct: f32,
    /// Light that left through the pavilion or below the horizon. It is decided by the path the
    /// light takes (the main leaf of a cell on the ledger); the Windowing figure of the ledger
    /// is decided by the leak share of a cell.
    pub leak_pct: f32,
    /// Light with no exit within the bounce budget, or that left sideways. On the ledger: the
    /// cells without a main leaf, or with more unfollowed light than it carries.
    pub lost_pct: f32,
    /// Contrast, 0 to 100: the mean step in lightness between neighboring cells of the pose
    /// ([`LightnessGrid::contrast`](super::LightnessGrid::contrast)).
    pub contrast: f32,
}

impl ObservationValue for AsetAreaShares {
    fn is_finite(&self) -> bool {
        [
            self.red_pct,
            self.green_pct,
            self.blue_pct,
            self.leak_pct,
            self.lost_pct,
            self.contrast,
        ]
        .is_finite()
    }
}

impl AsetAreaShares {
    /// The Dark share: leak plus lost.
    #[must_use]
    pub fn dark_pct(&self) -> f32 {
        self.leak_pct + self.lost_pct
    }
}
