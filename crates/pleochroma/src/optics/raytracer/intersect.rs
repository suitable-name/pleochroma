//! Polyhedron ray intersection (scalar and SIMD/SoA twins) and facet-edge
//! shading-normal rounding.

use super::camera::{HitRecord, Ray};
use crate::geometry::plane::GpuFacetPlane;
use glam::Vec3;

/// `|denom|` at or below this treats a ray as parallel to a slab plane.
///
/// The WGSL twins and the SIMD kernels carry the same literal; a test pins the WGSL copies.
pub(crate) const SLAB_PARALLEL_EPS: f32 = 1e-7;

/// A convex solid's slab interval along a ray, with the planes that bound it.
#[derive(Debug, Clone, Copy)]
pub(super) struct Slab {
    /// The largest entry parameter, `-1e30` while no plane faces the ray.
    pub(super) t_near: f32,
    /// The plane that bounds the interval at `t_near`.
    pub(super) near: Option<usize>,
    /// The smallest exit parameter, `1e30` while no plane faces away from the ray.
    pub(super) t_far: f32,
    /// The plane that bounds the interval at `t_far`.
    pub(super) far: Option<usize>,
}

/// Whether the ray's origin and direction are all finite: the slab scans give a NaN or infinite
/// ray no meaning, so both scans (scalar and `SoA`) answer a miss for it.
fn ray_is_finite(ray: Ray) -> bool {
    ray.origin.is_finite() && ray.dir.is_finite()
}

/// The slab loop of the scalar intersection, returning both ends and both planes instead of
/// choosing between them. `None` when the ray misses.
///
/// `ray.dir` must be unit length: the `1e-7` parallel threshold and the `1e-4` self-hit
/// offsets are distances along a unit direction.
pub(super) fn slab_interval(ray: Ray, planes: &[GpuFacetPlane]) -> Option<Slab> {
    // Every comparison with a NaN is false, so a NaN ray would keep the sentinel
    // interval and come back as a hit at `1e30`, costing the full bounce cap.
    if !ray_is_finite(ray) {
        return None;
    }
    let mut slab = Slab {
        t_near: -1e30,
        near: None,
        t_far: 1e30,
        far: None,
    };
    for (i, p) in planes.iter().enumerate() {
        let n = Vec3::from_array(p.normal);
        let denom = n.dot(ray.dir);
        let side = p.d + n.dot(ray.origin);
        let numer = -side;

        if denom.abs() > SLAB_PARALLEL_EPS {
            let t = numer / denom;
            if denom < 0.0 {
                if t > slab.t_near {
                    slab.t_near = t;
                    slab.near = Some(i);
                }
            } else if t < slab.t_far {
                slab.t_far = t;
                slab.far = Some(i);
            }
        } else if side > 0.0 {
            // Parallel to this plane and outside its half-space: the ray can never enter the
            // solid, so the slab method rejects it outright. Skipping the plane would instead
            // risk a false hit through the remaining planes. An empty plane list never runs
            // this loop, so it keeps the sentinel interval that the furnace check relies on.
            return None;
        }
    }
    // A ray direction entirely outside the solid's half-space intersection leaves the ends crossed.
    (slab.t_near <= slab.t_far).then_some(slab)
}

/// Intersects a ray with the convex solid bounded by `planes`: the entry hit for a ray that
/// starts outside, the exit hit for a ray that starts inside.
///
/// `ray.dir` must be unit length: the `1e-7` parallel threshold and the `1e-4` self-hit
/// offsets are distances along a unit direction.
#[must_use]
pub fn intersect_polyhedron(ray: Ray, planes: &[GpuFacetPlane]) -> Option<HitRecord> {
    let slab = slab_interval(ray, planes)?;
    let normal_of =
        |plane: Option<usize>| plane.map_or(Vec3::ZERO, |i| Vec3::from_array(planes[i].normal));

    if slab.t_near > 1e-4 {
        // Origin is outside the solid: the ray enters through the near (entry) plane.
        Some(HitRecord {
            t: slab.t_near,
            normal: normal_of(slab.near),
            facet_idx: slab.near.unwrap_or(0),
        })
    } else if slab.t_far > 1e-4 {
        // Origin is inside the solid (every entry plane lies behind the ray): the ray
        // exits through the far (exit) plane. Without this branch, any ray currently
        // inside the gem (e.g. after a refraction) would never find its exit facet and
        // intersect_polyhedron would incorrectly report a miss.
        Some(HitRecord {
            t: slab.t_far,
            normal: normal_of(slab.far),
            facet_idx: slab.far.unwrap_or(0),
        })
    } else {
        None
    }
}

