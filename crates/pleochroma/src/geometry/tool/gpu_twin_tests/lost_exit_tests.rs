//! The WGSL backward carve (`interior_exit_hit_tools`) and the per-ray tool mask of
//! the forward carve, ported to the host and pinned against the CPU. A child of
//! [`super`], which holds the forward carve port these ports share.

use super::*;

// ---- port of `ct_exit_begin` / `ct_exit_scan_add` / `ct_exit_step` / `ct_exit_found` ----

/// `interior_exit_hit_tools`: the slab loop of `intersect_ray`, then the backward carve, with
/// each tool's closed-form interval standing in for `ct_tool_ray_interval`.
fn gpu_style_lost_exit(
    ray: Ray,
    planes: &[GpuFacetPlane],
    tools: &[ToolPrimitive],
) -> Option<HitRecord> {
    gpu_style_lost_exit_counted(ray, planes, tools).0
}

/// [`gpu_style_lost_exit`] and the [`CarveCounts`] of its walk. The tool mask is built once per
/// ray (each tool's bounding test runs once); a scan visits the tools left in the mask and
/// clears those that are missed or start at or after the walk position, which only shrinks.
fn gpu_style_lost_exit_counted(
    ray: Ray,
    planes: &[GpuFacetPlane],
    tools: &[ToolPrimitive],
) -> (Option<HitRecord>, CarveCounts) {
    let mut counts = CarveCounts::default();
    let hit = lost_exit_with_counts(ray, planes, tools, &mut counts);
    (hit, counts)
}

fn lost_exit_with_counts(
    ray: Ray,
    planes: &[GpuFacetPlane],
    tools: &[ToolPrimitive],
    counts: &mut CarveCounts,
) -> Option<HitRecord> {
    let (mut t_near, mut t_far) = (-1e30_f32, 1e30_f32);
    let (mut far_n, mut far_i) = (Vec3::ZERO, 0_usize);
    for (i, p) in planes.iter().enumerate() {
        let n = Vec3::from_array(p.normal);
        let denom = n.dot(ray.dir);
        let side = p.d + n.dot(ray.origin);
        if denom.abs() > 1e-7 {
            let t = -side / denom;
            if denom < 0.0 {
                t_near = t_near.max(t);
            } else if t < t_far {
                t_far = t;
                far_n = n;
                far_i = i;
            }
        } else if side > 0.0 {
            return None;
        }
    }
    if t_near > t_far {
        return None;
    }
    // `ct_exit_begin`: pos, kind (0 none, 1 far plane, 2 tool), tool index.
    let (mut pos, mut kind, mut kind_k) = (T_FLOOR, 0_u8, 0_usize);
    if t_far <= T_FLOOR {
        pos = t_far;
        kind = 1;
    }
    // The per-ray tool mask (`CtMask`): one bit per tool, four `u32` words.
    let mut mask = [0_u32; 4];
    for (k, tool) in tools.iter().enumerate() {
        counts.reach_tests += 1;
        if ray_may_hit(tool, ray) {
            mask[k >> 5] |= 1 << (k & 31);
        }
    }
    let max_scans = mask.iter().map(|w| w.count_ones()).sum::<u32>();
    for _scan in 0..=max_scans {
        counts.scans += 1;
        // `ct_exit_scan_add` over the tools left in the mask.
        let mut covered: Option<(f32, usize)> = None;
        for (w, mut bits) in mask.into_iter().enumerate() {
            while bits != 0 {
                let k = w * 32 + bits.trailing_zeros() as usize;
                bits &= bits - 1;
                let interval = tools[k].ray_interval(ray);
                counts.interval_evals += 1;
                if counts.scans == 1 {
                    counts.first_scan_evals += 1;
                }
                if let Some((lo, hi)) = interval
                    && lo < pos
                    && pos <= hi
                    && covered.is_none_or(|(best, _)| lo < best)
                {
                    covered = Some((lo, k));
                }
                if interval.is_none_or(|(lo, _)| lo >= pos) {
                    mask[k >> 5] &= !(1 << (k & 31));
                }
            }
        }
        // `ct_exit_step`.
        let Some((lo, k)) = covered else {
            // `ct_exit_found`.
            if kind == 0 || pos <= t_near || pos < -T_FLOOR {
                return None;
            }
            let t = pos.max(0.0);
            return Some(if kind == 1 {
                HitRecord {
                    t,
                    normal: far_n,
                    facet_idx: far_i,
                }
            } else {
                HitRecord {
                    t,
                    // The WGSL evaluates the normal at `e.pos`, before the clamp to 0 that
                    // only `t` takes (the port had used the clamped point).
                    normal: -tools[kind_k].outward_normal(ray.origin + ray.dir * pos),
                    facet_idx: planes.len() + kind_k,
                }
            });
        };
        (pos, kind, kind_k) = (lo, 2, k);
    }
    None
}

