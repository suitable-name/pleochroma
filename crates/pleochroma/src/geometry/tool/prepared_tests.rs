//! The per-frame prepared tools ([`PreparedTools`]): each tool's pieces are built once, and the
//! bounding-sphere reject the ray scans use changes no hit.

use super::{
    PreparedTool, PreparedTools, ToolPrimitive, ToolSweep,
    gpu_twin_tests::{
        Rng, cube_planes, gpu_style_intersect_side_with, random_tool, same_hit,
        same_hit_within_bound,
    },
    piece_builds,
};
use crate::{
    geometry::StandardGemCuts,
    optics::{
        fluorescence::Fluorescence,
        materials::GemMaterial,
        raytracer::{
            Camera, LightingPreset, Ray, build_plane_soa, intersect_stone::intersect_stone_soa_side,
        },
    },
    renderer::{
        cpu_frame::trace_pixels_interleaved_geom,
        frame_scene::{FrameScene, PixelPartition, SampleRange},
    },
};
use glam::Vec3;

/// A CPU frame prepares each tool's pieces once, whatever its size and
/// sample count, and a stone without tools builds none. A caller or a tracer that rebuilds the
/// tools per pixel, sample or ray makes the count grow with the frame.
#[test]
fn a_frame_builds_each_tools_pieces_once_whatever_its_ray_count() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let soa = build_plane_soa(&planes);
    let material = GemMaterial::diamond();
    let camera = Camera::new(0.35, 1.2, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let tools = [
        ToolPrimitive::ball(Vec3::new(0.25, 0.32, 0.1), 0.22),
        ToolPrimitive::cylinder(Vec3::new(-0.3, 0.2, -0.2), Vec3::X, 0.08, 0.5),
    ];
    // The pixels of one frame of `size` by `size` and the pieces its trace built.
    let frame = |size: u32, samples: u32, tools: &[ToolPrimitive]| {
        let scene = FrameScene {
            camera: &camera,
            width: size,
            height: size,
            planes: &planes,
            facet_finishes: &[],
            material: &material,
            max_bounces: 8,
            environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
        };
        let before = piece_builds();
        let pixels = trace_pixels_interleaved_geom(
            &scene,
            tools,
            Fluorescence::none(),
            &soa,
            PixelPartition {
                first_pixel: 0,
                stride: 1,
            },
            SampleRange::new(0, samples),
        )
        .expect("a valid frame");
        (pixels, piece_builds() - before)
    };
    for (size, samples) in [(8, 1), (24, 4)] {
        let (cut, built) = frame(size, samples, &tools);
        assert_eq!(built, tools.len(), "{size} px, {samples} samples");
        let (flat, built) = frame(size, samples, &[]);
        assert_eq!(built, 0, "{size} px, {samples} samples, no tools");
        assert_ne!(cut, flat, "the frame's rays must meet the tools");
    }
}

/// The same scan with only the bounding-sphere reject off gives the same hit
/// bits and side, on random rays and on rays that graze a tool near the edge of its bounding
/// sphere. A reject that is too tight loses a grazing hit.
#[test]
fn the_reject_keeps_every_hit_bit_of_the_scan_without_it() {
    let planes = cube_planes();
    let soa = build_plane_soa(&planes);
    let compare = |tools: &[ToolPrimitive], ray: Ray| {
        let rejecting =
            intersect_stone_soa_side(ray, &soa, planes.len(), &PreparedTools::new(tools));
        let scanning = intersect_stone_soa_side(
            ray,
            &soa,
            planes.len(),
            &PreparedTools::without_reject(tools),
        );
        assert!(
            same_hit(rejecting.map(|(hit, _)| hit), scanning.map(|(hit, _)| hit)),
            "{ray:?}: {rejecting:?} vs {scanning:?}"
        );
        assert_eq!(
            rejecting.map(|(_, entering)| entering),
            scanning.map(|(_, entering)| entering),
            "{ray:?}"
        );
        rejecting
    };

    let mut rng = Rng(0x0D13_2C37);
    let mut rejected = 0_u32;
    for scene in 0..60_usize {
        let tools: Vec<ToolPrimitive> = (0..=(scene % 8)).map(|_| random_tool(&mut rng)).collect();
        for _ in 0..100 {
            let ray = Ray {
                origin: rng.unit_vec() * rng.range(0.1, 2.0),
                dir: rng.unit_vec(),
            };
            rejected += tools
                .iter()
                .map(|tool| u32::from(!PreparedTool::new(*tool).ray_may_hit(ray)))
                .sum::<u32>();
            compare(&tools, ray);
        }
    }
    assert!(rejected > 1_000, "the reject must fire ({rejected})");

    // A point just inside the outermost part of each tool, and a ray through it that touches
    // the sphere of that radius about the tool's centre: (tool, point, direction, way back).
    let grazing = [
        (
            ToolPrimitive::ball(Vec3::ZERO, 0.2),
            Vec3::new(0.2 * 0.999, 0.0, 0.0),
            Vec3::Y,
            0.2,
        ),
        (
            ToolPrimitive::cylinder(Vec3::ZERO, Vec3::Z, 0.1, 0.3),
            Vec3::new(0.1, 0.0, 0.3) * 0.999,
            Vec3::new(-3.0, 0.0, 1.0).normalize(),
            0.15,
        ),
    ];
    for (tool, point, dir, back) in grazing {
        let ray = Ray {
            origin: point - dir * back,
            dir,
        };
        let (hit, _) = compare(&[tool], ray).expect("the ray meets the tool or the cube");
        assert_eq!(hit.facet_idx, planes.len(), "the grazing hit: {hit:?}");
    }
}

