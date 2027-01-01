//! The measuring rule: library designs, hand-made plane sets and concave tools.

use super::*;
use crate::{design::ConstraintTier, preform::PreformSpec};
use glam::Vec3;
use pleochroma::geometry::{
    meet_solver::MeetConstraint, stone_metrics::measure_solid_with_vertices,
};
use pleochroma_formats::asc::parse_asc;
use pleochroma_vault::test_designs::{self, TestDesign};

#[test]
fn a_library_design_measures_with_extents_and_a_hull() {
    let Some(text) = test_designs::asc(TestDesign::Octahedron) else {
        return;
    };
    let schedule = parse_asc(&text).expect("the design parses");
    let preform = PreformSpec::cylinder_for_schedule(&schedule, 3.0, 1.0, 3.0);
    let design = Design::from_asc_schedule(preform, &schedule);
    let measuring = measuring_planes(&design).expect("the design solves");
    assert!(
        measuring.concave_error.is_none(),
        "a planar design has no concave tiers to resolve"
    );
    let measured = measure_planes(
        SolidExtentsSource::DesignFile,
        measuring.preform_plane_count,
        &measuring.planes,
        &measuring.tools,
    )
    .expect("the measurement finishes");
    assert_eq!(measured.stored.source, SolidExtentsSource::DesignFile);
    let extents = measured.stored.extents.expect("the facet planes close");
    assert!(extents.width_caliper <= extents.length_caliper);
    assert!(extents.volume > 0.0);
    let hull = measured.hull.expect("a design file keeps its hull");
    assert!(hull.vertices.len() >= 4, "{}", hull.vertices.len());
}

/// A cube of side 2.
const CUBE_ASC: &str = "GemCad 5.0\n\
    g 96 0.0\n\
    y 4 n\n\
    I 1.54\n\
    a 90.000000 1.00000000 0 24 48 72 G Set girdle thickness\n\
    a 0.000000 1.00000000 0 G Set stone size\n\
    a -0.000000 1.00000000 0 G Set stone size\n";

/// A cube of side 2 written here measures by its facet planes alone, without the design
/// library. Fails when the preform's planes are measured with the facets, when the hull is
/// dropped, or when a figure of the extents is wrong.
#[test]
fn a_cube_measures_with_its_extents_and_hull() {
    let schedule = parse_asc(CUBE_ASC).expect("the cube parses");
    let design = Design::from_asc_schedule(PreformSpec::block(4.0, 2.0, 4.0), &schedule);
    let measuring = measuring_planes(&design).expect("the design solves");
    let measured = measure_planes(
        SolidExtentsSource::DesignFile,
        measuring.preform_plane_count,
        &measuring.planes,
        &measuring.tools,
    )
    .expect("the measurement finishes");
    let extents = measured.stored.extents.expect("the facet planes close");
    assert!((extents.width_caliper - 2.0).abs() < 1e-5, "{extents:?}");
    assert!((extents.length_caliper - 2.0).abs() < 1e-5, "{extents:?}");
    assert!((extents.volume - 8.0).abs() < 1e-4, "{extents:?}");
    let hull = measured.hull.expect("a design file keeps its hull");
    assert_eq!(hull.vertices.len(), 8);
}

#[test]
fn a_design_that_does_not_solve_names_the_reason() {
    let mut design = Design::fresh(PreformSpec::block(1.0, 1.0, 2.0), 96, 4, 1.62);
    design.tiers.push(ConstraintTier {
        angle_deg: 30.0,
        name: "C1".to_string(),
        indices: vec![0.0, 24.0, 48.0, 72.0],
        constraint: MeetConstraint::MeetExisting,
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    });
    let error = measuring_planes(&design).expect_err("the crown has no scale reference");
    assert!(
        error.starts_with("its cutting instructions do not solve"),
        "{error}"
    );
    let of_the_solve = solved_arrangement(&design).expect_err("the same design");
    assert_eq!(of_the_solve, error);
}

/// The wrapper and the arrangement give the same planes, and the half-spaces are the design's.
#[test]
fn the_arrangement_is_the_one_the_measure_uses() {
    let schedule = parse_asc(CUBE_ASC).expect("the cube parses");
    let cube = Design::from_asc_schedule(PreformSpec::block(4.0, 2.0, 4.0), &schedule);
    let concave = Design::concave_fixture();
    for design in [&cube, &concave] {
        let arrangement = solved_arrangement(design).expect("solves");
        assert_eq!(
            arrangement.measuring,
            measuring_planes(design).expect("solves")
        );
        assert_eq!(arrangement.halfspaces, design.planes().expect("solves"));
        assert_eq!(arrangement.solved.len(), design.tiers.len());
    }
    let tools = solved_arrangement(&concave)
        .expect("solves")
        .measuring
        .tools;
    assert_ne!(tools, [] as [ToolPrimitive; 0]);
}

