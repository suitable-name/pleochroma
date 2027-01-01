//! Independent analytic fixtures, also dispatched through the real WGSL probe.

use super::{PreparedTool, PreparedTools, ToolKind, ToolPrimitive, ToolSweep};
use crate::{
    cast::f64_to_f32,
    geometry::GpuFacetPlane,
    optics::raytracer::{
        Ray, build_plane_soa,
        intersect_stone::{LostExit, intersect_stone_soa_side, lost_interior_exit},
    },
};
use glam::Vec3;

pub fn cube() -> [GpuFacetPlane; 6] {
    [
        Vec3::X,
        Vec3::NEG_X,
        Vec3::Y,
        Vec3::NEG_Y,
        Vec3::Z,
        Vec3::NEG_Z,
    ]
    .map(|n| GpuFacetPlane::new(n, -0.5))
}

pub struct CarveFixture {
    pub tools: Vec<ToolPrimitive>,
    ranges: Vec<Option<(f64, f64)>>,
}

pub fn carve_fixtures() -> Vec<CarveFixture> {
    let ball = |x, z, r| ToolPrimitive::ball(Vec3::new(x, 0.0, z), r);
    let axial = |z: f32, r: f32| {
        let (z, r) = (f64::from(z), f64::from(r));
        (
            ball(0.0, f64_to_f32(z), f64_to_f32(r)),
            Some((z - r, z + r)),
        )
    };
    let cylinder = ToolPrimitive::cylinder(Vec3::ZERO, Vec3::Z, 0.25, 0.5);
    let thin = 0.5_f32.next_down();
    let mut fixtures = Vec::new();
    let mut add = |entries: &[(ToolPrimitive, Option<(f64, f64)>)]| {
        let (tools, ranges) = entries.iter().copied().unzip();
        fixtures.push(CarveFixture { tools, ranges });
    };
    add(&[axial(0.0, 0.5)]);
    add(&[axial(0.0, thin)]);
    add(&[(cylinder, Some((-0.5, 0.5)))]);
    add(&[axial(0.25, 0.25)]);
    add(&[axial(-0.25, 0.25)]);
    add(&[(ball(0.25, 0.0, 0.25), None)]);
    for right in [axial(0.25, 0.25), axial(0.25_f32.next_up(), 0.25)] {
        let left = axial(-0.25, 0.25);
        add(&[left, right]);
        add(&[right, left]);
    }
    // Same physical exit, different radial profiles and placement order.
    add(&[axial(0.0, 0.25), axial(0.125, 0.125)]);
    add(&[axial(0.125, 0.125), axial(0.0, 0.25)]);
    fixtures
}

pub fn axial_rays() -> impl Iterator<Item = Ray> {
    [2.0_f32, 0.5, 0.50005, 0.49995, 0.25, 0.25005, 0.24995, 0.0]
        .into_iter()
        .flat_map(|z| {
            [-1.0, 1.0].map(|sign| Ray {
                origin: (z * sign) * Vec3::Z,
                dir: -sign * Vec3::Z,
            })
        })
}

#[derive(Clone, Copy, Debug)]
pub struct Surface {
    pub t: f32,
    pub entering: bool,
    pub facet: usize,
    pub normal: Vec3,
}

