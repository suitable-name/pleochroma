//! Refitting the table and culet heights after the angles move.
//!
//! The table and the culet are flat: their angle never changes, but their HEIGHT decides how
//! big they are. A steeper crown pushes the crown's apex up, so a table left at its old
//! height gets larger; a shallower pavilion pulls the apex up too and can lift it past the
//! culet plane, which then no longer touches the stone. A cutter fixes both by re-polishing
//! the flat at the height that gives the same size again.
//!
//! [`refit_flats`] does that for every pinned flat tier that had its own facet: a bisection on
//! the tier's mast, over the candidate's planes with every other mast held, until the flat's
//! facet has the area it had in the original stone. It never re-solves the design inside the
//! loop (only the plane set is rebuilt), so the caller solves the refitted design once at the
//! end and judges that. One bisection makes two bracket probes plus the halvings to one `f32`
//! step of the plane offset (about 27 for a table at scale 1), and returns the mast of a plane
//! the plane builder can express: the builder stores the offset as an `f32`, so a finer bracket
//! cannot move the plane any more.
//!
//! Meets win: a flat that met a point of the original stone (a tier of
//! [`StoneAnalysis::meet_targets`]) is not refitted. It keeps meeting that point
//! ([`super::keep_meets`]), and its size is whatever the meet gives.
//!
//! The search bracket is cut to the stone's own scale (its largest mast), so a design authored
//! at another size -- a girdle mast of 4 rather than the usual 1 -- is refitted as well.
//!
//! # Measuring a probe
//!
//! A probe needs ONE facet's area. Building the whole solid (`build_solid_mesh`) at every probe
//! is costly and a bisection makes dozens of probes per flat, so by default the low end of the
//! bracket and final depth build the mesh. Intermediate probes cut the flat's facet out
//! of its own plane ([`AreaMethod::Clipped`], see the `clip` module). The first mesh also shows
//! that the stone closes. Wherever the clipped figure cannot be vouched for to the mesh's own
//! tolerance -- a sliver of a facet, a plane lying on another, a solid that does not close --
//! the probe builds the mesh after all, so those answers are the mesh's own.
//! The full-mesh method builds it at every probe. An open mesh aborts the search.
//!
//! Each rebuild reads the tier and halfspace from [`Design::planes_with_provenance`].
//! Where only one offset can change, a patch checked against a second rebuild serves
//! intermediate probes. Another near-flat tier on the same side disables patching.
//!
//! Once the patched list is verified, the other planes stay fixed for the rest of the bisection,
//! so the constants of the clipped probe that depend only on them and on the probed normal (the
//! frame, each other plane's clipping coefficients, length and facing, the planes whose normal
//! coincides with the probed one) are built once in a `ClipContext`; each clipped probe then
//! computes only the right-hand side of each clipping plane from the current offset.

mod clip;
#[cfg(test)]
mod tests;

use self::clip::{ClipContext, Reference};
use super::{
    anchors::{mast_for_offset, scale_reference_mast},
    validity::{FlatRing, StoneAnalysis, polygon_area},
};
use glam::DVec3;
use pleochroma::geometry::{
    meet_solver::SolvedTier,
    plane::tier_is_crown_side,
    stone_metrics::{SolidMesh, SolidStatus, build_solid_mesh},
};
use pleochroma_cut_core::{AlignedMasts, Design, design::DesignPlanes, is_horizontal_angle};

/// A flat facet whose linear size is within this fraction of the original is left alone.
const REFIT_TOLERANCE: f64 = 0.02;

/// The lowest mast the bisection tries, as a fraction of the stone's scale: a flat just off
/// the girdle plane.
const BRACKET_LOW_FRACTION: f64 = 1e-4;

/// The highest mast the bisection tries, as a multiple of the stone's scale: far above any
/// crown apex or below any culet.
const BRACKET_HIGH_FRACTION: f64 = 3.0;

/// A guard for the bisection's stop: it ends earlier, when its two ends round to the same or to
/// neighbouring `f32` plane offsets (one step of the `f32` the plane builder stores).
const STOP_WIDTH_FRACTION: f64 = 1e-10;

/// Upper bound on bisection steps (the bracket halves every step).
const MAX_STEPS: usize = 60;