/// The backward carve port answers like the CPU's `lost_interior_exit` for restart
/// rays `5e-5` before and after real exits: the same outcome, facet, `t` and normal, over exits
/// through a facet and exits through a tool.
///
/// `t` and the normal agree within the derived twin bound (`twin_t_bound`,
/// `twin_normal_bound`), and the port takes the tool normal at the unclamped exit point as the
/// WGSL and the CPU do (the clamp to 0 applies to `t` only).
#[test]
fn the_backward_carve_port_matches_the_cpu_lost_exit() {
    use crate::optics::raytracer::intersect_stone::{LostExit, lost_interior_exit};
    let planes = cube_planes();
    let soa = build_plane_soa(&planes);
    let mut rng = Rng(0x1A70_0A07);
    let (mut through_tool, mut through_facet) = (0_u32, 0_u32);
    for scene in 0..200_usize {
        let count = 1 + scene % 6;
        let tools: Vec<ToolPrimitive> = (0..count).map(|_| random_tool(&mut rng)).collect();
        let prepared = PreparedTools::new(&tools);
        for _ in 0..200 {
            let ray = Ray {
                origin: rng.unit_vec() * 0.35 * rng.range(0.2, 1.0),
                dir: rng.unit_vec(),
            };
            let Some((hit, Some(false))) =
                intersect_stone_soa_side(ray, &soa, planes.len(), &prepared)
            else {
                continue;
            };
            let point = ray.origin + ray.dir * hit.t;
            for shift in [-5e-5_f32, 5e-5] {
                let restart = Ray {
                    origin: point + ray.dir * shift,
                    dir: ray.dir,
                };
                let cpu = match lost_interior_exit(restart, &soa, planes.len(), &prepared) {
                    LostExit::Exit(hit) => Some(hit),
                    LostExit::Outside => None,
                };
                let port = gpu_style_lost_exit(restart, &planes, &tools);
                match (cpu, port) {
                    (None, None) => {}
                    (Some(c), Some(p)) => {
                        assert_eq!(c.facet_idx, p.facet_idx, "scene {scene} {restart:?}");
                        assert!(
                            same_hit_within_bound(Some(c), Some(p), restart, planes.len(), &tools),
                            "scene {scene}: {c:?} vs {p:?}"
                        );
                        if c.facet_idx >= planes.len() {
                            through_tool += 1;
                        } else {
                            through_facet += 1;
                        }
                    }
                    _ => panic!("scene {scene} {restart:?}: CPU {cpu:?} vs port {port:?}"),
                }
            }
        }
    }
    assert!(through_tool >= 100, "{through_tool} exits through a tool");
    assert!(
        through_facet >= 100,
        "{through_facet} exits through a facet"
    );
}

/// The backward carve: `interior_exit_hit_tools` tests each tool's bounding sphere
/// once per ray, evaluates only the tools the ray touches, and drops from later scans the tools
/// whose interval starts at or after the walk position. Fixture: a cube of half size 1 with 12
/// balls of radius 0.1, three of them in an overlapping chain on the ray's line, which the
/// walk follows back through four scans, and nine far off. The ray starts inside the last ball
/// of the chain, so the walk ends beyond `1e-4` before the origin: no exit, the counts are the
/// point.
#[test]
fn the_backward_carve_tests_each_tool_once_per_ray_and_skips_tools_it_has_walked_past() {
    let planes: Vec<GpuFacetPlane> = cube_planes()
        .into_iter()
        .map(|p| GpuFacetPlane::new(Vec3::from_array(p.normal), -1.0))
        .collect();
    let mut tools: Vec<ToolPrimitive> = [0.0_f32, 0.15, 0.3]
        .into_iter()
        .map(|x| ToolPrimitive::ball(Vec3::new(x, 0.0, 0.0), 0.1))
        .collect();
    for i in 0..9_u8 {
        let x = 0.15f32.mul_add(f32::from(i), -0.6);
        tools.push(ToolPrimitive::ball(Vec3::new(x, 0.6, 0.3), 0.1));
    }
    assert_eq!(tools.len(), 12);
    let ray = Ray {
        origin: Vec3::new(0.35, 0.0, 0.0),
        dir: Vec3::X,
    };
    let (hit, counts) = gpu_style_lost_exit_counted(ray, &planes, &tools);
    assert!(
        hit.is_none(),
        "the walk leaves the origin's neighbourhood: {hit:?}"
    );
    assert_eq!(counts.reach_tests, 12, "once per tool, not once per scan");
    assert_eq!(counts.first_scan_evals, 3, "only the tools on the line");
    assert!(counts.scans >= 3, "the fixture needs scans: {counts:?}");
    // 3 + 3 + 2 + 1 over four scans, where the unmasked loop evaluates the three on the line
    // on every scan.
    assert!(
        counts.interval_evals <= 3 + 3 + 2 + 1,
        "too many interval evaluations: {counts:?}"
    );
    assert!(counts.interval_evals < 3 * counts.scans, "{counts:?}");
}