/// Builds the [`crate::simd::PlanesSoA32`] arena `intersect_polyhedron_soa` scans.
///
/// An entry point that takes bare planes builds it once per traced ray, not once per bounce.
/// It is `pub` so a batch caller tracing many samples against the same `planes` can build it
/// once and pass it to [`crate::optics::raytracer::trace_spectral_ray_with_finish_soa`].
#[must_use]
pub fn build_plane_soa(planes: &[GpuFacetPlane]) -> crate::simd::PlanesSoA32 {
    crate::simd::PlanesSoA32::from_normals_d(planes.iter().map(|p| (p.normal, p.d)), planes.len())
}

/// Bit-identical SoA/SIMD twin of [`intersect_polyhedron`], see `src/simd.rs`'s
/// determinism contract.
#[must_use]
pub(crate) fn intersect_polyhedron_soa(
    ray: Ray,
    soa: &crate::simd::PlanesSoA32,
) -> Option<HitRecord> {
    intersect_polyhedron_soa_past(ray, soa, 1e-4)
}

/// [`intersect_polyhedron_soa`] with the self-hit distance `floor` in place of `1e-4`: a hit at
/// or before it is the ray's own origin surface.
#[must_use]
pub(crate) fn intersect_polyhedron_soa_past(
    ray: Ray,
    soa: &crate::simd::PlanesSoA32,
    floor: f32,
) -> Option<HitRecord> {
    if !ray_is_finite(ray) {
        return None;
    }
    match crate::simd::slab_scan(soa, ray.origin, ray.dir) {
        crate::simd::SlabScan::Outside => None,
        crate::simd::SlabScan::Slab {
            t_near,
            near_idx,
            t_far,
            far_idx,
        } => {
            if t_near > t_far {
                None
            } else if t_near > floor {
                Some(HitRecord {
                    t: t_near,
                    normal: usize::try_from(near_idx).map_or(Vec3::ZERO, |idx| soa.normal(idx)),
                    facet_idx: usize::try_from(near_idx).unwrap_or(0),
                })
            } else if t_far > floor {
                Some(HitRecord {
                    t: t_far,
                    normal: usize::try_from(far_idx).map_or(Vec3::ZERO, |idx| soa.normal(idx)),
                    facet_idx: usize::try_from(far_idx).unwrap_or(0),
                })
            } else {
                None
            }
        }
    }
}

