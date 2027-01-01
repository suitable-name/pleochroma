//! The flush at a bounce off the glossy tray (`PathState::flush_radiance_to_nee`): the radiance
//! gathered so far, staged exit-split contributions included, is integrated at that moment with
//! that moment's `path_pdf`/`compat` and moved into `nee_xyz`, and both accumulators restart at
//! zero. Driven on a `PathState` directly, since its fields are private to the bounce loop.

use super::*;
use crate::{
    geometry::{cuts::StandardGemCuts, plane::GpuFacetPlane},
    optics::{
        fluorescence::Fluorescence,
        raytracer::{
            color::{integrate_channels_to_xyz, integrate_channels_to_xyz_families},
            environment::{LightingPreset, TrayMirror},
            intersect::{build_plane_soa, intersect_polyhedron_soa},
            refraction::DirectionMatch,
        },
    },
};

/// Builds a `PathState` over a round brilliant Diamond with exit splitting `exit_splitting`,
/// loads the accumulators with known values, flushes and compares with an independent
/// integration of the same sums.
fn check_flush(exit_splitting: bool) {
    let planes = StandardGemCuts::standard_round_brilliant();
    let plane_soa = build_plane_soa(&planes);
    let diamond = GemMaterial::diamond();
    let environment = LightingPreset::RingLights
        .studio(1.0, 0.0, 0.85)
        .with_backdrop(0.23);
    let scene = TraceScene {
        planes: &planes,
        tools: crate::geometry::tool::PreparedTools::none(),
        plane_soa: &plane_soa,
        facet_finishes: &[],
        ideal_surface: true,
        material: &diamond,
        fluorescence: Fluorescence::none(),
        max_bounces: 4,
        environment,
        surface_glare: 1.0,
        surface: crate::optics::raytracer::surface::SurfaceScene::IDEAL,
        zone_kernels: None,
        tables: None,
        studio_lights: None,
    };
    let switches = TraceSwitches {
        internal_mode_coupling: false,
        exit_splitting,
        nee: false,
        direction_match: DirectionMatch::default(),
        estimator: Estimator::Branching,
    };
    let ray = Ray {
        origin: Vec3::new(0.0, 2.5, 0.0),
        dir: Vec3::NEG_Y,
    };
    let mut split_radiance = [0.0f32; NUM_CHANNELS];
    let mut path = PathState::new(scene, ray, 11, 0.37, switches, &mut split_radiance);

    path.radiance = [0.5, 0.25, 0.0, 1.0, 0.125, 0.75, 0.0, 0.3];
    path.exit_split_ctx.split_radiance[2] = 0.25;
    path.exit_split_ctx.split_radiance[7] = 0.5;
    path.path_pdf = [1.0, 0.8, 0.6, 1.0, 0.5, 0.9, 1.0, 0.7];
    // Every channel keeps its own bit and the hero's, as `compat` always does.
    path.exit_split_ctx.compat = [0xFF, 0x7F, 0xFD, 0xFF, 0x11, 0xEF, 0xFF, 0xBF];
    path.nee_xyz = Vec3::new(0.01, 0.02, 0.03);

    // The same sums, integrated the way `finish_with_mask` integrates them.
    let mut summed = path.radiance;
    for (sum, &staged) in summed
        .iter_mut()
        .zip(path.exit_split_ctx.split_radiance.iter())
    {
        *sum += staged;
    }
    let integrated = if exit_splitting {
        integrate_channels_to_xyz_families(
            &summed,
            &path.camera_lambdas,
            &path.path_pdf,
            HERO_IDX,
            path.exit_split_ctx.compat,
        )
    } else {
        integrate_channels_to_xyz(&summed, &path.camera_lambdas, &path.path_pdf, HERO_IDX)
    };
    assert!(
        integrated.max_element() > 0.0,
        "the loaded radiance must integrate to something"
    );
    let before = path.nee_xyz;

    path.flush_radiance_to_nee();

    assert_eq!(
        path.nee_xyz.to_array().map(f32::to_bits),
        (before + integrated).to_array().map(f32::to_bits),
        "exit_splitting {exit_splitting}: the integrated sum joins nee_xyz"
    );
    assert_eq!(
        path.radiance, [0.0f32; NUM_CHANNELS],
        "radiance restarts at zero"
    );
    assert_eq!(
        *path.exit_split_ctx.split_radiance, [0.0f32; NUM_CHANNELS],
        "the staged exit-split contributions restart at zero"
    );
    assert!(!path.path_escaped, "a floor bounce is not an escape");
}