// Test-only per-thread counters include the final mesh checks.
#[cfg(test)]
thread_local! {
    static AREA_PROBES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static CLIPPED_ANSWERS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static MESH_BUILDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How a probe measures the area of the flat's facet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AreaMethod {
    /// Cut the facet out of its own plane where that can be vouched for to the mesh's tolerance,
    /// and build the mesh where it cannot. The first probe always builds it.
    Clipped,
    /// Build the whole solid's mesh at every probe. Test and bench builds only: the reference
    /// the clipped refit is tested and benched against.
    #[cfg(any(test, feature = "test-fixtures"))]
    FullMesh,
}

/// The new mast of one flat tier.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FlatRefit {
    /// The tier's position in `design.tiers`.
    pub tier_index: usize,
    /// The signed mast that gives the flat facet its original size again.
    pub new_mast: f64,
}

/// The builder keeps the first of coincident cuts. A dropped tier has no plane,
/// even if another tier's plane now occupies the old index.
fn flat_plane(planes: &DesignPlanes, tier_index: usize) -> Option<usize> {
    planes
        .as_slice()
        .iter()
        .position(|plane| plane.cut().is_some_and(|cut| cut.tier == tier_index))
}

fn closed_mesh(planes: &[(DVec3, f64)]) -> Option<SolidMesh> {
    if planes.iter().any(|(normal, offset)| {
        !normal.is_finite() || normal.length_squared() <= 0.25 || !offset.is_finite()
    }) {
        return None;
    }
    #[cfg(test)]
    MESH_BUILDS.with(|builds| builds.set(builds.get() + 1));
    match build_solid_mesh(planes) {
        SolidStatus::Closed(mesh) => Some(mesh),
        _ => None,
    }
}

/// A surviving plane beyond the apex has no ring and a valid area of zero.
fn mesh_area(mesh: &SolidMesh, plane_index: usize) -> Option<f64> {
    let area: f64 = mesh
        .rings
        .iter()
        .filter(|(plane, ring)| *plane == plane_index && ring.len() >= 3)
        .map(|(_, ring)| polygon_area(ring))
        .sum();
    area.is_finite().then_some(area)
}

/// The area of the facet on `planes[plane_index]`: the mesh's figure, or the clipper's where it
/// vouches for the same one. `None` for invalid geometry or a solid that does not close.
///
/// `reference` stays `None` until `method` has built a closed mesh, and is set from the first
/// one; the clipper answers only once it is set. `context` is the clipping constants of a
/// verified patched plane list ([`ClipContext`]); without one a clipped probe measures the
/// list through [`clip::facet_area`].
fn area_of_planes(
    planes: &[(DVec3, f64)],
    plane_index: usize,
    method: AreaMethod,
    reference: &mut Option<Reference>,
    context: Option<&mut ClipContext>,
) -> Option<f64> {
    planes.get(plane_index)?;
    if method == AreaMethod::Clipped
        && let Some(reference) = reference.as_ref()
    {
        let clipped = context.map_or_else(
            || clip::facet_area(planes, plane_index, reference),
            |context| clip::facet_area_in(context, planes, reference),
        );
        if let Some(area) = clipped {
            #[cfg(test)]
            CLIPPED_ANSWERS.with(|answers| answers.set(answers.get() + 1));
            return area.is_finite().then_some(area);
        }
    }
    let mesh = closed_mesh(planes)?;
    if method == AreaMethod::Clipped && reference.is_none() {
        *reference = Reference::from_mesh(&mesh);
    }
    mesh_area(&mesh, plane_index)
}

/// Facets of other tiers leaning less than this from the horizontal, on the flat's own side, can
/// share its normal: the plane builder's duplicate rule then relates them to the flat's plane.
const NEAR_FLAT_DEG: f64 = 0.5;

/// The offset the plane builder gives a tier of mast `mast`: its magnitude, through `f32`.
fn flat_offset(mast: f64) -> f64 {
    f64::from(pleochroma::cast::f64_to_f32(mast.abs()))
}

/// Whether two plane lists are the same bit for bit.
fn same_planes(a: &[(DVec3, f64)], b: &[(DVec3, f64)]) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(&(normal_a, offset_a), &(normal_b, offset_b))| {
                normal_a.to_array().map(f64::to_bits) == normal_b.to_array().map(f64::to_bits)
                    && offset_a.to_bits() == offset_b.to_bits()
            })
}

/// Where a bisection's plane list comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Patch {
    /// No probe has run.
    Unbuilt,
    /// The flat's plane is the only thing a mast changes (see [`Probes::can_patch`]); the next
    /// probe rebuilds the list once more to check the patched one against it.
    Unverified,
    /// A patched list equalled a rebuilt one bit for bit: later probes set the flat's offset
    /// instead of rebuilding.
    Verified,
    /// Every probe rebuilds the list from the design.
    Off,
}