/// Building the prepared tools decomposes each tool once, and tracing rays through them
/// builds no pieces again. If every `ray_interval` / `outward_normal` / `contains`
/// call rebuilds the tool's pieces, the counter grows with the ray count.
#[test]
fn prepared_tools_build_each_tools_pieces_once() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let soa = build_plane_soa(&planes);
    let swept = ToolPrimitive::cylinder(Vec3::new(0.0, 0.42, -0.35), Vec3::X, 0.1, 0.2);
    let swept = swept.with_sweep(
        ToolSweep::AcrossAxis,
        0.15,
        swept.axis_vec().any_orthonormal_vector(),
    );
    let tools = [
        ToolPrimitive::ball(Vec3::new(0.3, 0.4, 0.2), 0.2),
        ToolPrimitive::cylinder(Vec3::new(-0.3, 0.42, -0.2), Vec3::Z, 0.12, 0.3),
        ToolPrimitive::frustum(Vec3::new(0.0, 0.45, 0.35), Vec3::X, 0.1, 0.2, 0.25),
        ToolPrimitive::bicone(Vec3::new(-0.2, 0.4, 0.3), Vec3::Y, 0.2, 0.3),
        swept,
    ];

    let before = piece_builds();
    let prepared = PreparedTools::new(&tools);
    assert_eq!(piece_builds() - before, tools.len());

    let mut rng = Rng(0x51ED_270B);
    let mut tool_hits = 0_u32;
    for _ in 0..1_000 {
        let ray = Ray {
            origin: Vec3::new(rng.range(-0.6, 0.6), 3.0, rng.range(-0.6, 0.6)),
            dir: Vec3::new(0.1 * rng.signed(), -1.0, 0.1 * rng.signed()).normalize(),
        };
        if let Some((hit, _)) = intersect_stone_soa_side(ray, &soa, planes.len(), &prepared)
            && hit.facet_idx >= planes.len()
        {
            tool_hits += 1;
        }
    }
    assert!(
        tool_hits >= 100,
        "the rays must meet the tool surfaces ({tool_hits})"
    );
    assert_eq!(
        piece_builds() - before,
        tools.len(),
        "tracing rays rebuilt pieces"
    );
}

/// The bounding-sphere reject drops only tools the ray misses. Over random tool sets, the
/// production carve (which rejects) answers exactly what the scan over every tool's interval
/// answers (no reject): the same `t`, facet, normal and entry/exit side. The reject
/// fires for a good share of the (ray, tool) pairs, and a NaN ray is never rejected.
///
/// The reject is compared bit for bit on the f32 port with the reject on and
/// off (the same arithmetic, so only the reject differs); the f64 production carve is compared
/// with the unrejected port within the derived twin bound (`twin_t_bound`,
/// `twin_normal_bound`), as the f32 port is not the f64 carve.
#[test]
fn the_bounding_reject_changes_no_hit() {
    let planes = cube_planes();
    let soa = build_plane_soa(&planes);
    let mut rng = Rng(0xB0D1_5EED);
    let (mut pairs, mut rejected) = (0_u32, 0_u32);
    for scene in 0..240_usize {
        let count = 1 + scene % 12;
        let tools: Vec<ToolPrimitive> = (0..count).map(|_| random_tool(&mut rng)).collect();
        let prepared = PreparedTools::new(&tools);
        for i in 0..200 {
            let radius = if i % 2 == 0 { 2.5 } else { 0.35 };
            let ray = Ray {
                origin: rng.unit_vec() * radius * rng.range(0.2, 1.0),
                dir: rng.unit_vec(),
            };
            for k in 0..count {
                pairs += 1;
                rejected += u32::from(!prepared.get(k).ray_may_hit(ray));
            }
            let production = intersect_stone_soa_side(ray, &soa, planes.len(), &prepared);
            let unrejected = gpu_style_intersect_side_with(ray, &planes, &tools, false);
            let rejected = gpu_style_intersect_side_with(ray, &planes, &tools, true);
            assert!(
                same_hit(rejected.map(|(hit, _)| hit), unrejected.map(|(hit, _)| hit)),
                "scene {scene} ray {i}: reject {rejected:?} vs none {unrejected:?}"
            );
            assert!(
                same_hit_within_bound(
                    production.map(|(hit, _)| hit),
                    unrejected.map(|(hit, _)| hit),
                    ray,
                    planes.len(),
                    &tools
                ),
                "scene {scene} ray {i}: {production:?} vs {unrejected:?}"
            );
            assert_eq!(
                production.map(|(_, entering)| entering),
                unrejected.map(|(_, entering)| Some(entering)),
                "scene {scene} ray {i}: entry/exit"
            );
        }
    }
    assert!(
        rejected * 10 >= pairs,
        "the reject must fire for a tenth of the pairs ({rejected} of {pairs})"
    );

    let tool = PreparedTool::new(ToolPrimitive::ball(Vec3::ZERO, 0.2));
    let nan_ray = Ray {
        origin: Vec3::new(f32::NAN, 2.0, 0.1),
        dir: Vec3::NEG_Y,
    };
    assert!(tool.ray_may_hit(nan_ray), "a NaN ray is never rejected");
    let with_tool = PreparedTools::new(&[ToolPrimitive::ball(Vec3::ZERO, 0.2)]);
    assert!(intersect_stone_soa_side(nan_ray, &soa, planes.len(), &with_tool).is_none());
}