/// Facet edge rounding: perturbs a flat facet's shading normal near a meet edge, so the
/// soft glint of a rounded cut edge appears. The solid stays flat: [`intersect_polyhedron`]
/// still intersects the sharp planes, and only the normal fed to the Fresnel and refraction
/// calculation changes.
///
/// `planes` are the inward half-space constraints (`n.hit_point + d <= 0`) that define the
/// solid. The nearest plane other than the hit facet's, by signed distance from `hit_point`,
/// is the neighbour whose shared edge the hit approaches. The normal blends toward the angle
/// bisector of the two flat normals as that distance falls to zero, with a `smoothstep` ease
/// over `rounding_radius`, so the facet interior stays exactly flat.
///
/// The bisector is the shared value at the edge: evaluated from either facet, the result
/// converges to the same `normalize(A + B)`, so the shading has no seam.
///
/// `rounding_radius <= 0.0` or NaN (the default of every built-in material is 0) returns
/// `hit_normal` unchanged before any work, so existing scenes stay bit-identical.
///
/// Only the normal is rounded, the hit stays on the sharp facet, so a bent normal can face away
/// from a ray that the facet itself faces. A rounded convex edge has no such state (the ray
/// would meet the round part where it still faces it), so such a normal is not used:
/// `hit_normal` comes back ([`normal_faces_ray`]). `travel` is the direction the ray travels in
/// (the energy direction).
///
/// `pub(crate)` for the GPU check `renderer::gpu::shading_normal_check`, which compares the
/// WGSL twin `shaders/shading_normal.wgsl` against this function.
#[must_use]
pub(crate) fn shading_normal_near_edge(
    planes: &[GpuFacetPlane],
    hit_point: Vec3,
    hit_facet_idx: usize,
    hit_normal: Vec3,
    rounding_radius: f32,
    travel: Vec3,
) -> Vec3 {
    // A NaN radius is off like a non-positive one: it would turn the blend into NaN and the
    // normal into zero. The WGSL twin gates with `!(rounding_radius > 0.0)`.
    if rounding_radius.is_nan() || rounding_radius <= 0.0 {
        return hit_normal;
    }
    let mut nearest_dist = f32::INFINITY;
    let mut nearest_normal = hit_normal;
    for (i, p) in planes.iter().enumerate() {
        if i == hit_facet_idx {
            continue;
        }
        let n = Vec3::from_array(p.normal);
        // Signed distance from `hit_point` to plane `i`, using `intersect_polyhedron`'s
        // own `side = p.d + n.dot(x)` convention (`<= 0` inside/on-boundary): negated so
        // `dist >= 0`, reaching exactly `0.0` at a shared edge with facet `i`.
        let dist = -(p.d + n.dot(hit_point));
        if dist < nearest_dist {
            nearest_dist = dist;
            nearest_normal = n;
        }
    }
    if nearest_dist >= rounding_radius {
        return hit_normal;
    }
    let t = (1.0 - nearest_dist / rounding_radius).clamp(0.0, 1.0);
    let smooth_t = t * t * 2.0f32.mul_add(-t, 3.0);
    let bisector = (hit_normal + nearest_normal).normalize_or_zero();
    let rounded = (hit_normal * (1.0 - smooth_t) + bisector * smooth_t).normalize_or_zero();
    if normal_faces_ray(rounded, hit_normal, travel) {
        rounded
    } else {
        hit_normal
    }
}

/// Whether the bent normal `normal` faces a ray travelling along `travel` the way the facet's
/// own normal does, from inside and from outside alike.
#[must_use]
pub(crate) fn normal_faces_ray(normal: Vec3, facet_normal: Vec3, travel: Vec3) -> bool {
    travel.dot(normal) * travel.dot(facet_normal) > 0.0
}

/// The restart offset of a ray after a facet event.
const RESTART_OFFSET: f32 = 1e-4;
/// How far from a plane the point a ray restarted from may lie and still be on that facet.
const ON_FACET: f32 = 4e-6;
/// Directions closer to parallel than this to a facet are not moved: the set back would not
/// clear the facet.
const CROSSING_COSINE: f32 = 1e-3;

/// Where a ray that left the surface point `point` along `dir` leaves the convex hull of the
/// planes, when it went from that point into the hull; `None` for every other ray.
///
/// A rounded edge is convex: a ray that leaves it outwards has left the stone for good, even
/// where it runs behind the sharp facet, because that corner is what the rounding took away.
/// Cavities lie inside the hull, so this holds with tools too. A point inside the hull that is
/// on no plane (the surface of a cavity) is not such a ray. The WGSL twin is `hull_exit_start`
/// in `05_intersect_and_edge_rounding.wgsl`.
fn hull_exit_start(point: Vec3, dir: Vec3, soa: &crate::simd::PlanesSoA32) -> Option<Vec3> {
    let start = point + RESTART_OFFSET * dir;
    let mut on_surface = false;
    let mut exit = f32::INFINITY;
    for i in 0..soa.len() {
        let (n, d) = (soa.normal(i), soa.offset(i));
        let here = d + n.dot(point);
        if here > ON_FACET || d + n.dot(start) >= 0.0 {
            return None;
        }
        on_surface |= here >= -ON_FACET;
        let along = n.dot(dir);
        if along > SLAB_PARALLEL_EPS {
            exit = exit.min(-here / along);
        }
    }
    (on_surface && exit.is_finite()).then(|| point + (exit.max(0.0) + RESTART_OFFSET) * dir)
}