/// What one bisection knows between its probes: the plane list, a point inside the solid, how
/// each probe measures and, once the patched list is verified, the clipped probe's constants.
struct Probes<'a> {
    design: &'a Design,
    tier_index: usize,
    /// Valid only for the current list, refreshed from its provenance on every rebuild.
    plane_index: usize,
    method: AreaMethod,
    /// A point inside a closed solid with these normals, from the first probe that built a
    /// closed mesh; the clipper answers only once it has one.
    reference: Option<Reference>,
    /// The planes of the last probe.
    planes: Vec<(DVec3, f64)>,
    patch: Patch,
    /// The clipping constants of a verified patched plane list, for the clipped probes.
    context: Option<ClipContext>,
}

impl<'a> Probes<'a> {
    const fn new(design: &'a Design, tier_index: usize, method: AreaMethod) -> Self {
        Self {
            design,
            tier_index,
            plane_index: 0,
            method,
            reference: None,
            planes: Vec::new(),
            patch: Patch::Unbuilt,
            context: None,
        }
    }

    /// Restore the scratch mast before any lookup can fail. The plane and its owner
    /// are both read from this one arrangement, including after an earlier refit.
    fn rebuilt(&self, solved: &mut [SolvedTier], mast: f64) -> Option<DesignPlanes> {
        let tier = self.design.tiers.get(self.tier_index)?;
        if !is_horizontal_angle(tier.angle_deg)
            || !crate::solve_policy::usable_geometry(self.design, solved)
        {
            return None;
        }
        let previous = std::mem::replace(&mut solved[self.tier_index].mast, mast);
        let planes = AlignedMasts::new(self.design, solved)
            .map(|masts| self.design.planes_with_provenance(&masts));
        solved[self.tier_index].mast = previous;
        planes
    }

    /// Whether the flat's mast moves nothing but the offset of `self.planes[plane_index]`,
    /// given `self.planes` built at mast `mast`.
    ///
    /// The plane builder takes a tier's planes from that tier alone, gives a horizontal tier
    /// the offset [`flat_offset`], and drops a plane only for an earlier one with a coinciding
    /// normal and a close offset. So a rebuild at another mast has the same planes in the same
    /// order but for that offset, unless another tier can share this normal: a tier on the same
    /// side that is (nearly) flat too.
    fn can_patch(&self, mast: f64) -> bool {
        let Some(tier) = self.design.tiers.get(self.tier_index) else {
            return false;
        };
        let side = tier_is_crown_side(tier.angle_deg);
        is_horizontal_angle(tier.angle_deg)
            && self
                .planes
                .get(self.plane_index)
                .is_some_and(|&(_, offset)| offset.to_bits() == flat_offset(mast).to_bits())
            && !self.design.tiers.iter().enumerate().any(|(index, other)| {
                index != self.tier_index
                    && (other.angle_deg.abs() > 90.0
                        || (other.angle_deg.abs() < NEAR_FLAT_DEG
                            && tier_is_crown_side(other.angle_deg) == side))
            })
    }

    /// The area of the flat's facet when its tier has mast `mast` and every other mast stays as
    /// it is in `solved`.
    fn area(&mut self, solved: &mut [SolvedTier], mast: f64) -> Option<f64> {
        #[cfg(test)]
        AREA_PROBES.with(|probes| probes.set(probes.get() + 1));
        let offset = flat_offset(mast);
        if !offset.is_finite() || (mast != 0.0 && offset == 0.0) {
            return None;
        }
        if self.patch == Patch::Verified {
            self.planes[self.plane_index].1 = offset;
        } else {
            let built = self.rebuilt(solved, mast)?;
            let index = flat_plane(&built, self.tier_index)?;
            let planes = built.into_halfspaces();
            if self.patch == Patch::Unverified && index == self.plane_index {
                self.planes[index].1 = offset;
                if same_planes(&self.planes, &planes) {
                    self.patch = Patch::Verified;
                    if self.method == AreaMethod::Clipped {
                        self.context = ClipContext::new(&planes, index);
                    }
                }
            }
            self.planes = planes;
            self.plane_index = index;
            if self.patch != Patch::Verified {
                // A rebuild can change even the normals if another tier is
                // deduplicated. A reference is safe only on the verified path.
                self.reference = None;
                self.patch = if self.patch == Patch::Unbuilt && self.can_patch(mast) {
                    Patch::Unverified
                } else {
                    Patch::Off
                };
            }
        }
        area_of_planes(
            &self.planes,
            self.plane_index,
            self.method,
            &mut self.reference,
            self.context.as_mut(),
        )
    }