#[test]
fn a_measure_round_trips_through_serde() {
    let measure = DesignMeasure {
        stored: StoredSolidExtents {
            extents: Some(SolidExtents {
                width_caliper: 1.0,
                length_caliper: 2.0,
                width_axis: 1.0,
                length_axis: 2.0,
                height: 0.8,
                volume: 1.2,
            }),
            source: SolidExtentsSource::DesignFile,
        },
        hull: Some(SolidHull {
            vertices: vec![
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [0.0, 0.0, 1.0],
            ],
        }),
    };
    let text = serde_json::to_string(&measure).expect("serialise the measure");
    let back: DesignMeasure = serde_json::from_str(&text).expect("deserialise the measure");
    assert_eq!(back, measure);
}

/// The six planes of an axis-aligned box centred on the origin with the given half sizes.
fn box_planes(half: [f32; 3]) -> Vec<GpuFacetPlane> {
    [
        Vec3::X,
        Vec3::NEG_X,
        Vec3::Y,
        Vec3::NEG_Y,
        Vec3::Z,
        Vec3::NEG_Z,
    ]
    .into_iter()
    .map(|normal| {
        let along = normal.abs().dot(Vec3::from(half));
        GpuFacetPlane::try_new(normal, -along).expect("a valid scan plane")
    })
    .collect()
}

/// The bounding box `(min, max)` of a hull's vertices.
fn hull_bounds(hull: &SolidHull) -> ([f32; 3], [f32; 3]) {
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    for v in &hull.vertices {
        for axis in 0..3 {
            min[axis] = min[axis].min(v[axis]);
            max[axis] = max[axis].max(v[axis]);
        }
    }
    (min, max)
}

/// [`measure_planes`] of a geometry that classifies.
fn measured(
    source: SolidExtentsSource,
    preform_plane_count: usize,
    planes: &[GpuFacetPlane],
    tools: &[ToolPrimitive],
) -> DesignMeasure {
    measure_planes(source, preform_plane_count, planes, tools)
        .expect("test geometry should classify")
}

#[test]
fn a_design_file_is_measured_from_its_facet_planes_without_the_preform() {
    // A preform box that is tighter than the facets along z: measuring every plane
    // would give a 1 mm long stone instead of the facets' 3 mm.
    let mut planes = box_planes([0.5, 0.5, 0.5]);
    let preform_plane_count = planes.len();
    planes.extend(box_planes([0.5, 0.25, 1.5]));

    let result = measured(
        SolidExtentsSource::DesignFile,
        preform_plane_count,
        &planes,
        &[],
    );
    assert_eq!(result.stored.source, SolidExtentsSource::DesignFile);
    let extents = result.stored.extents.expect("the facet planes close");
    for (got, want) in [
        (extents.width_caliper, 1.0),
        (extents.length_caliper, 3.0),
        (extents.height, 0.5),
        (extents.volume, 1.5),
    ] {
        assert!((got - want).abs() < 1e-6, "{got} vs {want}");
    }

    let hull = result.hull.expect("a design file keeps its hull");
    assert_eq!(hull.vertices.len(), 8);
    let (min, max) = hull_bounds(&hull);
    for (axis, half) in [0.5_f32, 0.25, 1.5].into_iter().enumerate() {
        assert!(
            (max[axis] - half).abs() < 1e-6,
            "axis {axis} max {}",
            max[axis]
        );
        assert!(
            (min[axis] + half).abs() < 1e-6,
            "axis {axis} min {}",
            min[axis]
        );
    }
}

#[test]
fn hull_vertices_are_the_solids_vertices_narrowed_to_f32() {
    let half = 0.1_f32;
    let planes = box_planes([half; 3]);
    let hull = measured(SolidExtentsSource::DesignFile, 0, &planes, &[])
        .hull
        .expect("a hull");
    assert_eq!(hull.vertices.len(), 8);
    for v in &hull.vertices {
        for c in v {
            assert_eq!(
                c.abs(),
                half,
                "each coordinate is the plane offset, as an f32"
            );
        }
    }
}

#[test]
fn facet_planes_that_do_not_close_leave_the_design_unbounded_even_with_a_closed_preform() {
    let mut planes = box_planes([0.5, 0.5, 0.5]);
    let preform_plane_count = planes.len();
    // Only the x and y faces: open along z.
    planes.extend(box_planes([0.5, 0.25, 1.5]).into_iter().take(4));

    let result = measured(
        SolidExtentsSource::DesignFile,
        preform_plane_count,
        &planes,
        &[],
    );
    assert_eq!(result.stored.source, SolidExtentsSource::Unbounded);
    assert!(result.stored.extents.is_none() && result.hull.is_none());
}

