//! The bounce loop's inside/outside state on a concave stone.
//!
//! `inside_gem` toggles at every crossing, and each ray restarts `1e-4` past the surface it
//! crossed. Where a tool meets a facet or another tool (a rim or a crease), a second surface can
//! lie within that `1e-4`. The restart then lands in the other medium, and the toggle names the
//! wrong one for the rest of the stretch. The loop takes the state from the intersection
//! (`intersect_stone_soa_side`), and `inner::debug_assert_inside_gem_matches_geometry` checks it
//! against the geometry in debug builds. The stone in the test below has a ball dimple on the
//! table and a cylinder tunnel through the crown; paths reach the rim rarely (estimated at about
//! one in 10^5, not counted here).

use crate::{
    geometry::{cuts::StandardGemCuts, plane::GpuFacetPlane, tool::ToolPrimitive},
    optics::{
        fluorescence::Fluorescence,
        materials::GemMaterial,
        raytracer::{
            BACKDROP_GREY, Camera, LightingPreset, Ray, build_plane_soa,
            intersect_stone::intersect_stone_soa_side,
        },
    },
    renderer::{cpu_frame::trace_pixels_interleaved_geom, frame_scene::FrameScene},
};
use glam::Vec3;

const SIZE: u32 = 48;
const SPP: u32 = 48;

/// A ball dimple centred on the table plane (so its rim is a circle on the table) and a
/// cylinder tunnel that opens into the dimple and leaves the stone through the crown.
fn dimple_and_tunnel() -> [ToolPrimitive; 2] {
    [
        ToolPrimitive::ball(Vec3::new(0.25, 0.32, 0.1), 0.22),
        ToolPrimitive::cylinder(
            Vec3::new(-0.3, 0.2, -0.2),
            Vec3::new(1.0, 0.0, 0.2).normalize(),
            0.08,
            0.5,
        ),
    ]
}

/// `true` when `p` is in the stone's material: inside every plane and outside every tool.
fn in_material(planes: &[GpuFacetPlane], tools: &[ToolPrimitive], p: Vec3) -> bool {
    planes
        .iter()
        .all(|plane| Vec3::from_array(plane.normal).dot(p) + plane.d <= 0.0)
        && !tools.iter().any(|tool| tool.contains(p))
}

/// The side the intersection reports against a point classification, in every build: straight
/// rays through the dimple and tunnel stone, each restarted `1e-4` past the surface it crossed as
/// the bounce loop does, and at every hit the stretch just before it is in the material exactly
/// when the intersection says the hit is an exit. A probe within a few `1e-4` of another surface
/// can classify either way, so the check applies only where two probes agree (the rule of the
/// loop's own debug check).
#[test]
fn the_reported_side_matches_the_point_classification_on_a_concave_stone() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let soa = build_plane_soa(&planes);
    let tools = dimple_and_tunnel();
    let dir = Vec3::new(0.15, -1.0, 0.05).normalize();
    let mut checked = 0u32;
    for ix in 0..48u16 {
        for iz in 0..48u16 {
            let origin = Vec3::new(
                (2.4 / 47.0f32).mul_add(f32::from(ix), -1.2),
                3.0,
                (2.4 / 47.0f32).mul_add(f32::from(iz), -1.2),
            );
            let mut ray = Ray { origin, dir };
            for _ in 0..8 {
                let Some((hit, entering)) =
                    intersect_stone_soa_side(ray, &soa, planes.len(), &tools)
                else {
                    break;
                };
                let entering = entering.expect("a stone with tools reports the side it walked to");
                if hit.t >= 1e-3 {
                    let a = in_material(&planes, &tools, ray.origin + ray.dir * (hit.t - 1e-4));
                    let b = in_material(&planes, &tools, ray.origin + ray.dir * (hit.t - 2e-4));
                    assert!(
                        a != b || a != entering,
                        "ray {ix},{iz}: the hit at t = {} reports entering = {entering}, but the \
                         stretch before it is in the material = {a}",
                        hit.t
                    );
                    checked += 1;
                }
                ray.origin += ray.dir * (hit.t + 1e-4);
            }
        }
    }
    assert!(
        checked > 100,
        "test premise: the rays must meet the stone ({checked})"
    );
}

/// 48 x 48 pixels at 48 samples each. In a debug build every bounce checks the loop's state
/// against a point classification, which panics if the two disagree (for example after a
/// reflection off the table lands inside the dimple). That check is a `debug_assert`; the test
/// above runs the same comparison in every build, and this one proves that a full trace runs and
/// that the tools change the picture.
#[test]
fn a_dimple_and_tunnel_trace_without_losing_track_of_the_medium() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let soa = build_plane_soa(&planes);
    let material = GemMaterial::by_name("Diamond").expect("Diamond is a built-in material");
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0);
    let scene = FrameScene {
        camera: &camera,
        width: SIZE,
        height: SIZE,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 8,
        environment: LightingPreset::LightTent
            .studio(1.0, 0.4, 0.35)
            .with_backdrop(BACKDROP_GREY),
    };
    let tools = dimple_and_tunnel();
    let cut =
        trace_pixels_interleaved_geom(&scene, &tools, Fluorescence::none(), &soa, 0, 1, 0, SPP);
    let flat = trace_pixels_interleaved_geom(&scene, &[], Fluorescence::none(), &soa, 0, 1, 0, SPP);

    assert_eq!(cut.len(), (SIZE * SIZE) as usize);
    assert!(cut.iter().all(|p| p.is_finite()), "a non-finite pixel");
    // The test premise: the tools change the picture.
    assert_ne!(
        cut.iter().map(|p| p.y).sum::<f32>().to_bits(),
        flat.iter().map(|p| p.y).sum::<f32>().to_bits(),
        "the dimple and tunnel must show in the picture"
    );
}