/// The start of a ray that leaves the surface point `point` outwards along `dir` (an exit leaf,
/// a shadow ray): `point` plus the restart offset, or past the hull for a direction that runs
/// behind the sharp facet ([`hull_exit_start`]).
#[must_use]
pub(crate) fn leaving_origin(point: Vec3, dir: Vec3, soa: &crate::simd::PlanesSoA32) -> Vec3 {
    hull_exit_start(point, dir, soa).unwrap_or_else(|| point + dir * RESTART_OFFSET)
}

/// The restart of the ray after an event on the facet `facet_idx` whose direction crosses that
/// facet against its medium, as a bent normal can send it.
///
/// Inside the stone and crossing outwards: the ray meets the facet again, so it restarts behind
/// the point it left, and that next event runs at the facet's own normal (the bent one does not
/// face it). Where setting it back would leave the stone (at the edge of two facets) it starts
/// on the facet. Outside and crossing inwards: it has left for good and restarts past the hull.
///
/// A stone without edge rounding, a tool surface and a ray on the right side come back
/// unchanged. The WGSL twin is `restart_before_crossed_facet`.
#[must_use]
pub(crate) fn restart_before_crossed_facet(
    ray: Ray,
    inside: bool,
    soa: &crate::simd::PlanesSoA32,
    rounding_radius: f32,
    facet_idx: usize,
) -> Ray {
    if rounding_radius.is_nan() || rounding_radius <= 0.0 || facet_idx >= soa.len() {
        return ray;
    }
    let along = soa.normal(facet_idx).dot(ray.dir);
    let left = ray.origin - RESTART_OFFSET * ray.dir;
    let origin = if inside && along > CROSSING_COSINE {
        let back = ray.origin - 3.0 * RESTART_OFFSET * ray.dir;
        let stays = (0..soa.len()).all(|i| soa.offset(i) + soa.normal(i).dot(back) <= 0.0);
        if stays { back } else { left }
    } else if !inside && along < 0.0 {
        hull_exit_start(left, ray.dir, soa).unwrap_or(ray.origin)
    } else {
        ray.origin
    };
    Ray {
        origin,
        dir: ray.dir,
    }
}

#[cfg(test)]
mod restart_tests;

#[cfg(test)]
mod intersect_polyhedron_parallel_ray_tests {
    use super::*;

    /// A unit cube `[-0.5, 0.5]^3`, as the six axis-aligned facet planes.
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

    /// A ray parallel to the cube's top face (+Y, at y=0.5) and starting above it never enters
    /// the cube. The parallel-plane guard must reject it rather than fall through to the -X face.
    #[test]
    fn ray_parallel_to_and_outside_a_face_never_hits() {
        let planes = unit_cube_planes();
        let ray = Ray {
            origin: Vec3::new(-5.0, 2.0, 0.0),
            dir: Vec3::new(1.0, 0.0, 0.0),
        };
        let hit = intersect_polyhedron(ray, &planes);
        assert!(
            hit.is_none(),
            "a ray parallel to the top face and starting outside it should never hit the cube, got {hit:?}"
        );
    }

    /// The same direction from inside the top and bottom slab (y=0) never trips the guard and
    /// still hits through the -X face: the guard must not reject legitimate hits.
    #[test]
    fn ray_parallel_to_a_face_but_inside_its_half_space_still_hits() {
        let planes = unit_cube_planes();
        let ray = Ray {
            origin: Vec3::new(-5.0, 0.0, 0.0),
            dir: Vec3::new(1.0, 0.0, 0.0),
        };
        let hit = intersect_polyhedron(ray, &planes).expect("ray aimed at the cube should hit");
        assert!((hit.t - 4.5).abs() < 1e-4, "expected t=4.5, got {}", hit.t);
        assert!(
            (hit.normal - Vec3::NEG_X).length() < 1e-5,
            "expected entry through the -X face, got normal {:?}",
            hit.normal
        );
    }