#[test]
fn a_preform_count_past_the_end_measures_nothing_instead_of_panicking() {
    let planes = box_planes([0.5, 0.5, 0.5]);
    let result = measured(SolidExtentsSource::DesignFile, 100, &planes, &[]);
    assert_eq!(result.stored.source, SolidExtentsSource::Unbounded);
    assert!(result.stored.extents.is_none() && result.hull.is_none());
}

#[test]
fn angle_table_planes_are_measured_whole_and_never_get_a_hull() {
    // The preform count means nothing for the angle table's synthetic planes.
    let planes = box_planes([0.5, 0.25, 1.5]);
    let result = measured(SolidExtentsSource::AngleTable, 3, &planes, &[]);
    assert_eq!(result.stored.source, SolidExtentsSource::AngleTable);
    assert!(result.hull.is_none());
    let extents = result.stored.extents.expect("the box closes");
    assert!((extents.volume - 1.5).abs() < 1e-6);
}

/// A ball tool of `radius` centred at `centre`.
fn ball(centre: [f32; 3], radius: f32) -> ToolPrimitive {
    ToolPrimitive {
        kind: 0,
        sweep_kind: 0,
        pad: [0; 2],
        origin: [centre[0], centre[1], centre[2], radius],
        axis: [0.0, 1.0, 0.0, 0.0],
        profile: [0.0; 4],
        sweep_dir: [0.0; 4],
    }
}

#[test]
fn a_concave_tool_inside_the_outline_lowers_the_volume_and_nothing_else() {
    // A 1 x 0.5 x 3 box with a ball dimple (radius 0.2) centred on its top face: the
    // lower half of the ball is carved out of the stone.
    let planes = box_planes([0.5, 0.25, 1.5]);
    let tool = ball([0.0, 0.25, 0.0], 0.2);
    let flat_result = measured(SolidExtentsSource::DesignFile, 0, &planes, &[]);
    let carved_result = measured(SolidExtentsSource::DesignFile, 0, &planes, &[tool]);
    assert_eq!(carved_result.stored.source, SolidExtentsSource::DesignFile);
    let flat = flat_result.stored.extents.expect("closes");
    let carved = carved_result.stored.extents.expect("still closes");

    let removed = flat.volume - carved.volume;
    let hemisphere = 2.0 / 3.0 * std::f64::consts::PI * 0.2_f64.powi(3);
    assert!(
        (removed - hemisphere).abs() < 0.1 * hemisphere,
        "removed {removed} vs a hemisphere's {hemisphere}"
    );
    // The dimple sits inside the outline, so width, length and height stay the flat
    // stone's, to rounding noise (the carved hull comes from the carved mesh).
    for (got, want) in [
        (carved.width_caliper, flat.width_caliper),
        (carved.length_caliper, flat.length_caliper),
        (carved.width_axis, flat.width_axis),
        (carved.length_axis, flat.length_axis),
        (carved.height, flat.height),
    ] {
        // The carved mesh's corners carry the clipping's rounding (a few 1e-9 mm).
        assert!((got - want).abs() < 1e-8, "{got} vs {want}");
    }
    let carved_hull = carved_result.hull.expect("hull");
    let flat_hull = flat_result.hull.expect("hull");
    assert_eq!(carved_hull.vertices.len(), flat_hull.vertices.len());
    assert_eq!(
        carved_hull.vertices.len(),
        8,
        "the fit outline is still the box"
    );
    let (carved_min, carved_max) = hull_bounds(&carved_hull);
    let (flat_min, flat_max) = hull_bounds(&flat_hull);
    for axis in 0..3 {
        assert!((carved_min[axis] - flat_min[axis]).abs() < 1e-6);
        assert!((carved_max[axis] - flat_max[axis]).abs() < 1e-6);
    }
}

