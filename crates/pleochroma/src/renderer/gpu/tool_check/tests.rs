//! Tests of the concave-stone GPU self-tests; see the parent module.

use super::*;
use crate::renderer::gpu::{merge_tests::renderer_or_skip, test_support::context_or_skip};

#[test]
fn scenarios_cover_every_kind_and_sweep() {
    let all = scenarios();
    assert_eq!(all.len(), KINDS.len() * SWEEPS.len() + 1);
    for (name, tools) in &all {
        for tool in tools {
            assert_eq!(tool.validate(), Ok(()), "{name}");
        }
    }
}

/// Every kind with a reciprocating sweep whose half-stroke is NEGATIVE. `validate` rejects such a
/// tool, but the packer uploads it as it is; the CPU then does not sweep (`stroke > 0`), and the
/// shader's bounding reach `ct_reach` must not shrink below the unswept tool's own extent.
fn negative_stroke_scenarios() -> Vec<(String, Vec<ToolPrimitive>)> {
    let axis = Vec3::new(0.3, 0.9, 0.4).normalize();
    let mut out = Vec::new();
    for (kind_name, kind) in KINDS {
        for (sweep_name, sweep) in [
            ("along-axis", ToolSweep::AlongAxis),
            ("across-axis", ToolSweep::AcrossAxis),
        ] {
            let base = make_tool(kind, ToolSweep::None, Vec3::new(0.3, 0.2, 0.15), axis);
            let own = Vec3::new(base.axis[0], base.axis[1], base.axis[2]);
            let tool = base.with_sweep(sweep, -0.2, own.any_orthonormal_vector());
            out.push((
                format!("{kind_name} {sweep_name} negative stroke"),
                vec![tool],
            ));
        }
    }
    out
}

/// The bank above really carries a negative stroke with a sweep kind set.
#[test]
fn the_negative_stroke_scenarios_hold_negative_strokes() {
    let all = negative_stroke_scenarios();
    assert_eq!(all.len(), KINDS.len() * 2);
    for (name, tools) in &all {
        for tool in tools {
            assert!(tool.profile[2] < 0.0, "{name}");
            assert_ne!(tool.sweep_kind, 0, "{name}");
            assert!(tool.validate().is_err(), "{name}");
        }
    }
}

/// A tool with a negative stroke is intersected, contained and shaded on the GPU
/// as on the CPU, which does not sweep it. Before `ct_reach` took `max(stroke, 0)` the reach
/// shrank by the stroke and the GPU missed hits near the tool's ends. Fails without an adapter
/// under `PLEOCHROMA_REQUIRE_GPU=1`.
#[test]
fn gpu_tools_with_a_negative_stroke_reach_like_the_cpu() {
    let Some(ctx) = context_or_skip("gpu_tools_with_a_negative_stroke_reach_like_the_cpu") else {
        return;
    };
    let planes = StandardGemCuts::standard_round_brilliant();
    let probe = ToolProbe::new(&ctx);
    let mut rng = Rng(0x5712_0CE5);
    let mut result = ToolCheckResult::default();
    for (name, tools) in negative_stroke_scenarios() {
        check_scenario(&probe, &name, &planes, &tools, &mut rng, &mut result)
            .expect("the tool check scenario runs");
    }
    ctx.check_no_failure("tool_check negative stroke")
        .expect("the tool check negative stroke recorded no GPU failure");
    assert!(result.passed(), "{:#?}", result.mismatches);
    assert!(result.tool_hits > 500, "{} tool hits", result.tool_hits);
}