    /// A ray that starts inside the solid gets the EXIT hit (the far plane), as the docs of
    /// `intersect_polyhedron` and `HitRecord` state, not a miss and not the entry plane.
    #[test]
    fn a_ray_starting_inside_the_solid_gets_the_exit_hit() {
        let planes = unit_cube_planes();
        let ray = Ray {
            origin: Vec3::ZERO,
            dir: Vec3::X,
        };
        let hit = intersect_polyhedron(ray, &planes).expect("an inside ray exits the cube");
        assert!((hit.t - 0.5).abs() < 1e-5, "expected t=0.5, got {}", hit.t);
        assert!(
            (hit.normal - Vec3::X).length() < 1e-5,
            "expected exit through the +X face, got normal {:?}",
            hit.normal
        );
    }

    /// An empty plane list returns the `t = 1e30` sentinel hit, never `None`: the furnace
    /// check depends on it (see `renderer::gpu::furnace_check`).
    #[test]
    fn empty_planes_still_returns_the_sentinel_hit_not_none() {
        let ray = Ray {
            origin: Vec3::ZERO,
            dir: Vec3::new(0.0, -1.0, 0.0),
        };
        let hit = intersect_polyhedron(ray, &[]).expect("empty planes must still be Some");
        assert!((hit.t - 1e30).abs() < 1.0);
    }
}

/// Facet edge rounding: tests for
/// [`shading_normal_near_edge`] and the `GemMaterial::edge_rounding_radius` gate in
/// `trace_spectral_ray_inner`'s bounce loop.
#[cfg(test)]
mod edge_rounding_tests {
    use super::{
        super::{
            camera::Camera,
            environment::LightingPreset,
            sampling::hash_u32,
            transport::{TraceRay, trace_spectral_ray},
        },
        *,
    };
    use crate::{geometry::cuts::StandardGemCuts, optics::materials::GemMaterial};

    /// A minimal two-plane "corner" -- normal `(0,1,0)` (`y <= 0`) and normal `(1,0,0)`
    /// (`x <= 0`) -- whose shared edge is the entire line `x=0, y=0`. Not a closed
    /// polyhedron (this function never calls `intersect_polyhedron`, only loops over
    /// `planes`), just enough geometry to exercise the "nearest OTHER plane" logic
    /// directly and predictably.
    fn corner_planes() -> [GpuFacetPlane; 2] {
        [
            GpuFacetPlane {
                normal: [0.0, 1.0, 0.0],
                d: 0.0,
            },
            GpuFacetPlane {
                normal: [1.0, 0.0, 0.0],
                d: 0.0,
            },
        ]
    }

    #[test]
    fn edge_rounding_disabled_by_default_returns_flat_normal_unchanged() {
        let planes = corner_planes();
        let hit_point = Vec3::new(0.0, 0.0, 5.0); // exactly on the shared edge
        for radius in [0.0f32, -1.0, -0.001] {
            let flat = Vec3::new(0.0, 1.0, 0.0);
            let out = shading_normal_near_edge(&planes, hit_point, 0, flat, radius, Vec3::ONE);
            assert_eq!(
                out,
                Vec3::new(0.0, 1.0, 0.0),
                "radius <= 0.0 (radius={radius}) must return the flat normal completely \
                 unchanged"
            );
        }
    }

    /// A NaN radius is "off" like a non-positive one: the flat normal comes back bit for bit.
    #[test]
    fn a_nan_radius_returns_the_flat_normal() {
        let planes = corner_planes();
        let hit_normal = Vec3::new(0.0, 1.0, 0.0);
        let point = Vec3::new(0.0, 0.0, 5.0);
        let out = shading_normal_near_edge(&planes, point, 0, hit_normal, f32::NAN, Vec3::ONE);
        assert_eq!(
            out.to_array().map(f32::to_bits),
            hit_normal.to_array().map(f32::to_bits)
        );
    }