#[test]
fn a_concave_tool_that_removes_a_hull_vertex_gives_the_carved_hull() {
    // A ball centred on one top corner of the box removes that vertex, so the stored hull
    // is no longer the flat box's eight corners, and it stays inside the flat box.
    let planes = box_planes([0.5, 0.25, 1.5]);
    let tool = ball([0.5, 0.25, 1.5], 0.3);
    let flat_result = measured(SolidExtentsSource::DesignFile, 0, &planes, &[]);
    let carved_result = measured(SolidExtentsSource::DesignFile, 0, &planes, &[tool]);
    let flat = flat_result.stored.extents.expect("closes");
    let carved = carved_result.stored.extents.expect("still closes");
    let carved_hull = carved_result.hull.expect("hull");
    let flat_hull = flat_result.hull.expect("hull");
    assert_ne!(carved_hull.vertices.len(), flat_hull.vertices.len());
    let (flat_min, flat_max) = hull_bounds(&flat_hull);
    let (carved_min, carved_max) = hull_bounds(&carved_hull);
    for axis in 0..3 {
        assert!(carved_min[axis] >= flat_min[axis] - 1e-6);
        assert!(carved_max[axis] <= flat_max[axis] + 1e-6);
    }
    // Within the carved mesh's rounding (a few 1e-9 mm), as in the dimple test.
    for (got, flat) in [
        (carved.width_caliper, flat.width_caliper),
        (carved.length_caliper, flat.length_caliper),
        (carved.height, flat.height),
    ] {
        assert!(got <= flat + 1e-8, "{got} vs {flat}");
    }
    assert!(carved.volume < flat.volume);
}

#[test]
fn a_design_without_tools_keeps_its_exact_flat_vertices_and_extents() {
    let planes = box_planes([0.3, 0.17, 1.1]);
    let halfspaces: Vec<_> = planes
        .iter()
        .copied()
        .map(GpuFacetPlane::to_halfspace_f64)
        .collect();
    let (plain, verts) = measure_solid_with_vertices(&halfspaces).expect("closes");
    let result = measured(SolidExtentsSource::DesignFile, 0, &planes, &[]);
    let extents = result.stored.extents.expect("closes");
    assert_eq!(
        extents.width_caliper.to_bits(),
        plain.width_caliper.to_bits()
    );
    assert_eq!(
        extents.length_caliper.to_bits(),
        plain.length_caliper.to_bits()
    );
    assert_eq!(extents.height.to_bits(), plain.total_height.to_bits());
    // f32 is the hull storage precision; the test mirrors the production narrowing.
    let to_f32 = pleochroma::cast::f64_to_f32;
    let expected: Vec<[f32; 3]> = verts
        .iter()
        .map(|v| [to_f32(v.x), to_f32(v.y), to_f32(v.z)])
        .collect();
    assert_eq!(result.hull.expect("hull").vertices, expected);
}

#[test]
fn tools_are_measured_against_the_facets_not_the_preform() {
    // The leading preform box is tighter than the facets; the carve must still
    // use the facet stone (a tool in the facet stone's top face).
    let mut planes = box_planes([0.5, 0.1, 0.5]);
    let preform_plane_count = planes.len();
    planes.extend(box_planes([0.5, 0.25, 1.5]));
    let tool = ball([0.0, 0.25, 0.0], 0.2);
    let volume = measured(
        SolidExtentsSource::DesignFile,
        preform_plane_count,
        &planes,
        &[tool],
    )
    .stored
    .extents
    .expect("closes")
    .volume;
    assert!(volume < 1.5 && volume > 1.45, "{volume}");
}

#[test]
fn tools_that_remove_the_whole_stone_make_it_unmeasurable() {
    let planes = box_planes([0.5, 0.25, 1.5]);
    let everything = ball([0.0, 0.0, 0.0], 10.0);
    let result = measured(SolidExtentsSource::DesignFile, 0, &planes, &[everything]);
    assert_eq!(result.stored.source, SolidExtentsSource::Unbounded);
    assert!(result.stored.extents.is_none() && result.hull.is_none());
}

#[test]
fn a_planar_design_keeps_the_volume_of_the_plain_measure_bit_for_bit() {
    let planes = box_planes([0.3, 0.17, 1.1]);
    let halfspaces: Vec<_> = planes
        .iter()
        .copied()
        .map(GpuFacetPlane::to_halfspace_f64)
        .collect();
    let (plain, _) = measure_solid_with_vertices(&halfspaces).expect("closes");
    let extents = measured(SolidExtentsSource::DesignFile, 0, &planes, &[])
        .stored
        .extents;
    assert_eq!(
        extents.expect("closes").volume.to_bits(),
        plain.volume.to_bits()
    );
}

#[test]
fn incomplete_carving_is_distinct_from_a_completed_empty_result() {
    let reason = SolidIncompleteReason::ResourceLimit;
    assert_eq!(
        carved_stone(SolidStatus::Incomplete { reason }),
        Err(reason)
    );
    let vanished = SolidStatus::Degenerate {
        vertex_count: 0,
        volume: Some(0.0),
    };
    assert_eq!(carved_stone(vanished), Ok(None));
}
