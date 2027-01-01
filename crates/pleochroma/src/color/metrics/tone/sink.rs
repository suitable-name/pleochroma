//! The tone read from the leaves of a pose's ledger: each leaf inside the stone offers the light
//! the eye gets from it, at its path.

use glam::Vec3;

use super::{
    super::ledger::{
        Head, Leaf, LeafKind, LeafLight, LeafPaths, LeafSource, LedgerSink, Sky, cell_is_finite,
    },
    ToneAccumulator,
};

/// Reads the light of every leaf of one cell into `lights`; `false` when one is not finite, and
/// the cell is then no sample, as for the energy figures.
pub(in crate::color::metrics) fn read_lights(
    source: &impl LeafSource,
    leaves: &[Leaf],
    eye: Vec3,
    head: Head,
    lights: &mut Vec<LeafLight>,
) -> bool {
    lights.clear();
    // A figure's viewer-anchored sky is built about the line of sight of its pose.
    lights.extend(
        leaves
            .iter()
            .map(|leaf| source.light_of(leaf, eye, eye, head)),
    );
    lights
        .iter()
        .all(|light| light.open.is_finite() && light.seen.is_finite())
}

/// The sink of the face-up tone.
///
/// Every `Refracted` leaf is offered with `weight x seen`, its energy times the light the eye
/// gets from its direction, not clamped. Glare has no path in the stone and takes no part.
///
/// A cell that holds a weight, a direction, an unresolved share or a light that is not finite is
/// no sample. A pose whose cells on the stone are all like that has no tone.
pub(in crate::color::metrics) struct ToneSink<S = Sky> {
    accumulator: ToneAccumulator,
    sky: S,
    head: Head,
    /// The unit vector from the stone to the eye.
    eye: Vec3,
    /// The light of the leaves of the cell in hand, kept to reuse its memory.
    lights: Vec<LeafLight>,
    samples: u32,
    left_out: u32,
}

impl<S: LeafSource> ToneSink<S> {
    /// A sink that fills `accumulator` with the leaves of a pose seen from `eye`, under `sky`
    /// and `head`.
    pub(in crate::color::metrics) const fn new(
        accumulator: ToneAccumulator,
        sky: S,
        head: Head,
        eye: Vec3,
    ) -> Self {
        Self {
            accumulator,
            sky,
            head,
            eye,
            lights: Vec::new(),
            samples: 0,
            left_out: 0,
        }
    }

    /// How many cells entered the accumulator: those on the stone that are finite.
    pub(in crate::color::metrics) const fn samples(&self) -> u32 {
        self.samples
    }

    /// The filled accumulator, whose `observe_returning` gives the tone.
    pub(in crate::color::metrics) fn into_accumulator(mut self) -> ToneAccumulator {
        self.accumulator.without_sample = self.samples == 0 && self.left_out > 0;
        self.accumulator
    }
}

impl<S: LeafSource> LedgerSink for ToneSink<S> {
    /// Side records are needed in the per-axis and the zone mode only.
    fn wants_paths(&self) -> bool {
        self.accumulator.wants_principal_paths()
    }

    fn cell(
        &mut self,
        _i: u16,
        _j: u16,
        leaves: &[Leaf],
        paths: &[LeafPaths],
        _facets: &[u16],
        unresolved: f32,
    ) {
        if !cell_is_finite(leaves, unresolved)
            || !read_lights(&self.sky, leaves, self.eye, self.head, &mut self.lights)
        {
            self.left_out += 1;
            return;
        }
        self.samples += 1;
        for (at, (leaf, light)) in leaves.iter().zip(&self.lights).enumerate() {
            if leaf.kind == LeafKind::Refracted {
                let weight = leaf.weight * light.seen;
                self.accumulator.offer_leaf(weight, leaf, paths.get(at));
            }
        }
    }

    fn miss(&mut self, _i: u16, _j: u16) {}
}