    /// A ray with a NaN or infinite origin or direction is a miss, in the scalar scan
    /// and in its `SoA` twin, not a sentinel hit that would cost the full bounce cap.
    #[test]
    fn a_nan_ray_is_a_miss_in_both_scans() {
        let planes = StandardGemCuts::standard_round_brilliant();
        let soa = build_plane_soa(&planes);
        let down = Vec3::new(0.0, 0.0, -1.0);
        let above = Vec3::new(0.0, 0.0, 5.0);
        for ray in [
            Ray {
                origin: Vec3::new(f32::NAN, 0.0, 5.0),
                dir: down,
            },
            Ray {
                origin: above,
                dir: Vec3::new(f32::NAN, f32::NAN, f32::NAN),
            },
            Ray {
                origin: Vec3::new(f32::INFINITY, 0.0, 5.0),
                dir: down,
            },
            Ray {
                origin: Vec3::new(0.0, f32::NEG_INFINITY, 5.0),
                dir: down,
            },
            Ray {
                origin: above,
                dir: Vec3::new(0.0, f32::INFINITY, -1.0),
            },
            Ray {
                origin: above,
                dir: Vec3::new(f32::NEG_INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY),
            },
        ] {
            assert!(intersect_polyhedron(ray, &planes).is_none(), "scalar scan");
            assert!(slab_interval(ray, &planes).is_none(), "slab interval");
            assert!(intersect_polyhedron_soa(ray, &soa).is_none(), "SoA scan");
        }
        // The finite twin of those rays does hit, so the misses above come from the guard.
        let hit = Ray {
            origin: above,
            dir: down,
        };
        assert!(intersect_polyhedron(hit, &planes).is_some());
        assert!(intersect_polyhedron_soa(hit, &soa).is_some());
    }

    /// An antiparallel neighbour farther away than the radius leaves the flat normal, and a
    /// facet index past the plane list does not panic and gives a unit normal.
    #[test]
    fn degenerate_neighbours_and_indices_stay_well_defined() {
        let planes = [
            GpuFacetPlane {
                normal: [0.0, 1.0, 0.0],
                d: 0.0,
            },
            GpuFacetPlane {
                normal: [0.0, -1.0, 0.0],
                d: -1.0,
            },
        ];
        let hit_normal = Vec3::new(0.0, 1.0, 0.0);
        let point = Vec3::new(0.0, 0.0, 5.0);
        let out = shading_normal_near_edge(&planes, point, 0, hit_normal, 0.5, Vec3::ONE);
        assert_eq!(out, hit_normal);
        let out = shading_normal_near_edge(&planes, point, 99, hit_normal, 0.5, Vec3::ONE);
        assert!(
            (out.length() - 1.0).abs() < 1e-5 || out == hit_normal,
            "{out:?}"
        );
    }

    /// Evaluated from either facet, a hit point on their shared edge gives the same shading
    /// normal: no seam.
    #[test]
    fn edge_rounding_is_continuous_across_a_shared_edge() {
        let planes = corner_planes();
        let hit_point = Vec3::new(0.0, 0.0, 5.0); // on both planes exactly (dist == 0)
        let up = Vec3::new(0.0, 1.0, 0.0);
        let right = Vec3::new(1.0, 0.0, 0.0);
        let from_a = shading_normal_near_edge(&planes, hit_point, 0, up, 1.0, Vec3::ONE);
        let from_b = shading_normal_near_edge(&planes, hit_point, 1, right, 1.0, Vec3::ONE);
        assert!(
            (from_a - from_b).length() < 1e-5,
            "shading normal at a shared edge must agree regardless of which facet was hit: \
             from_a={from_a:?}, from_b={from_b:?}"
        );
        let expected_bisector = Vec3::new(1.0, 1.0, 0.0).normalize();
        assert!(
            (from_a - expected_bisector).length() < 1e-5,
            "at the exact edge, the shading normal should be the angle bisector \
             {expected_bisector:?}, got {from_a:?}"
        );
    }

