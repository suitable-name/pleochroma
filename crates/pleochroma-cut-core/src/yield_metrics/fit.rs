//! [`exceeds_preform`] and its finding, [`PreformFit`]: whether a schedule's own facet planes
//! (preform aside) imply a solid bigger than the stated rough.
//!
//! The facets are measured without the preform, because the combined arrangement always fits inside
//! the preform.

use crate::design::{AlignedMasts, Design};
use pleochroma::geometry::{
    meet_solver::SolvedTier,
    stone_metrics::{SolidMetrics, SolidStatus, build_solid_mesh_and_measure, measure_solid},
};

/// Whether the schedule's own facet planes -- **ignoring the preform entirely** --
/// exceed the stated rough's own dimensions, and by how much.
///
/// # Why this needs the preform-LESS arrangement
///
/// `Design::planes` always includes the preform's half-spaces, so the combined
/// arrangement can never exceed the preform. The facet planes alone have no such
/// bound: most schedules rely on the preform's walls and so are usually
/// [`SolidStatus::Unbounded`] (normal, not a warning). When they do close, a solid
/// bigger than the preform on any axis means the preform silently truncates the design.
///
/// Named-axis comparison ([`PreformFit::exceeds_width`]/etc.), not a single number:
/// a stone can be too wide without being too tall and vice versa.
///
/// # Returns
///
/// `None` when there is nothing meaningful to compare: the facets alone don't close
/// into a solid (the common case, not itself a fit problem), or either solid fails
/// to measure.
#[must_use]
pub fn exceeds_preform(design: &Design, solved: &[SolvedTier]) -> Option<PreformFit> {
    exceeds_preform_with(design, solved, None)
}

