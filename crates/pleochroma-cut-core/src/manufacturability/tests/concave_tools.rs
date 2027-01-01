//! Tests of the tool-related manufacturability warnings and the concave check.

use super::*;

#[test]
fn two_balls_at_the_same_spot_overlap_and_a_planar_design_stays_silent() {
    use pleochroma::geometry::tool::ToolPrimitive;
    // On the +z facet, so each ball is an ordinary cut (a ball at the centre would sit wholly
    // inside the stone, which is its own warning).
    let ball = ToolPrimitive::ball(glam::Vec3::new(0.0, 0.0, 1.0), 0.3);
    let warnings = concave_tool_warnings(
        &unit_cube_planes(),
        0,
        &[ball, ball],
        &[(0, 0), (0, 1)],
        DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2,
    );
    assert_eq!(
        warnings,
        vec![ManufacturabilityWarning::ToolsOverlap { a: 0, b: 1 }]
    );

    let mut design = Design::fresh(PreformSpec::block(1.0, 1.0, 2.0), 96, 4, 1.62);
    design
        .tiers
        .push(tier("T", 0.0, MeetConstraint::ScaleReference(0.3), &[]));
    let solved = solved(&design);
    assert_eq!(
        check_concave_tools(&design, &solved, DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2),
        [] as [ManufacturabilityWarning; 0]
    );
}

/// The cached concave warnings equal a fresh computation, on a repeat call and after the
/// geometry changed (a stale hit would return the old stone's answer).
#[test]
fn concave_tool_warnings_cache_never_changes_the_result() {
    let uncached = |design: &Design| {
        let solved = solved(design);
        let (planes, tools, placements) = design
            .geometry_from_solved(&solved)
            .expect("the fixture resolves");
        concave_tool_warnings(
            &planes,
            design.preform.planes().len(),
            &tools,
            &placements,
            DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2,
        )
    };
    let cached = |design: &Design| {
        check_concave_tools(
            design,
            &solved(design),
            DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2,
        )
    };
    let design = Design::concave_fixture();
    let fresh = uncached(&design);
    assert_eq!(cached(&design), fresh, "first call fills the cache");
    assert_eq!(cached(&design), fresh, "second call reads it");

    let mut wider = design.clone();
    wider.concave_tiers[0].diameter_ratio = 0.9;
    assert_eq!(cached(&wider), uncached(&wider), "a changed tool is a miss");
    assert_eq!(cached(&design), fresh, "and the first stone still answers");
}
/// `|x|, |y|, |z| <= 1`, in the order x, -x, y, -y, z, -z.
fn unit_cube_planes() -> Vec<(glam::DVec3, f64)> {
    use glam::DVec3;
    vec![
        (DVec3::X, 1.0),
        (DVec3::NEG_X, 1.0),
        (DVec3::Y, 1.0),
        (DVec3::NEG_Y, 1.0),
        (DVec3::Z, 1.0),
        (DVec3::NEG_Z, 1.0),
    ]
}

/// A tangent ball cannot overlap either of two genuine nearby dimples in the stone.
/// Scaling a plane does not change the result, and tool ids retain their input positions.
#[test]
fn tangent_balls_do_not_create_false_overlaps() {
    use pleochroma::geometry::tool::ToolPrimitive;
    let mut planes = unit_cube_planes();
    planes[0] = (2.0 * glam::DVec3::X, 2.0);
    let ball = |x| ToolPrimitive::ball(glam::Vec3::new(x, 0.0, 0.0), 0.5);
    assert_eq!(
        concave_tool_warnings(
            &planes,
            0,
            &[ball(1.5), ball(1.45), ball(1.45)],
            &[(7, 3), (7, 4), (7, 5)],
            DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2,
        ),
        vec![
            ManufacturabilityWarning::ToolMissesStone {
                tier: 7,
                placement: 3
            },
            ManufacturabilityWarning::ToolsOverlap { a: 1, b: 2 },
        ]
    );
}