/// The flush with exit splitting on (family integration) and off (hero comb).
#[test]
fn the_flush_moves_the_integrated_radiance_to_nee_and_zeroes_both_accumulators() {
    check_flush(true);
    check_flush(false);
}

/// The axis-aligned cube `[-half, half]^3` as outward facet planes.
fn cube_planes(half: f32) -> Vec<GpuFacetPlane> {
    [
        Vec3::X,
        Vec3::NEG_X,
        Vec3::Y,
        Vec3::NEG_Y,
        Vec3::Z,
        Vec3::NEG_Z,
    ]
    .into_iter()
    .map(|n| GpuFacetPlane::new(n, -half))
    .collect()
}

/// The switches of a plain branching trace.
fn plain_switches() -> TraceSwitches {
    TraceSwitches {
        internal_mode_coupling: false,
        exit_splitting: false,
        nee: false,
        direction_match: DirectionMatch::default(),
        estimator: Estimator::Branching,
    }
}

/// A scene over `planes` with a bounce budget of `max_bounces`.
fn scene_over<'a>(
    planes: &'a [GpuFacetPlane],
    plane_soa: &'a crate::simd::PlanesSoA32,
    material: &'a GemMaterial,
    environment: EnvironmentSource<'a>,
    max_bounces: u32,
) -> TraceScene<'a> {
    TraceScene {
        planes,
        tools: crate::geometry::tool::PreparedTools::none(),
        plane_soa,
        facet_finishes: &[],
        ideal_surface: true,
        material,
        fluorescence: Fluorescence::none(),
        max_bounces,
        environment,
        surface_glare: 1.0,
        surface: crate::optics::raytracer::surface::SurfaceScene::IDEAL,
        zone_kernels: None,
        tables: None,
        studio_lights: None,
    }
}

/// A miss while `inside_gem` ends the path with no radiance, where the same miss outside the
/// stone deposits the environment.
#[test]
fn an_interior_miss_ends_the_path_without_radiance() {
    let planes = cube_planes(0.5);
    let plane_soa = build_plane_soa(&planes);
    let diamond = GemMaterial::diamond();
    let ray = Ray {
        origin: Vec3::new(0.0, 2.5, 0.0),
        dir: Vec3::Y,
    };
    let miss = |inside_gem: bool| {
        let environment = LightingPreset::IsoHemisphere.studio(1.0, 0.85, 0.95);
        let scene = scene_over(&planes, &plane_soa, &diamond, environment, 4);
        let mut split_radiance = [0.0f32; NUM_CHANNELS];
        let mut path = PathState::new(scene, ray, 11, 0.37, plain_switches(), &mut split_radiance);
        path.inside_gem = inside_gem;
        let mut termination: Option<&mut (u32, PathTermination)> = None;
        let flow = path.handle_miss(1, None, &mut termination);
        (
            matches!(flow, Flow::Stop),
            path.path_escaped,
            path.radiance,
            path.nee_xyz,
        )
    };
    let (stopped, escaped, radiance, _) = miss(false);
    assert!(stopped && escaped);
    assert!(
        radiance.iter().any(|&r| r > 0.0),
        "the exterior miss must see the environment"
    );
    let (stopped, escaped, radiance, nee_xyz) = miss(true);
    assert!(stopped, "an interior miss ends the path");
    assert!(!escaped, "an interior miss is no escape");
    assert_eq!(radiance, [0.0f32; NUM_CHANNELS]);
    assert_eq!(nee_xyz, Vec3::ZERO);
}