    #[test]
    fn edge_rounding_leaves_facet_interior_exactly_flat_far_from_any_edge() {
        let planes = corner_planes();
        // On facet 0's own plane (y=0) but far (distance 10) from facet 1's plane.
        let hit_point = Vec3::new(-10.0, 0.0, 5.0);
        let flat = Vec3::new(0.0, 1.0, 0.0);
        let out = shading_normal_near_edge(&planes, hit_point, 0, flat, 1.0, Vec3::ONE);
        assert_eq!(
            out,
            Vec3::new(0.0, 1.0, 0.0),
            "a point far from every other plane (beyond rounding_radius) must return the \
             flat normal exactly unperturbed"
        );
    }

    /// A bent normal that faces away from the arriving ray is not used. Near
    /// the edge of the planes `y <= 0` and `x <= 0` a ray runs towards the first and away from
    /// the second. Fails on a rounding that returns the bent normal whatever the ray does.
    #[test]
    fn a_bent_normal_that_faces_away_from_the_ray_is_not_used() {
        let planes = corner_planes();
        let hit_point = Vec3::new(-0.1, 0.0, 5.0);
        let flat = Vec3::Y;
        let round = |travel| shading_normal_near_edge(&planes, hit_point, 0, flat, 1.0, travel);
        let bent = round(Vec3::ONE);
        assert!(bent.x > 0.5 && bent.y > 0.5, "{bent:?}");
        let away = Vec3::new(-0.9, 0.2, 0.0).normalize();
        for travel in [away, -away] {
            assert_eq!(round(travel), flat, "{travel:?}");
        }
        // Either side of the limit, where the ray is perpendicular to the bent normal.
        let limit = Vec3::new(-bent.y, bent.x, 0.0);
        for side in [1.0, -1.0] {
            let kept = (limit + 1e-3 * bent) * side;
            let dropped = (limit - 1e-3 * bent) * side;
            assert_eq!(round(kept.normalize()), bent, "{kept:?}");
            assert_eq!(round(dropped.normalize()), flat, "{dropped:?}");
        }
    }

    /// A partial-distance case checked against the documented smoothstep formula,
    /// independently re-derived here (not copied from the implementation).
    #[test]
    fn edge_rounding_partial_blend_matches_documented_smoothstep_formula() {
        let planes = corner_planes();
        let radius = 1.0f32;
        let dist_to_other = 0.5f32; // hit_point = (-0.5, 0, 5) is 0.5 from plane 1
        let hit_point = Vec3::new(-dist_to_other, 0.0, 5.0);
        let hit_normal = Vec3::new(0.0, 1.0, 0.0);
        let neighbor_normal = Vec3::new(1.0, 0.0, 0.0);

        let t = (1.0 - dist_to_other / radius).clamp(0.0, 1.0);
        let smooth_t = t * t * 2.0f32.mul_add(-t, 3.0);
        let bisector = (hit_normal + neighbor_normal).normalize();
        let expected = (hit_normal * (1.0 - smooth_t) + bisector * smooth_t).normalize();

        let actual = shading_normal_near_edge(&planes, hit_point, 0, hit_normal, radius, Vec3::ONE);
        assert!(
            (actual - expected).length() < 1e-5,
            "partial-blend result should match the documented smoothstep formula: \
             expected={expected:?}, actual={actual:?}"
        );
    }

