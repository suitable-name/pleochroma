//! Tests for the design export modules.
//!
//! They cover [`super::planes`]'s plane arrangement/cheater-offset behaviour,
//! [`super::refractive`]'s catalogue-aware refractive index, and
//! [`super::schedule`]'s `.asc` export -- including the panic-to-error
//! (`SolveMismatch`) conversions all three share.

use super::meet_name_is_asc_safe;
use crate::{
    design::{
        ConcaveTier, ConcaveTool, ConstraintTier, Design, ToolMotion,
        tests::fixtures::{brilliant_with_a_picked_lower_girdle, round_brilliant_design},
    },
    material::MaterialSelection,
    preform::PreformSpec,
};
use glam::DVec3;
use pleochroma::{
    geometry::{
        GpuFacetPlane,
        cuts::StandardGemCuts,
        meet_solver::{MeetConstraint, SolvedTier},
        stone_metrics::measure_solid,
    },
    optics::materials::GemMaterial,
};

/// `planes_through_tier` at the last tier index must match
/// `planes_from_solved` exactly, and at tier 0 must include only the
/// preform planes plus the first tier's own facet (the "Table" tier has
/// no indices, so exactly one plane).
#[test]
fn planes_through_tier_truncates_the_schedule() {
    let design = round_brilliant_design();
    let solved = design
        .solve()
        .expect("every tier is pinned via ScaleReference");
    let full = design.planes_from_solved(&solved);
    let through_last = design.planes_through_tier(&solved, design.tiers.len() - 1);
    assert_eq!(full.len(), through_last.len());

    let preform_count = design.preform.planes().len();
    let through_first = design.planes_through_tier(&solved, 0);
    assert_eq!(through_first.len(), preform_count + 1);
}

/// A `through_tier` past the last tier index must behave exactly like
/// `planes_from_solved` (every tier included).
#[test]
fn planes_through_tier_past_the_end_includes_everything() {
    let design = round_brilliant_design();
    let solved = design
        .solve()
        .expect("every tier is pinned via ScaleReference");
    let full = design.planes_from_solved(&solved);
    let past_end = design.planes_through_tier(&solved, 1000);
    assert_eq!(full.len(), past_end.len());
}

/// `preform_y_offset` must actually shift the
/// preform's own two horizontal planes in BOTH `planes_from_solved` and
/// `planes_through_tier` -- the two production entry points a real
/// solid/preview build from -- while leaving every schedule-facet plane
/// (and the plane count) completely unchanged, matching
/// `PreformSpec::planes_offset`'s own contract.
#[test]
fn preform_y_offset_shifts_the_preforms_own_planes_in_every_production_arrangement() {
    let mut design = round_brilliant_design();
    let solved = design
        .solve()
        .expect("every tier is pinned via ScaleReference");
    let unshifted = design.planes_from_solved(&solved);
    let unshifted_through = design.planes_through_tier(&solved, design.tiers.len() - 1);

    design.preform_y_offset = 0.25;
    let shifted = design.planes_from_solved(&solved);
    let shifted_through = design.planes_through_tier(&solved, design.tiers.len() - 1);

    assert_eq!(unshifted.len(), shifted.len());
    assert_eq!(unshifted_through.len(), shifted_through.len());
    // Same plane count as the unshifted arrangement, so this is exactly
    // `preform.planes_offset(0.25)` followed by the same facet planes --
    // the preform's own two horizontal planes (pushed last by
    // `PreformSpec::planes`) must have moved; every other plane must not.
    let preform_count = design.preform.planes().len();
    for i in 0..preform_count - 2 {
        assert_eq!(unshifted[i], shifted[i], "non-vertical preform plane {i}");
    }
    assert_ne!(unshifted[preform_count - 2].1, shifted[preform_count - 2].1);
    assert_ne!(unshifted[preform_count - 1].1, shifted[preform_count - 1].1);
    for i in preform_count..unshifted.len() {
        assert_eq!(unshifted[i], shifted[i], "schedule facet plane {i}");
    }
}

