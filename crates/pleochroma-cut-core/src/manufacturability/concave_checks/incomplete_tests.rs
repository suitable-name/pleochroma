//! Checked reconstruction failures in the concave-tool probes and cache.

use super::*;
use crate::manufacturability::DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2;
use glam::Vec3;

const REFUSAL: SolidIncompleteReason = SolidIncompleteReason::ResourceLimit;

fn cube() -> [Plane; 6] {
    [
        DVec3::X,
        DVec3::NEG_X,
        DVec3::Y,
        DVec3::NEG_Y,
        DVec3::Z,
        DVec3::NEG_Z,
    ]
    .map(|normal| (normal, 1.0))
}

fn refuse_probe(_: &[Plane]) -> SolidStatus {
    SolidStatus::Incomplete { reason: REFUSAL }
}

#[test]
fn an_incomplete_tool_contact_is_not_a_miss() {
    let planes = cube();
    let ball = ToolPrimitive::ball(Vec3::Z, 0.3);
    let warnings = |probe: fn(&[Plane]) -> SolidStatus| {
        concave_tool_warnings_with_flat(
            &planes,
            0,
            &[ball],
            &[(0, 0)],
            DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2,
            None,
            Solids {
                probe,
                stopped: &|| false,
            },
        )
    };
    assert_eq!(
        warnings(build_solid_mesh)
            .expect("a completed contact check")
            .len(),
        0
    );
    assert_eq!(
        warnings_or_incomplete(warnings(refuse_probe)),
        [ManufacturabilityWarning::GeometryIncomplete { reason: REFUSAL }],
    );
}

#[test]
fn an_incomplete_overlap_is_not_a_completed_check() {
    let planes = cube();
    let ball = ToolPrimitive::ball(Vec3::Z, 0.3);
    let warnings = |probe: fn(&[Plane]) -> SolidStatus| {
        concave_tool_warnings_with_flat(
            &planes,
            0,
            &[ball, ball],
            &[(0, 0), (0, 1)],
            DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2,
            None,
            Solids {
                probe,
                stopped: &|| false,
            },
        )
    };
    assert_eq!(
        warnings(build_solid_mesh).expect("the two contacts overlap"),
        [ManufacturabilityWarning::ToolsOverlap { a: 0, b: 1 }],
    );
    assert_eq!(warnings(refuse_probe), Err(CheckEnd::Incomplete(REFUSAL)));
}

#[test]
fn an_incomplete_mesh_cannot_be_interpreted_as_empty() {
    assert!(matches!(completed_mesh(refuse_probe(&[])), Err(REFUSAL)));
    assert!(matches!(
        completed_mesh(SolidStatus::Degenerate {
            vertex_count: 0,
            volume: Some(0.0),
        }),
        Ok(None)
    ));
    assert!(matches!(
        completed_mesh(build_solid_mesh(&cube())),
        Ok(Some(_))
    ));
}

/// When the carved stone is unbounded or degenerate, the hull-vertex check reads the flat
/// stone's own corners that survive the tool (no other warning reports such a carve, so it cannot
/// stay silent); reporting every removed extreme corner would be a false positive.
#[test]
fn a_degenerate_carve_judges_the_hull_vertex_by_the_surviving_flat_corners() {
    let (lo, hi) = (DVec3::splat(-1.0), DVec3::splat(1.0));
    let eps = 1e-9;
    let vertices: Vec<DVec3> = (0..8)
        .map(|i| {
            DVec3::new(
                if i & 1 == 0 { -1.0 } else { 1.0 },
                if i & 2 == 0 { -1.0 } else { 1.0 },
                if i & 4 == 0 { -1.0 } else { 1.0 },
            )
        })
        .collect();
    // A tool region that holds only the corner (1, 1, 1): x + y + z > 2.5 is outside it, so the
    // polytope is the half-space x + y + z >= 2.5 written as planes (n.v - m < -eps inside).
    let corner_cut: Vec<Plane> = vec![(-DVec3::ONE, -2.5)];
    let lost = flat_extremes_lost(&vertices, &corner_cut, (lo, hi), eps);
    assert_eq!(
        lost,
        [[false, false]; 3],
        "other corners still stand on every extreme"
    );
    assert!(!sets_extent(DVec3::ONE, (lo, hi), eps, lost));
    // A tool that holds every corner leaves no extreme standing.
    let everything: Vec<Plane> = vec![(DVec3::X, 10.0)];
    let lost = flat_extremes_lost(&vertices, &everything, (lo, hi), eps);
    assert_eq!(lost, [[true, true]; 3]);
    assert!(sets_extent(DVec3::ONE, (lo, hi), eps, lost));
    // With a carved mesh the mesh decides, as before.
    assert!(sets_extent(DVec3::ONE, (lo, hi), eps, [[true, true]; 3]));
    assert!(!sets_extent(DVec3::ONE, (lo, hi), eps, [[false, false]; 3]));
}