impl CarveFixture {
    /// Classify the open spans at their midpoints. This oracle uses the set
    /// difference directly, without sorting event types or counting depth.
    pub(crate) fn expected(&self, ray: Ray, recovery: bool) -> Option<Surface> {
        let time = |z: f64| (z - f64::from(ray.origin.z)) / f64::from(ray.dir.z);
        let interval = |(a, b)| {
            let (a, b) = (time(a), time(b));
            (a.min(b), a.max(b))
        };
        let slab = interval((-0.5, 0.5));
        let cutters: Vec<_> = self.ranges.iter().map(|r| r.map(interval)).collect();
        let mut positions = vec![slab.0, slab.1];
        for &(lo, hi) in cutters.iter().flatten() {
            positions.push(lo);
            positions.push(hi);
        }
        positions.sort_unstable_by(f64::total_cmp);
        positions.dedup();
        let solid = |t| {
            slab.0 < t && t < slab.1 && !cutters.iter().flatten().any(|&(lo, hi)| lo < t && t < hi)
        };
        let mut last = None;
        let floor = f64::from(1e-4_f32);
        for (i, &t) in positions.iter().enumerate() {
            let left = i > 0 && solid(f64::midpoint(positions[i - 1], t));
            let right = i + 1 < positions.len() && solid(f64::midpoint(t, positions[i + 1]));
            if left == right {
                continue;
            }
            if recovery && t > floor {
                break;
            }
            if !recovery && t <= floor {
                continue;
            }
            if recovery && (right || t < -floor) {
                last = None;
                continue;
            }
            let n = if right { -ray.dir } else { ray.dir };
            let facet = if (right && t == slab.0) || (!right && t == slab.1) {
                if n.z > 0.0 { 4 } else { 5 }
            } else {
                6 + cutters
                    .iter()
                    .position(|r| r.is_some_and(|(lo, hi)| t == if right { hi } else { lo }))
                    .expect("one cutter bounds the material")
            };
            let surface = Surface {
                t: f64_to_f32(if recovery { t.max(0.0) } else { t }),
                entering: right,
                facet,
                normal: n,
            };
            if !recovery {
                return Some(surface);
            }
            last = Some(surface);
        }
        last
    }
}

#[test]
fn coincident_csg_occupancy_and_lost_exit_match_open_span_oracle() {
    let planes = cube();
    let soa = build_plane_soa(&planes);
    let fixtures = carve_fixtures();
    for scene in &fixtures {
        let prepared = PreparedTools::new(&scene.tools);
        for ray in axial_rays() {
            let hit = intersect_stone_soa_side(ray, &soa, planes.len(), &prepared);
            let lost = lost_interior_exit(ray, &soa, planes.len(), &prepared);
            for (recover, actual) in [
                (false, hit.map(|(h, side)| (h, side.unwrap()))),
                (
                    true,
                    match lost {
                        LostExit::Outside => None,
                        LostExit::Exit(h) => Some((h, false)),
                    },
                ),
            ] {
                let want = scene.expected(ray, recover);
                assert_eq!(
                    actual.is_some(),
                    want.is_some(),
                    "{ray:?}, recovery={recover}"
                );
                if let (Some((h, side)), Some(want)) = (actual, want) {
                    assert_eq!((h.facet_idx, side), (want.facet, want.entering), "{ray:?}");
                    assert_eq!(h.normal, want.normal, "{ray:?}");
                    assert!(
                        (h.t - want.t).abs() <= 2.0 * f32::EPSILON * want.t.abs(),
                        "{ray:?}, actual={}, expected={}",
                        h.t,
                        want.t
                    );
                }
            }
        }
    }
    // The other event order would see the slab entry before applying the coincident tool entry.
    let first = axial_rays().next().unwrap();
    let slab_entry = 1.5_f32;
    assert_eq!(
        fixtures[0].tools[0].ray_interval(first).unwrap().0,
        slab_entry
    );
    assert!(slab_entry > 1e-4 && fixtures[0].expected(first, false).is_none());
    // The thin control has the same rounded entry parameter but real material.
    assert_eq!(
        fixtures[1].tools[0].ray_interval(first).unwrap().0,
        slab_entry
    );
    assert!(fixtures[1].expected(first, false).is_some());
}

pub struct RootFixture {
    pub tool: ToolPrimitive,
    pub ray: Ray,
    pub span: Option<(f64, f64)>,
}

