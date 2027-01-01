//! [`check_manufacturability`], the orchestrator, plus checks 1 and 2 (the
//! two that need a real solved mesh): [`check_vanishing_facets`] and
//! [`check_undersized_facets`], and the plane-boundary/area machinery they
//! share. Check 6 (the concave tools) is in [`super::concave_checks`]. See the parent
//! module's doc comment for why these run off an already-solved design rather than forcing
//! a second solve.

use super::{
    concave_checks::{
        CheckEnd, FlatStone, check_concave_tools, check_concave_tools_with_flat,
        warnings_or_incomplete,
    },
    warning::ManufacturabilityWarning,
};
use crate::design::{AlignedMasts, Design};
use glam::DVec3;
use pleochroma::geometry::{
    cuts::normals_coincide,
    meet_solver::{SolveStrategy, SolvedTier},
    stone_metrics::{SolidMesh, SolidMetrics, SolidStatus},
};
use std::collections::BTreeMap;

/// Default minimum facet area for [`check_undersized_facets`].
///
/// Expressed as a fraction of the stone's own measured width squared rather than
/// an absolute number -- masts (and areas) are in an arbitrary per-design "mast
/// unit" scale, so an absolute threshold would mean a different real fraction of
/// the stone on every design.
///
/// **A reasoned default, not a corpus-measured one**: `1e-4` is `(1%)^2`, i.e. it
/// flags a facet whose *linear* extent is below roughly 1% of the stone's own
/// width -- smaller than that and a standard faceting lap has no real margin to
/// polish the facet flat without rounding its edges into its neighbors. A facet that is
/// long but narrow is judged by its width as well: see [`check_undersized_facets`].
/// Exposed as a parameter so a caller who disagrees can override it.
pub const DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2: f64 = 1e-4;

/// A facet narrower than this multiple of the minimum linear size (the square root of the
/// area threshold) is undersized however long it is. Half: a facet half as wide as the
/// smallest acceptable square cannot be polished flat either.
const NARROW_FACET_WIDTH_FACTOR: f64 = 0.5;

/// Runs every check over `design`'s current authored state. The concave-tool check
/// ([`check_concave_tools`]) runs only when the design has concave tiers.
///
/// Uses `solved` (an already-[`Design::solve`]'d, or [`Design::resolve_dirty`]'d,
/// mast list -- see this module's doc comment for why a second solve is not
/// forced here) for the checks that need real geometry.
///
/// `min_facet_area_fraction_of_w2` is [`check_undersized_facets`]'s threshold,
/// expressed as a fraction of the solid's measured width squared -- pass
/// [`DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2`] for the reasoned default.
///
/// Checks 3/4/5 always run (they need no mast at all). Checks 1/2 run only when
/// `solved` actually closes into a real solid ([`SolidStatus::Closed`]). An
/// incomplete result, unbounded geometry or a degenerate arrangement has no well-defined
/// facet set to check. When reconstruction cannot finish, the geometry checks report
/// [`ManufacturabilityWarning::GeometryIncomplete`].
///
/// A `solved` that does not have one entry per tier `design` currently has (in the same
/// order) gives only the checks that need no mast: no geometry is read from it.
#[must_use]
pub fn check_manufacturability(
    design: &Design,
    solved: &[SolvedTier],
    min_facet_area_fraction_of_w2: f64,
) -> Vec<ManufacturabilityWarning> {
    // A check that nothing stops always has an answer.
    check_until(design, solved, min_facet_area_fraction_of_w2, &|| false).unwrap_or_default()
}

