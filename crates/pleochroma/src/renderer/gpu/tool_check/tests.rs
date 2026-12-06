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

/// Per tool primitive (cylinder, cone, ball, disc; plunge and both reciprocating
/// sweeps) the megakernel's intersection, containment and shading-normal agree with the
/// CPU, one scene of mixed tools included.
#[test]
fn gpu_tool_intersection_matches_cpu_for_every_primitive() {
    let Some(ctx) = context_or_skip("gpu_tool_intersection_matches_cpu_for_every_primitive") else {
        return;
    };
    let result = run(&ctx);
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