impl RootFixture {
    pub(crate) fn error_scale(&self, lo: f64, hi: f64, regular_floor: f64) -> f64 {
        let size = f64::from(self.tool.axis[3].max(self.tool.origin[3]));
        let t_scale = lo.abs().max(hi.abs());
        if (1e-14..=1e14).contains(&size) {
            t_scale.max(regular_floor)
        } else {
            // A fixed absolute floor would accept even a zero-length chord
            // when the entire calibrated fixture is very small.
            t_scale.max(size)
        }
    }
}

pub fn root_fixtures() -> Vec<RootFixture> {
    let mut fixtures = Vec::new();
    let mut add = |tool, origin, dir, span| {
        fixtures.push(RootFixture {
            tool,
            ray: Ray { origin, dir },
            span,
        });
    };
    for scale in [0.0625_f32, 1.0, 8.0] {
        let r = 0.001 * scale;
        let ball = ToolPrimitive::ball(Vec3::ZERO, r);
        for origin in [0.0_f32, 4.0 * scale, 64.0 * scale] {
            for x in [0.0_f32, r.next_down(), r, r.next_up()] {
                let r64 = f64::from(r);
                let x64 = f64::from(x);
                let c = x64.mul_add(x64, -(r64 * r64));
                let t = f64::from(origin);
                let span = (c < 0.0).then(|| (t - (-c).sqrt(), t + (-c).sqrt()));
                add(ball, Vec3::new(x, 0.0, origin), Vec3::NEG_Z, span);
            }
        }
        let r = 0.0001 * scale;
        let dir = Vec3::new(0.0002, 0.0, 1.0);
        let half = f64::from(r) / f64::from(dir.x);
        let cutter = ToolPrimitive::cylinder(Vec3::ZERO, Vec3::Z, r, scale);
        add(cutter, Vec3::ZERO, dir, Some((-half, half)));
        let shift = 8.0 * scale;
        add(
            cutter,
            -dir * shift,
            dir,
            Some((f64::from(shift) - half, f64::from(shift) + half)),
        );
        add(
            cutter,
            Vec3::ZERO,
            Vec3::Z,
            Some((-f64::from(scale), f64::from(scale))),
        );
    }
    // The exact closest point is (1/2, -3/8, 0), with length 5/8.
    // The ray direction (3/4, 1, 0) has length 5/4.
    let near = Vec3::new(0.5, -0.375, 0.0);
    let tangent_dir = Vec3::new(0.75, 1.0, 0.0);
    let exact = 0.625_f32;
    for travel in [0.0_f32, 4.0, 128.0] {
        for radius in [exact.next_down(), exact, exact.next_up()] {
            let r = f64::from(radius);
            let half = (r.mul_add(r, -0.625_f64.powi(2)).max(0.0)).sqrt() / 1.25;
            let t = f64::from(travel);
            let span = (half > 0.0).then_some((t - half, t + half));
            add(
                ToolPrimitive::ball(Vec3::ZERO, radius),
                near - tangent_dir * travel,
                tangent_dir,
                span,
            );
        }
    }
    swept_and_cone_fixtures(&mut fixtures);
    fixtures
}