/// The body of [`check_manufacturability`]: `stopped` is asked before the flat checks and
/// before each solid of the concave check. `None` when it said yes.
pub(super) fn check_until(
    design: &Design,
    solved: &[SolvedTier],
    min_facet_area_fraction_of_w2: f64,
    stopped: &dyn Fn() -> bool,
) -> Option<Vec<ManufacturabilityWarning>> {
    if stopped() {
        return None;
    }
    let Some(masts) = AlignedMasts::new(design, solved) else {
        return Some(check_manufacturability_flat_with_geometry(
            design,
            solved,
            None,
            None,
            min_facet_area_fraction_of_w2,
        ));
    };
    // One schedule gives the planes and the facet boundaries the flat checks read.
    let schedule = design.geometry_schedule_from_solved(masts.as_slice());
    let planes = design.planes_from_schedule(&schedule);
    // One arrangement walk gives the mesh, the metrics and the vertices: the flat checks read
    // the first two, and the concave check the flat stone as it is.
    let flat = FlatStone::of(&planes);
    let (mesh, metrics) = match &flat.status {
        SolidStatus::Closed(mesh) => (
            Some(mesh),
            flat.measured.as_ref().map(|(metrics, _)| metrics),
        ),
        SolidStatus::Incomplete { .. }
        | SolidStatus::Unbounded { .. }
        | SolidStatus::Degenerate { .. } => (None, None),
    };
    let mut warnings = flat_checks(
        design,
        mesh.map(|mesh| (mesh, &schedule)),
        metrics,
        min_facet_area_fraction_of_w2,
    );
    let concave = match &flat.status {
        SolidStatus::Incomplete { reason } => Err(CheckEnd::Incomplete(*reason)),
        _ => check_concave_tools_with_flat(
            design,
            solved,
            min_facet_area_fraction_of_w2,
            Some(flat),
            stopped,
        ),
    };
    if matches!(concave, Err(CheckEnd::Stopped)) {
        return None;
    }
    warnings.extend(warnings_or_incomplete(concave));
    Some(warnings)
}

/// [`check_manufacturability`] for a caller that already built the geometry of `solved`.
///
/// `mesh` is `Some` exactly when `build_solid_mesh(&design.planes_from_aligned(masts))`
/// is [`SolidStatus::Closed`], and `metrics` is `measure_solid` of those same planes (only
/// read when `mesh` is `Some`).
///
/// Lets a caller that already holds both, such as the optimiser, skip rebuilding them.
/// The warnings are the same as [`check_manufacturability`]'s. A caller that does not read the
/// concave-tool warnings uses [`check_manufacturability_flat_with_geometry`], which leaves the
/// costliest check out.
///
/// A mast list of the wrong length gives the warnings as for [`check_manufacturability`].
#[must_use]
pub fn check_manufacturability_with_geometry(
    design: &Design,
    solved: &[SolvedTier],
    mesh: Option<&SolidMesh>,
    metrics: Option<&SolidMetrics>,
    min_facet_area_fraction_of_w2: f64,
) -> Vec<ManufacturabilityWarning> {
    let mut warnings = check_manufacturability_flat_with_geometry(
        design,
        solved,
        mesh,
        metrics,
        min_facet_area_fraction_of_w2,
    );
    warnings.extend(check_concave_tools(
        design,
        solved,
        min_facet_area_fraction_of_w2,
    ));
    warnings
}

/// [`check_manufacturability_with_geometry`] without the concave-tool check: checks 1 to 5
/// only, in the same order and with the same warnings.
///
/// Check 6 builds many plane-arrangement meshes and fills a small shared cache, which a caller
/// that never reads its warnings (the optimizer judges candidates by the flat checks) should
/// not pay for per candidate.
///
/// A mast list of the wrong length gives only the checks that need no mast (the geometry
/// checks, 1 and 2, are left out).
#[must_use]
pub fn check_manufacturability_flat_with_geometry(
    design: &Design,
    solved: &[SolvedTier],
    mesh: Option<&SolidMesh>,
    metrics: Option<&SolidMetrics>,
    min_facet_area_fraction_of_w2: f64,
) -> Vec<ManufacturabilityWarning> {
    let schedule = match (mesh, AlignedMasts::new(design, solved)) {
        (Some(_), Some(masts)) => Some(design.geometry_schedule_from_solved(masts.as_slice())),
        _ => None,
    };
    flat_checks(
        design,
        mesh.zip(schedule.as_ref()),
        metrics,
        min_facet_area_fraction_of_w2,
    )
}