/// Dyadic Pythagorean triples give exact tangencies to an edge (3,4,5)
/// and a corner (1,2,2,3). The corner is closest midway through the stroke.
#[test]
fn edge_and_corner_grazes_are_misses_but_nearby_cuts_are_not() {
    use glam::Vec3;
    use pleochroma::geometry::tool::{ToolPrimitive, ToolSweep};

    let edge = |radius| ToolPrimitive::ball(Vec3::new(1.375, 1.5, 0.0), radius);
    let corner = |radius| {
        ToolPrimitive::ball(Vec3::new(1.125, 1.25, 1.25), radius).with_sweep(
            ToolSweep::AcrossAxis,
            0.125,
            Vec3::new(2.0, -1.0, 0.0).normalize(),
        )
    };
    let end = |radius| {
        ToolPrimitive::ball(Vec3::new(1.375, 0.0, 1.75), radius).with_sweep(
            ToolSweep::AlongAxis,
            0.25,
            Vec3::ZERO,
        )
    };
    for (tangent, cutting) in [
        (edge(0.625), edge(0.675)),
        (corner(0.375), corner(0.425)),
        (end(0.625), end(0.675)),
    ] {
        for tool in [&tangent, &cutting] {
            tool.validate().expect("a valid ball and stroke");
        }
        let warnings = |tool| {
            concave_tool_warnings(
                &unit_cube_planes(),
                0,
                &[tool],
                &[(2, 1)],
                DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2,
            )
        };
        let planes = unit_cube_planes();
        assert!(super::super::tool_cull::ball_misses(&tangent, &planes));
        assert!(!super::super::tool_cull::ball_misses(&cutting, &planes));
        let miss = ManufacturabilityWarning::ToolMissesStone {
            tier: 2,
            placement: 1,
        };
        assert_eq!(warnings(tangent), std::slice::from_ref(&miss));
        assert!(!warnings(cutting).contains(&miss));
    }
}

/// A tool that only grazes the stone removes nothing: it is reported as missing, and the
/// text says it lies outside the stone or only grazes it.
#[test]
fn a_tool_that_only_grazes_the_stone_warns_tool_misses_stone() {
    use pleochroma::geometry::tool::ToolPrimitive;
    let tools = [ToolPrimitive::ball(glam::Vec3::new(1.5, 0.0, 0.0), 0.5)];
    let warnings = concave_tool_warnings(
        &unit_cube_planes(),
        0,
        &tools,
        &[(0, 0)],
        DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2,
    );
    assert_eq!(
        warnings,
        vec![ManufacturabilityWarning::ToolMissesStone {
            tier: 0,
            placement: 0
        }]
    );
    assert!(warnings[0].to_string().contains("only grazes it"));
}

#[test]
fn a_tool_entirely_outside_the_stone_warns_tool_misses_stone() {
    use pleochroma::geometry::tool::ToolPrimitive;
    let tools = [ToolPrimitive::ball(glam::Vec3::new(5.0, 0.0, 0.0), 0.5)];
    let warnings = concave_tool_warnings(
        &unit_cube_planes(),
        0,
        &tools,
        &[(0, 0)],
        DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2,
    );
    assert_eq!(
        warnings,
        vec![ManufacturabilityWarning::ToolMissesStone {
            tier: 0,
            placement: 0
        }]
    );
    assert!(warnings[0].to_string().contains("lies outside it"));
    assert_eq!(warnings[0].concave_tier(), Some(0));
}

#[test]
fn a_through_cylinder_on_the_girdle_warns_breaks_through() {
    use pleochroma::geometry::tool::ToolPrimitive;
    // A cylinder along z, well past both z walls, with no stroke: a plain hole.
    let hole = ToolPrimitive::cylinder(glam::Vec3::ZERO, glam::Vec3::Z, 0.3, 2.0);
    let warnings = concave_tool_warnings(
        &unit_cube_planes(),
        0,
        &[hole],
        &[(2, 3)],
        DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2,
    );
    // Facet 4 is the +z wall, the lowest-numbered of the opposite pair.
    assert_eq!(
        warnings,
        vec![ManufacturabilityWarning::ToolBreaksThrough {
            tier: 2,
            placement: 3,
            facet: 4
        }]
    );
    assert_eq!(warnings[0].facet_plane_index(), Some(4));

    // The same cylinder reciprocating along its own axis leaves through those
    // walls by design, so it is not a break-through.
    let groove = hole.with_sweep(
        pleochroma::geometry::tool::ToolSweep::AlongAxis,
        1.0,
        glam::Vec3::ZERO,
    );
    assert_eq!(
        concave_tool_warnings(
            &unit_cube_planes(),
            0,
            &[groove],
            &[(0, 0)],
            DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2,
        ),
        [] as [ManufacturabilityWarning; 0]
    );
}