/// The swept-capsule, across-axis, frustum-scale and cone fixtures of
/// [`root_fixtures`], appended to `fixtures`.
fn swept_and_cone_fixtures(fixtures: &mut Vec<RootFixture>) {
    let mut add = |tool, origin, dir, span| {
        fixtures.push(RootFixture {
            tool,
            ray: Ray { origin, dir },
            span,
        });
    };
    let remote = Vec3::Z * 16_777_216.0;
    let capsule =
        ToolPrimitive::ball(remote, 0.125).with_sweep(ToolSweep::AlongAxis, 0.25, Vec3::ZERO);
    let far_cylinder = ToolPrimitive::cylinder(remote, Vec3::Z, 0.125, 0.125).with_sweep(
        ToolSweep::AlongAxis,
        0.25,
        Vec3::ZERO,
    );
    for tool in [capsule, far_cylinder] {
        assert!(tool.contains(remote + Vec3::X * 0.0625));
        assert!(!tool.contains(remote + Vec3::X * 0.25));
        add(tool, remote, Vec3::Z, Some((-0.375, 0.375)));
    }
    let off_perpendicular = Vec3::new(1.0, 0.0, 0.00005);
    let across = ToolPrimitive::ball(Vec3::ZERO, 0.125).with_sweep(
        ToolSweep::AcrossAxis,
        0.25,
        off_perpendicular,
    );
    assert!(across.validate().is_ok());
    assert!(across.contains(Vec3::new(0.25, 0.0, -0.125)));
    add(across, Vec3::X * 0.25, Vec3::Z, Some((-0.125, 0.125)));

    for scale in [1e-22, 1e25] {
        let tool = ToolPrimitive::frustum(Vec3::ZERO, Vec3::Z, 0.5 * scale, scale, scale);
        assert!(tool.validate().is_ok());
        let mid_radius = f64::midpoint(f64::from(tool.profile[0]), f64::from(tool.profile[1]));
        add(tool, Vec3::ZERO, Vec3::X, Some((-mid_radius, mid_radius)));
    }

    let cone = ToolPrimitive::frustum(Vec3::ZERO, Vec3::Z, 0.0, 2.0, 1.0);
    let near_generator_start = Vec3::new(-0.499_95, 0.0, -0.5);
    let near_generator = Vec3::new(-1.000_1, 0.0, 1.0);
    let span = cone_span(near_generator_start, near_generator);
    assert!(span.is_some_and(|(lo, hi)| lo < 0.0 && hi > 0.25 && hi < 0.75));
    add(cone, near_generator_start, near_generator, span);
    for origin in [Vec3::new(0.0, 0.0, -4.0), Vec3::new(0.2, 0.0, -1.0)] {
        for dir in [
            Vec3::Z,
            Vec3::new(0.999_9, 0.0, 1.0),
            Vec3::new(1.0, 0.0, 1.0),
        ] {
            add(cone, origin, dir, cone_span(origin, dir));
        }
    }
}

/// Along these rays the radial coordinate is |x|, so the cone constraints
/// are four linear half-spaces. No quadratic solver enters the reference.
fn cone_span(o: Vec3, d: Vec3) -> Option<(f64, f64)> {
    let (x, z, dx, dz) = (
        f64::from(o.x),
        f64::from(o.z),
        f64::from(d.x),
        f64::from(d.z),
    );
    let mut lo = f64::NEG_INFINITY;
    let mut hi = f64::INFINITY;
    for (offset, speed) in [
        (z - 1.0, dz),
        (-z - 1.0, -dz),
        (x - z - 1.0, dx - dz),
        (-x - z - 1.0, -dx - dz),
    ] {
        if speed > 0.0 {
            hi = hi.min(-offset / speed);
        } else if speed < 0.0 {
            lo = lo.max(-offset / speed);
        } else if offset >= 0.0 {
            return None;
        }
    }
    (lo < hi).then_some((lo, hi))
}

fn endpoint_residual(case: &RootFixture, t: f64) -> f64 {
    let origin = case.ray.origin.as_dvec3() - case.tool.centre().as_dvec3();
    let mut point = origin + case.ray.dir.as_dvec3() * t;
    let r = f64::from(case.tool.origin[3]);
    let along = if case.tool.sweep() == Some(ToolSweep::AlongAxis) {
        f64::from(case.tool.profile[2])
    } else {
        0.0
    };
    let half = f64::from(case.tool.axis[3]) + along;
    if case.tool.kind() == Some(ToolKind::Ball) {
        if case.tool.sweep() == Some(ToolSweep::AcrossAxis) {
            let stroke = f64::from(case.tool.profile[2]);
            point.x -= point.x.clamp(-stroke, stroke);
        } else {
            point.z -= point.z.clamp(-along, along);
        }
        return (point.length() - r).abs();
    }
    let rho = point.x.hypot(point.y);
    let side = if case.tool.kind() == Some(ToolKind::Cylinder) {
        r
    } else {
        let (r0, r1) = (
            f64::from(case.tool.profile[0]),
            f64::from(case.tool.profile[1]),
        );
        r0 + (r1 - r0) * (point.z + half) / (2.0 * half)
    };
    (rho - side).abs().min((point.z.abs() - half).abs())
}

