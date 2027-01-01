//! Exact CSG ray intersection against a stone: a convex polyhedron minus a
//! list of convex tool volumes.
//!
//! With no tools both entry points return exactly what
//! [`intersect_polyhedron`] / [`intersect_polyhedron_soa`] return, so a design
//! without concave facets is bit-identical to before. With tools the slab
//! interval `[a, b]` of the polyhedron is computed in widened precision,
//! each tool contributes its analytic interval `[c, d]`, and the hit is the
//! first boundary of `[a, b] \ (union of [c, d])` past the `1e-4` floor.

use super::{
    camera::{HitRecord, Ray},
    intersect::{
        SLAB_PARALLEL_EPS, intersect_polyhedron, intersect_polyhedron_soa,
        intersect_polyhedron_soa_past,
    },
};
use crate::{
    cast::f64_to_f32,
    geometry::tool::{MAX_TOOL_PRIMITIVES, PreparedTool, PreparedTools, StoneGeometry},
    simd::PlanesSoA32,
};
use glam::Vec3;

/// Hits at or before this parameter are the ray's own origin surface.
pub(crate) const T_FLOOR: f32 = 1e-4;

/// One boundary on the ray. `key` orders ties: plane entry `0`, plane exit
/// `1`, then tool `k` as `2 + 2k` (entry) and `3 + 2k` (exit), i.e. a plane
/// beats a tool and a lower tool index beats a higher one.
#[derive(Clone, Copy)]
struct Boundary {
    t: f64,
    key: u32,
}

struct Slab {
    t_near: f64,
    near: Option<usize>,
    t_far: f64,
    far: Option<usize>,
}

/// Walks the sorted boundaries of `[a, b]` and every tool interval and returns
/// the first change of the "inside the stone" state past `floor`, with the
/// state it changes *to*: `true` when the hit is an entry into the material
/// (the ray was in air or in a cavity just before it), `false` when it is an
/// exit.
///
/// The state also advances over every boundary at or before `floor`, so it
/// is the state of the stretch of ray that ends at the hit, whatever the
/// restart offset of the caller did to the ray's own bookkeeping.
fn carve(
    ray: Ray,
    floor: f32,
    slab: &Slab,
    plane_count: usize,
    tools: &PreparedTools,
    plane_normal: impl Fn(usize) -> Vec3,
) -> Option<(HitRecord, bool)> {
    debug_assert!(tools.len() <= MAX_TOOL_PRIMITIVES, "too many tools");
    // Excess tools are ignored rather than overflowing the stack array; the
    // validators reject such scenes before they get here.
    let tools = &tools.as_slice()[..tools.len().min(MAX_TOOL_PRIMITIVES)];
    // A stone has a handful of tools: the small event array spares clearing the full one.
    if tools.len() <= SMALL_TOOL_COUNT {
        carve_sized::<{ event_array_len(0) }>(ray, floor, slab, plane_count, tools, plane_normal)
    } else {
        carve_sized::<{ event_array_len(MAX_TOOL_PRIMITIVES) }>(
            ray,
            floor,
            slab,
            plane_count,
            tools,
            plane_normal,
        )
    }
}

/// Tool counts up to this use the small event array of [`carve`].
const SMALL_TOOL_COUNT: usize = 8;

/// The length of the event array [`carve`] clears for `tool_count` tools: the small array up to
/// [`SMALL_TOOL_COUNT`] tools, the full one (two boundaries per possible tool plus the slab's
/// two) above. `carve_sized` asserts that its `N` is this value.
const fn event_array_len(tool_count: usize) -> usize {
    if tool_count <= SMALL_TOOL_COUNT {
        2 * SMALL_TOOL_COUNT + 2
    } else {
        2 * MAX_TOOL_PRIMITIVES + 2
    }
}

/// Writes the slab's two boundaries and every tool interval of `ray` into `events`, sorted by
/// `(t, key)`, and returns how many it wrote. `events` holds the slab's two plus two per tool.
fn fill_sorted_events(
    events: &mut [Boundary],
    ray: Ray,
    slab: &Slab,
    tools: &[PreparedTool],
) -> usize {
    events[0] = Boundary {
        t: slab.t_near,
        key: 0,
    };
    events[1] = Boundary {
        t: slab.t_far,
        key: 1,
    };
    let mut n = 2;
    for (k, tool) in tools.iter().enumerate() {
        if let Some((c, d)) = tool.ray_interval_precise(ray) {
            if c >= d {
                continue;
            }
            let key = 2 + 2 * u32::try_from(k).expect("a stone has few tool primitives");
            events[n] = Boundary { t: c, key };
            events[n + 1] = Boundary { t: d, key: key + 1 };
            n += 2;
        }
    }
    events[..n].sort_unstable_by(|x, y| x.t.total_cmp(&y.t).then(x.key.cmp(&y.key)));
    n
}

