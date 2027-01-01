//! Recalculate shape and yield from the closed design and its authored rough.

use glam::DVec3;
use pleochroma::{
    geometry::stone_metrics::{SolidStatus, build_solid_mesh_and_measure, measure_solid},
    render_setup::anchor_width_of,
};

use crate::{
    explore::{BaseAnalysis, ShapeFigures},
    manufacturability::polygon_area,
};

pub(super) fn check(
    analysis: &BaseAnalysis,
    specific_gravity: Option<f64>,
    figures: &ShapeFigures,
    label: &str,
) {
    let (SolidStatus::Closed(mesh), Some(metrics)) = build_solid_mesh_and_measure(&analysis.planes)
    else {
        panic!("{label}: the solved planes must enclose a measurable solid");
    };
    let design = &analysis.design;
    let width = metrics.width_axis;
    assert!(width.is_finite() && width > 0.0, "{label}: invalid solid width");
    let finished = measure_solid(&analysis.planes).expect("the fixture solid measures");
    let rough = measure_solid(&design.preform.planes()).expect("the fixture rough measures");
    assert!(rough.volume > 0.0, "{label}: the rough has positive volume");
    let weight = design.girdle_diameter_mm.zip(anchor_width_of(&finished))
        .zip(specific_gravity).map(|((diameter, anchor), gravity)| {
            finished.volume * (diameter / anchor).powi(3) * gravity / 200.0
        });
    let rings = mesh.rings.iter().filter(|(plane, ring)| {
        ring.len() >= 3 && analysis.plane_ranges.iter().any(|tier| tier.contains(plane))
    });
    let smallest = rings.clone().map(|(_, ring)| polygon_area(ring)).min_by(f64::total_cmp)
        .unwrap_or_else(|| panic!("{label}: the stone has no real tier facets"));
    let table = design.tiers.iter().position(|tier| tier.angle_deg.to_bits() == 0)
        .and_then(|tier| {
            let planes = &analysis.plane_ranges[tier];
            mesh.rings.iter().find(|(plane, ring)| planes.contains(plane) && ring.len() >= 3)
        });
    let percent = |distance| 100.0 * distance / width;
    let expected = ShapeFigures {
        volumetric_yield: Some(finished.volume / rough.volume),
        carat_weight: weight,
        depth_pct: Some(percent(metrics.total_height)),
        table_width_pct: table.map(|(_, ring)| percent(horizontal_width(ring))),
        crown_height_pct: metrics.crown_height.map(percent),
        pavilion_depth_pct: metrics.pavilion_depth.map(percent),
        girdle_thickness_pct: analysis.girdle_level.as_ref().map(|level| {
            (percent(level.thickness.0), percent(level.thickness.1))
        }),
        facet_count: rings.count(),
        tier_count: design.tiers.len(),
        smallest_facet_area_w2: Some(smallest / width.powi(2)),
        smallest_facet_mm: design.girdle_diameter_mm.map(|diameter| {
            smallest.sqrt() * (diameter / width)
        }),
    };
    assert_eq!(*figures, expected, "{label}: solved geometry, yield and estimated mass");
}

fn horizontal_width(ring: &[DVec3]) -> f64 {
    let extent = |coordinate: fn(DVec3) -> f64| {
        let coords = ring.iter().copied().map(coordinate);
        let max = coords.clone().max_by(f64::total_cmp).expect("the table has corners");
        let min = coords.min_by(f64::total_cmp).expect("the table has corners");
        max - min
    };
    extent(|point| point.x).min(extent(|point| point.z))
}