pub fn cylinder_normal_fixture() -> (ToolPrimitive, [(Ray, f32, Vec3); 2]) {
    let cylinder = ToolPrimitive::cylinder(Vec3::ZERO, Vec3::Z, 0.0001, 1.0);
    let skew = Vec3::new(0.0002, 0.0, 1.0);
    (
        cylinder,
        [
            (
                Ray {
                    origin: -0.25 * skew,
                    dir: skew,
                },
                0.75,
                Vec3::NEG_X,
            ),
            (
                Ray {
                    origin: -Vec3::Z * 0.25,
                    dir: Vec3::Z,
                },
                1.25,
                Vec3::NEG_Z,
            ),
        ],
    )
}

#[test]
fn conditioned_cutter_side_and_cap_resolve_to_the_physical_normal() {
    let (tool, rays) = cylinder_normal_fixture();
    let planes = cube().map(|p| GpuFacetPlane { d: -2.0, ..p });
    let arena = build_plane_soa(&planes);
    let tools = PreparedTools::new(&[tool]);
    for (ray, time, normal) in rays {
        let (hit, entering) = intersect_stone_soa_side(ray, &arena, planes.len(), &tools).unwrap();
        assert_eq!((entering, hit.facet_idx), (Some(true), planes.len()));
        assert!((hit.t - time).abs() <= 2.0 * f32::EPSILON);
        assert!(hit.normal.distance(normal) <= f32::EPSILON);
    }
}

#[test]
fn conditioned_cutter_roots_match_independent_local_geometry() {
    for case in root_fixtures() {
        let actual = PreparedTool::new(case.tool).ray_interval_precise(case.ray);
        assert_eq!(
            actual.is_some(),
            case.span.is_some(),
            "{:?} {:?}",
            case.tool,
            case.ray
        );
        if let (Some((a, b)), Some((lo, hi))) = (actual, case.span) {
            let tolerance = 2e-10 * case.error_scale(lo, hi, 0.0001);
            assert!(
                (a - lo).abs() <= tolerance && (b - hi).abs() <= tolerance,
                "{:?} {:?}: {a}..{b}, expected {lo}..{hi}",
                case.tool,
                case.ray
            );
            assert!(endpoint_residual(&case, a).max(endpoint_residual(&case, b)) <= tolerance);
        }
    }
    let old_a = 0.0002_f32.powi(2);
    assert!(old_a < 1e-7 && 0.0001_f32 / 0.0002 == 0.5);
    let old_c = 0.001_f32.mul_add(-0.001, 16.0);
    assert!(4.0_f32.mul_add(4.0, -old_c) < 1e-7 * (16.0 + old_c.abs()));
}

pub fn profiles() -> Vec<ToolPrimitive> {
    let mut result = Vec::new();
    for [rn, rim, rp] in [
        [0.0, 1.0, 2.0],
        [2.0, 1.0, 0.0],
        [1.5, 1.5, 0.5],
        [0.5, 1.5, 1.5],
        [1.0, 1.0, 1.0],
        [0.25, 1.5, 0.5],
    ] {
        for axis in [Vec3::Z, Vec3::NEG_Z] {
            for stroke in [0.25, 0.0] {
                let mut tool = ToolPrimitive::bicone(Vec3::ZERO, axis, rim, 1.0).with_sweep(
                    ToolSweep::AlongAxis,
                    stroke,
                    Vec3::ZERO,
                );
                tool.profile[0] = rn;
                tool.profile[1] = rp;
                result.push(tool);
            }
        }
    }
    result
}