/// The carve tests each tool's bounding sphere once per ray (not once per scan),
/// evaluates only the tools the ray touches on the first scan, and drops from later scans the
/// tools it has passed. Fixture: a cube of half size 1 with 12 balls of radius 0.1, three of
/// them in an overlapping chain on the ray's line (the walk needs four scans) and nine far off.
#[test]
fn the_gpu_carve_tests_each_tool_once_per_ray_and_skips_tools_behind_the_scan() {
    let planes: Vec<GpuFacetPlane> = cube_planes()
        .into_iter()
        .map(|p| GpuFacetPlane::new(Vec3::from_array(p.normal), -1.0))
        .collect();
    let mut tools: Vec<ToolPrimitive> = [0.0_f32, 0.15, 0.3]
        .into_iter()
        .map(|x| ToolPrimitive::ball(Vec3::new(x, 0.0, 0.0), 0.1))
        .collect();
    for i in 0..9_u8 {
        let x = 0.15f32.mul_add(f32::from(i), -0.6);
        tools.push(ToolPrimitive::ball(Vec3::new(x, 0.6, 0.3), 0.1));
    }
    assert_eq!(tools.len(), 12);
    let ray = Ray {
        origin: Vec3::ZERO,
        dir: Vec3::X,
    };
    let (hit, counts) = gpu_style_intersect_side_counted(ray, &planes, &tools, true);
    let (hit, entering) = hit.expect("the chain ends inside the stone");
    assert_eq!(
        hit.facet_idx,
        planes.len() + 2,
        "the last ball of the chain"
    );
    assert!(entering, "the stone resumes where the chain ends");
    assert!(counts.scans >= 3, "the fixture needs scans: {counts:?}");
    assert_eq!(counts.reach_tests, 12, "once per tool, not once per scan");
    assert_eq!(counts.first_scan_evals, 3, "only the tools on the line");
    // A scan visits the tools left in the mask: the three of the first scan, then each scan
    // drops the tool the scan before it had passed (3 + 3 + 2 + 1 over four scans, where the
    // unmasked loop evaluates the three on the line on every scan).
    assert!(
        counts.interval_evals <= 3 + 3 + 2 + 1,
        "too many interval evaluations: {counts:?}"
    );
    assert!(counts.interval_evals < 3 * counts.scans, "{counts:?}");
}

/// Tool sets of 33 and 65 tools use the second and third mask word; the port still
/// gives the CPU's hit, facet, normal and side bit for bit, and some hits are on tools in those
/// words.
///
/// `t` and normal agree within the derived twin bound (`twin_t_bound`,
/// `twin_normal_bound`); facet and side stay exact.
#[test]
fn the_mask_words_beyond_the_first_give_the_cpu_result() {
    let planes = cube_planes();
    let soa = build_plane_soa(&planes);
    let mut rng = Rng(0x2B7E_1516);
    let (mut past_32, mut past_64) = (0_u32, 0_u32);
    for scene in 0..60_usize {
        let count = if scene % 2 == 0 { 33 } else { 65 };
        let tools: Vec<ToolPrimitive> = (0..count).map(|_| random_tool(&mut rng)).collect();
        let prepared = PreparedTools::new(&tools);
        let geom = StoneGeometry {
            planes: &planes,
            tools: &tools,
        };
        for i in 0..100 {
            let radius = if i % 2 == 0 { 2.5 } else { 0.35 };
            let ray = Ray {
                origin: rng.unit_vec() * radius * rng.range(0.2, 1.0),
                dir: rng.unit_vec(),
            };
            let cpu = intersect_stone(ray, geom);
            let port = gpu_style_intersect_side(ray, &planes, &tools);
            assert!(
                same_hit_within_bound(cpu, port.map(|(hit, _)| hit), ray, planes.len(), &tools),
                "scene {scene} ray {i}: CPU {cpu:?} vs port {port:?}"
            );
            let cpu_side = intersect_stone_soa_side(ray, &soa, planes.len(), &prepared)
                .map(|(_, entering)| entering);
            assert_eq!(port.map(|(_, entering)| Some(entering)), cpu_side);
            if let Some(hit) = cpu.filter(|h| h.facet_idx >= planes.len()) {
                let tool = hit.facet_idx - planes.len();
                past_32 += u32::from(tool >= 32);
                past_64 += u32::from(tool >= 64);
            }
        }
    }
    assert!(past_32 > 0, "no hit on a tool of the second word");
    assert!(past_64 > 0, "no hit on a tool of the third word");
}