/// A cheater offset recorded on exactly one tier must rotate that tier's OWN
/// facet plane(s) about `+Y` and leave every other plane -- preform planes
/// AND every other tier's facet planes -- byte-identical, in both
/// `planes_from_solved` and `planes_through_tier` (the two production
/// arrangements the solid/facet map/manufacturability checks all read from).
/// Without this rotation, this offset would be persisted and printed but
/// completely ignored by the geometry.
#[test]
fn cheater_offset_rotates_only_its_own_tiers_planes() {
    let mut design = round_brilliant_design();
    let solved = design
        .solve()
        .expect("every tier is pinned via ScaleReference");
    let unrotated = design.planes_from_solved(&solved);
    let unrotated_through = design.planes_through_tier(&solved, design.tiers.len() - 1);

    // Tier 2 ("Crown Main") gets a real cheater offset; every other tier stays
    // untouched.
    design.cheater_offsets_deg.insert(2, 0.5);
    let rotated = design.planes_from_solved(&solved);
    let rotated_through = design.planes_through_tier(&solved, design.tiers.len() - 1);

    assert_eq!(unrotated.len(), rotated.len());
    assert_eq!(unrotated_through.len(), rotated_through.len());

    let schedule = design.to_asc_schedule_from_solved(&solved);
    let boundaries = crate::manufacturability::facet_plane_boundaries(&design, &schedule);
    let preform_len = design.preform.planes().len();
    let tier2_start = preform_len + boundaries[1];
    let tier2_end = preform_len + boundaries[2];
    assert!(
        tier2_end > tier2_start,
        "Crown Main must contribute at least one facet plane"
    );

    for i in 0..unrotated.len() {
        if (tier2_start..tier2_end).contains(&i) {
            assert_ne!(
                unrotated[i].0, rotated[i].0,
                "plane {i} (Crown Main's own facet) must have rotated"
            );
            // The offset only shifts azimuth: the plane's own distance from
            // the origin is unchanged.
            assert!((unrotated[i].1 - rotated[i].1).abs() < 1e-9);
        } else {
            assert_eq!(unrotated[i], rotated[i], "plane {i} must not have moved");
        }
    }
    for i in 0..unrotated_through.len() {
        assert_eq!(
            unrotated_through[i].1, rotated_through[i].1,
            "plane {i} offset must not have moved"
        );
        if (tier2_start..tier2_end).contains(&i) {
            assert_ne!(unrotated_through[i].0, rotated_through[i].0);
        } else {
            assert_eq!(unrotated_through[i].0, rotated_through[i].0);
        }
    }
}

/// `facet_plane_boundaries` deduplicates with the schedule's own gear index offset, as
/// the production plane builder does.
///
/// Tier A (45 degrees, no index) has the one plane `(0, cos, sin)`, which is azimuth 90 degrees.
/// Tier B (the same angle and mast, index 24 on a 96-tooth wheel) lies at azimuth 90 degrees
/// only at offset 0, where it duplicates A and is dropped (boundaries `[1, 1]`). At the
/// schedule's offset of 2.5 teeth it lies at 99.4 degrees and is a plane of its own
/// (boundaries `[1, 2]`). Deduplicating at reference angle 0 would count `[1, 1]`,
/// one plane fewer than the production builder keeps.
#[test]
fn facet_plane_boundaries_use_the_schedules_own_gear_index_offset() {
    let tier = |name: &str, indices: Vec<f64>| ConstraintTier {
        angle_deg: 45.0,
        name: name.to_string(),
        indices,
        constraint: MeetConstraint::ScaleReference(0.5),
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    };
    let mut design = Design::fresh(PreformSpec::block(2.0, 1.0, 2.0), 96, 4, 1.62);
    design.tiers.push(tier("A", Vec::new()));
    design.tiers.push(tier("B", vec![24.0]));
    design.meta.gear_index_offset = 2.5;
    let solved = design
        .solve()
        .expect("every tier is pinned via ScaleReference");
    let schedule = design.to_asc_schedule_from_solved(&solved);
    assert_eq!(schedule.gear_index_offset.to_bits(), 2.5_f64.to_bits());
    let boundaries = crate::manufacturability::facet_plane_boundaries(&design, &schedule);
    assert_eq!(StandardGemCuts::from_asc_schedule(&schedule).len(), 2);
    assert_eq!(boundaries, vec![1, 2]);
    assert_eq!(
        StandardGemCuts::asc_tier_plane_boundaries(&schedule, 0.0),
        vec![1, 1],
        "at reference angle 0 the second tier would be dropped as a duplicate"
    );
}

