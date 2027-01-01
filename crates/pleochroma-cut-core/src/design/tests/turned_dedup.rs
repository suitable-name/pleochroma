//! Every reader of the plane provenance or of the tier boundaries decides which
//! planes repeat which on the planes as DRAWN (cheater turns included), as
//! `Design::planes_with_provenance` does.

use crate::{
    design::{
        AlignedMasts, ConstraintTier, Design, ScheduleMeta, SurfaceFinish, SurfaceGrade,
        TierFrosting, TierSurface, hinge::tier_plane_ranges,
    },
    manufacturability::facet_plane_boundaries,
    preform::PreformSpec,
};
use pleochroma::{
    geometry::{cuts::StandardGemCuts, meet_solver::MeetConstraint},
    optics::raytracer::surface::FacetSurface,
};

/// Two tiers at 45 degrees with the same mast: A has index 24 and B index 25 on a 96-tooth
/// wheel, and B is turned back by one tooth (3.75 degrees), so B's drawn plane is A's. Unturned
/// they are two planes; turned they are one.
fn turned_alias_pair() -> Design {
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
    design
}

/// Tier boundaries and plane ranges: two planes that are equal only after the turn
/// are counted once by `facet_plane_boundaries`, `tier_plane_ranges` and
/// `tier_for_plane_index`, as the reference `planes_with_provenance` has them. The unturned
/// dedup of the solid crate counts two.
#[test]
fn planes_equal_only_after_the_turn_are_one_plane_in_the_boundaries_and_ranges() {
    let design = turned_alias_pair();
    let solved = design.solve().expect("both tiers are pinned");
    let masts = AlignedMasts::new(&design, &solved).expect("aligned");
    let p = design.preform.plane_count();
    assert_eq!(
        design.planes_with_provenance(&masts).len(),
        p + 1,
        "the reference keeps one plane for the pair"
    );

    let schedule = design.to_asc_schedule_from_solved(&solved);
    assert_eq!(
        StandardGemCuts::asc_tier_plane_boundaries(&schedule, 0.0),
        vec![1, 2],
        "the unturned dedup sees two planes"
    );
    assert_eq!(facet_plane_boundaries(&design, &schedule), vec![1, 1]);
    assert_eq!(
        tier_plane_ranges(&design, &solved),
        vec![p..p + 1, p + 1..p + 1]
    );
    assert_eq!(design.tier_for_plane_index(&solved, p), Some(0));
    assert_eq!(design.tier_for_plane_index(&solved, p + 1), None);
}

/// Provenance table: the alias table maps B's facet to A's retained plane, and the
/// unturned table of the solid crate maps it to a plane of its own.
#[test]
fn the_provenance_table_maps_a_plane_equal_after_the_turn_to_the_retained_one() {
    let design = turned_alias_pair();
    let solved = design.solve().expect("both tiers are pinned");
    let schedule = design.to_asc_schedule_from_solved(&solved);
    assert_eq!(
        StandardGemCuts::asc_plane_provenance(&schedule),
        vec![vec![0], vec![1]]
    );
    assert_eq!(
        design.turned_asc_planes(&schedule).provenance,
        vec![vec![0], vec![0]]
    );
}

/// Export: the facet of tier B that is tier A's plane after the turn is exported as
/// the retained facet (A's index, A's shift), so the exported design draws the same plane. The
/// old export put the owning tier's shift on the alias's own index (25 stays 25).
#[test]
fn an_alias_facet_is_exported_as_the_retained_facet() {
    let design = turned_alias_pair();
    let solved = design.solve().expect("both tiers are pinned");
    let exported = design.to_asc_schedule_from_solved_with_cheater_offsets(&solved, &[]);
    assert_eq!(exported.tiers[0].indices, vec![24.0]);
    assert_eq!(
        exported.tiers[1].indices,
        vec![24.0],
        "the alias draws the retained facet"
    );
    assert_eq!(
        StandardGemCuts::from_asc_schedule(&exported).len(),
        1,
        "the exported file draws the one plane the model has"
    );
}

/// Frosting and surfaces: a finish stated on tier B lands on A's retained plane (the
/// plane B draws), and no plane past the arrangement is named.
#[test]
fn frosting_and_surfaces_of_an_alias_tier_land_on_the_retained_plane() {
    let mut design = turned_alias_pair();
    let id = design.tier_ids[1];
    design.tier_frosting.insert(id, TierFrosting::Tier);
    design.tier_surfaces.insert(
        id,
        TierSurface::of_tier(SurfaceFinish::of_grade(SurfaceGrade::GroundFine)),
    );
    let solved = design.solve().expect("both tiers are pinned");
    let p = design.preform.plane_count();
    let total = design.planes_from_solved(&solved).len();
    assert_eq!(total, p + 1);

    let frosted = design.frosted_planes_from_solved(&solved);
    assert_eq!(frosted, vec![u32::try_from(p).expect("small")]);

    let surfaces = design.facet_surfaces_from_solved(&solved);
    assert_eq!(
        surfaces.len(),
        total,
        "no surface word past the arrangement"
    );
    assert_ne!(surfaces[p], FacetSurface::IDEAL);
}