#[cfg(any(test, feature = "test-fixtures"))]
thread_local! {
    /// How many rough-fit checks (schedule build, mesh walk, measure walk) this thread ran: the
    /// probe of the scale-only path. Compiled for this crate's tests and the
    /// `test-fixtures` feature only.
    static FIT_CHECKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The number of rough-fit checks this thread ran so far.
///
/// Test support, available in this crate's tests and with the `test-fixtures` feature: a test
/// takes it before and after a call and asserts the difference, to pin that the call runs no
/// rough-fit check (or exactly one).
#[cfg(any(test, feature = "test-fixtures"))]
#[must_use]
pub fn fit_checks_run() -> usize {
    FIT_CHECKS.with(std::cell::Cell::get)
}

/// [`exceeds_preform`] for a caller that already measured the rough.
///
/// `rough` is `measure_solid(&design.preform.planes())` when the caller has it. It is used when
/// the rough sits at no vertical offset ([`Design::preform_y_offset`] is zero), where those are
/// the planes this function would measure; otherwise, and for `None`, the rough is measured
/// here.
pub(super) fn exceeds_preform_with(
    design: &Design,
    solved: &[SolvedTier],
    rough: Option<&SolidMetrics>,
) -> Option<PreformFit> {
    #[cfg(any(test, feature = "test-fixtures"))]
    FIT_CHECKS.with(|count| count.set(count.get() + 1));
    let schedule = design.geometry_schedule_from_solved(solved);
    let preform_planes = design.preform.planes_offset(design.preform_y_offset);
    // The facet planes as the production arrangement has them, cheater offsets applied: the
    // arrangement lists the rough's planes first.
    let facet_planes: Vec<(glam::DVec3, f64)> = design
        .planes_from_schedule(&schedule)
        .split_off(preform_planes.len());

    // One arrangement walk gives the mesh and the metrics of the facets alone.
    let (status, measured) = build_solid_mesh_and_measure(&facet_planes);
    let SolidStatus::Closed(mesh) = status else {
        return None;
    };
    let facets_alone = measured?;
    let measured_here;
    let preform = match rough {
        Some(rough) if design.preform_y_offset == 0.0 => rough,
        _ => {
            measured_here = measure_solid(&preform_planes)?;
            &measured_here
        }
    };

    let fit = PreformFit {
        design_width: facets_alone.width_axis,
        design_length: facets_alone.length_axis,
        design_height: facets_alone.total_height,
        preform_width: preform.width_axis,
        preform_length: preform.length_axis,
        preform_height: preform.total_height,
        outside_halfspace: worst_halfspace_violation(&mesh.positions, &preform_planes),
    };
    fit.exceeds_any().then_some(fit)
}

/// Metrics of the finished stone for the yield figures: the flat solid's, with
/// the volume of the concave-carved mesh when the design has concave tiers
/// ([`Design::measure_from_solved_geom`], i.e. `build_solid_mesh_geom`).
///
/// Without concave tiers this is exactly `measure_solid(&design.planes_from_aligned(masts))`,
/// so planar yield figures do not move. `None` when `solved` is not one entry per tier of
/// `design`. Concave tiers that cannot be resolved
/// (an invalid tier, too many placements) fall back to the flat stone: a yield
/// figure that is slightly high is a better answer for a half-edited design than
/// none, and the validation error is reported elsewhere.
pub(super) fn finished_metrics(design: &Design, solved: &[SolvedTier]) -> Option<SolidMetrics> {
    let masts = AlignedMasts::new(design, solved)?;
    let flat = || measure_solid(&design.planes_from_aligned(&masts));
    if design.concave_tiers.is_empty() {
        return flat();
    }
    design
        .measure_from_solved_geom(masts.as_slice())
        .unwrap_or_else(|_| flat())
}

/// The worst violation of `planes`' half-spaces (`n . x <= m`) by any of `vertices`: the
/// offending plane's index into `planes` and how far outside it the worst vertex sits. `None`
/// when every vertex satisfies every plane within [`FIT_EPS_REL`].
///
/// This is the exact, general preform-fit test. The axis-aligned extents of [`PreformFit`] agree
/// with it only for a [`crate::preform::PreformShape::Block`] preform. For a cylinder or a
/// planned rough ([`crate::preform::PreformShape::Planes`]) a vertex can sit inside every extent
/// yet outside a wall plane, so the half-space test is the one that counts.
pub(super) fn worst_halfspace_violation(
    vertices: &[glam::DVec3],
    planes: &[(glam::DVec3, f64)],
) -> Option<(usize, f64)> {
    let mut worst: Option<(usize, f64)> = None;
    for &v in vertices {
        for (i, &(n, m)) in planes.iter().enumerate() {
            let violation = n.dot(v) - m;
            let eps = FIT_EPS_REL * m.abs();
            if violation > eps && worst.is_none_or(|(_, w)| violation > w) {
                worst = Some((i, violation));
            }
        }
    }
    worst
}

/// One [`exceeds_preform`] finding.
///
/// The schedule's own facet-plane-only measured extents against the stated preform's
/// own, all in model (mast) units. Only ever constructed (by [`exceeds_preform`])
/// when at least one axis genuinely exceeds -- see [`Self::exceeds_any`].
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PreformFit {
    /// Width of the design, in mast units.
    pub design_width: f64,
    /// Length of the design, in mast units.
    pub design_length: f64,
    /// Height of the design, in mast units.
    pub design_height: f64,
    /// Width of the preform, in mast units.
    pub preform_width: f64,
    /// Length of the preform, in mast units.
    pub preform_length: f64,
    /// Height of the preform, in mast units.
    pub preform_height: f64,
    /// `Some((plane index, max violation))` when some solved-stone vertex sits outside one of the
    /// preform's half-space planes (indexing the output of
    /// [`crate::preform::PreformSpec::planes`]), by how much in model units; see
    /// [`worst_halfspace_violation`]. The extents scale their slack by the preform's full extent,
    /// this test by each plane's offset (half the extent for a block), so a violation between the
    /// two slacks can trip one check and not the other.
    pub outside_halfspace: Option<(usize, f64)>,
}

/// Relative slack, as a fraction of the preform's extent (or of a half-space plane's offset),
/// below which a design axis or a solved vertex counts as fitting. It is relative because
/// [`exceeds_preform`] narrows the facet planes to `f32` (`GpuFacetPlane`) before measuring
/// them, so the noise scales with the design's own magnitude: a mast equal to the preform's
/// half-width can measure a hair over it. See
/// `a_design_whose_own_width_exactly_matches_the_preform_is_not_reported_as_exceeding`.
const FIT_EPS_REL: f64 = 1e-6;

impl PreformFit {
    /// `true` iff the design's own facet-plane-only width exceeds the preform's,
    /// by more than [`FIT_EPS_REL`] of the preform's own width.
    #[must_use]
    pub fn exceeds_width(&self) -> bool {
        self.design_width > FIT_EPS_REL.mul_add(self.preform_width.abs(), self.preform_width)
    }

    /// `true` iff the design's own facet-plane-only length exceeds the preform's,
    /// by more than [`FIT_EPS_REL`] of the preform's own length.
    #[must_use]
    pub fn exceeds_length(&self) -> bool {
        self.design_length > FIT_EPS_REL.mul_add(self.preform_length.abs(), self.preform_length)
    }

    /// `true` iff the design's own facet-plane-only total height exceeds the
    /// preform's, by more than [`FIT_EPS_REL`] of the preform's own height.
    #[must_use]
    pub fn exceeds_height(&self) -> bool {
        self.design_height > FIT_EPS_REL.mul_add(self.preform_height.abs(), self.preform_height)
    }

    /// `true` iff some solved-stone vertex lies outside one of the preform's
    /// own half-space planes -- the exact, general test; see
    /// [`Self::outside_halfspace`]'s doc comment.
    #[must_use]
    pub const fn exceeds_halfspace(&self) -> bool {
        self.outside_halfspace.is_some()
    }

    /// `true` iff any of the three axes exceeds, or the exact half-space
    /// check catches a poking-out vertex the extents alone missed -- what
    /// [`exceeds_preform`] gates its `Some`/`None` on.
    #[must_use]
    pub fn exceeds_any(&self) -> bool {
        self.exceeds_width()
            || self.exceeds_length()
            || self.exceeds_height()
            || self.exceeds_halfspace()
    }

    /// Scales every field by `mm_per_unit` (a LINEAR factor -- these are extents, not
    /// volumes; contrast [`super::scale::volume_mm3`]'s cube) for a caller that wants
    /// to show the mismatch in real millimetres rather than mast units.
    #[must_use]
    pub fn to_mm(&self, mm_per_unit: f64) -> Self {
        Self {
            design_width: self.design_width * mm_per_unit,
            design_length: self.design_length * mm_per_unit,
            design_height: self.design_height * mm_per_unit,
            preform_width: self.preform_width * mm_per_unit,
            preform_length: self.preform_length * mm_per_unit,
            preform_height: self.preform_height * mm_per_unit,
            outside_halfspace: self
                .outside_halfspace
                .map(|(plane, violation)| (plane, violation * mm_per_unit)),
        }
    }
}

impl PreformFit {
    /// The finding as a sentence, every length followed by `unit`: pass `"mm"` for a fit
    /// converted by [`Self::to_mm`], or `"model units"` for one still in mast units. The rough's
    /// face is named by its 1-based number in the list of the rough's planes.
    #[must_use]
    pub fn describe(&self, unit: &str) -> String {
        let mut parts = Vec::new();
        if self.exceeds_width() {
            parts.push(format!(
                "width {:.4} {unit} > rough {:.4} {unit}",
                self.design_width, self.preform_width
            ));
        }
        if self.exceeds_length() {
            parts.push(format!(
                "length {:.4} {unit} > rough {:.4} {unit}",
                self.design_length, self.preform_length
            ));
        }
        if self.exceeds_height() {
            parts.push(format!(
                "height {:.4} {unit} > rough {:.4} {unit}",
                self.design_height, self.preform_height
            ));
        }
        if let Some((plane, violation)) = self.outside_halfspace {
            parts.push(format!(
                "a vertex is outside face {} of the rough by {violation:.4} {unit}",
                plane + 1
            ));
        }
        format!("design exceeds its stated rough: {}", parts.join(", "))
    }
}

impl std::fmt::Display for PreformFit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.describe("model units"))
    }
}