/// The plane count the kernel derives (`scene_plane_count`, probe mode 3) is the
/// real plane count for the right tool count, and `total - min(5 * num_tools, total)` for a count
/// that is too large (zero, not a wrapped 4 billion). Fails without an adapter under
/// `PLEOCHROMA_REQUIRE_GPU=1`.
#[test]
fn gpu_plane_count_does_not_wrap_for_a_too_large_tool_count() {
    let Some(ctx) = context_or_skip("gpu_plane_count_does_not_wrap_for_a_too_large_tool_count")
    else {
        return;
    };
    let planes = StandardGemCuts::standard_round_brilliant();
    let tools = make_tool(
        ToolKind::Ball,
        ToolSweep::None,
        Vec3::new(0.3, 0.2, 0.15),
        Vec3::Z,
    );
    let tools = [tools];
    let total = planes.len() + crate::geometry::tool::TOOL_RECORD_VECS * tools.len();
    let probe = ToolProbe::new(&ctx);
    let query = [ProbeCase {
        origin: [0.0; 4],
        dir: [0.0; 4],
        mode: [3, 0, 0, 0],
        travel: [0.0; 4],
    }];
    for tool_count in [1u32, 2, 3, 40, 1_000, 1_000_000] {
        let outs = probe
            .run_with_tool_count(&planes, &tools, &query, tool_count)
            .expect("the tool count probe runs");
        let records = crate::geometry::tool::TOOL_RECORD_VECS * tool_count as usize;
        let expected = total - records.min(total);
        assert!(
            (outs[0].a[0] - expected as f32).abs() < 0.5,
            "num_tools {tool_count}: plane count {}, expected {expected}",
            outs[0].a[0]
        );
        assert!((outs[0].a[1] - total as f32).abs() < 0.5, "arrayLength");
    }
    ctx.check_no_failure("tool_check plane count")
        .expect("the tool check plane count recorded no GPU failure");
}

/// Per tool primitive (cylinder, cone, ball, disc; plunge and both reciprocating
/// sweeps) the megakernel's intersection, containment and shading-normal agree with the
/// CPU, one scene of mixed tools included.
#[test]
fn gpu_tool_intersection_matches_cpu_for_every_primitive() {
    let Some(ctx) = context_or_skip("gpu_tool_intersection_matches_cpu_for_every_primitive") else {
        return;
    };
    let result = run(&ctx).expect("the tool check runs");
    println!(
        "tool check: {} compared, {} knife-edge excluded, {} tool hits, {} rim-wedge rays, {} \
         mismatches",
        result.compared,
        result.excluded_knife_edge,
        result.tool_hits,
        result.rim_wedge_rays,
        result.total_mismatches
    );
    assert!(result.passed(), "{:#?}", result.mismatches);
    assert!(
        result.rim_wedge_rays > 0,
        "no rim-wedge restart ray survived the knife-edge filter"
    );
    assert!(
        result.tool_hits > 1_500,
        "the scenarios must exercise tool surfaces ({} hits)",
        result.tool_hits
    );
    assert!(
        result.excluded_knife_edge * 10 < result.compared,
        "too many knife-edge exclusions: {} of {}",
        result.excluded_knife_edge,
        result.compared
    );
}

/// A concave stone rendered through the whole megakernel path shows the CPU's tool
/// effect: cut minus flat agrees within 25 %, the cut is not the flat stone, and the
/// total brightness agrees within 3 %.
#[test]
fn gpu_concave_image_reproduces_the_cpu_tool_effect() {
    let Some(mut renderer) = renderer_or_skip("gpu_concave_image_reproduces_the_cpu_tool_effect")
    else {
        return;
    };
    let r = run_image_comparison(&mut renderer).expect("the GPU renders the concave scene");
    println!("{r:?}");
    let effect = r.cpu_effect();
    assert!(
        effect.abs() > 0.01 * r.cpu_flat_mean,
        "test premise: the tools must visibly change the CPU image ({r:?})"
    );
    assert!(
        (r.gpu_effect() - effect).abs() <= 0.25 * effect.abs(),
        "GPU tool effect {} vs CPU {effect} ({r:?})",
        r.gpu_effect()
    );
    assert!(
        (r.gpu_cut_mean - r.cpu_cut_mean).abs() <= 0.03 * r.cpu_cut_mean,
        "GPU cut mean vs CPU ({r:?})"
    );
    // Per quadrant, so a tool effect that lands in the wrong part of the frame (a mirrored
    // groove, a displaced dimple) cannot average out. The tolerance is the whole-frame rule's
    // absolute size (25 % of the whole-frame CPU effect) applied to each quadrant; it was not
    // measured per quadrant, so a first run may need a re-measure.
    for (quadrant, (gpu, cpu)) in r
        .gpu_quadrant_effect
        .iter()
        .zip(&r.cpu_quadrant_effect)
        .enumerate()
    {
        assert!(
            (gpu - cpu).abs() <= 0.25 * effect.abs(),
            "quadrant {quadrant}: GPU tool effect {gpu} vs CPU {cpu} ({r:?})"
        );
    }
}