/// [`check_manufacturability_flat_with_geometry`] for a caller that already holds the geometry
/// schedule of `solved` (the gate that certified the candidate built it for its planes), so the
/// checks build none.
///
/// `schedule` must be this design's own geometry schedule of `solved`
/// ([`Design::geometry_schedule_from_solved`]). The warnings are the same as
/// [`check_manufacturability_flat_with_geometry`]'s; as there, a mast list of the wrong length
/// gives only the checks that need no mast.
#[must_use]
pub fn check_manufacturability_flat_with_schedule(
    design: &Design,
    solved: &[SolvedTier],
    schedule: &pleochroma_formats::asc::AscSchedule,
    mesh: Option<&SolidMesh>,
    metrics: Option<&SolidMetrics>,
    min_facet_area_fraction_of_w2: f64,
) -> Vec<ManufacturabilityWarning> {
    let geometry = match mesh {
        Some(mesh) if AlignedMasts::new(design, solved).is_some() => Some((mesh, schedule)),
        _ => None,
    };
    flat_checks(design, geometry, metrics, min_facet_area_fraction_of_w2)
}

/// Checks 1 to 5. `geometry` is the closed mesh with the geometry schedule of the same design
/// and masts, when both are known (a caller that holds the schedule passes it on and no second
/// one is built).
fn flat_checks(
    design: &Design,
    geometry: Option<(&SolidMesh, &pleochroma_formats::asc::AscSchedule)>,
    metrics: Option<&SolidMetrics>,
    min_facet_area_fraction_of_w2: f64,
) -> Vec<ManufacturabilityWarning> {
    let mut warnings = super::authored_checks::check_gear_quantization(design);
    warnings.extend(super::authored_checks::check_cut_order(design));
    warnings.extend(super::authored_checks::check_meet_name_asc_safety(design));

    if let Some((mesh, schedule)) = geometry {
        let boundaries = facet_plane_boundaries(design, schedule);
        let preform_len = design.preform.plane_count();
        let ring_by_index: BTreeMap<usize, &Vec<glam::DVec3>> =
            mesh.rings.iter().map(|(i, ring)| (*i, ring)).collect();

        warnings.extend(check_vanishing_facets(
            design,
            schedule,
            preform_len,
            &boundaries,
            &ring_by_index,
        ));

        if let Some(metrics) = metrics {
            let threshold = min_facet_area_fraction_of_w2 * metrics.width_axis * metrics.width_axis;
            warnings.extend(check_undersized_facets(
                design,
                preform_len,
                &boundaries,
                &ring_by_index,
                threshold,
                metrics.width_axis,
            ));
        }
    }

    warnings
}

/// Cumulative facet-plane count per tier prefix.
///
/// `boundaries[i]` covers `schedule.tiers[0..=i]`: how many facet planes
/// `StandardGemCuts::from_asc_schedule` places at or before tier `i`, in
/// [`Design::planes`]'s combined list. The caller adds the
/// preform's own plane count.
///
/// The count comes from the production plane builder rather than a re-derivation, because
/// it deduplicates near-identical planes: a tier does not always contribute
/// `indices.len().max(1)` planes. Dedup only drops an element based on earlier ones, so one
/// pass over the schedule gives every prefix count. The pass is the production dedup: the
/// schedule's own gear index offset and the planes as drawn, cheater turns of `design`
/// included (`Design::turned_tier_plane_boundaries`), so two planes that coincide only once
/// turned count once.
///
/// `pub`, not re-exported crate-wide, since this `mesh_checks` module is itself private:
/// [`crate::design::Design::tier_for_plane_index`] reaches it through the `pub(crate)`
/// re-export in this module's parent.
pub fn facet_plane_boundaries(
    design: &Design,
    schedule: &pleochroma_formats::asc::AscSchedule,
) -> Vec<usize> {
    design.turned_tier_plane_boundaries(schedule)
}

/// How close two plane offsets must be, as a fraction of the largest offset, for the mesh
/// builder to take planes with the same normal as one face (its own `EPS_FACE`).
const COINCIDENT_OFFSET_FRACTION: f64 = 2e-5;