    /// Check the exact stored depth on a fresh mesh. A later flat can hide an
    /// earlier one, so keep its size and ownership intact on this same solid.
    fn confirms(
        &self,
        solved: &mut [SolvedTier],
        offset: f64,
        target: f64,
        earlier: &[&FlatRing],
    ) -> Option<bool> {
        #[cfg(test)]
        AREA_PROBES.with(|probes| probes.set(probes.get() + 1));
        let built = self.rebuilt(solved, offset)?;
        let index = flat_plane(&built, self.tier_index)?;
        let mesh = closed_mesh(&built.halfspaces())?;
        let area = mesh_area(&mesh, index)?;
        Some(
            within_tolerance(area, target)
                && earlier.iter().all(|ring| {
                    flat_plane(&built, ring.tier_index)
                        .and_then(|plane| mesh_area(&mesh, plane))
                        .is_some_and(|area| within_tolerance(area, ring.area))
                }),
        )
    }
}

/// The scale of the stone `solved` describes: its largest mast magnitude (in a design
/// normalised the usual way that is the girdle's mast, 1), or 1 when nothing is solved.
///
/// Every mast scales together when a design is authored at another size, so the refit's
/// search bracket is cut to this instead of to fixed heights.
fn stone_scale(solved: &[SolvedTier]) -> f64 {
    let largest = solved
        .iter()
        .map(|tier| tier.mast.abs())
        .filter(|mast| mast.is_finite())
        .fold(0.0_f64, f64::max);
    if largest > 0.0 { largest } else { 1.0 }
}

fn within_tolerance(area: f64, target: f64) -> bool {
    (1.0 - REFIT_TOLERANCE..=1.0 + REFIT_TOLERANCE).contains(&(area / target).sqrt())
}

/// Find a representable depth giving the target linear size. A change of sign
/// across a vanished facet can be a jump over the target, so the bracket alone
/// cannot establish that the answer exists.
fn bisect_mast(
    mut probes: Probes<'_>,
    solved: &mut [SolvedTier],
    target: f64,
    scale: f64,
    earlier: &[&FlatRing],
    should_stop: &dyn Fn() -> bool,
) -> Option<f64> {
    let (mut low, mut high) = (BRACKET_LOW_FRACTION * scale, BRACKET_HIGH_FRACTION * scale);
    if !target.is_finite() || target <= 0.0 || !high.is_finite() || low <= 0.0 {
        return None;
    }
    // A lower mast has a larger facet. Both probes must own their planes,
    // including the upper one where the facet itself often has zero area.
    if should_stop() {
        return None;
    }
    let low_area = probes.area(solved, low)?;
    if should_stop() {
        return None;
    }
    let high_area = probes.area(solved, high)?;
    if low_area < target || high_area > target {
        return None;
    }
    // A solution exactly on the bracket boundary need not be approached
    // through intermediate depths where a duplicate can hide the tier.
    if low_area.to_bits() == target.to_bits() {
        high = low;
    } else if high_area.to_bits() == target.to_bits() {
        low = high;
    }
    for _ in 0..MAX_STEPS {
        if low.to_bits() == high.to_bits() {
            break;
        }
        if should_stop() {
            return None;
        }
        let mid = f64::midpoint(low, high);
        if probes.area(solved, mid)? > target {
            low = mid;
        } else {
            high = mid;
        }
        let (lo, hi) = (
            pleochroma::cast::f64_to_f32(low),
            pleochroma::cast::f64_to_f32(high),
        );
        if hi <= lo.next_up() || high - low < STOP_WIDTH_FRACTION * scale {
            break;
        }
    }
    // At adjacent offsets the midpoint rounds to one endpoint. If that
    // misses, the other may still have the required area.
    let depths = [f64::midpoint(low, high), low, high].map(flat_offset);
    for (i, &depth) in depths.iter().enumerate() {
        if depths[..i].contains(&depth) {
            continue;
        }
        if should_stop() {
            return None;
        }
        if probes.confirms(solved, depth, target, earlier)? {
            return Some(depth);
        }
    }
    None
}