/// A cube corner is a vertex on every extreme, but the other corners and the faces still set the
/// cube's extents, so a tool on one corner removes the meet and leaves the stone as large.
#[test]
fn a_ball_on_a_corner_removes_the_meet_but_not_the_extent() {
    use pleochroma::geometry::tool::ToolPrimitive;
    let ball = ToolPrimitive::ball(glam::Vec3::new(1.0, 1.0, 1.0), 0.5);
    let warnings = concave_tool_warnings(
        &unit_cube_planes(),
        0,
        &[ball],
        &[(0, 0)],
        DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2,
    );
    let meets = warnings
        .iter()
        .filter(|w| matches!(w, ManufacturabilityWarning::ToolRemovesMeet { .. }))
        .count();
    assert_eq!(meets, 1, "{warnings:?}");
    assert!(
        !warnings
            .iter()
            .any(|w| matches!(w, ManufacturabilityWarning::ToolRemovesHullVertex { .. })),
        "the cube keeps its extents of 1 through the other corners: {warnings:?}"
    );
}

/// A square pyramid with its apex at `(0, 1, 0)` and its base at `y = -1`, half-width 1.
fn square_pyramid_planes() -> Vec<(glam::DVec3, f64)> {
    use glam::DVec3;
    let s = 5.0_f64.sqrt();
    vec![
        (DVec3::new(2.0, 1.0, 0.0) / s, 1.0 / s),
        (DVec3::new(-2.0, 1.0, 0.0) / s, 1.0 / s),
        (DVec3::new(0.0, 1.0, 2.0) / s, 1.0 / s),
        (DVec3::new(0.0, 1.0, -2.0) / s, 1.0 / s),
        (DVec3::NEG_Y, 1.0),
    ]
}

/// The apex alone sets the pyramid's height, so a tool that takes it makes the stone lower.
#[test]
fn a_ball_on_the_only_vertex_of_an_extent_removes_the_hull_vertex() {
    use pleochroma::geometry::tool::ToolPrimitive;
    let ball = ToolPrimitive::ball(glam::Vec3::new(0.0, 1.0, 0.0), 0.3);
    let warnings = concave_tool_warnings(
        &square_pyramid_planes(),
        0,
        &[ball],
        &[(0, 0)],
        DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2,
    );
    assert!(
        warnings.contains(&ManufacturabilityWarning::ToolRemovesHullVertex {
            tier: 0,
            placement: 0
        }),
        "{warnings:?}"
    );
}

/// A tool that removes volume but reaches neither a flat facet nor another tool is a void; one
/// that opens into another tool's cavity is reached through that tool.
#[test]
fn a_tool_that_opens_into_another_tool_is_not_enclosed() {
    use pleochroma::geometry::tool::ToolPrimitive;
    let inner = ToolPrimitive::ball(glam::Vec3::new(0.0, 0.0, 0.3), 0.2);
    let outer = ToolPrimitive::ball(glam::Vec3::new(0.0, 0.0, 0.8), 0.4);
    let alone = concave_tool_warnings(
        &unit_cube_planes(),
        0,
        &[inner],
        &[(0, 0)],
        DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2,
    );
    assert_eq!(
        alone,
        vec![ManufacturabilityWarning::ToolEnclosed {
            tier: 0,
            placement: 0
        }]
    );
    let together = concave_tool_warnings(
        &unit_cube_planes(),
        0,
        &[outer, inner],
        &[(0, 0), (0, 1)],
        DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2,
    );
    assert!(
        !together
            .iter()
            .any(|w| matches!(w, ManufacturabilityWarning::ToolEnclosed { .. })),
        "{together:?}"
    );
    assert!(
        together.contains(&ManufacturabilityWarning::ToolsOverlap { a: 0, b: 1 }),
        "{together:?}"
    );
}

/// The flat entry point is checks 1 to 5 alone: a design with concave tiers gives the same
/// warnings as the full entry point less the concave ones.
#[test]
fn the_flat_entry_point_leaves_out_exactly_the_concave_warnings() {
    let design = Design::concave_fixture();
    let solved = solved(&design);
    let planes = design.planes_from_solved(&solved);
    let SolidStatus::Closed(mesh) = pleochroma::geometry::stone_metrics::build_solid_mesh(&planes)
    else {
        panic!("the fixture closes");
    };
    let metrics = pleochroma::geometry::stone_metrics::measure_solid(&planes);
    let flat = check_manufacturability_flat_with_geometry(
        &design,
        &solved,
        Some(&mesh),
        metrics.as_ref(),
        DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2,
    );
    let mut full = check_manufacturability_with_geometry(
        &design,
        &solved,
        Some(&mesh),
        metrics.as_ref(),
        DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2,
    );
    let concave = check_concave_tools(&design, &solved, DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2);
    assert_eq!(full.split_off(full.len() - concave.len()), concave);
    assert_eq!(full, flat);
}

