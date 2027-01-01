//! One sample of the optical image: the chain of one camera ray, read as the image reads it.
//!
//! The image is an overlay of a picture, so the sample is scored under the lighting of that
//! picture, which its caller hands over as a sky and a head, and the head sits at the sample's
//! own eye, `-ray.dir`. A dome that stays with the viewer is built about the frame's axis, one
//! for the whole image.
//!
//! The class of a sample is the class of a cell ([`CellBudget::class`]) on the summed leaves of
//! both rays of a birefringent stone, so every sample has one. So is its lightness, which the
//! scintillation layer reads again for the ray of a turned camera
//! ([`ImageLight::turned_lightness`]), by the rule of the rock.

use glam::{DMat3, Vec3};

use super::{
    super::{
        image_types::{ExtinctionReason, RayDetail},
        prepared::PreparedEval,
    },
    appearance::{CellBudget, CellClass, cell_budget},
    budget::LeafSource,
    chain::{CellBuffers, CellOutcome, trace_cell},
    dispersion::leaf_dispersion,
    record::{Leaf, LeafKind, cell_is_finite, main_leaf_of},
    rock::{TurnedBack, budget_lightness},
    sky::{Head, LeafLight, Sky},
};
use crate::{cast::f64_to_f32, optics::raytracer::Ray};

/// The leaves a worker holds without growing its buffer.
///
/// A planar stone stays far below it, so the allocations of an image do not depend on which
/// pixels a worker traced.
const RESERVED_LEAVES: usize = 1024;
/// The facet entries a worker holds without growing its buffer (see [`RESERVED_LEAVES`]).
const RESERVED_FACETS: usize = 4096;

/// The buffers one worker traces its samples into.
pub(in crate::color::metrics) struct SampleBuffers {
    cells: CellBuffers,
}

impl SampleBuffers {
    pub(in crate::color::metrics) fn new() -> Self {
        let mut cells = CellBuffers::new(false);
        cells.leaves.reserve(RESERVED_LEAVES);
        cells.facets.reserve(RESERVED_FACETS);
        Self { cells }
    }
}

/// What a sample that meets the stone looks like.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::color::metrics) enum SampleClass {
    Window,
    Lit,
    /// Dark, with the reason.
    Extinct(ExtinctionReason),
    /// The cell holds a number that is not finite: it is no sample of a class share, and it is
    /// counted in the unclassified class so that the classes still add up to the hits.
    Unclassified,
}

/// One sample that meets the stone.
#[derive(Clone, Copy, Debug)]
pub(in crate::color::metrics) struct ImageSample {
    pub(in crate::color::metrics) class: SampleClass,
    /// The entry facet, the exit facet and reflections of the main leaf, and why the sample
    /// is dark.
    pub(in crate::color::metrics) detail: RayDetail,
    /// The sum of `w L V` over the leaves that went through the stone, not clamped.
    pub(in crate::color::metrics) energy_brilliance: f32,
    /// The sum of `w L V` over the light reflected off the outside.
    pub(in crate::color::metrics) energy_glare: f32,
    /// The dispersion of the main leaf in degrees; `None` when Fire was not asked for, the
    /// sample has no main leaf or that leaf is unpaired.
    pub(in crate::color::metrics) spread_deg: Option<f32>,
    /// The lightness of the sample's cell, 0 to 1; `None` when the environment gives white
    /// paper no light or the cell is not finite.
    pub(in crate::color::metrics) lightness: Option<f32>,
}

/// A lighting in which no leaf reads light: that of a picture whose environment gives white
/// paper none.
struct Dark;

impl LeafSource for Dark {
    fn light_of(&self, _leaf: &Leaf, _axis: Vec3, _eye: Vec3, _head: Head) -> LeafLight {
        LeafLight::default()
    }

    fn splits_into_shares(&self) -> bool {
        false
    }

    fn at_most_one(&self) -> bool {
        true
    }
}

/// What every sample of one image is scored under.
pub(in crate::color::metrics) struct ImageLight {
    /// The sky and head of the picture; `None` when it gives white paper no light.
    scored: Option<(Sky, Head)>,
    /// What a dome that stays with the viewer is built about.
    axis: Vec3,
}

impl ImageLight {
    /// `scored` is [`metric_sky`](super::sky::metric_sky) of the picture and `axis` the unit
    /// direction from the stone against the camera's viewing direction.
    pub(in crate::color::metrics) const fn new(scored: Option<(Sky, Head)>, axis: Vec3) -> Self {
        Self { scored, axis }
    }

    /// Traces the camera ray `ray` through the stone of `eval`; `None` when it misses.
    ///
    /// `want_fire` asks for the dispersion of the main leaf.
    pub(in crate::color::metrics) fn sample(
        &self,
        eval: &PreparedEval<'_>,
        ray: Ray,
        want_fire: bool,
        buffers: &mut SampleBuffers,
    ) -> Option<ImageSample> {
        self.sample_traced(eval, ray, want_fire, buffers, trace_cell)
    }