/// The boundary the ray leaves the material through when the intersection reports none.
pub(crate) enum LostExit {
    /// The ray leaves through this boundary (the far facet or a tool surface).
    Exit(HitRecord),
    /// The ray is not in the material.
    Outside,
}

/// [`LostExit`] of an interior ray the intersection lost: [`carve`] skips every change of state
/// at or before [`T_FLOOR`], so an exit within the restart offset gives no hit.
///
/// The stone along the ray is the slab minus the union of the tool intervals. The last stretch
/// of material that ends at or before [`T_FLOOR`] and no earlier than `-1e-4` is left through
/// its end boundary, at `t = max(end, 0)`; the hit is built as [`carve`] builds it. No such
/// stretch, no slab, or a non-finite ray: the ray is [`LostExit::Outside`].
pub(crate) fn lost_interior_exit(
    ray: Ray,
    plane_soa: &PlanesSoA32,
    planes_len: usize,
    tools: &PreparedTools,
) -> LostExit {
    let Some(slab) = soa_slab(ray, plane_soa) else {
        return LostExit::Outside;
    };
    let tools = &tools.as_slice()[..tools.len().min(MAX_TOOL_PRIMITIVES)];
    let normal_of = |i: usize| plane_soa.normal(i);
    if tools.len() <= SMALL_TOOL_COUNT {
        lost_exit_sized::<{ event_array_len(0) }>(ray, &slab, planes_len, tools, normal_of)
    } else {
        lost_exit_sized::<{ event_array_len(MAX_TOOL_PRIMITIVES) }>(
            ray, &slab, planes_len, tools, normal_of,
        )
    }
}

/// [`lost_interior_exit`] with an event array of `N` boundaries.
fn lost_exit_sized<const N: usize>(
    ray: Ray,
    slab: &Slab,
    plane_count: usize,
    tools: &[PreparedTool],
    plane_normal: impl Fn(usize) -> Vec3,
) -> LostExit {
    debug_assert_eq!(
        N,
        event_array_len(tools.len()),
        "the event array fits the tools"
    );
    let mut events = [Boundary { t: 0.0, key: 0 }; N];
    let n = fill_sorted_events(&mut events, ray, slab, tools);
    let mut last_exit = None;
    let floor = f64::from(T_FLOOR);
    for (ev, inside) in transitions(&events[..n]) {
        if ev.t > floor {
            break;
        }
        last_exit = (!inside && ev.t >= -floor).then_some(ev);
    }
    last_exit.map_or(LostExit::Outside, |ev| {
        let mut hit = boundary_hit(ev, ray, slab, plane_count, tools, &plane_normal);
        hit.t = hit.t.max(0.0);
        LostExit::Exit(hit)
    })
}

/// The arithmetic bound here is in the precision used for the endpoint
/// calculation. A positive interval smaller than a single f32 step can still
/// easily exceed it. Comparing consecutive pairs would let a chain of almost
/// coincident parameters collapse a larger gap, so compare to the group start.
fn coincident(a: f64, b: f64) -> bool {
    a == b || (a - b).abs() <= 4.0 * f64::EPSILON * a.abs().max(b.abs())
}

fn transitions(events: &[Boundary]) -> impl Iterator<Item = (Boundary, bool)> {
    let mut plane_depth = 0i32;
    let mut tool_depth = 0i32;
    let mut remaining = events;
    std::iter::from_fn(move || {
        while let Some(first) = remaining.first() {
            let count = remaining.partition_point(|ev| coincident(first.t, ev.t));
            let (group, tail) = remaining.split_at(count);
            remaining = tail;

            let before = plane_depth > 0 && tool_depth == 0;
            for ev in group {
                match ev.key {
                    0 => plane_depth += 1,
                    1 => plane_depth -= 1,
                    k if k % 2 == 0 => tool_depth += 1,
                    _ => tool_depth -= 1,
                }
            }
            let after = plane_depth > 0 && tool_depth == 0;
            if before != after {
                // A plane entry and a cutter exit can each expose material.
                // A plane exit and a cutter entry can each block it.
                let owner = group
                    .iter()
                    .filter(|ev| match ev.key {
                        0 => after,
                        1 => !after,
                        k => (k % 2 == 1) == after,
                    })
                    .min_by_key(|ev| ev.key)
                    .copied()
                    .expect("one event drives the occupancy transition");
                return Some((owner, after));
            }
        }
        None
    })
}