/// Up to 2000 restart rays of `planes`, each `5e-5` before a real exit of the stone, and the
/// number of candidates dropped as knife edges (two facing planes at the same distance).
fn restart_rays_short_of_an_exit(planes: &[GpuFacetPlane]) -> (Vec<Ray>, usize) {
    use crate::optics::raytracer::intersect::intersect_polyhedron_soa;
    let soa = build_plane_soa(planes);
    let mut rng = Rng(0x1A70_0C07);
    let mut rays = Vec::new();
    let mut excluded = 0_usize;
    let mut attempts = 0_usize;
    while rays.len() < 2_000 && attempts < 400_000 {
        attempts += 1;
        let origin = rng.unit_vec() * rng.range(0.05, 0.5);
        if !inside_planes(planes, origin) {
            continue;
        }
        let first = Ray {
            origin,
            dir: rng.unit_vec(),
        };
        let Some(exit) = intersect_polyhedron_soa(first, &soa) else {
            continue;
        };
        let restart = Ray {
            origin: first.origin + first.dir * (exit.t - 5e-5),
            dir: first.dir,
        };
        if intersect_polyhedron_soa(restart, &soa).is_some() {
            continue;
        }
        let mut distances: Vec<f32> = planes
            .iter()
            .filter_map(|plane| {
                let n = Vec3::from_array(plane.normal);
                let denom = n.dot(restart.dir);
                (denom > 1e-7).then(|| -(plane.d + n.dot(restart.origin)) / denom)
            })
            .filter(|t| *t >= -1e-4)
            .map(|t| t.max(0.0))
            .collect();
        distances.sort_by(f32::total_cmp);
        if distances.len() > 1 && distances[1] - distances[0] < 1e-6 {
            excluded += 1;
            continue;
        }
        rays.push(restart);
    }
    (rays, excluded)
}