/// Whether plane `index` of `planes` lies on the same face as a plane that owns a ring of the
/// mesh (`ring_by_index`).
///
/// The mesh builder keeps one of two planes with the same normal and offset and files the face
/// under that plane's index, so the other has no ring although its facet is on the surface.
/// The rule is the builder's: normals that coincide and offsets within its face tolerance.
fn shares_a_ring_with_a_coincident_plane(
    planes: &[(DVec3, f64)],
    index: usize,
    ring_by_index: &BTreeMap<usize, &Vec<DVec3>>,
) -> bool {
    let Some(&(normal, offset)) = planes.get(index) else {
        return false;
    };
    let tolerance =
        COINCIDENT_OFFSET_FRACTION * planes.iter().map(|p| p.1.abs()).fold(0.0, f64::max);
    planes.iter().enumerate().any(|(other, &(n, m))| {
        other != index
            && ring_by_index.contains_key(&other)
            && normals_coincide(normal, n)
            && (offset - m).abs() <= tolerance
    })
}

/// Check 1: a facet plane this tier describes never reaches the solid's surface --
/// see the module docs.
///
/// `preform_len` and `boundaries` (from [`facet_plane_boundaries`]) locate each
/// tier's own slice of [`Design::planes`]'s combined list; `ring_by_index` (keyed
/// by that same combined-list index) is present for exactly the planes
/// `SolidMesh::rings` kept -- so a plane index in a tier's range absent from
/// `ring_by_index` is a vanished facet, unless another plane on the same face owns the
/// ring (a facet that coincides with a face of the rough, or with another facet, is on the
/// surface; the mesh files its ring under the other plane's index).
///
/// A plane that does not reach the surface may have been cut away by a later tier, lies
/// outside the rough, or had its material removed by an earlier tier: the check does not
/// tell these apart.
///
/// A tier whose own facet-plane count falls short of its authored
/// `indices.len().max(1)` had one of its planes deduplicated against an earlier
/// tier's identical plane (see [`facet_plane_boundaries`]) -- a data redundancy,
/// not a vanished facet, and not attributable to one specific index without
/// re-deriving which one collided. `vanished`/`total` are always exact counts, but
/// the exact index value is not necessarily reliable in that rare case.
fn check_vanishing_facets(
    design: &Design,
    schedule: &pleochroma_formats::asc::AscSchedule,
    preform_len: usize,
    boundaries: &[usize],
    ring_by_index: &BTreeMap<usize, &Vec<glam::DVec3>>,
) -> Vec<ManufacturabilityWarning> {
    let mut warnings = Vec::new();
    // The combined plane list is only needed to look for a coincident plane, so it is built
    // when a plane without a ring first turns up, from the schedule the caller already holds
    // (Not from a second schedule of the same design.)
    let planes = std::cell::OnceCell::new();
    let reaches_surface = |index: usize| {
        ring_by_index.contains_key(&index)
            || shares_a_ring_with_a_coincident_plane(
                planes.get_or_init(|| design.planes_from_schedule(schedule)),
                index,
                ring_by_index,
            )
    };
    let mut prev = 0usize;
    for (tier_index, tier) in design.tiers.iter().enumerate() {
        let end = boundaries[tier_index];
        let total = end - prev;
        let vanished = (preform_len + prev..preform_len + end)
            .filter(|&i| !reaches_surface(i))
            .count();
        if vanished > 0 {
            warnings.push(ManufacturabilityWarning::VanishingFacet {
                tier_index,
                tier_id: design.tier_id_at_or_synthetic(tier_index),
                tier_name: tier.name.clone(),
                vanished,
                total,
            });
        }
        prev = end;
    }
    warnings
}