fn boundary_hit(
    ev: Boundary,
    ray: Ray,
    slab: &Slab,
    plane_count: usize,
    tools: &[PreparedTool],
    plane_normal: impl Fn(usize) -> Vec3,
) -> HitRecord {
    let t = f64_to_f32(ev.t);
    if ev.key < 2 {
        let idx = if ev.key == 0 { slab.near } else { slab.far };
        return HitRecord {
            t,
            normal: idx.map_or(Vec3::ZERO, plane_normal),
            facet_idx: idx.unwrap_or(0),
        };
    }

    let tool_idx = ((ev.key - 2) / 2) as usize;
    HitRecord {
        t,
        normal: -tools[tool_idx].ray_boundary_normal(ray, ev.t),
        facet_idx: plane_count + tool_idx,
    }
}

/// `carve` with an event array of `N` boundaries.
fn carve_sized<const N: usize>(
    ray: Ray,
    floor: f32,
    slab: &Slab,
    plane_count: usize,
    tools: &[PreparedTool],
    plane_normal: impl Fn(usize) -> Vec3,
) -> Option<(HitRecord, bool)> {
    debug_assert_eq!(
        N,
        event_array_len(tools.len()),
        "the event array fits the tools"
    );
    let mut events = [Boundary { t: 0.0, key: 0 }; N];
    let n = fill_sorted_events(&mut events, ray, slab, tools);
    let (ev, entering) = transitions(&events[..n]).find(|(ev, _)| ev.t > f64::from(floor))?;
    Some((
        boundary_hit(ev, ray, slab, plane_count, tools, plane_normal),
        entering,
    ))
}

/// Intersects a ray with the stone `geom` (its polyhedron minus every tool).
///
/// Returns the first surface the ray meets: the entry from outside, or the
/// exit/next surface for a ray that starts inside the material.
///
/// Prepares the tools of `geom` on every call; a caller tracing many rays builds one
/// [`PreparedTools`] and uses [`intersect_stone_soa`].
///
/// With no tools the result is `intersect_polyhedron`'s, bit for bit,
/// including the `t = 1e30` sentinel hit for an empty plane list. A tool hit
/// has `facet_idx == planes.len() + k`. A boundary is reported without saying
/// whether it is an entry or an exit, as [`HitRecord`] does.
#[must_use]
pub fn intersect_stone(ray: Ray, geom: StoneGeometry<'_>) -> Option<HitRecord> {
    if geom.is_convex() {
        return intersect_polyhedron(ray, geom.planes);
    }
    let slab = precise_slab(ray, geom.planes.len(), |i| {
        let plane = &geom.planes[i];
        (Vec3::from_array(plane.normal), plane.d)
    })?;
    let tools = PreparedTools::new(geom.tools);
    carve(ray, T_FLOOR, &slab, geom.planes.len(), &tools, |i| {
        Vec3::from_array(geom.planes[i].normal)
    })
    .map(|(hit, _)| hit)
}

/// `SoA` twin used by transport: identical result to [`intersect_stone`].
///
/// Concave stones use the same wide slab scan in both layouts.
pub(crate) fn intersect_stone_soa(
    ray: Ray,
    plane_soa: &PlanesSoA32,
    planes_len: usize,
    tools: &PreparedTools,
) -> Option<HitRecord> {
    intersect_stone_soa_side(ray, plane_soa, planes_len, tools).map(|(hit, _)| hit)
}

