//! The area figures of one pose: how much of the face looks a certain way.
//!
//! [`cell_budget`] splits the light of one cell, with every light of the sky clamped to 1, the
//! white of the model: a spot cannot look more than white, however bright what it mirrors.
//! [`CellBudget::class`] sorts the cell into one of three classes, and [`AppearanceSink`]
//! counts the classes over a pose. The energy sums read the same leaves without the clamp and
//! are kept apart, in [`budget`](super::budget).
//!
//! Two figures read the leaves in their own way: the zones of the main leaf of a cell, in
//! `zones`, and Contrast, the step in lightness between neighboring cells, in `contrast`, on the
//! grid of `lightness`.

use glam::Vec3;
use serde::{Deserialize, Serialize};

use super::{
    super::model::{DARK_LUMINANCE_FACTOR, WINDOW_LEAK_SHARE},
    Head, Leaf, LeafKind, LeafPaths, LedgerSink, Sky,
    budget::LeafSource,
    record::cell_is_finite,
};
use crate::cast::f64_to_f32;

mod contrast;
mod lightness;
mod zones;

pub(super) use contrast::lightness as cell_lightness;
pub use lightness::{LightnessGrid, LightnessGridError};
pub(in crate::color::metrics) use lightness::{LightnessReading, LightnessSink};
pub(in crate::color::metrics) use zones::{ZoneSink, zone_shares_of};

/// Where the light of one cell goes, as shares of it, for the class of the cell.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::color::metrics) struct CellBudget {
    /// What the eye gets from the cell, glare included.
    pub(in crate::color::metrics) b: f32,
    /// The part of [`Self::b`] that is reflected off the outside of the stone.
    pub(in crate::color::metrics) g: f32,
    /// What the head blocks.
    pub(in crate::color::metrics) h: f32,
    /// What goes through the stone and out of its back.
    pub(in crate::color::metrics) k: f32,
    /// What leaves through the front toward the dark part of the sky.
    pub(in crate::color::metrics) d: f32,
    /// What was not followed further.
    pub(in crate::color::metrics) u: f32,
    /// What the eye gets through the stone. It is summed from the refracted leaves, not taken
    /// as `b - g`: the rounded difference can fall below a threshold the sum is on.
    pub(in crate::color::metrics) t: f32,
}

/// What a cell looks like.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::color::metrics) enum CellClass {
    /// Most of its light goes out of the back: the spot is see-through.
    Window,
    /// The light through the stone makes it at least middle gray.
    Lit,
    /// Darker than middle gray and no window.
    Extinct {
        /// The head blocks at least as much as is lost by the back, by the dark part of the
        /// sky and unfollowed together.
        by_head: bool,
    },
}

impl CellBudget {
    /// Whether every share is a number.
    pub(in crate::color::metrics) fn is_finite(&self) -> bool {
        [self.b, self.g, self.h, self.k, self.d, self.u, self.t]
            .into_iter()
            .all(f32::is_finite)
    }

    /// The class of the cell, the rules tried in this order: window, lit, extinct.
    #[must_use]
    pub(in crate::color::metrics) fn class(&self) -> CellClass {
        if self.k >= WINDOW_LEAK_SHARE {
            CellClass::Window
        } else if self.t >= DARK_LUMINANCE_FACTOR {
            CellClass::Lit
        } else {
            let elsewhere = f64::from(self.k) + f64::from(self.u) + f64::from(self.d);
            CellClass::Extinct {
                by_head: f64::from(self.h) >= elsewhere,
            }
        }
    }
}

/// `light` with the white of the model as its limit; a light that is not finite stays without
/// a value, so that its cell gets no class, as it is no sample of the energy figures.
fn up_to_white(light: f32) -> f64 {
    if light.is_finite() {
        f64::from(light.clamp(0.0, 1.0))
    } else {
        f64::NAN
    }
}

/// The budget of the cell that holds `leaves` and lost `unresolved` of its light.
///
/// `axis` is what a sky anchored to the viewer is built around and `eye` is where the head is,
/// as in [`Sky::light_toward`].
#[must_use]
pub(in crate::color::metrics) fn cell_budget(
    leaves: &[Leaf],
    unresolved: f32,
    sky: &impl LeafSource,
    axis: Vec3,
    eye: Vec3,
    head: Head,
) -> CellBudget {
    let (mut seen_light, mut glare, mut through) = (0.0_f64, 0.0_f64, 0.0_f64);
    let (mut blocked, mut back, mut dark) = (0.0_f64, 0.0_f64, 0.0_f64);
    for leaf in leaves {
        let light = sky.light_of(leaf, axis, eye, head);
        let (open, seen) = (up_to_white(light.open), up_to_white(light.seen));
        let weight = f64::from(leaf.weight);
        let received = weight * seen;
        seen_light += received;
        match leaf.kind {
            LeafKind::Glare => glare += received,
            LeafKind::Refracted => through += received,
        }
        // Product and sum stay two steps: a fused multiply-add is software in the browser.
        let held_back = weight * (open - seen);
        blocked += held_back;
        if leaf.kind == LeafKind::Refracted && leaf.down_facing {
            back += weight;
        } else {
            let unlit = weight * (1.0 - open);
            dark += unlit;
        }
    }
    CellBudget {
        b: f64_to_f32(seen_light),
        g: f64_to_f32(glare),
        h: f64_to_f32(blocked),
        k: f64_to_f32(back),
        d: f64_to_f32(dark),
        u: unresolved,
        t: f64_to_f32(through),
    }
}