/// Check 2: a facet survives but is too small -- its polygon area is below `threshold`, or
/// it is narrower than [`NARROW_FACET_WIDTH_FACTOR`] times the linear size `threshold`
/// stands for. See the module docs and [`DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2`].
///
/// A long, thin facet can have an area above the threshold and still be too narrow to polish,
/// so the smaller of its area and the square of twice its narrowest width is what is compared
/// and reported.
///
/// `width_axis` is passed straight through onto every
/// [`ManufacturabilityWarning::UndersizedFacet`] this raises, unused for the
/// threshold comparison itself (already baked into `threshold` by the caller) --
/// only so that warning's `Display` impl can report a cutter-meaningful
/// percentage of stone width instead of a raw, design-scale area.
fn check_undersized_facets(
    design: &Design,
    preform_len: usize,
    boundaries: &[usize],
    ring_by_index: &BTreeMap<usize, &Vec<glam::DVec3>>,
    threshold: f64,
    width_axis: f64,
) -> Vec<ManufacturabilityWarning> {
    let mut warnings = Vec::new();
    let mut prev = 0usize;
    let narrowest_allowed = NARROW_FACET_WIDTH_FACTOR * threshold.sqrt();
    for (tier_index, tier) in design.tiers.iter().enumerate() {
        let end = boundaries[tier_index];
        for plane_index in preform_len + prev..preform_len + end {
            if let Some(ring) = ring_by_index.get(&plane_index) {
                let width = narrowest_width(ring);
                let size = if width < narrowest_allowed {
                    // The area of a square as wide as the facet, in the units of the area.
                    polygon_area(ring).min((width / NARROW_FACET_WIDTH_FACTOR).powi(2))
                } else {
                    polygon_area(ring)
                };
                if size < threshold {
                    warnings.push(ManufacturabilityWarning::UndersizedFacet {
                        tier_index,
                        tier_id: design.tier_id_at_or_synthetic(tier_index),
                        tier_name: tier.name.clone(),
                        facet_plane_index: plane_index,
                        area: size,
                        threshold,
                        width_axis,
                    });
                }
            }
        }
        prev = end;
    }
    warnings
}

/// Tier indices whose solved mast came from neither a real authored anchor
/// nor real vertex-derived structure.
///
/// Indices are into `solved`, which lines up 1:1 with `Design::tiers` -- see
/// [`crate::design::Design::planes_from_solved`]'s alignment contract.
/// "Neither" means neither [`SolveStrategy::ScaleReference`] nor real
/// vertex-derived structure ([`SolveStrategy::DependencyOrder`] or
/// [`SolveStrategy::JointGroup`]) -- i.e. [`SolveStrategy::LeastSquaresFallback`]
/// or [`SolveStrategy::Failed`].
///
/// These are the suspects a [`SolidStatus::Degenerate`] verdict's caller
/// should point the user at: every other tier's mast came from a real
/// authored dimension or from where the design's own facets actually meet,
/// so a tier that could not be placed from any of that real structure is the
/// more likely cause of a degenerate arrangement.
#[must_use]
pub fn degenerate_suspects(solved: &[SolvedTier]) -> Vec<usize> {
    solved
        .iter()
        .enumerate()
        .filter(|(_, tier)| {
            matches!(
                tier.strategy,
                SolveStrategy::LeastSquaresFallback | SolveStrategy::Failed
            )
        })
        .map(|(index, _)| index)
        .collect()
}

/// Area of a planar polygon given as an ordered ring of 3D vertices: the standard
/// vector-area shoelace formula, generalized off the ring's own centroid so it
/// needs no assumption about which 2D plane the polygon lies in (`0.5 * |sum of
/// (v_i - c) x (v_{i+1} - c)|`, exact for a planar, non-self-intersecting polygon
/// regardless of its normal's orientation).
pub fn polygon_area(ring: &[glam::DVec3]) -> f64 {
    if ring.len() < 3 {
        return 0.0;
    }
    let centroid = ring.iter().copied().sum::<glam::DVec3>() / ring.len() as f64;
    let mut cross_sum = glam::DVec3::ZERO;
    for i in 0..ring.len() {
        let a = ring[i] - centroid;
        let b = ring[(i + 1) % ring.len()] - centroid;
        cross_sum += a.cross(b);
    }
    0.5 * cross_sum.length()
}