/// [`intersect_stone_soa`] that also reports which side of the surface the ray
/// came from.
///
/// The second field is `Some(true)` when the hit is an entry into the material
/// (the stretch of ray before it is in air or in a cavity) and `Some(false)`
/// when it is an exit (the stretch is in the material); `None` for a stone
/// without tools, where the transport's own toggle is exact and nothing is
/// computed (the hit is `intersect_polyhedron_soa`'s, bit for bit).
///
/// The bounce loop restarts a ray `1e-4` past the surface it just crossed, and
/// [`T_FLOOR`] makes the next intersection ignore any boundary that restart
/// stepped over. On a concave stone two surfaces can lie that close (the rim
/// where a tool meets a facet, or the crease where two tools meet), so the
/// loop's `inside_gem` toggle can disagree with the stretch it is about to
/// trace. This answer is the state the intersection itself walked to, so the
/// loop adopts it.
pub(crate) fn intersect_stone_soa_side(
    ray: Ray,
    plane_soa: &PlanesSoA32,
    planes_len: usize,
    tools: &PreparedTools,
) -> Option<(HitRecord, Option<bool>)> {
    if tools.is_empty() {
        return intersect_polyhedron_soa(ray, plane_soa).map(|hit| (hit, None));
    }
    intersect_stone_soa_side_past(ray, plane_soa, planes_len, tools, T_FLOOR)
}

/// [`intersect_stone_soa_side`] with the self-hit distance `floor` in place of [`T_FLOOR`].
///
/// A caller whose restart offset grows with the stone passes that offset, so that a stone
/// gives the same hits at every size.
pub(crate) fn intersect_stone_soa_side_past(
    ray: Ray,
    plane_soa: &PlanesSoA32,
    planes_len: usize,
    tools: &PreparedTools,
    floor: f32,
) -> Option<(HitRecord, Option<bool>)> {
    if tools.is_empty() {
        return intersect_polyhedron_soa_past(ray, plane_soa, floor).map(|hit| (hit, None));
    }
    let slab = soa_slab(ray, plane_soa)?;
    carve(ray, floor, &slab, planes_len, tools, |i| {
        plane_soa.normal(i)
    })
    .map(|(hit, entering)| (hit, Some(entering)))
}

fn soa_slab(ray: Ray, planes: &PlanesSoA32) -> Option<Slab> {
    precise_slab(ray, planes.len(), |i| (planes.normal(i), planes.offset(i)))
}

fn precise_slab(ray: Ray, count: usize, plane: impl Fn(usize) -> (Vec3, f32)) -> Option<Slab> {
    if !(ray.origin.is_finite() && ray.dir.is_finite()) {
        return None;
    }
    let origin = ray.origin.as_dvec3();
    let dir = ray.dir.as_dvec3();
    let mut slab = Slab {
        t_near: -1e30,
        near: None,
        t_far: 1e30,
        far: None,
    };
    for i in 0..count {
        let (normal, offset) = plane(i);
        let normal = normal.as_dvec3();
        let denominator = normal.dot(dir);
        let side = normal.dot(origin) + f64::from(offset);
        if denominator.abs() <= f64::from(SLAB_PARALLEL_EPS) {
            if side > 0.0 {
                return None;
            }
            continue;
        }
        let t = -side / denominator;
        if denominator < 0.0 && t > slab.t_near {
            slab.t_near = t;
            slab.near = Some(i);
        }
        if denominator > 0.0 && t < slab.t_far {
            slab.t_far = t;
            slab.far = Some(i);
        }
    }
    (slab.t_near <= slab.t_far).then_some(slab)
}