/// The recorded reason of an interior miss is `NoExit` (nothing deposited, no escape),
/// that of an exterior miss `Escaped`; the slot is real, so the reason is seen.
#[test]
fn an_interior_miss_is_recorded_as_no_exit_and_an_exterior_miss_as_escaped() {
    let planes = cube_planes(0.5);
    let plane_soa = build_plane_soa(&planes);
    let diamond = GemMaterial::diamond();
    let ray = Ray {
        origin: Vec3::new(0.0, 2.5, 0.0),
        dir: Vec3::Y,
    };
    let miss = |inside_gem: bool| {
        let environment = LightingPreset::IsoHemisphere.studio(1.0, 0.85, 0.95);
        let scene = scene_over(&planes, &plane_soa, &diamond, environment, 4);
        let mut split_radiance = [0.0f32; NUM_CHANNELS];
        let mut path = PathState::new(scene, ray, 11, 0.37, plain_switches(), &mut split_radiance);
        path.inside_gem = inside_gem;
        let mut slot = (u32::MAX, PathTermination::HitCap);
        let mut termination = Some(&mut slot);
        path.handle_miss(3, None, &mut termination);
        (slot, path.path_escaped, path.radiance)
    };
    let (slot, escaped, radiance) = miss(true);
    assert_eq!(slot, (3, PathTermination::NoExit));
    assert!(!escaped);
    assert_eq!(radiance, [0.0f32; NUM_CHANNELS]);
    let (slot, escaped, _) = miss(false);
    assert_eq!(slot, (3, PathTermination::Escaped));
    assert!(escaped);
}

/// A ray inside the stone whose exit facet lies within the restart offset is missed by the
/// polyhedron intersection and leaves through that facet; one already just outside the facet
/// it faces leaves at once; nothing is resolved outside the stone.
#[test]
fn an_interior_ray_near_its_exit_facet_leaves_through_it() {
    let planes = cube_planes(0.5);
    let plane_soa = build_plane_soa(&planes);
    let diamond = GemMaterial::diamond();
    let exit = |x: f32, inside_gem: bool| {
        let environment = LightingPreset::IsoHemisphere.studio(1.0, 0.85, 0.95);
        let scene = scene_over(&planes, &plane_soa, &diamond, environment, 4);
        let ray = Ray {
            origin: Vec3::new(x, 0.1, -0.2),
            dir: Vec3::X,
        };
        let mut split_radiance = [0.0f32; NUM_CHANNELS];
        let mut path = PathState::new(scene, ray, 11, 0.37, plain_switches(), &mut split_radiance);
        path.inside_gem = inside_gem;
        (
            intersect_polyhedron_soa(ray, &plane_soa).is_none(),
            path.interior_exit_hit(),
        )
    };
    // 5e-5 short of the +X facet: the intersection reports no hit.
    let (lost, hit) = exit(0.49995, true);
    assert!(lost, "the fixture ray must be lost by the intersection");
    let hit = hit.expect("the facet ahead is the exit");
    assert_eq!(hit.facet_idx, 0);
    assert_eq!(hit.normal, Vec3::X);
    assert!((hit.t - 5e-5).abs() < 1e-6, "t = {}", hit.t);
    // 3e-5 past the facet: it leaves at once.
    let (lost, hit) = exit(0.50003, true);
    assert!(lost);
    let hit = hit.expect("a point just outside the facet it faces leaves through it");
    assert_eq!((hit.facet_idx, hit.t), (0, 0.0));
    // Outside the stone nothing is resolved.
    assert!(exit(0.49995, false).1.is_none());
}

/// [`scene_over`] with the prepared `tools` of a concave stone.
fn scene_over_tools<'a>(
    planes: &'a [GpuFacetPlane],
    plane_soa: &'a crate::simd::PlanesSoA32,
    tools: &'a crate::geometry::tool::PreparedTools,
    material: &'a GemMaterial,
    environment: EnvironmentSource<'a>,
) -> TraceScene<'a> {
    TraceScene {
        tools,
        ..scene_over(planes, plane_soa, material, environment, 4)
    }
}