/// The rotated plane normals (what the solid, tracer and diagram read) and the
/// normals rebuilt from the `.asc` export with the offset baked into its
/// indices must agree including sign: a positive offset moves the facet toward
/// higher index numbers in both.
///
/// The offset is half an index-wheel tooth (`360 / 96 / 2` degrees) so the baked
/// index shift of `0.5` survives the export's 3-decimal rounding exactly.
#[test]
fn cheater_offset_rotation_matches_the_exported_index_shift() {
    let mut design = round_brilliant_design();
    let solved = design
        .solve()
        .expect("every tier is pinned via ScaleReference");
    let unshifted = design.planes_from_solved(&solved);
    design.cheater_offsets_deg.insert(2, 1.875);
    let via_rotation = design.planes_from_solved(&solved);

    let exported = design.to_asc_schedule_from_solved_with_cheater_offsets(&solved, &[]);
    let via_indices: Vec<(DVec3, f64)> = StandardGemCuts::from_asc_schedule(&exported)
        .into_iter()
        .map(GpuFacetPlane::to_halfspace_f64)
        .collect();

    let preform_len = design.preform.planes().len();
    assert_eq!(via_rotation.len() - preform_len, via_indices.len());
    let mut moved = 0usize;
    for (i, expected) in via_indices.iter().enumerate() {
        let (normal, offset) = via_rotation[preform_len + i];
        assert!(
            (normal - expected.0).length() < 1e-5,
            "facet plane {i}: rotated normal {normal:?} vs exported-index normal {:?}",
            expected.0
        );
        assert!((offset - expected.1).abs() < 1e-5, "facet plane {i} offset");
        if (normal - unshifted[preform_len + i].0).length() > 1e-3 {
            moved += 1;
        }
    }
    assert!(
        moved > 0,
        "the offset must actually move Crown Main's facets"
    );
}

/// The one export schedule (`to_asc_schedule_for_export_with`, used by the desktop, the
/// command line and the browser) bakes the cheater offsets into the indices like the save path
/// and the older `to_asc_schedule_for_export` do, and refuses a misaligned mast list.
#[test]
fn the_export_schedule_bakes_the_cheater_offsets_for_every_caller() {
    let mut design = round_brilliant_design();
    let solved = design
        .solve()
        .expect("every tier is pinned via ScaleReference");
    let plain = design.to_asc_schedule_from_solved(&solved);
    design.cheater_offsets_deg.insert(2, 1.875);
    let indices = |schedule: &pleochroma_formats::asc::AscSchedule| -> Vec<Vec<f64>> {
        schedule.tiers.iter().map(|t| t.indices.clone()).collect()
    };
    let baked = design.to_asc_schedule_from_solved_with_cheater_offsets(&solved, &[]);
    let exported = design.to_asc_schedule_for_export_with(&solved, &[]);
    assert_ne!(
        indices(&exported),
        indices(&plain),
        "the offset must move the exported indices"
    );
    assert_eq!(indices(&exported), indices(&baked));
    assert_eq!(
        indices(&exported),
        indices(&design.to_asc_schedule_for_export(&solved))
    );
    assert!(
        design
            .try_to_asc_schedule_for_export_with(&solved[1..], &[])
            .is_err()
    );
}

/// The baked index shift stays on the wheel: a facet at index 0 moved backwards is written at
/// the end of the wheel, not as a negative index, and one moved past the last tooth starts again.
#[test]
fn the_exported_index_shift_wraps_onto_the_wheel() {
    let mut design = round_brilliant_design();
    let solved = design
        .solve()
        .expect("every tier is pinned via ScaleReference");
    let gear = f64::from(design.meta.gear_teeth_abs());
    assert!(
        design.tiers[2].indices.contains(&0.0),
        "the test needs a facet at index 0"
    );
    for (offset_deg, expected) in [(-1.875, gear - 0.5), (1.875, 0.5)] {
        design.cheater_offsets_deg.insert(2, offset_deg);
        let exported = design.to_asc_schedule_from_solved_with_cheater_offsets(&solved, &[]);
        assert!(
            exported.tiers[2]
                .indices
                .iter()
                .all(|&index| (0.0..gear).contains(&index)),
            "{:?}",
            exported.tiers[2].indices
        );
        assert!(
            exported.tiers[2]
                .indices
                .iter()
                .any(|&index| (index - expected).abs() < 1e-9),
            "the facet at 0 moved to {expected}: {:?}",
            exported.tiers[2].indices
        );
    }
}