#[cfg(test)]
mod grouping_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::{StandardGemCuts, ToolPrimitive, plane::GpuFacetPlane};

    fn unit_cube_planes() -> Vec<GpuFacetPlane> {
        [
            (Vec3::X, -0.5),
            (Vec3::NEG_X, -0.5),
            (Vec3::Y, -0.5),
            (Vec3::NEG_Y, -0.5),
            (Vec3::Z, -0.5),
            (Vec3::NEG_Z, -0.5),
        ]
        .into_iter()
        .map(|(n, d)| GpuFacetPlane::new(n, d))
        .collect()
    }

    /// xorshift32, as elsewhere in this workspace.
    struct Rng(u32);

    impl Rng {
        fn next_u32(&mut self) -> u32 {
            let mut x = self.0;
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            self.0 = x;
            x
        }

        fn signed(&mut self) -> f32 {
            (self.next_u32() >> 8) as f32 / (1u32 << 23) as f32 - 1.0
        }

        fn unit_vec(&mut self) -> Vec3 {
            loop {
                let v = Vec3::new(self.signed(), self.signed(), self.signed());
                let l = v.length();
                if (0.1..=1.0).contains(&l) {
                    return v / l;
                }
            }
        }
    }

    fn same_hit(a: Option<HitRecord>, b: Option<HitRecord>) -> bool {
        match (a, b) {
            (None, None) => true,
            (Some(a), Some(b)) => {
                a.t.to_bits() == b.t.to_bits()
                    && a.facet_idx == b.facet_idx
                    && a.normal.x.to_bits() == b.normal.x.to_bits()
                    && a.normal.y.to_bits() == b.normal.y.to_bits()
                    && a.normal.z.to_bits() == b.normal.z.to_bits()
            }
            _ => false,
        }
    }

    #[test]
    fn intersect_stone_with_no_tools_is_bit_identical_to_intersect_polyhedron() {
        let cases: [Vec<GpuFacetPlane>; 3] = [
            unit_cube_planes(),
            StandardGemCuts::standard_round_brilliant(),
            Vec::new(),
        ];
        let mut rng = Rng(0xC0FF_EE11);
        for planes in &cases {
            let soa = crate::optics::raytracer::build_plane_soa(planes);
            for i in 0..2_000 {
                // Alternate outside origins and (for the closed cases) inside
                // ones so both the entry and the exit branch are covered.
                let radius = if i % 2 == 0 { 3.0 } else { 0.2 };
                let ray = Ray {
                    origin: rng.unit_vec() * radius,
                    dir: rng.unit_vec(),
                };
                let reference = intersect_polyhedron(ray, planes);
                let got = intersect_stone(ray, StoneGeometry::planes_only(planes));
                assert!(same_hit(reference, got), "{reference:?} vs {got:?}");
                let got_soa = intersect_stone_soa(ray, &soa, planes.len(), PreparedTools::none());
                assert!(
                    same_hit(intersect_polyhedron_soa(ray, &soa), got_soa),
                    "soa {got_soa:?}"
                );
            }
        }
        let ray = Ray {
            origin: Vec3::ZERO,
            dir: Vec3::NEG_Y,
        };
        let sentinel = intersect_stone(ray, StoneGeometry::planes_only(&[]))
            .expect("empty planes keep the 1e30 sentinel hit");
        assert!((sentinel.t - 1e30).abs() < 1.0);
    }

    #[test]
    fn grazing_restart_from_a_small_cylinder_does_not_self_intersect() {
        // A cylinder of radius 0.05 along Z, cut out of the unit cube. A ray
        // restarted on its surface heading outward must not report the surface
        // it stands on.
        let planes = unit_cube_planes();
        let tools = [ToolPrimitive::cylinder(Vec3::ZERO, Vec3::Z, 0.05, 2.0)];
        let geom = StoneGeometry {
            planes: &planes,
            tools: &tools,
        };
        let mut rng = Rng(0x1234_5678);
        for _ in 0..5_000 {
            let phi = (rng.signed() + 1.0) * std::f32::consts::PI;
            let radial = Vec3::new(phi.cos(), phi.sin(), 0.0);
            let origin = radial * 0.05 + Vec3::Z * (0.3 * rng.signed());
            // Outward, including grazing directions near the tangent plane.
            let tangent = Vec3::new(-radial.y, radial.x, 0.0);
            let lean = rng.signed().abs();
            let dir = (radial * (0.05 + lean) + tangent * rng.signed() + Vec3::Z * rng.signed())
                .normalize();
            if dir.dot(radial) <= 0.0 {
                continue;
            }
            let hit = intersect_stone(Ray { origin, dir }, geom).expect("leaves through the cube");
            assert!(
                hit.facet_idx < planes.len(),
                "restart re-hit the cylinder: {hit:?}"
            );
        }
    }

    #[test]
    fn stone_hit_normal_on_a_tool_points_into_the_cavity() {
        // A groove of radius 0.2 along Y through the cube's top, centred at
        // y-axis x = 0, z = 0.5 (half sunk). A ray coming straight down enters
        // the groove and meets the groove's far wall.
        let planes = unit_cube_planes();
        let tools = [ToolPrimitive::cylinder(
            Vec3::new(0.0, 0.5, 0.0),
            Vec3::Z,
            0.2,
            2.0,
        )];
        let geom = StoneGeometry {
            planes: &planes,
            tools: &tools,
        };
        for x in [-0.15f32, -0.05, 0.0, 0.1, 0.18] {
            let ray = Ray {
                origin: Vec3::new(x, 2.0, 0.1),
                dir: Vec3::NEG_Y,
            };
            let hit = intersect_stone(ray, geom).expect("hits the groove floor");
            assert_eq!(hit.facet_idx, planes.len(), "tool facet id");
            assert!(
                hit.normal.dot(ray.dir) < 0.0,
                "normal {:?} does not face the incoming ray",
                hit.normal
            );
            let expected_y = 0.5 - x.mul_add(-x, 0.2f32 * 0.2).sqrt();
            let point = ray.origin + ray.dir * hit.t;
            assert!((point.y - expected_y).abs() < 1e-4, "{point:?}");
        }
        // Outside the groove the ray still lands on the top plane (+Y, id 2).
        let ray = Ray {
            origin: Vec3::new(0.4, 2.0, 0.1),
            dir: Vec3::NEG_Y,
        };
        let hit = intersect_stone(ray, geom).expect("hits the top plane");
        assert_eq!(hit.facet_idx, 2);
    }

    /// A stone with a tool answers a NaN or infinite ray with a miss, in the scalar
    /// entry (`intersect_stone`, through `slab_interval`) and in the `SoA` twin
    /// (`intersect_stone_soa_side`, its own guard), as the tool-free scans do. The finite ray of
    /// the same stone hits, so the misses come from the guard.
    #[test]
    fn a_non_finite_ray_is_a_miss_for_a_stone_with_a_tool() {
        let planes = unit_cube_planes();
        let tools = [ToolPrimitive::cylinder(
            Vec3::new(0.0, 0.5, 0.0),
            Vec3::Z,
            0.2,
            2.0,
        )];
        let geom = StoneGeometry {
            planes: &planes,
            tools: &tools,
        };
        let soa = crate::optics::raytracer::build_plane_soa(&planes);
        let prepared = PreparedTools::new(&tools);
        let origin = Vec3::new(0.0, 2.0, 0.1);
        let rays = [
            (Vec3::new(f32::NAN, 2.0, 0.1), Vec3::NEG_Y),
            (origin, Vec3::new(f32::NAN, -1.0, 0.0)),
            (Vec3::new(f32::INFINITY, 2.0, 0.1), Vec3::NEG_Y),
            (origin, Vec3::new(0.0, f32::NEG_INFINITY, 0.0)),
            (
                origin,
                Vec3::new(f32::INFINITY, f32::INFINITY, f32::INFINITY),
            ),
        ];
        for (origin, dir) in rays {
            let ray = Ray { origin, dir };
            assert!(intersect_stone(ray, geom).is_none(), "scalar {ray:?}");
            assert!(
                intersect_stone_soa_side(ray, &soa, planes.len(), &prepared).is_none(),
                "soa {ray:?}"
            );
            assert!(
                intersect_stone_soa(ray, &soa, planes.len(), &prepared).is_none(),
                "soa {ray:?}"
            );
        }
        let finite = Ray {
            origin,
            dir: Vec3::NEG_Y,
        };
        assert!(intersect_stone(finite, geom).is_some());
        assert!(intersect_stone_soa(finite, &soa, planes.len(), &prepared).is_some());
    }

    /// The rim where a tool meets a facet leaves a wedge of material the bounce loop's
    /// `1e-4` restart can step across. A ball centred on the unit cube's top face: a ray
    /// restarted in the wedge, `5e-5` outside the ball and `1e-4` below the face, heading
    /// into the ball, is in the cavity for the rest of its stretch. The ball boundary it
    /// crossed is within [`T_FLOOR`], so it is not a hit, and the hit that follows (the ball's
    /// far side, back into the material) is an entry: the loop's toggle, which would still
    /// say "inside the material", has to take that from the intersection.
    #[test]
    fn a_restart_across_a_tool_rim_wedge_reports_the_hit_as_an_entry() {
        let planes = unit_cube_planes();
        let tools = PreparedTools::new(&[ToolPrimitive::ball(Vec3::new(0.0, 0.5, 0.0), 0.3)]);
        let soa = crate::optics::raytracer::build_plane_soa(&planes);
        let wedge = Ray {
            origin: Vec3::new(0.300_05, 0.499_9, 0.0),
            dir: Vec3::NEG_X,
        };
        let (hit, entering) = intersect_stone_soa_side(wedge, &soa, planes.len(), &tools)
            .expect("the ray leaves the ball through its far side");
        assert_eq!(hit.facet_idx, planes.len(), "the ball's far side: {hit:?}");
        assert!((hit.t - 0.600_05).abs() < 1e-4, "{hit:?}");
        assert_eq!(entering, Some(true), "{hit:?}");
        assert!(hit.normal.dot(wedge.dir) < 0.0, "an entry faces the ray");

        // The same ray started in the material on the ball's own side of the rim, far
        // enough from it, meets the ball as an exit from the material.
        let inside = Ray {
            origin: Vec3::new(0.4, 0.4, 0.0),
            dir: Vec3::NEG_X,
        };
        let (hit, entering) = intersect_stone_soa_side(inside, &soa, planes.len(), &tools)
            .expect("the ray meets the ball");
        assert_eq!(hit.facet_idx, planes.len(), "{hit:?}");
        assert_eq!(entering, Some(false), "{hit:?}");
        assert!(hit.normal.dot(inside.dir) > 0.0, "an exit faces away");

        // No tools: the plain polyhedron result, no side computed.
        let (plain, side) =
            intersect_stone_soa_side(inside, &soa, planes.len(), PreparedTools::none())
                .expect("the ray leaves the cube");
        assert_eq!(side, None);
        assert_eq!(
            plain.t.to_bits(),
            intersect_polyhedron_soa(inside, &soa)
                .expect("the same ray")
                .t
                .to_bits()
        );
    }

    /// A stone with up to `SMALL_TOOL_COUNT` tools clears the small event array, not the
    /// 258-boundary one, and more tools still trace correctly through the full array (the
    /// `debug_assert_eq` of `carve_sized` ties each call to this policy).
    #[test]
    fn carve_clears_an_event_array_sized_to_the_tool_count() {
        let small = event_array_len(0);
        assert_eq!(small, 2 * SMALL_TOOL_COUNT + 2);
        assert!(small < 2 * MAX_TOOL_PRIMITIVES + 2);
        for count in 0..=SMALL_TOOL_COUNT {
            assert_eq!(event_array_len(count), small, "{count} tools");
        }
        assert_eq!(
            event_array_len(SMALL_TOOL_COUNT + 1),
            2 * MAX_TOOL_PRIMITIVES + 2
        );

        let planes = unit_cube_planes();
        let groove = ToolPrimitive::ball(Vec3::new(0.0, 0.5, 0.0), 0.2);
        let far = ToolPrimitive::ball(Vec3::new(40.0, 40.0, 40.0), 0.1);
        let ray = Ray {
            origin: Vec3::new(0.0, 2.0, 0.0),
            dir: Vec3::NEG_Y,
        };
        let few = [groove];
        let mut many = vec![far; SMALL_TOOL_COUNT];
        many.push(groove);
        let hit_few = intersect_stone(
            ray,
            StoneGeometry {
                planes: &planes,
                tools: &few,
            },
        );
        let hit_many = intersect_stone(
            ray,
            StoneGeometry {
                planes: &planes,
                tools: &many,
            },
        )
        .expect("the ball is hit");
        let hit_few = hit_few.expect("the ball is hit");
        assert_eq!(hit_few.t.to_bits(), hit_many.t.to_bits());
        assert_eq!(hit_few.facet_idx, planes.len());
        assert_eq!(hit_many.facet_idx, planes.len() + SMALL_TOOL_COUNT);
    }

    #[test]
    fn soa_twin_matches_the_scalar_kernel_with_tools_on_seeded_rays() {
        // The scalar entry prepares its tools per call; the twin reads the prepared set.
        let planes = StandardGemCuts::standard_round_brilliant();
        let tools =
            [
                ToolPrimitive::ball(Vec3::new(0.2, 0.3, 0.1), 0.25),
                ToolPrimitive::frustum(Vec3::new(-0.3, 0.0, 0.2), Vec3::Y, 0.1, 0.2, 0.3)
                    .with_sweep(crate::geometry::tool::ToolSweep::AlongAxis, 0.1, Vec3::ZERO),
            ];
        let soa = crate::optics::raytracer::build_plane_soa(&planes);
        let prepared = PreparedTools::new(&tools);
        let geom = StoneGeometry {
            planes: &planes,
            tools: &tools,
        };
        let mut rng = Rng(0xDEAD_BEEF);
        for i in 0..3_000 {
            let radius = if i % 2 == 0 { 4.0 } else { 0.3 };
            let ray = Ray {
                origin: rng.unit_vec() * radius,
                dir: rng.unit_vec(),
            };
            let a = intersect_stone(ray, geom);
            let b = intersect_stone_soa(ray, &soa, planes.len(), &prepared);
            assert!(same_hit(a, b), "{a:?} vs {b:?}");
        }
    }
}
