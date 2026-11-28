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
