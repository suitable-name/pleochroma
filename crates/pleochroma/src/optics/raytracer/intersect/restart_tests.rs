//! Where a ray goes on when its direction crosses the sharp facet that a
//! rounded edge's bent normal sent it from.

use super::*;
use crate::{
    geometry::tool::{PreparedTools, ToolPrimitive},
    optics::raytracer::intersect_stone::intersect_stone_soa,
    simd::PlanesSoA32,
};

/// The planes of the cube of half width 0.5.
fn cube() -> PlanesSoA32 {
    let planes: Vec<_> = [
        Vec3::X,
        Vec3::NEG_X,
        Vec3::Y,
        Vec3::NEG_Y,
        Vec3::Z,
        Vec3::NEG_Z,
    ]
    .into_iter()
    .map(|n| GpuFacetPlane::new(n, -0.5))
    .collect();
    build_plane_soa(&planes)
}

/// The index of the cube's top facet.
const TOP: usize = 2;

/// The ray an event at `point` along `dir` starts with.
fn restarted(point: Vec3, dir: Vec3) -> Ray {
    let dir = dir.normalize();
    Ray {
        origin: point + 1e-4 * dir,
        dir,
    }
}

const ON_TOP: Vec3 = Vec3::new(0.1, 0.5, 0.2);

/// Inside and crossing outwards: the same facet again. Fails when the restart stays in front of
/// the facet.
#[test]
fn an_inside_ray_that_crossed_its_facet_meets_it_again() {
    let soa = cube();
    let ray = restarted(ON_TOP, Vec3::new(1.0, 0.2, 0.0));
    let moved = restart_before_crossed_facet(ray, true, &soa, 0.1, TOP);
    let hit = intersect_polyhedron_soa(moved, &soa).expect("the same facet");
    assert_eq!(hit.facet_idx, TOP);
    assert!((hit.t - 2e-4).abs() < 1e-5, "{}", hit.t);
}

/// Outside and crossing inwards: gone for good, also with a tool cut into the stone. Fails on a
/// restart that stays in the hull (the ray then hits the stone) and on one that sets it back
/// onto the facet.
#[test]
fn an_outside_ray_that_crossed_its_facet_escapes() {
    let soa = cube();
    let tools = [ToolPrimitive::ball(Vec3::new(0.3, 0.45, 0.2), 0.15)];
    let prepared = PreparedTools::new(&tools);
    let ray = restarted(ON_TOP, Vec3::new(1.0, -0.2, 0.0));
    for tools in [PreparedTools::none(), &prepared] {
        let before = intersect_stone_soa(ray, &soa, soa.len(), tools);
        assert!(before.is_some(), "premise: the old restart meets the stone");
        let moved = restart_before_crossed_facet(ray, false, &soa, 0.1, TOP);
        assert!(moved.origin.x > 0.5, "{moved:?}");
        assert_eq!(moved.dir, ray.dir);
        assert!(intersect_stone_soa(moved, &soa, soa.len(), tools).is_none());
        // A leaving ray from the same point starts at the same place.
        let start = leaving_origin(ON_TOP, ray.dir, &soa);
        assert!((start - moved.origin).length() < 1e-5, "{start:?}");
    }
}

/// At the edge of two facets a set back inside ray would pass the neighbour; it stays on the
/// hull's inner side instead. Fails when it is set back regardless.
#[test]
fn an_inside_ray_at_an_edge_stays_in_the_stone() {
    let soa = cube();
    let near_edge = Vec3::new(0.5 - 5e-5, 0.5, 0.0);
    let ray = restarted(near_edge, Vec3::new(-1.0, 0.2, 0.0));
    let moved = restart_before_crossed_facet(ray, true, &soa, 0.1, TOP);
    for i in 0..soa.len() {
        let side = soa.offset(i) + soa.normal(i).dot(moved.origin);
        assert!(side <= 4e-6, "plane {i}: {side}");
    }
}

/// Without rounding, on the right side and on a tool surface nothing moves, and a leaving ray
/// that goes outwards starts where it always did, bit for bit.
#[test]
fn every_other_ray_is_unchanged() {
    let soa = cube();
    let out = restarted(ON_TOP, Vec3::new(1.0, 0.2, 0.0));
    let into = restarted(ON_TOP, Vec3::new(1.0, -0.2, 0.0));
    for (ray, inside) in [(out, true), (into, false)] {
        assert_eq!(
            restart_before_crossed_facet(ray, inside, &soa, 0.0, TOP),
            ray
        );
        assert_eq!(
            restart_before_crossed_facet(ray, inside, &soa, 0.1, soa.len()),
            ray
        );
    }
    for (ray, inside) in [(out, false), (into, true)] {
        assert_eq!(
            restart_before_crossed_facet(ray, inside, &soa, 0.1, TOP),
            ray
        );
    }
    assert_eq!(leaving_origin(ON_TOP, out.dir, &soa), out.origin);
    // A point on a cavity surface is inside the hull but on no plane.
    let cavity = Vec3::new(0.1, 0.2, 0.2);
    assert_eq!(
        leaving_origin(cavity, into.dir, &soa),
        cavity + into.dir * 1e-4
    );
}