/// [`cell_budget`] of a cell of a pose seen from the unit direction `eye`; `None` for a cell that
/// is no sample, because its leaves, their light or its unresolved share are not all finite.
///
/// A figure's viewer-anchored sky is built about the line of sight of its pose.
pub(in crate::color::metrics) fn sample_budget(
    leaves: &[Leaf],
    unresolved: f32,
    sky: &impl LeafSource,
    eye: Vec3,
    head: Head,
) -> Option<CellBudget> {
    let budget = cell_budget(leaves, unresolved, sky, eye, eye, head);
    (cell_is_finite(leaves, unresolved) && budget.is_finite()).then_some(budget)
}

/// The area figures of one pose, in percent of the cells on the stone.
///
/// Lit, window and extinct cells are all the cells, so the first three add up to 100.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct FaceAppearance {
    /// Cells lit through the stone.
    pub lit_pct: f32,
    /// See-through cells.
    pub window_pct: f32,
    /// Dark cells.
    pub extinct_pct: f32,
    /// The dark cells whose light the head takes; a part of [`Self::extinct_pct`].
    pub extinct_by_head_pct: f32,
}

/// How many cells of a pose fell into each class.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::color::metrics) struct ClassCounts {
    pub(in crate::color::metrics) window: u32,
    pub(in crate::color::metrics) lit: u32,
    pub(in crate::color::metrics) extinct: u32,
    /// The extinct cells with the head as cause.
    pub(in crate::color::metrics) extinct_by_head: u32,
}

impl ClassCounts {
    /// The cells that have a class.
    #[must_use]
    pub(in crate::color::metrics) const fn samples(&self) -> u32 {
        self.window + self.lit + self.extinct
    }

    fn add(&mut self, class: CellClass) {
        match class {
            CellClass::Window => self.window += 1,
            CellClass::Lit => self.lit += 1,
            CellClass::Extinct { by_head } => {
                self.extinct += 1;
                self.extinct_by_head += u32::from(by_head);
            }
        }
    }

    /// The shares; `None` without a cell, which is no figure of zero.
    fn shares(&self) -> Option<FaceAppearance> {
        let samples = self.samples();
        let percent = |count: u32| f64_to_f32(100.0 * f64::from(count) / f64::from(samples));
        (samples > 0).then(|| FaceAppearance {
            lit_pct: percent(self.lit),
            window_pct: percent(self.window),
            extinct_pct: percent(self.extinct),
            extinct_by_head_pct: percent(self.extinct_by_head),
        })
    }
}

/// What an [`AppearanceSink`] has counted.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::color::metrics) struct AreaReading {
    /// The cells whose ray meets the stone; those without a finite budget have no class.
    pub(in crate::color::metrics) on_stone: u32,
    pub(in crate::color::metrics) counts: ClassCounts,
    pub(in crate::color::metrics) appearance: Option<FaceAppearance>,
}

/// The sink of the area figures of one pose under one sky and head.
pub(in crate::color::metrics) struct AppearanceSink<S = Sky> {
    sky: S,
    head: Head,
    eye: Vec3,
    on_stone: u32,
    counts: ClassCounts,
}

impl<S: LeafSource> AppearanceSink<S> {
    /// An empty sink of a pose seen from the unit direction `eye`.
    pub(in crate::color::metrics) fn new(eye: Vec3, sky: S, head: Head) -> Self {
        Self {
            sky,
            head,
            eye,
            on_stone: 0,
            counts: ClassCounts::default(),
        }
    }

    /// The figures of the cells the sink was handed.
    #[must_use]
    pub(in crate::color::metrics) fn finish(self) -> AreaReading {
        AreaReading {
            on_stone: self.on_stone,
            counts: self.counts,
            appearance: self.counts.shares(),
        }
    }
}

impl<S: LeafSource> LedgerSink for AppearanceSink<S> {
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
        if let Some(budget) = sample_budget(leaves, unresolved, &self.sky, self.eye, self.head) {
            self.counts.add(budget.class());
        }
    }

    fn miss(&mut self, _i: u16, _j: u16) {}
}

#[cfg(test)]
mod tests;