/// The megakernel's `interior_exit_hit` (probe mode 5) answers like the CPU's
/// `nearest_facing_plane_exit` for a ray just short of a facet: on the fixed rays of the CPU
/// tests (a cube, a lone plane at the parallel guard) and on 2000 restart rays `5e-5` before an
/// exit of the round brilliant. Fails without an adapter under `PLEOCHROMA_REQUIRE_GPU=1`.
#[test]
fn gpu_interior_exit_of_a_ray_just_short_of_a_facet_matches_the_cpu() {
    use crate::optics::raytracer::nearest_facing_plane_exit;
    let Some(ctx) =
        context_or_skip("gpu_interior_exit_of_a_ray_just_short_of_a_facet_matches_the_cpu")
    else {
        return;
    };
    let probe = ToolProbe::new(&ctx);
    let run = |planes: &[GpuFacetPlane], rays: &[Ray]| -> Vec<ProbeOut> {
        let cases: Vec<ProbeCase> = rays.iter().copied().map(ProbeCase::interior_exit).collect();
        probe.run(planes, &[], &cases).expect("the probe runs")
    };
    let ray = |origin: Vec3, dir: Vec3| Ray { origin, dir };

    // Stone A: the unit cube.
    let cube: Vec<GpuFacetPlane> = [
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
    let at = |x: f32| ray(Vec3::new(x, 0.1, -0.2), Vec3::X);
    let outs = run(&cube, &[at(0.49995), at(0.50003), at(0.50009), at(0.50011)]);
    assert!(outs[0].a[0] > 0.5 && outs[0].a[2] == 0.0, "{:?}", outs[0].a);
    assert!((outs[0].a[1] - 5e-5).abs() < 1e-6, "t = {}", outs[0].a[1]);
    assert_eq!(outs[0].b[..3], [1.0, 0.0, 0.0]);
    assert!(outs[1].a[0] > 0.5 && outs[1].a[1] == 0.0 && outs[1].a[2] == 0.0);
    assert!(outs[2].a[0] > 0.5 && outs[2].a[1] == 0.0);
    assert!(outs[3].a[0] < 0.5, "beyond the restart offset");
    for out in &outs {
        assert_eq!(out.a[3], 0.0, "the planar rule reports no side");
    }

    // One plane, and rays near the parallel guard.
    let lone = [GpuFacetPlane::new(Vec3::X, -0.5)];
    let along = |dx: f32| ray(Vec3::ZERO, Vec3::new(dx, 1.0, 0.0));
    let just_above = f32::from_bits(1e-7f32.to_bits() + 1);
    let dxs = [0.0, 1e-8, 1e-7, -1e-3, just_above];
    let rays: Vec<Ray> = dxs.iter().map(|&dx| along(dx)).collect();
    let outs = run(&lone, &rays);
    for (dx, out) in dxs[..4].iter().zip(&outs) {
        assert!(out.a[0] < 0.5, "dx {dx}: no hit expected, got {:?}", out.a);
    }
    assert!(outs[4].a[0] > 0.5, "one float above the guard");
    assert!(
        outs[4].a[1].is_finite() && outs[4].a[1] > 1.0e6,
        "{}",
        outs[4].a[1]
    );

    // Stone B: the round brilliant, restart rays just short of a real exit.
    let planes = StandardGemCuts::standard_round_brilliant();
    let (rays, excluded) = restart_rays_short_of_an_exit(&planes);
    let outs = run(&planes, &rays);
    let mut mismatches = Vec::new();
    for (ray, out) in rays.iter().zip(&outs) {
        let cpu = nearest_facing_plane_exit(&planes, *ray);
        let same = cpu.map_or(out.a[0] < 0.5, |c| {
            out.a[0] > 0.5
                && crate::cast::f32_to_usize(out.a[2]) == c.facet_idx
                && (out.a[1] - c.t).abs() < 1e-6
                && out.b[..3].iter().map(|v| v.to_bits()).eq([
                    c.normal.x.to_bits(),
                    c.normal.y.to_bits(),
                    c.normal.z.to_bits(),
                ])
        });
        if !same || out.a[3] != 0.0 {
            mismatches.push(format!("{ray:?}: CPU {cpu:?}, GPU {:?} {:?}", out.a, out.b));
        }
    }
    ctx.check_no_failure("tool_check interior exit")
        .expect("the tool check interior exit recorded no GPU failure");
    assert!(mismatches.is_empty(), "{mismatches:#?}");
    assert!(rays.len() >= 1_000, "only {} rays compared", rays.len());
    assert!(
        excluded * 10 < rays.len(),
        "{excluded} knife-edge exclusions of {}",
        rays.len()
    );
}

/// Rays on and beside the axis of a cone, a reversed cone and a bicone cut into the table of
/// the round brilliant (the face-up centre pixel and its neighbours, from above and from below)
/// meet the tool surface on the GPU as on the CPU. Removing the `qa < 0` branch of
/// `ct_frustum_interval` makes the GPU report the table facet or a miss where the CPU reports
/// the tool. Fails without an adapter under `PLEOCHROMA_REQUIRE_GPU=1`.
///
/// The bicone's outer apex on the axis has no radial direction; the CPU picks
/// the axial end-cap normal because it compares the cap and the side at the unrounded point.
/// `ct_tool_ray_normal` now passes the point's axial coordinate with its low word to
/// `ct_tool_surface_relative` and keeps the product error of the side distance, so the cap
/// wins the tie as on the CPU instead of the side with an arbitrary radial direction.
#[test]
fn gpu_on_axis_cone_rays_match_the_cpu() {
    let Some(ctx) = context_or_skip("gpu_on_axis_cone_rays_match_the_cpu") else {
        return;
    };
    let planes = StandardGemCuts::standard_round_brilliant();
    let soa = build_plane_soa(&planes);
    let table = intersect_stone(
        Ray {
            origin: Vec3::new(0.0, 2.5, 0.0),
            dir: Vec3::NEG_Y,
        },
        StoneGeometry {
            planes: &planes,
            tools: &[],
        },
    )
    .expect("a ray down the axis hits the table");
    let y_t = 2.5 - table.t;
    let centre = Vec3::new(0.0, y_t, 0.0);
    let scenarios = [
        (
            "cone into the table",
            ToolPrimitive::frustum(centre, Vec3::Y, 0.05, 0.2, 0.2),
        ),
        (
            "reversed cone",
            ToolPrimitive::frustum(centre, Vec3::Y, 0.2, 0.05, 0.2),
        ),
        ("bicone", ToolPrimitive::bicone(centre, Vec3::Y, 0.2, 0.2)),
    ];
    let probe = ToolProbe::new(&ctx);
    let mut mismatches = Vec::new();
    for (name, tool) in scenarios {
        assert_eq!(tool.validate(), Ok(()), "{name}");
        let tools = [tool];
        let prepared = PreparedTools::new(&tools);
        let mut rays = Vec::new();
        for dx in [0.0_f32, 1e-5, 1e-4, 4.5e-4, 1e-3] {
            rays.push(Ray {
                origin: Vec3::new(dx, 2.5, 0.0),
                dir: Vec3::NEG_Y,
            });
            rays.push(Ray {
                origin: Vec3::new(dx, -2.5, 0.0),
                dir: Vec3::Y,
            });
        }
        let cpu: Vec<_> = rays
            .iter()
            .map(|&ray| intersect_stone_soa_side(ray, &soa, planes.len(), &prepared))
            .collect();
        let on_axis = cpu[0].expect("the axis ray hits the stone").0;
        assert!(
            on_axis.facet_idx >= planes.len(),
            "{name}: premise, the axis ray meets the tool ({on_axis:?})"
        );
        let cases: Vec<ProbeCase> = rays.iter().copied().map(ProbeCase::intersect).collect();
        let outs = probe
            .run(&planes, &tools, &cases)
            .expect("the on-axis cone probe runs");
        for ((ray, cpu), out) in rays.iter().zip(&cpu).zip(&outs) {
            let (hit, side) = cpu.map_or((None, None), |(hit, side)| (Some(hit), side));
            if let Err(what) = compare_hit(hit, side, out) {
                mismatches.push(format!("[{name}] ray {ray:?}: {what}"));
            }
        }
    }
    ctx.check_no_failure("tool_check on-axis cone")
        .expect("the tool check on-axis cone recorded no GPU failure");
    assert!(mismatches.is_empty(), "{mismatches:#?}");
}

/// The CPU answer of `lost_interior_exit` as `compare_hit` takes it: the hit and its side
/// (an exit), or no hit.
fn cpu_lost_exit(
    ray: Ray,
    soa: &crate::simd::PlanesSoA32,
    planes: usize,
    tools: &PreparedTools,
) -> (Option<HitRecord>, Option<bool>) {
    use crate::optics::raytracer::intersect_stone::{LostExit, lost_interior_exit};
    match lost_interior_exit(ray, soa, planes, tools) {
        LostExit::Exit(hit) => (Some(hit), Some(false)),
        LostExit::Outside => (None, None),
    }
}

/// The megakernel's `interior_exit_hit_tools` (probe mode 4) answers like the CPU's
/// `lost_interior_exit` on the three rays of the CPU test (a facet exit, a tool exit, a ray
/// outside the material) and on restart rays `5e-5` before and after every real exit of every
/// scenario. Fails without an adapter under `PLEOCHROMA_REQUIRE_GPU=1`.
#[test]
fn gpu_lost_interior_exits_match_the_cpu() {
    let Some(ctx) = context_or_skip("gpu_lost_interior_exits_match_the_cpu") else {
        return;
    };
    let probe = ToolProbe::new(&ctx);
    let mut rng = Rng(0x1A70_0007);
    let mut compared = 0;
    let mut mismatches = Vec::new();
    let mut check =
        |name: &str, planes: &[GpuFacetPlane], tools: &[ToolPrimitive], rays: &[Ray]| {
            let soa = build_plane_soa(planes);
            let prepared = PreparedTools::new(tools);
            let cases: Vec<ProbeCase> = rays.iter().copied().map(ProbeCase::lost_exit).collect();
            let outs = probe
                .run(planes, tools, &cases)
                .expect("the lost interior exit probe runs");
            for (ray, out) in rays.iter().zip(&outs) {
                let (cpu, side) = cpu_lost_exit(*ray, &soa, planes.len(), &prepared);
                compared += 1;
                if let Err(what) = compare_hit(cpu, side, out) {
                    mismatches.push(format!("[{name}] ray {ray:?}: {what}"));
                }
            }
        };

    // The rays of the CPU test: a unit cube with a ball dimple in its +Y face.
    let cube: Vec<GpuFacetPlane> = [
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
    let dimple = [ToolPrimitive::ball(Vec3::new(0.0, 0.5, 0.0), 0.2)];
    let fixed = [
        Ray {
            origin: Vec3::new(0.49995, 0.1, -0.2),
            dir: Vec3::X,
        },
        Ray {
            origin: Vec3::new(0.0, 0.3 - 5e-5, 0.0),
            dir: Vec3::Y,
        },
        Ray {
            origin: Vec3::new(0.0, 0.35, 0.0),
            dir: Vec3::Y,
        },
    ];
    check("dimple", &cube, &dimple, &fixed);

    // Restart rays around every real exit of the scenarios.
    let planes = StandardGemCuts::standard_round_brilliant();
    for (name, tools) in scenarios() {
        let soa = build_plane_soa(&planes);
        let prepared = PreparedTools::new(&tools);
        let mut restarts = Vec::new();
        for ray in scenario_rays(&mut rng, &planes, &tools) {
            let Some((hit, Some(false))) =
                intersect_stone_soa_side(ray, &soa, planes.len(), &prepared)
            else {
                continue;
            };
            let point = ray.origin + ray.dir * hit.t;
            for shift in [-5e-5_f32, 5e-5] {
                let origin = point + ray.dir * shift;
                if contains_is_stable(&tools, origin) {
                    restarts.push(Ray {
                        origin,
                        dir: ray.dir,
                    });
                }
            }
        }
        check(&name, &planes, &tools, &restarts);
    }
    ctx.check_no_failure("tool_check lost interior exits")
        .expect("the tool check lost interior exits recorded no GPU failure");
    assert!(mismatches.is_empty(), "{mismatches:#?}");
    assert!(compared > 200, "only {compared} exits compared");
}

/// A probe answer that reproduces `hit` (entry or exit `side` code, as the kernel writes it).
fn probe_out_for(hit: &HitRecord, side: f32) -> ProbeOut {
    ProbeOut {
        a: [1.0, hit.t, hit.facet_idx as f32, side],
        b: [hit.normal.x, hit.normal.y, hit.normal.z, 0.0],
    }
}

/// `compare_hit` accepts a probe answer that reproduces the CPU hit and rejects a wrong facet,
/// `t`, side or normal, so a comparison that always passed would be caught.
#[test]
fn compare_hit_accepts_the_cpu_hit_and_rejects_each_wrong_field() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let ray = Ray {
        origin: Vec3::new(0.05, 4.0, 0.02),
        dir: Vec3::NEG_Y,
    };
    let geom = StoneGeometry {
        planes: &planes,
        tools: &[],
    };
    let hit = intersect_stone(ray, geom).expect("a ray down the axis hits the table");
    let side = Some(true);
    let code = side_code(side);

    assert_eq!(
        compare_hit(Some(hit), side, &probe_out_for(&hit, code)),
        Ok(())
    );

    let mut wrong_facet = probe_out_for(&hit, code);
    wrong_facet.a[2] += 1.0;
    assert!(compare_hit(Some(hit), side, &wrong_facet).is_err());

    let mut wrong_t = probe_out_for(&hit, code);
    wrong_t.a[1] = hit.t.mul_add(1.0 + 2e-4, 2e-4);
    assert!(compare_hit(Some(hit), side, &wrong_t).is_err());

    let flipped_side = probe_out_for(&hit, if code == 1.0 { 2.0 } else { 1.0 });
    assert!(compare_hit(Some(hit), side, &flipped_side).is_err());

    let mut wrong_normal = probe_out_for(&hit, code);
    wrong_normal.b[0] += 0.01;
    assert!(compare_hit(Some(hit), side, &wrong_normal).is_err());
}

/// The expectation for a plane hit away from every tool is the CPU's
/// `shading_normal_near_edge`, which near an edge differs from the geometric normal, and not the
/// geometric normal or a GPU answer; a hit near a tool keeps the geometric normal.
#[test]
fn the_planar_shading_expectation_is_the_cpu_edge_rounding() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let geom = StoneGeometry {
        planes: &planes,
        tools: &[],
    };
    let mut rounded = 0;
    for step in -375_i16..=375 {
        let ray = Ray {
            origin: Vec3::new(f32::from(step) * 0.004, 4.0, 0.02),
            dir: Vec3::NEG_Y,
        };
        let Some(hit) = intersect_stone(ray, geom) else {
            continue;
        };
        let p = ray.origin + ray.dir * hit.t;
        let query = (p, hit.facet_idx, hit.normal, ray.dir);
        let (expected, why, tolerance) = shading_expectation(&planes, &[], query);
        let cpu = shading_normal_near_edge(
            &planes,
            p,
            hit.facet_idx,
            hit.normal,
            ROUNDING_RADIUS,
            ray.dir,
        );
        assert_eq!(expected, cpu, "at {p:?}");
        assert_eq!(why, "the planar edge rounding");
        assert_eq!(tolerance, PLANAR_ROUNDING_TOLERANCE);
        if (cpu - hit.normal).abs().max_element() > 1e-3 {
            rounded += 1;
        }
    }
    assert!(
        rounded > 0,
        "no probe ray hit within the rounding radius of an edge"
    );
    let tool_hit = (Vec3::ZERO, planes.len(), Vec3::Y, Vec3::NEG_Y); // a facet past the planes
    let (kept, why, _) = shading_expectation(&planes, &[], tool_hit);
    assert_eq!((kept, why), (Vec3::Y, "the geometric normal"));
}