/// N16 through `concave_tool_warnings_with_flat`: a cube (half-width 1), a ball of radius 5 at
/// its centre that swallows it, and a small ball at one corner.
///
/// The carve is certainly not a closed solid: every face of the cube lies inside the big ball's
/// polytope (its planes stand at least 4.8 from the centre, the cube's corners at 1.74), so
/// `concave::build` drops every flat piece, and the big ball's own faces, all outside the cube,
/// clip away against the cube's planes. No ring is collected, the volume is 0, `finish` answers
/// `Degenerate` and `carved_mesh` gives `Ok(None)`.
///
/// Then the loop over the tools is reached for both balls (each removes volume from flat
/// facets). The big ball removes every corner, so none stands on an extreme afterwards and it
/// gets the hull-vertex warning. The small ball removes one corner only; the other seven still
/// stand on every extreme, so it gets none (judging the extremes alone would report it).
#[test]
fn a_tool_beside_a_swallowing_tool_does_not_remove_a_hull_vertex_when_the_carve_is_open() {
    let planes = cube();
    let swallow = ToolPrimitive::ball(Vec3::ZERO, 5.0);
    let small = ToolPrimitive::ball(Vec3::ONE, 0.3);
    let tools = [swallow, small];
    let flat = FlatStone::of(&planes);
    assert!(
        matches!(
            carved_mesh(&planes, &tools, &[false, false], &flat.status),
            Ok(None)
        ),
        "the swallowed stone has no carved mesh"
    );
    let warnings = concave_tool_warnings_with_flat(
        &planes,
        0,
        &tools,
        &[(0, 0), (0, 1)],
        DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2,
        None,
        Solids {
            probe: build_solid_mesh,
            stopped: &|| false,
        },
    )
    .expect("the checks complete");
    assert!(
        warnings.contains(&ManufacturabilityWarning::ToolRemovesHullVertex {
            tier: 0,
            placement: 0
        }),
        "the swallowing ball removes every corner: {warnings:?}"
    );
    assert!(
        !warnings.contains(&ManufacturabilityWarning::ToolRemovesHullVertex {
            tier: 0,
            placement: 1
        }),
        "the small ball leaves seven corners standing: {warnings:?}"
    );
}

#[test]
fn incomplete_checks_are_retried_and_completed_checks_are_reused() {
    let cache = ConcaveWarningsCache::default();
    let key = ConcaveWarningsKey::new(&cube(), 0, &[], &[], DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2);
    let refused = CheckEnd::Incomplete(REFUSAL);
    assert_eq!(
        check_and_cache_concave_warnings(&cache, key.clone(), || Err(refused)),
        Err(refused),
    );
    assert!(cache.lock().unwrap().is_empty());
    // A stopped check is not filed either.
    assert_eq!(
        check_and_cache_concave_warnings(&cache, key.clone(), || Err(CheckEnd::Stopped)),
        Err(CheckEnd::Stopped),
    );
    assert!(cache.lock().unwrap().is_empty());
    let complete = vec![ManufacturabilityWarning::ToolMissesStone {
        tier: 0,
        placement: 0,
    }];
    assert_eq!(
        check_and_cache_concave_warnings(&cache, key.clone(), || Ok(complete.clone())),
        Ok(complete.clone()),
    );
    assert_eq!(
        check_and_cache_concave_warnings(&cache, key, || Err(refused)),
        Ok(complete),
    );
}

#[test]
fn a_supplied_incomplete_flat_mesh_takes_precedence_over_a_cached_result() {
    let design = Design::concave_fixture();
    let solved = design.solve().expect("the fixture solves");
    let threshold = DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2;
    let complete = check_concave_tools_with_flat(&design, &solved, threshold, None, &|| false)
        .expect("the fixture's checks complete");
    let flat = FlatStone {
        status: SolidStatus::Incomplete { reason: REFUSAL },
        measured: None,
    };
    assert_eq!(
        check_concave_tools_with_flat(&design, &solved, threshold, Some(flat), &|| false),
        Err(CheckEnd::Incomplete(REFUSAL)),
    );
    assert_eq!(
        check_concave_tools_with_flat(&design, &solved, threshold, None, &|| false),
        Ok(complete)
    );
}