/// Three dimples on the concave fixture's stone: two at one place, which cut into each other,
/// and one on the far side.
fn three_dimples_two_touching() -> Design {
    let mut design = Design::concave_fixture();
    let dimple = design.concave_tiers[1].clone();
    let placed = |name: &str, index: f64, diameter_ratio: f64| {
        let mut tier = dimple.clone();
        name.clone_into(&mut tier.name);
        tier.indices = vec![index];
        tier.diameter_ratio = diameter_ratio;
        tier
    };
    design.concave_tiers = vec![
        placed("A", 0.0, 0.1),
        placed("B", 0.0, 0.12),
        placed("C", 8.0, 0.1),
    ];
    design.ensure_concave_tier_ids();
    design
}

/// Every question of a stoppable check ends it, and a check that nobody stops answers like the
/// plain one.
#[test]
fn the_tool_check_asks_before_every_solid() {
    let design = three_dimples_two_touching();
    let masts = solved(&design);
    let asked = std::cell::Cell::new(0_usize);
    // Each key is new to the shared cache: the threshold moves by one bit, the warnings do not.
    let fraction = |n: u64| f64::from_bits(DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2.to_bits() + n);
    let run = |design: &Design, solved: Option<&[SolvedTier]>, n: u64, stop_at: usize| {
        asked.set(0);
        check_manufacturability_until(design, solved, fraction(n), &|| {
            asked.set(asked.get() + 1);
            asked.get() == stop_at
        })
    };

    let full = run(&design, Some(&masts), 1, 0).expect("nothing stops it");
    // The flat checks, the carved stone, one pair and three tools.
    assert_eq!(asked.get(), 6);
    assert_eq!(
        full,
        check_manufacturability_available(&design, Some(&masts), fraction(1))
    );
    for stop_at in 1..=6 {
        let key = 1 + stop_at as u64;
        assert_eq!(run(&design, Some(&masts), key, stop_at), None, "{stop_at}");
        // The stopped check left nothing in the cache: the same key is worked out in full.
        assert_eq!(run(&design, Some(&masts), key, 0), Some(full.clone()));
        assert_eq!(asked.get(), 6, "{stop_at}");
    }

    let mut planar = design.clone();
    planar.concave_tiers.clear();
    let planar_masts = solved(&planar);
    assert!(run(&planar, Some(&planar_masts), 20, 0).is_some());
    assert_eq!(asked.get(), 1);
    assert!(run(&design, None, 21, 0).is_some());
    assert_eq!(asked.get(), 0);
}

/// `check_manufacturability` arranges the flat stone once and hands it to the concave check: its
/// warnings are the flat checks' followed by the concave check's own, which arranges the stone
/// again for itself (`concave_tool_warnings` is not cached).
#[test]
fn check_manufacturability_shares_the_flat_stone_with_the_concave_check() {
    let base = Design::concave_fixture();
    let mut wider = base.clone();
    wider.concave_tiers[0].diameter_ratio = 0.9;
    for design in [base, wider] {
        let solved = solved(&design);
        let planes = design.planes_from_solved(&solved);
        let SolidStatus::Closed(mesh) =
            pleochroma::geometry::stone_metrics::build_solid_mesh(&planes)
        else {
            panic!("the fixture closes");
        };
        let metrics = pleochroma::geometry::stone_metrics::measure_solid(&planes);
        let mut expected = check_manufacturability_flat_with_geometry(
            &design,
            &solved,
            Some(&mesh),
            metrics.as_ref(),
            DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2,
        );
        let (flat_planes, tools, placements) = design
            .geometry_from_solved(&solved)
            .expect("the fixture resolves");
        expected.extend(concave_tool_warnings(
            &flat_planes,
            design.preform.planes().len(),
            &tools,
            &placements,
            DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2,
        ));
        assert_eq!(
            check_manufacturability(&design, &solved, DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2),
            expected
        );
    }
}
