//! The **Doubling** figure of a birefringent stone.
//!
//! **Doubling** is the mean angular separation, in arc-minutes, between the exit directions of
//! the two modes of a cell that both light the eye and leave through the same facet, weighted by
//! the product of the two modes' transmitted shares and exit cosines. It is what a cutter looks
//! for through the table ("how far apart are the two images of a back facet"). It is `0.0` for
//! an isotropic stone and for an evaluation without a single qualifying pair.
//!
//! [`DoublingSink`] reads the figure from a pose's ledger. A cell's pair there is the largest
//! transmitted host leaf of each of its two rays, when both leave through the same facet and
//! both light the eye. Where the largest host of ray 0 left the stone before the cell's light
//! split, the cell has no pair.

use glam::Vec3;

use super::{
    ledger::{
        Head, Leaf, LeafKind, LeafLight, LeafPaths, LeafSource, LedgerSink, Sky, cell_is_finite,
        separation_deg,
    },
    tone::sink::read_lights,
};

/// The `Refracted` host leaf of ray `ray` with the largest weight, the first one in trace order
/// on a tie; a guest is none.
fn strongest_host(leaves: &[Leaf], ray: u8) -> Option<usize> {
    leaves
        .iter()
        .enumerate()
        .filter(|(_, leaf)| leaf.kind == LeafKind::Refracted && leaf.ray == ray && !leaf.guest)
        .reduce(|best, next| {
            if next.1.weight > best.1.weight {
                next
            } else {
                best
            }
        })
        .map(|(at, _)| at)
}

/// The sink of the Doubling figure of a ledger.
///
/// The host leaf of each of the two rays of a cell is chosen first ([`strongest_host`]), and
/// then both have to leave through one facet and light the eye under the sky and the head. A
/// pair weighs `T1 T2 c1 c2`, its leaves' transmitted shares and exit cosines; the light only
/// decides whether it counts. A cell without such a pair adds nothing, and so does a cell
/// that holds a number that is not finite. Where the host of ray 0 is [`Leaf::unsplit`],
/// there was no ray 1 where it left: the cell has no pair, and no weaker leaf steps in.
pub(super) struct DoublingSink<S = Sky> {
    sky: S,
    head: Head,
    /// The unit vector from the stone to the eye.
    eye: Vec3,
    /// `sum w * separation` (arc-minutes).
    angle_weighted: f64,
    /// `sum w`.
    weight: f64,
    /// The light of the leaves of the cell in hand, kept to reuse its memory.
    lights: Vec<LeafLight>,
}

impl<S: LeafSource> DoublingSink<S> {
    /// An empty sink of a pose seen from the unit direction `eye`, under `sky` and `head`.
    pub(super) const fn new(sky: S, head: Head, eye: Vec3) -> Self {
        Self {
            sky,
            head,
            eye,
            angle_weighted: 0.0,
            weight: 0.0,
            lights: Vec::new(),
        }
    }

    /// `doubling_arcmin`: the weighted mean separation of the pairs, `0.0` without a pair.
    pub(super) fn finish(&self) -> f32 {
        if self.weight > 0.0 {
            crate::cast::f64_to_f32(self.angle_weighted / self.weight)
        } else {
            0.0
        }
    }
}

impl<S: LeafSource> LedgerSink for DoublingSink<S> {
    fn cell(
        &mut self,
        _i: u16,
        _j: u16,
        leaves: &[Leaf],
        _paths: &[LeafPaths],
        _facets: &[u16],
        unresolved: f32,
    ) {
        if !cell_is_finite(leaves, unresolved)
            || !read_lights(&self.sky, leaves, self.eye, self.head, &mut self.lights)
        {
            return;
        }
        let (Some(first), Some(second)) = (strongest_host(leaves, 0), strongest_host(leaves, 1))
        else {
            return;
        };
        let (a, b) = (&leaves[first], &leaves[second]);
        let lit = self.lights[first].seen > 0.0 && self.lights[second].seen > 0.0;
        if a.unsplit || a.exit_facet != b.exit_facet || !lit {
            return;
        }
        let transmitted = f64::from(a.weight) * f64::from(b.weight);
        let cosines = f64::from(a.exit_cos.max(0.0)) * f64::from(b.exit_cos.max(0.0));
        let weight = transmitted * cosines;
        if weight > 0.0 && weight.is_finite() {
            let angle_weighted = separation_deg(a.dir, b.dir) * 60.0 * weight;
            self.angle_weighted += angle_weighted;
            self.weight += weight;
        }
    }

    fn miss(&mut self, _i: u16, _j: u16) {}
}

#[cfg(test)]
mod tests;