pub fn sections(tool: &ToolPrimitive) -> impl Iterator<Item = (f32, Option<f64>)> + '_ {
    let h = tool.axis[3];
    let s = tool.profile[2];
    [-h - s, -h + s, -s, 0.0, s, h - s, h + s, -0.5, 0.5, 1.0]
        .into_iter()
        .flat_map(|z| [z.next_down(), z, z.next_up()])
        .map(|z| (z, maximum_at(tool, f64::from(z))))
}

fn maximum_at(tool: &ToolPrimitive, z: f64) -> Option<f64> {
    let (h, s) = (f64::from(tool.axis[3]), f64::from(tool.profile[2]));
    let lo = (z - s).max(-h);
    let hi = (z + s).min(h);
    if lo > hi {
        return None;
    }
    let (left, rim, right) = (
        f64::from(tool.profile[0]),
        f64::from(tool.origin[3]),
        f64::from(tool.profile[1]),
    );
    let r = |a: f64| {
        if a < 0.0 {
            ((a + h) / h).mul_add(rim - left, left)
        } else {
            (a / h).mul_add(right - rim, rim)
        }
    };
    Some(
        r(lo)
            .max(r(hi))
            .max(if lo <= 0.0 && hi >= 0.0 { rim } else { 0.0 }),
    )
}

#[test]
fn bicone_validation_resolves_a_one_ulp_concavity_violation() {
    use super::ToolPrimitiveError;

    let mut invalid = ToolPrimitive::bicone(Vec3::ZERO, Vec3::Z, 1.0, 1.0);
    invalid.profile[0] = 1.0;
    invalid.profile[1] = 1.0_f32.next_up();
    assert_eq!(invalid.profile[0] + invalid.profile[1], 2.0);
    assert_eq!(
        invalid.validate(),
        Err(ToolPrimitiveError::InconsistentRadii)
    );
    let large = f32::MAX * 0.25;
    let mut valid = ToolPrimitive::bicone(Vec3::ZERO, Vec3::Z, large, large);
    valid.profile[1] = 2.0 * large;
    assert!(valid.validate().is_ok());
    let oversized = valid.with_sweep(ToolSweep::AlongAxis, f32::MAX, Vec3::ZERO);
    assert_eq!(
        oversized.validate(),
        Err(ToolPrimitiveError::UnrepresentableExtent)
    );
}

#[test]
fn axial_cutter_envelope_matches_the_maximum_over_translations() {
    for tool in profiles() {
        assert_eq!(tool.kind(), Some(ToolKind::Bicone));
        assert!(tool.validate().is_ok());
        let profile = tool.cutting_profile();
        let profile = profile.as_ref();
        for (z, expect) in sections(&tool) {
            let actual = profile.windows(2).find_map(|s| {
                let [(lo, a), (hi, b)] = [s[0], s[1]];
                let z = f64::from(z);
                (lo <= z && z <= hi).then_some(((z - lo) / (hi - lo)).mul_add(b - a, a))
            });
            assert_eq!(actual.is_some(), expect.is_some(), "{tool:?} z={z}");
            if let (Some(r), Some(want)) = (actual, expect) {
                assert!((r - want).abs() <= 8.0 * f64::EPSILON, "{tool:?} z={z}");
                let origin = Vec3::Z * (tool.axis[2] * z);
                let span = tool.ray_interval(Ray {
                    origin,
                    dir: Vec3::X,
                });
                if want > 0.0 {
                    let (lo, hi) = span.expect("a section of positive radius");
                    assert!((f64::from(lo) + want).abs() <= 2e-7);
                    assert!((f64::from(hi) - want).abs() <= 2e-7);
                    assert!(tool.contains(origin + Vec3::X * f64_to_f32(0.5 * want)));
                }
            }
        }
    }
    let tool = profiles()[0];
    assert!(tool.contains(Vec3::new(1.0, 0.0, 1.0)));
    // A central-plateau tessellation would connect (0.25, 1) to (1.25, 2).
    assert_ne!(maximum_at(&tool, 1.0), Some(1.75));
}