/// A facet that repeats an earlier tier's plane is exported with that plane's shift, as the
/// geometry rotates the one plane that is kept: the file holds the facet the model has.
#[test]
fn an_aliased_facet_is_exported_with_the_shift_of_the_plane_it_repeats() {
    // The tiers start with identical angle, depth and indices. They are aliases only
    // when the normals still coincide after their independent cheater turns.
    let text = "\
GemCad 5.0
g 96 0
y 8 y
I 1.54
H Twin
a 40 1.0 0 n First 12 24 36 48 60 72 84
a 40 1.0 0 n Second 12 24 36 48 60 72 84
a 0 0.5 n Table
";
    let schedule = pleochroma_formats::asc::parse_asc(text).expect("the fixture parses");
    // The first index of a tier line stands before the `n`, so the indices are 0, 12 ... 84.
    assert_eq!(
        schedule.tiers[0].indices,
        [0.0, 12.0, 24.0, 36.0, 48.0, 60.0, 72.0, 84.0]
    );
    let preform = PreformSpec::cylinder_for_schedule(&schedule, 3.0, 1.0, 3.0);
    let mut design = Design::from_asc_schedule(preform, &schedule);
    let solved = design.solve().expect("every tier is pinned");
    design.cheater_offsets_deg.insert(0, 1.875);
    design.cheater_offsets_deg.insert(1, 3.75);

    let distinct = design.to_asc_schedule_from_solved_with_cheater_offsets(&solved, &[]);
    assert!((distinct.tiers[0].indices[1] - 12.5).abs() < 1e-9);
    assert!((distinct.tiers[1].indices[1] - 13.0).abs() < 1e-9);
    // A thousandth of a tooth is visible at export precision but its angular
    // separation (0.00375 degrees) lies inside the plane deduplication threshold.
    design.cheater_offsets_deg.insert(1, 1.875 + 0.00375);
    let built = design.turned_asc_planes(&schedule);
    assert_eq!(built.provenance[0], built.provenance[1]);
    let exported = design.to_asc_schedule_from_solved_with_cheater_offsets(&solved, &[]);
    assert_eq!(
        exported.tiers[1].indices, exported.tiers[0].indices,
        "the second tier's facets are the first tier's rotated planes"
    );
    assert!(
        (exported.tiers[0].indices[1] - 12.5).abs() < 1e-9,
        "{:?}",
        exported.tiers[0].indices
    );
}

/// A cheater offset of exactly `0.0` (the default: no offset recorded, or one cleared back
/// to zero) must leave every plane unchanged.
#[test]
fn zero_cheater_offset_changes_nothing() {
    let mut design = round_brilliant_design();
    let solved = design
        .solve()
        .expect("every tier is pinned via ScaleReference");
    let before = design.planes_from_solved(&solved);
    design.cheater_offsets_deg.insert(2, 0.0);
    let after = design.planes_from_solved(&solved);
    assert_eq!(before, after);
}

/// `gear_index_offset` is NOT geometry-inert for a block
/// preform (see [`crate::edit::Edit::SetGearIndexOffset`]'s doc comment)
/// -- it rotates every solved facet plane's azimuth (see
/// `pleochroma::geometry::cuts::StandardGemCuts::index_to_azimuth`) while the
/// block's own fixed walls do not rotate with it, so the combined plane
/// arrangement genuinely changes, not just a relabeling of the same solid.
#[test]
fn gear_index_offset_changes_planes_from_solved_on_a_block_preform() {
    let mut design = round_brilliant_design();
    let solved = design
        .solve()
        .expect("every tier is pinned via ScaleReference");
    let unrotated = design.planes_from_solved(&solved);

    design.meta.gear_index_offset = 6.0;
    let rotated = design.planes_from_solved(&solved);

    assert_eq!(
        unrotated.len(),
        rotated.len(),
        "an index-offset change must not add or drop planes"
    );
    assert_ne!(
        unrotated, rotated,
        "gear_index_offset must rotate the facet planes on a block preform, \
         contrary to the old 'affects no geometry' doc"
    );
}

// --- meet_name_is_asc_safe ---