/// Every scenario holds rim-wedge restart rays, and the restart rays survive the knife-edge
/// filter often enough to be compared (a GPU run reports the count; this checks the generator).
#[test]
fn rim_wedge_rays_start_between_a_tool_and_a_facet() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let mut total = 0;
    for (name, tools) in scenarios() {
        let rays = rim_wedge_rays(&mut Rng(WEDGE_SEED), &planes, &tools);
        for ray in &rays {
            assert!(inside_planes(&planes, ray.origin), "{name}: {ray:?}");
            assert!(!any_tool_contains(&tools, ray.origin), "{name}: {ray:?}");
        }
        total += rays.len();
    }
    assert!(total > 0, "no scenario produced a rim-wedge ray");
}

/// The hit points of the round brilliant for `rays` (point, facet, geometric normal).
fn brilliant_hits(
    planes: &[GpuFacetPlane],
    rays: impl Iterator<Item = Ray>,
) -> Vec<(Vec3, usize, Vec3)> {
    let geom = StoneGeometry { planes, tools: &[] };
    rays.filter_map(|ray| {
        intersect_stone(ray, geom)
            .map(|hit| (ray.origin + ray.dir * hit.t, hit.facet_idx, hit.normal))
    })
    .collect()
}

/// The 751 probe rays: straight down along a line over the crown.
fn probe_rays() -> impl Iterator<Item = Ray> {
    (-375_i16..=375).map(|step| Ray {
        origin: Vec3::new(f32::from(step) * 0.004, 4.0, 0.02),
        dir: Vec3::NEG_Y,
    })
}

