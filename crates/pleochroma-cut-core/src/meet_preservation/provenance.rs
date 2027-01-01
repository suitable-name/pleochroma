//! Map authored index instances to the exact planes retained by production dedup.
use super::{Plane, PreservationViolation};
use crate::design::{ConstraintTier, Design, ScheduleMeta, TierId};
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_formats::asc::AscSchedule;

/// An original surface implicated in a meet failure. Tier names need not be unique.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AffectedSurface {
    /// A zero-based face of the original rough.
    Preform(usize),
    /// An authored facet before deduplication.
    Facet {
        /// Stable tier identity in the captured design.
        tier: TierId,
        /// Zero-based index instance within that tier.
        instance: usize,
        /// The captured name for display.
        name: String,
    },
}

impl std::fmt::Display for AffectedSurface {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Preform(i) => write!(f, "rough face {}", i + 1),
            Self::Facet { instance, name, .. } => write!(f, "{name} / facet {}", instance + 1),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum SurfaceKey {
    Preform(usize),
    Facet(TierId, usize),
}

/// `planes` are the production planes of `design` for `solved` (`planes_from_solved`),
/// which the caller already holds. Builds a schedule of its own, so only a test uses it:
/// production callers hold the schedule and call [`surfaces_of_schedule`].
#[cfg(test)]
pub(super) fn surfaces(
    design: &Design,
    solved: &[pleochroma::geometry::meet_solver::SolvedTier],
    planes: &[Plane],
) -> Result<Vec<(SurfaceKey, Plane)>, PreservationViolation> {
    surfaces_of_schedule(
        design,
        &design.geometry_schedule_from_solved(solved),
        planes,
    )
}

/// [`surfaces`] for a caller that holds the schedule `planes` were built from
/// (`Design::planes_and_schedule_from_solved`), so the schedule is not built a second time.
pub(super) fn surfaces_of_schedule(
    design: &Design,
    schedule: &AscSchedule,
    planes: &[Plane],
) -> Result<Vec<(SurfaceKey, Plane)>, PreservationViolation> {
    let mut result: Vec<_> = design
        .preform
        .planes_offset(design.preform_y_offset)
        .into_iter()
        .enumerate()
        .map(|(i, p)| (SurfaceKey::Preform(i), p))
        .collect();
    let preform_len = result.len();
    for (row, aliases) in design
        .turned_asc_planes(schedule)
        .provenance
        .iter()
        .enumerate()
    {
        let id = design.tier_id_at_or_synthetic(row);
        for (instance, &plane) in aliases.iter().enumerate() {
            let plane = planes.get(preform_len + plane).ok_or_else(|| {
                PreservationViolation::InvalidBaseline("unmapped production facet".into())
            })?;
            result.push((SurfaceKey::Facet(id, instance), *plane));
        }
    }
    Ok(result)
}

/// Compare geometry inputs while permitting only angle and existing pinned-mast edits.
///
/// Compares by reference, without a copy of either design. Every field of the three
/// types is named here on purpose: a new field does not compile until it is compared or
/// skipped. Skipped: the material, the schedule's refractive index and each tier's angle (a
/// pinned mast too, when both sides are pinned), which an optimization or a retarget may
/// change; the tier ids are compared by [`Design::tier_ids_eq`], the per-tier maps by
/// [`Design::tier_maps_eq`], and the counters and file extras are bookkeeping.
pub(super) fn same_authoring(original: &Design, candidate: &Design) -> bool {
    let Design {
        preform,
        meta,
        tiers,
        girdle_diameter_mm,
        preform_y_offset,
        cheater_offsets_deg,
        tier_notes,
        material: _,
        tier_ids: _,
        next_tier_id: _,
        tier_targets: _,
        concave_tiers,
        concave_frame,
        concave_tier_ids: _,
        tier_relations: _,
        tier_frosting: _,
        tier_surfaces: _,
        tier_meet_picks: _,
        render_effects,
        crystal_axis_plan,
        ri_range_choice,
        file_extras: _,
    } = original;
    let Design {
        preform: other_preform,
        meta: other_meta,
        tiers: other_tiers,
        girdle_diameter_mm: other_girdle_diameter_mm,
        preform_y_offset: other_preform_y_offset,
        cheater_offsets_deg: other_cheater_offsets_deg,
        tier_notes: other_tier_notes,
        material: _,
        tier_ids: _,
        next_tier_id: _,
        tier_targets: _,
        concave_tiers: other_concave_tiers,
        concave_frame: other_concave_frame,
        concave_tier_ids: _,
        tier_relations: _,
        tier_frosting: _,
        tier_surfaces: _,
        tier_meet_picks: _,
        render_effects: other_render_effects,
        crystal_axis_plan: other_crystal_axis_plan,
        ri_range_choice: other_ri_range_choice,
        file_extras: _,
    } = candidate;
    tiers.len() == other_tiers.len()
        && preform == other_preform
        && same_meta(meta, other_meta)
        && tiers.iter().zip(other_tiers).all(|(a, b)| same_tier(a, b))
        && concave_tiers == other_concave_tiers
        && concave_frame == other_concave_frame
        && girdle_diameter_mm == other_girdle_diameter_mm
        && render_effects == other_render_effects
        && crystal_axis_plan == other_crystal_axis_plan
        && ri_range_choice == other_ri_range_choice
        && preform_y_offset == other_preform_y_offset
        && cheater_offsets_deg == other_cheater_offsets_deg
        && tier_notes == other_tier_notes
        && original.tier_maps_eq(candidate)
        && original.tier_ids_eq(candidate)
}

/// [`same_authoring`] for the schedule metadata: every field but the refractive index.
fn same_meta(original: &ScheduleMeta, candidate: &ScheduleMeta) -> bool {
    let ScheduleMeta {
        gemcad_version,
        gear_teeth,
        gear_index_offset,
        symmetry_order,
        mirror,
        refractive_index: _,
        headers,
        footnotes,
    } = original;
    let ScheduleMeta {
        gemcad_version: other_gemcad_version,
        gear_teeth: other_gear_teeth,
        gear_index_offset: other_gear_index_offset,
        symmetry_order: other_symmetry_order,
        mirror: other_mirror,
        refractive_index: _,
        headers: other_headers,
        footnotes: other_footnotes,
    } = candidate;
    gemcad_version == other_gemcad_version
        && gear_teeth == other_gear_teeth
        && gear_index_offset == other_gear_index_offset
        && symmetry_order == other_symmetry_order
        && mirror == other_mirror
        && headers == other_headers
        && footnotes == other_footnotes
}

/// [`same_authoring`] for one tier: every field but the angle, and the constraint unless it
/// is more than a pinned mast changing to another pinned mast.
fn same_tier(original: &ConstraintTier, candidate: &ConstraintTier) -> bool {
    let ConstraintTier {
        angle_deg: _,
        name,
        indices,
        constraint,
        imported_meet,
        original_notes,
        detached,
    } = original;
    let ConstraintTier {
        angle_deg: _,
        name: other_name,
        indices: other_indices,
        constraint: other_constraint,
        imported_meet: other_imported_meet,
        original_notes: other_original_notes,
        detached: other_detached,
    } = candidate;
    let both_pinned = matches!(constraint, MeetConstraint::ScaleReference(_))
        && matches!(other_constraint, MeetConstraint::ScaleReference(_));
    name == other_name
        && indices == other_indices
        && (both_pinned || constraint == other_constraint)
        && imported_meet == other_imported_meet
        && original_notes == other_original_notes
        && detached == other_detached
}

/// The old form of [`same_authoring`]: a normalized copy of the candidate compared
/// with `==`. Kept so the test can show that the form by reference answers the same.
#[cfg(test)]
pub(super) fn same_authoring_by_normalizing(original: &Design, candidate: &Design) -> bool {
    if original.tiers.len() != candidate.tiers.len() {
        return false;
    }
    let mut normalized = candidate.clone();
    normalized.material = original.material.clone();
    normalized.meta.refractive_index = original.meta.refractive_index;
    for (before, after) in original.tiers.iter().zip(&mut normalized.tiers) {
        after.angle_deg = before.angle_deg;
        if matches!(before.constraint, MeetConstraint::ScaleReference(_))
            && matches!(after.constraint, MeetConstraint::ScaleReference(_))
        {
            after.constraint = before.constraint.clone();
        }
    }
    original == &normalized && original.tier_ids_eq(&normalized)
}

#[cfg(test)]
mod turned_alias_tests {
    use super::{SurfaceKey, surfaces};
    use crate::{
        design::{ConstraintTier, Design, ScheduleMeta},
        preform::PreformSpec,
    };
    use pleochroma::geometry::meet_solver::MeetConstraint;