#[test]
fn meet_name_is_asc_safe_accepts_a_plain_alphanumeric_name() {
    assert!(meet_name_is_asc_safe("P1"));
    assert!(meet_name_is_asc_safe("Girdle"));
    assert!(meet_name_is_asc_safe("C1"));
}

#[test]
fn meet_name_is_asc_safe_rejects_whitespace_and_separators() {
    assert!(!meet_name_is_asc_safe("Crown Main"));
    assert!(!meet_name_is_asc_safe("P1,P2"));
    assert!(!meet_name_is_asc_safe("P1;P2"));
    assert!(!meet_name_is_asc_safe(""));
}

#[test]
fn meet_name_is_asc_safe_rejects_leading_or_trailing_punctuation() {
    // The mirrored-tier naming convention (`ConstraintTier::mirrored_to_other_block`)
    // is exactly the case this guards: `"Main'"` re-parses as `"Main"`.
    assert!(!meet_name_is_asc_safe("Main'"));
    assert!(!meet_name_is_asc_safe("'Main"));
}

// --- SolveMismatch (panic-to-error conversion) ---

/// `try_to_asc_schedule_from_solved` must return [`crate::design::SolveMismatch`]
/// instead of panicking on a misaligned `solved`, and
/// `to_asc_schedule_from_solved` must still panic on the exact same
/// input.
#[test]
fn try_to_asc_schedule_from_solved_reports_a_mismatch_instead_of_panicking() {
    let design = round_brilliant_design();
    let bogus_solved: Vec<SolvedTier> = Vec::new();
    let err = design
        .try_to_asc_schedule_from_solved(&bogus_solved)
        .expect_err("empty solved list must not align with 8 tiers");
    assert_eq!(err.expected_tiers, design.tiers.len());
    assert_eq!(err.got_tiers, 0);
}

#[test]
#[should_panic(expected = "to_asc_schedule_from_solved: `solved`")]
fn to_asc_schedule_from_solved_still_panics_on_a_mismatch() {
    let design = round_brilliant_design();
    let bogus_solved: Vec<SolvedTier> = Vec::new();
    let _ = design.to_asc_schedule_from_solved(&bogus_solved);
}

/// Same pair of checks for `planes_through_tier`/`try_planes_through_tier`.
#[test]
fn try_planes_through_tier_reports_a_mismatch_instead_of_panicking() {
    let design = round_brilliant_design();
    let bogus_solved: Vec<SolvedTier> = Vec::new();
    let err = design
        .try_planes_through_tier(&bogus_solved, 0)
        .expect_err("empty solved list must not align with 8 tiers");
    assert_eq!(err.expected_tiers, design.tiers.len());
    assert_eq!(err.got_tiers, 0);
}

#[test]
#[should_panic(expected = "planes_through_tier: `solved`")]
fn planes_through_tier_still_panics_on_a_mismatch() {
    let design = round_brilliant_design();
    let bogus_solved: Vec<SolvedTier> = Vec::new();
    let _ = design.planes_through_tier(&bogus_solved, 0);
}

fn concave_pair(design: &mut Design) {
    design.concave_tiers = vec![
        ConcaveTier {
            name: "Groove".to_string(),
            angle_deg: -62.0,
            indices: vec![3.0, 11.5, 19.0],
            instructions: "cut to depth".to_string(),
            tool: ConcaveTool::Cylinder,
            tool_azimuth_deg: 90.0,
            displacement: [0.0, 0.12, 0.05],
            diameter_ratio: 0.25,
            tool_angle_deg: None,
            motion: ToolMotion::Reciprocating,
        },
        ConcaveTier {
            name: "Pit".to_string(),
            angle_deg: 40.0,
            indices: vec![0.0],
            instructions: String::new(),
            tool: ConcaveTool::Cone,
            tool_azimuth_deg: 0.0,
            displacement: [0.0; 3],
            diameter_ratio: 0.5,
            tool_angle_deg: Some(60.0),
            motion: ToolMotion::Plunge,
        },
    ];
}