/// Signed distances (`-(d + n . p)`) from `p` to every plane but `facet`, nearest first, with the
/// plane index.
fn sorted_distances(planes: &[GpuFacetPlane], p: Vec3, facet: usize) -> Vec<(f32, usize)> {
    let mut out: Vec<(f32, usize)> = planes
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != facet)
        .map(|(i, plane)| (-(plane.d + Vec3::from_array(plane.normal).dot(p)), i))
        .collect();
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out
}

/// `planes` without plane `dropped`, and where `facet` sits in the shorter list.
fn without_plane(
    planes: &[GpuFacetPlane],
    dropped: usize,
    facet: usize,
) -> (Vec<GpuFacetPlane>, usize) {
    let kept = planes
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != dropped)
        .map(|(_, plane)| *plane)
        .collect();
    (kept, if dropped < facet { facet - 1 } else { facet })
}

/// The tolerance is derived from the rounding radius and the distance rounding.
#[test]
fn the_planar_tolerance_follows_the_radius() {
    let expected = 1.5 / ROUNDING_RADIUS * planar::DISTANCE_ROUNDING;
    assert_eq!(PLANAR_ROUNDING_TOLERANCE, expected);
    const { assert!(PLANAR_ROUNDING_TOLERANCE < 5e-5) };
}