/// The narrowest width of a convex planar polygon given as an ordered ring: the least, over
/// its edges, of how far its farthest vertex lies from that edge's line. `0.0` for fewer than
/// three vertices; an edge of zero length is skipped.
fn narrowest_width(ring: &[glam::DVec3]) -> f64 {
    if ring.len() < 3 {
        return 0.0;
    }
    (0..ring.len())
        .filter_map(|i| {
            let start = ring[i];
            let edge = ring[(i + 1) % ring.len()] - start;
            let length = edge.length();
            (length > 0.0).then(|| {
                ring.iter()
                    .map(|&vertex| edge.cross(vertex - start).length() / length)
                    .fold(0.0, f64::max)
            })
        })
        .fold(f64::INFINITY, f64::min)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{design::ConstraintTier, preform::PreformSpec};
    use pleochroma::geometry::meet_solver::MeetConstraint;

    /// A rectangle `across` wide and `along` long, in the plane `y = 0`.
    fn rectangle(across: f64, along: f64) -> Vec<DVec3> {
        vec![
            DVec3::new(0.0, 0.0, 0.0),
            DVec3::new(along, 0.0, 0.0),
            DVec3::new(along, 0.0, across),
            DVec3::new(0.0, 0.0, across),
        ]
    }

    /// A mast list one short of the tiers reads no geometry: the checks that need no mast still
    /// answer, and nothing panics.
    #[test]
    fn a_short_mast_list_gives_only_the_checks_that_need_no_mast() {
        use crate::design::ScheduleMeta;
        let design = Design::new(
            PreformSpec::block(2.0, 1.0, 2.0),
            ScheduleMeta::standard_round_brilliant(),
            ConstraintTier::standard_round_brilliant(),
        );
        let solved = design.solve().expect("the round brilliant solves");
        let short = &solved[..solved.len() - 1];
        let authored_only = check_manufacturability_flat_with_geometry(
            &design,
            short,
            None,
            None,
            DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2,
        );
        let warnings =
            check_manufacturability(&design, short, DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2);
        assert_eq!(warnings, authored_only);
    }

    #[test]
    fn the_narrowest_width_of_a_polygon_is_its_smallest_altitude_across_an_edge() {
        let narrow = narrowest_width(&rectangle(0.003, 0.04));
        assert!((narrow - 0.003).abs() < 1e-15, "{narrow}");
        let triangle = [
            DVec3::new(0.0, 0.0, 0.0),
            DVec3::new(2.0, 0.0, 0.0),
            DVec3::new(0.0, 0.0, 1.0),
        ];
        // The shortest altitude is the one onto the hypotenuse, 2 / sqrt 5.
        assert!((narrowest_width(&triangle) - 2.0 / 5.0_f64.sqrt()).abs() < 1e-12);
        assert_eq!(narrowest_width(&triangle[..2]), 0.0);
    }

    /// A facet 0.3 % of the stone's width wide and 4 % long has an area of `1.2e-4` of the
    /// width squared, above the default threshold, and is still too narrow to polish.
    #[test]
    fn a_long_thin_facet_is_undersized_though_its_area_clears_the_threshold() {
        let mut design = Design::fresh(PreformSpec::block(1.0, 1.0, 2.0), 96, 4, 1.62);
        design.tiers.push(ConstraintTier {
            angle_deg: 0.0,
            name: "T".to_string(),
            indices: Vec::new(),
            constraint: MeetConstraint::ScaleReference(0.3),
            imported_meet: None,
            original_notes: None,
            detached: Vec::new(),
        });
        let width = 1.0;
        let threshold = DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2 * width * width;
        let judge = |ring: &Vec<DVec3>| {
            let rings = BTreeMap::from([(0, ring)]);
            check_undersized_facets(&design, 0, &[1], &rings, threshold, width)
        };
        let thin = rectangle(0.003 * width, 0.04 * width);
        assert!(polygon_area(&thin) > threshold);
        let flagged = judge(&thin);
        assert_eq!(flagged.len(), 1, "{flagged:?}");
        let square = rectangle(0.02 * width, 0.02 * width);
        assert!(judge(&square).is_empty(), "a compact square is not flagged");
    }
}