/// The carved measure reads the flat stone's metrics from the one measure that sizes the
/// tools; every figure equals measuring the flat stone on its own and carving it with the same tools.
#[test]
fn the_carved_measure_equals_the_flat_measure_carved_by_the_tools() {
    let mut design = round_brilliant_design();
    concave_pair(&mut design);
    let solved = design.solve().expect("solves");
    let measured = design
        .measure_from_solved_geom(&solved)
        .expect("the tiers resolve");
    let (planes, tools, _) = design
        .geometry_from_solved(&solved)
        .expect("the tiers resolve");
    assert!(!tools.is_empty(), "the design has tools to carve with");
    let expected = Design::carved_metrics(measure_solid(&planes), &planes, &tools);
    assert!(expected.is_some(), "the carved stone closes");
    assert_eq!(
        measured.map(|m| (m.volume.to_bits(), m.width_axis.to_bits())),
        expected.map(|m| (m.volume.to_bits(), m.width_axis.to_bits()))
    );
}

/// The carved measure walks the plane arrangement of the flat stone once for its metrics
/// and the tools' `W`, not twice: it makes fewer arrangement walks than the two-step path (the
/// tools from `geometry_from_solved`, then a second measure of the flat stone).
#[test]
fn the_carved_measure_walks_the_flat_stone_once() {
    let mut design = round_brilliant_design();
    concave_pair(&mut design);
    let solved = design.solve().expect("solves");

    let before = pleochroma::geometry::stone_metrics::arrangement_walk_count();
    let measured = design
        .measure_from_solved_geom(&solved)
        .expect("the tiers resolve");
    let one_measure = pleochroma::geometry::stone_metrics::arrangement_walk_count() - before;
    assert!(measured.is_some(), "the carved stone closes");

    let before = pleochroma::geometry::stone_metrics::arrangement_walk_count();
    let (planes, tools, _) = design
        .geometry_from_solved(&solved)
        .expect("the tiers resolve");
    let _ = Design::carved_metrics(measure_solid(&planes), &planes, &tools);
    let two_measures = pleochroma::geometry::stone_metrics::arrangement_walk_count() - before;

    assert!(one_measure > 0, "the counter sees the walks");
    assert!(
        one_measure < two_measures,
        "{one_measure} walks against {two_measures} for the two-measure path"
    );
}

#[test]
fn asc_export_omits_concave_tiers_and_appends_two_footnotes_per_tier() {
    let planar = round_brilliant_design();
    let mut design = round_brilliant_design();
    design.meta.footnotes = vec!["my own note".to_string()];
    concave_pair(&mut design);
    let solved = design.solve().expect("solves");
    let schedule = design.to_asc_schedule_for_export(&solved);

    assert_eq!(schedule.tiers.len(), planar.tiers.len());
    // Pavilion-side tier first (cutting order), then the crown-side one.
    assert_eq!(
        schedule.footnotes,
        vec![
            "my own note".to_string(),
            "Groove  -62.00  3 11.50 19  cut to depth  [concave tier]".to_string(),
            "CYL  +90.00 deg  X = 0.000, Y = 0.120, Z = 0.050  D/W = 0.250, reciprocating  \
             [concave tier]"
                .to_string(),
            "Pit  40.00  0  [concave tier]".to_string(),
            "CON  0.00 deg  X = 0.000, Y = 0.000, Z = 0.000  D/W = 0.500, angle = 60.00 deg, \
             plunge  [concave tier]"
                .to_string(),
        ]
    );
    // Every generated line is ASCII (GemCad reads an `.asc` as single-byte text) and
    // ends in the marker the load recognises them by; the user's own note has neither.
    for line in &schedule.footnotes[1..] {
        assert!(line.is_ascii(), "{line:?}");
        assert!(
            line.ends_with(crate::design::CONCAVE_FOOTNOTE_MARKER),
            "{line:?}"
        );
    }
    // The writer accepts every line, and the plain schedule is untouched.
    pleochroma_formats::asc::to_asc_string(&schedule).expect("every footnote is one line");
    assert_eq!(
        design.to_asc_schedule_from_solved(&solved).footnotes,
        vec!["my own note".to_string()]
    );
    assert_eq!(
        planar.export_warnings(),
        [] as [crate::manufacturability::ManufacturabilityWarning; 0]
    );
    assert_eq!(
        design.export_warnings(),
        vec![
            crate::manufacturability::ManufacturabilityWarning::ConcaveTiersOmittedFromExport {
                count: 2
            }
        ]
    );
}