/// At stable points, a nearest-plane distance moved by `DISTANCE_ROUNDING` (what a
/// fused distance on the GPU does) moves every component of the CPU's planar rounding by no more
/// than the tolerance; a radius off by 1 percent moves at least one point past it.
#[test]
fn a_fused_distance_stays_inside_the_planar_tolerance() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let hits = brilliant_hits(&planes, probe_rays());
    assert!(hits.len() > 300, "too few probe hits: {}", hits.len());
    let mut within_reach = 0;
    let mut leaves_with_radius = 0;
    for (p, facet, n) in hits {
        let others = sorted_distances(&planes, p, facet);
        let (nearest, plane) = others[0];
        if !nearest_plane_is_stable(&planes, p, facet) {
            continue;
        }
        let base = shading_normal_near_edge(&planes, p, facet, n, ROUNDING_RADIUS, -n);
        let wider = shading_normal_near_edge(&planes, p, facet, n, ROUNDING_RADIUS * 1.01, -n);
        if (wider - base).abs().max_element() > PLANAR_ROUNDING_TOLERANCE {
            leaves_with_radius += 1;
        }
        if nearest >= ROUNDING_RADIUS {
            continue;
        }
        within_reach += 1;
        let nearest_normal = Vec3::from_array(planes[plane].normal);
        for sign in [-1.0_f32, 1.0] {
            // Moving the point against the plane normal lengthens its signed distance.
            let moved = p - nearest_normal * (sign * planar::DISTANCE_ROUNDING);
            let fused = shading_normal_near_edge(&planes, moved, facet, n, ROUNDING_RADIUS, -n);
            let off = (fused - base).abs().max_element();
            assert!(
                off <= PLANAR_ROUNDING_TOLERANCE,
                "at {p:?} facet {facet}: a distance moved by {sign} x DISTANCE_ROUNDING changed a \
                 component by {off}"
            );
        }
    }
    assert!(
        within_reach > 0,
        "no stable probe point lies within the rounding radius"
    );
    assert!(
        leaves_with_radius > 0,
        "a radius off by 1 percent never left the tolerance"
    );
}

