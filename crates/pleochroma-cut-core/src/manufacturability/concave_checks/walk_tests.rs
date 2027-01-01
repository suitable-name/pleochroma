//! One flat walk per consumer of a concave design, counted apart from the carved work.

use super::*;
use crate::{manufacturability::check_manufacturability, yield_metrics::exceeds_preform};
use pleochroma::geometry::stone_metrics::{
    StoneProportions, arrangement_walk_count, measure_solid,
};
use std::cell::Cell;

/// The walks `work` makes, with its result.
fn walked<T>(work: impl FnOnce() -> T) -> (T, usize) {
    let before = arrangement_walk_count();
    let result = work();
    (result, arrangement_walk_count() - before)
}

/// Fails when the check of a concave design arranges its
/// flat stone twice (in the check itself or in the tool placement), when the carved work walks
/// anything but its probes and its carve, or when proportions or the rough fit walk the
/// stone's facets twice.
#[test]
fn a_concave_design_is_walked_flat_once_and_the_carved_work_is_counted_apart() {
    // The walks of the clipped probe meshes, carved work by definition.
    thread_local! {
        static PROBE_WALKS: Cell<usize> = const { Cell::new(0) };
    }
    fn counting_probe(planes: &[Plane]) -> SolidStatus {
        let (status, walks) = walked(|| build_solid_mesh(planes));
        PROBE_WALKS.with(|total| total.set(total.get() + walks));
        status
    }

    let design = Design::concave_fixture();
    let solved = design.solve().expect("the fixture pins every mast");
    let (planes, tools, placements) = design
        .geometry_from_solved(&solved)
        .expect("reference geometry");
    // A threshold no other test uses, so the check misses the shared warnings cache.
    let threshold = 1.093_751e-4;

    // The carved work alone, on a flat stone arranged beforehand.
    let (flat, flat_walks) = walked(|| FlatStone::of(&planes));
    assert_eq!(flat_walks, 1);
    let SolidStatus::Closed(flat_mesh) = &flat.status else {
        panic!("the fixture's flat stone closes");
    };
    let flat_mesh = flat_mesh.clone();
    let misses: Vec<bool> = tools
        .iter()
        .map(|tool| ball_misses(tool, &planes))
        .collect();
    assert!(
        misses.iter().any(|&miss| !miss),
        "some tool reaches the stone"
    );
    let cutters: Vec<ToolPrimitive> = tools
        .iter()
        .zip(&misses)
        .filter_map(|(&tool, &miss)| (!miss).then_some(tool))
        .collect();
    let (carved, carve_walks) =
        walked(|| build_solid_mesh_geom_from_flat(&planes, &cutters, &flat_mesh));
    let SolidStatus::Closed(carved) = carved else {
        panic!("the carved fixture closes");
    };
    assert!(
        mesh_volume(&carved) < mesh_volume(&flat_mesh),
        "the tools remove material"
    );
    PROBE_WALKS.with(|total| total.set(0));
    let (expected, carved_path_walks) = walked(|| {
        concave_tool_warnings_with_flat(
            &planes,
            design.preform.plane_count(),
            &tools,
            &placements,
            threshold,
            Some(flat),
            Solids {
                probe: counting_probe,
                stopped: &|| false,
            },
        )
        .expect("the checks complete")
    });
    let probe_walks = PROBE_WALKS.with(Cell::get);
    assert!(probe_walks > 0, "the checks did probe the carved stone");
    assert_eq!(
        carved_path_walks,
        probe_walks + carve_walks,
        "given the flat stone, the carved work never arranges it again"
    );

    // The whole check: one flat walk on top of exactly that carved work.
    let (warnings, total) = walked(|| check_manufacturability(&design, &solved, threshold));
    assert_eq!(total, 1 + carved_path_walks);
    for warning in &expected {
        assert!(warnings.contains(warning), "{warning:?} of {warnings:?}");
    }

    // Proportions: one walk, and the figures of a separate mesh and measure.
    let (proportions, walks) = walked(|| design.stone_proportions(&solved));
    assert_eq!(walks, 1);
    let SolidStatus::Closed(mesh) = build_solid_mesh(&planes) else {
        panic!("the fixture's flat stone closes");
    };
    let metrics = measure_solid(&planes).expect("the fixture measures");
    assert_eq!(
        proportions,
        Some(StoneProportions::from_solid(&metrics, &mesh, &planes))
    );

    // The rough fit: the facets once, then the rough once.
    let rough = design.preform.planes_offset(design.preform_y_offset);
    let (_, rough_walks) = walked(|| measure_solid(&rough));
    let (_, fit_walks) = walked(|| exceeds_preform(&design, &solved));
    assert_eq!(fit_walks, 1 + rough_walks);
}