/// The refits that bring every pinned flat facet of `candidate` back to the size it had in
/// `original`.
///
/// `candidate_analysis` is the analysis of `candidate`: its solved masts, flat rings and plane
/// ranges. A flat whose facet is already within [`REFIT_TOLERANCE`] of the original size (in
/// linear size), a flat that is not pinned by a `ScaleReference`, and a flat the bisection
/// cannot bracket are all left out. A flat that met a point of the original stone (a tier of
/// [`StoneAnalysis::meet_targets`]) is left to [`super::keep_meets`]: meets win, so its size
/// is whatever the meet gives.
#[must_use]
pub fn refit_flats(
    candidate: &Design,
    candidate_analysis: &StoneAnalysis,
    original: &StoneAnalysis,
    should_stop: &dyn Fn() -> bool,
) -> Vec<FlatRefit> {
    refit_flats_with(
        AreaMethod::Clipped,
        candidate,
        candidate_analysis,
        original,
        should_stop,
    )
}

/// The shared body of [`refit_flats`] and [`refit_flats_by`]: the refits of `candidate` with
/// every probe measured by `method`. Empty when the candidate's solved masts are not one entry
/// per tier.
#[must_use]
fn refit_flats_with(
    method: AreaMethod,
    candidate: &Design,
    candidate_analysis: &StoneAnalysis,
    original: &StoneAnalysis,
    should_stop: &dyn Fn() -> bool,
) -> Vec<FlatRefit> {
    let candidate_solved = &candidate_analysis.solved;
    if !crate::solve_policy::usable_geometry(candidate, candidate_solved) {
        return Vec::new();
    }
    let scale = stone_scale(candidate_solved);
    let mut work = candidate_solved.clone();
    let mut refits = Vec::new();
    let mut earlier = Vec::new();
    for flat in &original.flats {
        if should_stop() {
            break;
        }
        let Some(old_mast) = scale_reference_mast(candidate, flat.tier_index) else {
            continue;
        };
        if original
            .meet_targets
            .iter()
            .any(|target| target.tier == flat.tier_index)
        {
            continue;
        }
        let target = flat.area;
        if !target.is_finite() || target <= 0.0 {
            continue;
        }
        let current = candidate_analysis
            .flats
            .iter()
            .find(|other| other.tier_index == flat.tier_index)
            .map_or(0.0, |other| other.area);
        if !current.is_finite() || current < 0.0 || within_tolerance(current, target) {
            continue;
        }
        if candidate_analysis
            .ranges
            .get(flat.tier_index)
            .is_none_or(std::ops::Range::is_empty)
        {
            continue;
        }
        let Some(offset) = bisect_mast(
            Probes::new(candidate, flat.tier_index, method),
            &mut work,
            target,
            scale,
            &earlier,
            should_stop,
        ) else {
            continue;
        };
        let Some(new_mast) = mast_for_offset(old_mast, offset, 0.0) else {
            continue;
        };
        // Solved tiers carry magnitudes. Only the authored pin carries a sign.
        work[flat.tier_index].mast = offset;
        earlier.push(flat);
        refits.push(FlatRefit {
            tier_index: flat.tier_index,
            new_mast,
        });
    }
    refits
}

/// [`refit_flats`] measuring its probes by `method`.
///
/// [`AreaMethod::FullMesh`] is the reference the clipped refit is tested and benched against.
/// Test and bench builds only. Empty when the candidate's solved masts are not one entry per
/// tier.
#[cfg(any(test, feature = "test-fixtures"))]
#[must_use]
pub fn refit_flats_by(
    method: AreaMethod,
    candidate: &Design,
    candidate_analysis: &StoneAnalysis,
    original: &StoneAnalysis,
    should_stop: &dyn Fn() -> bool,
) -> Vec<FlatRefit> {
    refit_flats_with(method, candidate, candidate_analysis, original, should_stop)
}

/// The area of the facet of flat tier `tier_index` at mast `mast`, measured by `method`.
///
/// It is a one-shot probe of `design` and its `analysis`. Returns zero for invalid geometry
/// or when the tier lacks its own plane in the candidate or the probe.
///
/// Test and bench equipment: the bench's `probe_*` functions time one full-mesh probe through
/// it.
#[cfg(any(test, feature = "test-fixtures"))]
#[must_use]
pub fn flat_area_at(
    method: AreaMethod,
    design: &Design,
    analysis: &StoneAnalysis,
    tier_index: usize,
    mast: f64,
) -> f64 {
    if analysis
        .ranges
        .get(tier_index)
        .is_none_or(std::ops::Range::is_empty)
    {
        return 0.0;
    }
    let mut work = analysis.solved.clone();
    let mut probes = Probes::new(design, tier_index, method);
    probes.area(&mut work, mast).unwrap_or_default()
}