/// A point equally near two neighbour planes near a vertex of the round brilliant is
/// excluded as unstable, and the CPU answer with either plane chosen differs by more than the
/// tolerance, so comparing it with the GPU would be a coin flip.
#[test]
fn a_point_equally_near_two_edges_is_excluded() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let rays = (-100_i16..=100).flat_map(|ix| {
        (-100_i16..=100).map(move |iz| Ray {
            origin: Vec3::new(f32::from(ix) * 0.005, 4.0, f32::from(iz) * 0.005),
            dir: Vec3::NEG_Y,
        })
    });
    let mut checked = 0;
    for (p0, facet, n) in brilliant_hits(&planes, rays) {
        if facet >= planes.len() {
            continue;
        }
        let near = sorted_distances(&planes, p0, facet);
        let ((da, a), (db, b)) = (near[0], near[1]);
        let (na, nb) = (
            Vec3::from_array(planes[a].normal),
            Vec3::from_array(planes[b].normal),
        );
        let in_plane = (na - nb) - n * n.dot(na - nb);
        if db >= ROUNDING_RADIUS
            || da <= 0.0
            || in_plane.length() < 0.05
            || (na - nb).length() < 0.1
        {
            continue;
        }
        // Slide along the facet plane until both distances are equal.
        let along = in_plane.normalize();
        let p = p0 + along * ((da - db) / in_plane.length());
        let moved = sorted_distances(&planes, p, facet);
        let same_pair =
            (moved[0].1 == a && moved[1].1 == b) || (moved[0].1 == b && moved[1].1 == a);
        if !same_pair || moved[0].0 <= 0.0 || moved[1].0 >= ROUNDING_RADIUS {
            continue;
        }
        assert!(
            !nearest_plane_is_stable(&planes, p, facet),
            "a point equally near planes {a} and {b} counted as stable"
        );
        let (without_a, facet_a) = without_plane(&planes, a, facet);
        let (without_b, facet_b) = without_plane(&planes, b, facet);
        let toward_b = shading_normal_near_edge(&without_a, p, facet_a, n, ROUNDING_RADIUS, -n);
        let toward_a = shading_normal_near_edge(&without_b, p, facet_b, n, ROUNDING_RADIUS, -n);
        assert!(
            (toward_a - toward_b).abs().max_element() > PLANAR_ROUNDING_TOLERANCE,
            "the two choices agree at {p:?}"
        );
        checked += 1;
        if checked == 5 {
            break;
        }
    }
    assert!(checked > 0, "no point equally near two edges was found");
}