/// On a stone with tools an interior ray the intersection loses leaves through the
/// surface its stretch of material ends at, whether that is the far facet or a tool's surface;
/// a ray that is not in the material at all (a stale `inside_gem`) is an escape, not a dead
/// path. Stone: the unit cube with a ball dimple in its +Y face.
#[test]
fn an_interior_ray_of_a_concave_stone_near_its_exit_leaves_through_that_surface() {
    use crate::{
        geometry::tool::{PreparedTools, ToolPrimitive},
        optics::raytracer::intersect_stone::intersect_stone_soa_side,
    };
    let planes = cube_planes(0.5);
    let plane_soa = build_plane_soa(&planes);
    let tools = PreparedTools::new(&[ToolPrimitive::ball(Vec3::new(0.0, 0.5, 0.0), 0.2)]);
    let diamond = GemMaterial::diamond();
    let run = |origin: Vec3, dir: Vec3| {
        let environment = LightingPreset::IsoHemisphere.studio(1.0, 0.85, 0.95);
        let ray = Ray { origin, dir };
        let lost = intersect_stone_soa_side(ray, &plane_soa, planes.len(), &tools).is_none();
        let scene = scene_over_tools(&planes, &plane_soa, &tools, &diamond, environment);
        let mut split_radiance = [0.0f32; NUM_CHANNELS];
        let mut path = PathState::new(scene, ray, 11, 0.37, plain_switches(), &mut split_radiance);
        path.inside_gem = true;
        let hit = path.interior_exit_hit();
        let flow = hit.is_none().then(|| {
            let mut termination: Option<&mut (u32, PathTermination)> = None;
            let flow = path.handle_miss(1, None, &mut termination);
            (matches!(flow, Flow::Stop), path.path_escaped, path.radiance)
        });
        (lost, hit, path.inside_gem, flow)
    };

    // a. 5e-5 short of the +X facet, far from the tool.
    let (lost, hit, inside_gem, _) = run(Vec3::new(0.49995, 0.1, -0.2), Vec3::X);
    assert!(lost, "the fixture ray must be lost by the intersection");
    let hit = hit.expect("the facet ahead is the exit");
    assert_eq!(hit.facet_idx, 0);
    assert_eq!(hit.normal, Vec3::X);
    assert!((hit.t - 5e-5).abs() < 1e-6, "t = {}", hit.t);
    assert!(
        inside_gem,
        "the exit is a hit, the ray is still in the material"
    );

    // b. 5e-5 below the bottom of the dimple: the tool surface is the exit.
    let (lost, hit, inside_gem, _) = run(Vec3::new(0.0, 0.3 - 5e-5, 0.0), Vec3::Y);
    assert!(lost, "the fixture ray must be lost by the intersection");
    let hit = hit.expect("the dimple's bottom is the exit");
    assert_eq!(hit.facet_idx, planes.len(), "the tool's facet id");
    assert!((hit.normal - Vec3::Y).length() < 1e-4, "{:?}", hit.normal);
    assert!((hit.t - 5e-5).abs() < 1e-6, "t = {}", hit.t);
    assert!(inside_gem);

    // c. Inside the cavity with a stale flag: not in the material, so an escape.
    let (_, hit, inside_gem, flow) = run(Vec3::new(0.0, 0.35, 0.0), Vec3::Y);
    assert!(hit.is_none());
    assert!(!inside_gem, "a ray outside the material clears the flag");
    let (stopped, escaped, radiance) = flow.expect("the miss was handled");
    assert!(stopped && escaped, "the path escapes");
    assert!(
        radiance.iter().any(|&r| r > 0.0),
        "the escape sees the environment"
    );
}

/// A ray inside the stone, shot along `dir` from `origin` over `planes`: what `interior_exit_hit`
/// finds.
fn exit_of(planes: &[GpuFacetPlane], origin: Vec3, dir: Vec3) -> Option<HitRecord> {
    let plane_soa = build_plane_soa(planes);
    let diamond = GemMaterial::diamond();
    let environment = LightingPreset::IsoHemisphere.studio(1.0, 0.85, 0.95);
    let scene = scene_over(planes, &plane_soa, &diamond, environment, 4);
    let mut split_radiance = [0.0f32; NUM_CHANNELS];
    let mut path = PathState::new(
        scene,
        Ray { origin, dir },
        11,
        0.37,
        plain_switches(),
        &mut split_radiance,
    );
    path.inside_gem = true;
    path.interior_exit_hit()
}