/// A caller that holds a concave tier only as stored text gets the very lines the design's
/// export writes, from the same functions, and a degree sign typed into the instructions is
/// written as `deg` like the tool line's, so the whole line stays ASCII.
#[test]
fn the_footnote_builders_give_the_lines_the_design_export_writes() {
    let mut design = round_brilliant_design();
    concave_pair(&mut design);
    design.concave_tiers[0].instructions = "tilt 45°".to_string();
    let solved = design.solve().expect("solves");
    let schedule = design.to_asc_schedule_for_export(&solved);

    let [groove_facet, groove_tool, pit_facet, pit_tool] = schedule.footnotes.as_slice() else {
        panic!("two footnotes per tier: {:?}", schedule.footnotes);
    };
    assert_eq!(
        groove_facet,
        "Groove  -62.00  3 11.50 19  tilt 45 deg  [concave tier]"
    );
    assert_eq!(
        *groove_facet,
        crate::design::concave_facet_footnote("Groove", "-62.00", "3 11.50 19", "tilt 45°")
    );
    assert_eq!(
        *groove_tool,
        crate::design::concave_tool_footnote(
            "CYL  +90.00°  X = 0.000, Y = 0.120, Z = 0.050  D/W = 0.250, reciprocating"
        )
    );
    // An empty instruction leaves no trailing spaces before the marker.
    assert_eq!(
        *pit_facet,
        crate::design::concave_facet_footnote("Pit", "40.00", "0", "")
    );
    assert_eq!(
        *pit_tool,
        crate::design::concave_tool_footnote(
            "CON  0.00°  X = 0.000, Y = 0.000, Z = 0.000  D/W = 0.500, angle = 60.00°, plunge"
        )
    );
    assert!(schedule.footnotes.iter().all(|line| line.is_ascii()));
}

/// A generated footnote is ASCII whatever the tier's name or instruction holds.
#[test]
fn a_generated_footnote_has_no_non_ascii_character() {
    let line = super::concave_facet_footnote(
        "Rinne\u{e9} \u{b0}",
        "-62.00",
        "3 11.50",
        "Cut \u{2013} deep",
    );
    assert!(line.is_ascii(), "{line}");
    assert!(line.contains(" deg"), "{line}");
    assert!(line.ends_with(super::CONCAVE_FOOTNOTE_MARKER), "{line}");
}

#[test]
fn asc_export_then_import_then_export_does_not_duplicate_concave_footnotes() {
    let mut design = round_brilliant_design();
    design.meta.footnotes = vec!["my own note".to_string()];
    concave_pair(&mut design);
    let solved = design.solve().expect("solves");
    let first = design.to_asc_schedule_for_export(&solved);
    let text = pleochroma_formats::asc::to_asc_string(&first).expect("writes");

    let parsed = pleochroma_formats::asc::parse_asc(&text).expect("parses");
    let mut reimported = Design::from_asc_schedule(PreformSpec::block(2.0, 1.0, 2.0), &parsed);
    assert_eq!(
        reimported.meta.footnotes, first.footnotes,
        "footnotes import"
    );
    // Re-importing leaves them as footnotes only; the author re-adds the tiers.
    concave_pair(&mut reimported);
    let solved = reimported.solve().expect("solves");
    let second = reimported.to_asc_schedule_for_export(&solved);
    assert_eq!(second.footnotes, first.footnotes);
    // The design's own footnote list was never mutated by the strip.
    assert_eq!(reimported.meta.footnotes, first.footnotes);
}

mod concave_footnotes;
mod refractive;

/// The `.asc` export of a picked tier says what a named meet says and nothing more: the `G`
/// text names the corner's tiers, and every mast and note equals the export of the same design
/// without the pick.
#[test]
fn asc_export_of_a_picked_tier_is_the_named_meet() {
    let (design, solved) = brilliant_with_a_picked_lower_girdle();
    let schedule = design.to_asc_schedule_from_solved(&solved);
    assert_eq!(schedule.tiers[6].notes, "Meet Girdle, Pavilion Main");

    let mut unpicked = design;
    unpicked.tier_meet_picks.clear();
    let plain = unpicked.to_asc_schedule_from_solved(&solved);
    assert_eq!(schedule.tiers.len(), plain.tiers.len());
    for (picked, other) in schedule.tiers.iter().zip(&plain.tiers) {
        assert_eq!(picked.mast, other.mast);
        assert_eq!(picked.notes, other.notes);
        assert_eq!(picked.indices, other.indices);
    }
}