    /// A material with `edge_rounding_radius == 0.0` traces bit-identically whether the radius
    /// is the default or set explicitly.
    #[test]
    fn default_off_edge_rounding_is_bit_identical() {
        let planes = StandardGemCuts::standard_round_brilliant();
        let material_default = GemMaterial::diamond();
        assert!(material_default.edge_rounding_radius <= 0.0);
        let material_explicit_zero = material_default.clone().with_edge_rounding(0.0);
        let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
        let env = || LightingPreset::Daylight.studio(1.0, 0.4, 0.35);

        for iy in 0..6usize {
            for ix in 0..6usize {
                let ray = camera.generate_ray(ix as f32, iy as f32, 6.0, 6.0, 0.5, 0.5);
                for s in 0..4u32 {
                    let pixel_id = u32::try_from(iy * 6 + ix).expect("a 6 x 6 grid");
                    let seed = hash_u32(pixel_id ^ hash_u32(s ^ 0x2468_ACE0));
                    let hero_rand = crate::optics::raytracer::unit_from_u32(hash_u32(seed));
                    let trace_ray = TraceRay {
                        initial_ray: ray,
                        max_bounces: 10,
                        environment: env(),
                        rng_seed: seed,
                        hero_rand,
                    };
                    let a = trace_spectral_ray(trace_ray, &planes, &material_default, None);
                    let b = trace_spectral_ray(trace_ray, &planes, &material_explicit_zero, None);
                    assert_eq!(
                        a.to_array(),
                        b.to_array(),
                        "edge_rounding_radius=0.0 (default) vs 0.0 (explicit) must be BIT \
                         identical at pixel ({ix},{iy}) sample {s}"
                    );
                }
            }
        }
    }

    /// A rounded edge must change the face-up appearance measurably, not merely run.
    #[test]
    fn edge_rounding_measurably_changes_face_up_appearance() {
        const SAMPLES_PER_PIXEL: u32 = 128;
        const GRID: usize = 16;

        let planes = StandardGemCuts::standard_round_brilliant();
        let sharp = GemMaterial::diamond();
        let rounded = sharp.clone().with_edge_rounding(0.02);
        let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
        let env = || LightingPreset::RingLights.studio(1.0, 0.85, 0.95);

        let mut sum_sharp = Vec3::ZERO;
        let mut sum_rounded = Vec3::ZERO;
        let mut count = 0u32;
        for iy in 0..GRID {
            for ix in 0..GRID {
                let ray =
                    camera.generate_ray(ix as f32, iy as f32, GRID as f32, GRID as f32, 0.5, 0.5);
                for s in 0..SAMPLES_PER_PIXEL {
                    let pixel_id = u32::try_from(iy * GRID + ix).expect("a small grid");
                    let seed = hash_u32(pixel_id ^ hash_u32(s ^ 0xF00D_CAFE));
                    let hero_rand = crate::optics::raytracer::unit_from_u32(hash_u32(seed));
                    let trace_ray = TraceRay {
                        initial_ray: ray,
                        max_bounces: 12,
                        environment: env(),
                        rng_seed: seed,
                        hero_rand,
                    };
                    sum_sharp += trace_spectral_ray(trace_ray, &planes, &sharp, None);
                    sum_rounded += trace_spectral_ray(trace_ray, &planes, &rounded, None);
                    count += 1;
                }
            }
        }
        let mean_sharp = sum_sharp / count as f32;
        let mean_rounded = sum_rounded / count as f32;
        let delta_y = (mean_rounded.y - mean_sharp.y).abs();
        let relative_change = delta_y / mean_sharp.y.max(1e-6);
        println!(
            "[edge-rounding face-up] sharp Y={:.5} rounded Y={:.5} delta_y={:.5} ({:.2}%) over {count} samples",
            mean_sharp.y,
            mean_rounded.y,
            delta_y,
            100.0 * relative_change
        );
        assert!(
            relative_change > 0.005,
            "rounding meet-point edges should measurably change face-up brightness \
             (>0.5%), not render identically to a perfectly sharp stone -- got {:.4}% \
             (sharp Y={:.5}, rounded Y={:.5})",
            100.0 * relative_change,
            mean_sharp.y,
            mean_rounded.y
        );
    }

    // The edge-rounding white furnace lives in `tests/raytracer_tests/
    // white_furnace_stone_anchors.rs`, where it averages over the stone pixels.
}