    /// Tier B (index 25) is turned back by one tooth onto tier A's plane (index 24).
    /// The production arrangement keeps one plane for the pair, so both facets must map to it;
    /// the unturned provenance named a plane past the arrangement for B and the map failed.
    #[test]
    fn a_facet_equal_to_an_earlier_plane_after_the_turn_maps_to_that_plane() {
        let tier = |name: &str, index: f64| ConstraintTier {
            angle_deg: 45.0,
            name: name.to_string(),
            indices: vec![index],
            constraint: MeetConstraint::ScaleReference(0.8),
            imported_meet: None,
            original_notes: None,
            detached: Vec::new(),
        };
        let mut meta = ScheduleMeta::standard_round_brilliant();
        meta.gear_teeth = 96;
        meta.gear_index_offset = 0.0;
        let mut design = Design::new(
            PreformSpec::block(2.0, 1.0, 2.0),
            meta,
            vec![tier("A", 24.0), tier("B", 25.0)],
        );
        design.cheater_offsets_deg.insert(1, -3.75);
        let solved = design.solve().expect("both tiers are pinned");
        let planes = design.planes_from_solved(&solved);
        let preform_len = design.preform.plane_count();
        assert_eq!(planes.len(), preform_len + 1);
        let mapped = surfaces(&design, &solved, &planes).expect("every facet has a plane");
        let facets: Vec<_> = mapped
            .iter()
            .filter(|(key, _)| matches!(key, SurfaceKey::Facet(..)))
            .collect();
        assert_eq!(facets.len(), 2);
        assert_eq!(facets[0].1, planes[preform_len]);
        assert_eq!(facets[1].1, planes[preform_len]);
    }
}