    /// [`Self::sample`] with the trace that fills the cell, which a test replaces by one that
    /// stops early.
    fn sample_traced(
        &self,
        eval: &PreparedEval<'_>,
        ray: Ray,
        want_fire: bool,
        buffers: &mut SampleBuffers,
        trace: impl FnOnce(&PreparedEval<'_>, Ray, &mut CellBuffers) -> CellOutcome,
    ) -> Option<ImageSample> {
        let entry_facet = eval.stone().intersect(ray)?.facet_idx;
        let cells = &mut buffers.cells;
        let CellOutcome::Traced { unresolved } = trace(eval, ray, cells) else {
            return None;
        };
        let leaves = cells.leaves.as_slice();
        let eye = -ray.dir;
        let budget = self.budget(leaves, unresolved, eye);
        let energies = self.energies(leaves, eye);
        let finite = cell_is_finite(leaves, unresolved)
            && budget.is_finite()
            && energies.iter().all(|energy| energy.is_finite());
        let class = if finite {
            self.class_of(&budget)
        } else {
            SampleClass::Unclassified
        };
        let [energy_brilliance, energy_glare] = if finite { energies } else { [0.0; 2] };
        let main = main_leaf_of(leaves);
        let spread_deg = main.filter(|_| want_fire && finite).and_then(|leaf| {
            let start = usize::from(leaf.path_start);
            let path = cells
                .facets
                .get(start..start + usize::from(leaf.path_len))?;
            leaf_dispersion(eval.stone(), eval, ray, leaf, path).filter(|delta| delta.is_finite())
        });
        Some(ImageSample {
            class,
            detail: RayDetail {
                entry_facet: Some(entry_facet),
                exit_facet: main.map(|leaf| usize::from(leaf.exit_facet)),
                bounces: main.map_or(0, |leaf| u32::from(leaf.reflections)),
                reason: match class {
                    SampleClass::Extinct(reason) => reason,
                    SampleClass::Unclassified => ExtinctionReason::Invalid,
                    SampleClass::Window | SampleClass::Lit => ExtinctionReason::None,
                },
            },
            energy_brilliance,
            energy_glare,
            spread_deg,
            lightness: self
                .scored
                .as_ref()
                .and_then(|_| budget_lightness(leaves, unresolved, &budget)),
        })
    }

    /// The lightness of the cell of `ray`, the ray of a camera that `turn` made out of the
    /// image's own, as the image's camera lights it: every leaf direction is turned back
    /// before the sky and the head are read, and the eye is `eye`, that of the centre ray in
    /// the image's own camera.
    ///
    /// `None` when the ray misses the stone, the cell is not finite or the environment gives
    /// white paper no light.
    pub(in crate::color::metrics) fn turned_lightness(
        &self,
        eval: &PreparedEval<'_>,
        ray: Ray,
        turn: DMat3,
        eye: Vec3,
        buffers: &mut SampleBuffers,
    ) -> Option<f32> {
        let (sky, head) = self.scored.as_ref()?;
        let cells = &mut buffers.cells;
        let CellOutcome::Traced { unresolved } = trace_cell(eval, ray, cells) else {
            return None;
        };
        let light = |dir: Vec3, down_facing: bool| {
            sky.light_toward(dir, down_facing, self.axis, eye, *head)
                .seen
        };
        // A rotation is undone by its transpose.
        let turned = TurnedBack {
            back: turn.transpose(),
            light: &light,
        };
        // The source carries the head itself.
        let budget = cell_budget(
            &cells.leaves,
            unresolved,
            &turned,
            self.axis,
            eye,
            Head::none(),
        );
        budget_lightness(&cells.leaves, unresolved, &budget)
    }

    /// The budget of the sample's cell, every light clamped to the white of the model.
    fn budget(&self, leaves: &[Leaf], unresolved: f32, eye: Vec3) -> CellBudget {
        match &self.scored {
            Some((sky, head)) => cell_budget(leaves, unresolved, sky, self.axis, eye, *head),
            None => cell_budget(leaves, unresolved, &Dark, self.axis, eye, Head::none()),
        }
    }

    /// The light the eye gets through the stone and off its outside, neither clamped.
    fn energies(&self, leaves: &[Leaf], eye: Vec3) -> [f32; 2] {
        let Some((sky, head)) = &self.scored else {
            return [0.0; 2];
        };
        let (mut through, mut glare) = (0.0_f64, 0.0_f64);
        for leaf in leaves {
            let seen = sky.light(leaf, self.axis, eye, *head).seen;
            let received = f64::from(leaf.weight) * f64::from(seen);
            match leaf.kind {
                LeafKind::Refracted => through += received,
                LeafKind::Glare => glare += received,
            }
        }
        [f64_to_f32(through), f64_to_f32(glare)]
    }

    fn class_of(&self, budget: &CellBudget) -> SampleClass {
        match budget.class() {
            CellClass::Window => SampleClass::Window,
            CellClass::Lit => SampleClass::Lit,
            CellClass::Extinct { by_head } => SampleClass::Extinct(if self.scored.is_none() {
                ExtinctionReason::InsufficientIllumination
            } else if by_head {
                ExtinctionReason::ObserverShadow
            } else if budget.u > 0.0
                && budget.u >= budget.h
                && budget.u >= budget.k
                && budget.u >= budget.d
            {
                ExtinctionReason::BounceBudget
            } else {
                ExtinctionReason::InsufficientIllumination
            }),
        }
    }
}

#[cfg(test)]
mod tests;