/// A facet the ray runs parallel to, or almost, is no exit: a denominator of `1e-7` or less is
/// skipped (the guard is inclusive), one float above it is taken, and a facet the ray faces away
/// from is never taken.
#[test]
fn an_interior_ray_parallel_to_a_facet_does_not_exit_through_it() {
    let planes = [GpuFacetPlane::new(Vec3::X, -0.5)];
    let along = |dir_x: f32| exit_of(&planes, Vec3::ZERO, Vec3::new(dir_x, 1.0, 0.0));
    assert!(along(0.0).is_none(), "parallel");
    assert!(along(1e-8).is_none(), "under the guard");
    assert!(along(1e-7).is_none(), "the guard itself");
    assert!(along(-1e-3).is_none(), "facing away");
    let just_above = f32::from_bits(1e-7f32.to_bits() + 1);
    let hit = along(just_above).expect("one float above the guard the facet is ahead");
    assert_eq!(hit.facet_idx, 0);
    assert!(
        hit.t.is_finite() && hit.t > 1.0e6,
        "the distance along a grazing ray is huge but finite: {}",
        hit.t
    );
}

/// A restart point just outside the facet it faces leaves through it at once while it is within
/// the `1e-4` restart offset, and is not resolved past that.
#[test]
fn an_interior_ray_leaves_through_a_facet_only_within_the_restart_offset() {
    let planes = cube_planes(0.5);
    let past = |x: f32| exit_of(&planes, Vec3::new(x, 0.1, -0.2), Vec3::X);
    // 9e-5 past the +X facet: inside the offset.
    let hit = past(0.50009).expect("inside the restart offset");
    assert_eq!((hit.facet_idx, hit.t), (0, 0.0));
    // 1.1e-4 past it: outside the offset, and no other facet lies ahead.
    assert!(past(0.50011).is_none(), "beyond the restart offset");
}

/// The restart off the tray floor leaves the path in the air, whatever side flag it arrived with.
#[test]
fn a_tray_reflection_restart_clears_inside_gem() {
    let planes = cube_planes(0.5);
    let plane_soa = build_plane_soa(&planes);
    let diamond = GemMaterial::diamond();
    let mirror = TrayMirror::new(-1.0, 0.04).expect("R0 = 0.04 is a mirror");
    let environment = LightingPreset::RingLights
        .studio(1.0, 0.0, 0.85)
        .with_backdrop(0.23)
        .with_head_shadow(0.0)
        .with_tray_mirror(Some(mirror));
    let scene = scene_over(&planes, &plane_soa, &diamond, environment, 4);
    let ray = Ray {
        origin: Vec3::ZERO,
        dir: Vec3::NEG_Y,
    };
    let mut split_radiance = [0.0f32; NUM_CHANNELS];
    let mut path = PathState::new(scene, ray, 11, 0.37, plain_switches(), &mut split_radiance);
    path.inside_gem = true;
    let floor = mirror
        .hit(ray.origin, ray.dir)
        .expect("the ray meets the tray plane");
    path.restart_from_floor(&floor);
    assert!(!path.inside_gem);
    assert_eq!(path.current_ray.dir, floor.reflected);
}

/// A bounce budget of `u32::MAX` runs at most [`MAX_TRACER_BOUNCES`] iterations.
#[test]
fn an_unbounded_bounce_budget_is_clamped() {
    let planes = cube_planes(0.5);
    let plane_soa = build_plane_soa(&planes);
    let diamond = GemMaterial::diamond();
    let environment = LightingPreset::IsoHemisphere.studio(1.0, 0.85, 0.95);
    let ray = Ray {
        origin: Vec3::new(0.0, 2.5, 0.0),
        dir: Vec3::NEG_Y,
    };
    let scene = scene_over(&planes, &plane_soa, &diamond, environment, u32::MAX);
    let mut split_radiance = [0.0f32; NUM_CHANNELS];
    let path = PathState::new(scene, ray, 11, 0.37, plain_switches(), &mut split_radiance);
    assert_eq!(path.bounce_limit(), MAX_TRACER_BOUNCES);
    let (xyz, _) =
        trace_spectral_ray_core(&scene, ray, 11, 0.37, plain_switches(), (None, None, None));
    assert!(xyz.is_finite(), "{xyz}");
}
