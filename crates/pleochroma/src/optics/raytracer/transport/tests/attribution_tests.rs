//! The attribution recorder: it changes no bit of the traced radiance, and the events it
//! records label each path by its final escape.

use super::super::{
    super::{
        camera::{HitRecord, Ray},
        environment::LightingPreset,
        intersect::build_plane_soa,
    },
    PathEvents, PathTermination, StoneStay, TraceRay, TraceRequest,
    test_support::{bits, ray_for, seeded},
    trace_spectral_ray_attributed_soa_geom, trace_spectral_ray_with_finish_soa_geom,
};
use crate::{
    color::metrics::{AttributionLighting, ExtinctionReason, SpectralClass, classify_path},
    geometry::{
        cuts::StandardGemCuts,
        plane::GpuFacetPlane,
        tool::{PreparedTools, StoneGeometry, ToolPrimitive},
    },
    optics::{fluorescence::Fluorescence, materials::GemMaterial},
};
use glam::Vec3;

/// First seed of this file's sample sequence.
const SEED_BASE: u32 = 9000;

/// Traces sample `i` of `ray` plainly and attributed, returning both results.
fn both(
    i: u32,
    ray: Ray,
    material: &GemMaterial,
    environment: crate::optics::raytracer::EnvironmentSource<'_>,
    max_bounces: u32,
) -> (Vec3, Vec3, PathEvents) {
    let planes = StandardGemCuts::standard_round_brilliant();
    let plane_soa = build_plane_soa(&planes);
    let geom = StoneGeometry::planes_only(&planes);
    let fluorescence = Fluorescence::none();
    let (seed, hero) = seeded(SEED_BASE, i);
    let request = TraceRequest {
        ray: TraceRay {
            initial_ray: ray,
            max_bounces,
            environment,
            rng_seed: seed,
            hero_rand: hero,
        },
        geom,
        plane_soa: &plane_soa,
        prepared_tools: crate::geometry::tool::PreparedTools::none(),
        facet_finishes: &[],
        fluorescence,
        studio_lights: None,
    };
    let plain = trace_spectral_ray_with_finish_soa_geom(request, material, None);
    let (attributed, events) = trace_spectral_ray_attributed_soa_geom(request, material, None);
    (plain, attributed, events)
}

/// A field-solve failure injected into the crystal bounces of real traced paths reaches the
/// path's events and the classifier labels every such path `Extinct(Invalid)`; the same rays
/// without the injection record no failure. Channel 0 fails at every crystal bounce; a path that
/// faces no crystal bounce (a camera ray that misses the stone) has no facet event and no label.
#[test]
fn an_injected_field_solve_failure_in_a_real_trace_labels_the_path_invalid() {
    use crate::optics::raytracer::refraction::InjectedFieldSolveFailure;

    let environment = LightingPreset::IsoHemisphere.studio(1.0, 0.85, 0.95);
    let lighting = AttributionLighting::new(environment);
    let material = GemMaterial::by_name("Zircon").expect("built-in material");
    let mut labelled = 0u32;
    for i in 0..200 {
        let ray = ray_for(i);
        let (_, _, clean) = both(i, ray, &material, environment, 12);
        assert_eq!(clean.field_solve_failures, 0, "sample {i}");
        let faulty = {
            let _injected = InjectedFieldSolveFailure::channel(0);
            both(i, ray, &material, environment, 12).2
        };
        if clean.first_facet.is_some() {
            assert!(faulty.field_solve_failures > 0, "sample {i}");
            assert_eq!(
                classify_path(&faulty, -ray.dir, &lighting),
                Some(SpectralClass::Extinct(ExtinctionReason::Invalid)),
                "sample {i}"
            );
            labelled += 1;
        }
    }
    assert!(
        labelled > 20,
        "the fixture rays must often hit the stone: {labelled}"
    );
}

/// The recorder only observes: 10 000 rays over three materials give the same bits with and
/// without it.
#[test]
fn attributed_radiance_equals_plain_radiance() {
    let environment = LightingPreset::RingLights.studio(1.0, 0.85, 0.95);
    for name in ["Diamond", "Ruby", "Zircon"] {
        let material = GemMaterial::by_name(name).expect("built-in material");
        for i in 0..3_334 {
            let (plain, attributed, _) = both(i, ray_for(i), &material, environment, 12);
            assert_eq!(bits(plain), bits(attributed), "{name} sample {i}");
        }
    }
}

/// A convex stone never lets a path back in after it left, and a path that entered almost never
/// loses itself inside.
///
/// "Almost": inside a convex polyhedron a ray can miss its exit only through floating-point
/// effects at a facet edge. The loop restarts each ray `1e-4` past the facet it hit, and
/// `intersect_polyhedron_soa` reports a miss when the exit lies within `1e-4` or the restart
/// point already sits outside a neighbouring plane. Both need the hit to fall within about
/// `1e-4` of an edge. An interior ray that finds no facet leaves through the nearest facet it
/// faces, or ends without radiance; only the second case is a lost path, classified
/// `Extinct(NoIntersection)`, and the test counts those. Sample 2015 of this fixture is such a
/// case; its geometry does not depend on the lighting.
///
/// Bound: the share of a facet within `delta = 1e-4` of an edge is
/// `(total edge length * 2 * delta) / surface area`. For the round brilliant (about 100 edges of
/// mean length 0.4, surface area about 6) that is `1.3e-3` per facet event. Counting every
/// near-edge event as a loss (an over-estimate) and at most 12 events per path, a path is lost
/// with probability at most `1.6e-2`. The assertion allows 2 % of the entered paths.
#[test]
fn a_convex_stone_never_reenters_and_rarely_loses_a_path_after_entry() {
    let environment = LightingPreset::IsoHemisphere.studio(1.0, 0.85, 0.95);
    let lighting = AttributionLighting::new(environment);
    let material = GemMaterial::by_name("Diamond").expect("built-in material");
    let (mut entered, mut lost) = (0u32, 0u32);
    for i in 0..4_000 {
        let ray = ray_for(i);
        let (_, _, events) = both(i, ray, &material, environment, 12);
        assert_ne!(events.stay, StoneStay::Reentered, "sample {i}");
        let class = classify_path(&events, -ray.dir, &lighting);
        lost += u32::from(class == Some(SpectralClass::Extinct(ExtinctionReason::NoIntersection)));
        if events.first_facet.is_some_and(|(_, entered)| entered) {
            entered += 1;
            assert!(events.termination.is_some(), "sample {i}");
        }
    }
    assert!(
        entered > 200,
        "the fixture rays must often enter: {entered}"
    );
    // 2 % of the entered paths, see the derivation above (integer form avoids a float cast).
    assert!(
        lost * 50 <= entered,
        "{lost} of {entered} entered paths found no intersection inside a convex stone"
    );
}

/// Ordinary geometry never produces `PathTermination::NoExit`. A 16 x 16 grid of
/// rays down onto the round brilliant, every one traced to its end, drops none inside.
#[test]
fn a_sound_convex_stone_never_records_no_exit() {
    let environment = LightingPreset::IsoHemisphere.studio(1.0, 0.85, 0.95);
    let material = GemMaterial::by_name("Diamond").expect("built-in material");
    let mut entered = 0u32;
    for ix in 0..16u16 {
        for iz in 0..16u16 {
            let ray = Ray {
                origin: Vec3::new(
                    (f32::from(ix) - 7.5).mul_add(0.08, 0.003),
                    2.5,
                    (f32::from(iz) - 7.5).mul_add(0.08, 0.001),
                ),
                dir: Vec3::NEG_Y,
            };
            let (_, _, events) = both(u32::from(ix * 16 + iz), ray, &material, environment, 12);
            entered += u32::from(events.first_facet.is_some_and(|(_, entered)| entered));
            assert_ne!(
                events.termination,
                Some(PathTermination::NoExit),
                "ray {ix},{iz}"
            );
        }
    }
    assert!(
        entered > 100,
        "the grid must mostly enter the stone: {entered}"
    );
}

/// A camera ray that never meets the stone records only its escape.
#[test]
fn a_missing_ray_records_only_the_escape() {
    let environment = LightingPreset::IsoHemisphere.studio(1.0, 0.85, 0.95);
    let material = GemMaterial::by_name("Diamond").expect("built-in material");
    let ray = Ray {
        origin: Vec3::new(0.0, 2.5, 0.0),
        dir: Vec3::Y,
    };
    let (_, _, events) = both(1, ray, &material, environment, 12);
    assert!(events.first_facet.is_none() && events.first_exit.is_none());
    assert_eq!(events.escaped_dir.map(bits), Some(bits(Vec3::Y)));
    assert_eq!(events.termination, Some(PathTermination::Escaped));
    let lighting = AttributionLighting::new(environment);
    assert_eq!(classify_path(&events, -ray.dir, &lighting), None);
}

/// Surface glare scales only the outside reflection: with the control at zero the glare
/// class delivers no luminance, and no sample changes class.
#[test]
fn glare_is_bounce_zero_outside() {
    let material = GemMaterial::by_name("Diamond").expect("built-in material");
    let run = |glare: f32| {
        // Uniform radiance: the table reflection delivers light whatever direction it takes.
        let environment = LightingPreset::IsoHemisphere
            .studio(1.0, 0.85, 0.95)
            .with_surface_glare(glare);
        let lighting = AttributionLighting::new(environment);
        let ray = Ray {
            origin: Vec3::new(0.0, 2.5, 0.0),
            dir: Vec3::new(0.18, -1.0, 0.07).normalize(),
        };
        let (mut glare_y, mut glare_count) = (0.0f32, 0);
        let mut classes = Vec::new();
        for i in 0..512 {
            let (_, xyz, events) = both(i, ray, &material, environment, 12);
            let class = classify_path(&events, -ray.dir, &lighting);
            if class == Some(SpectralClass::SurfaceGlare) {
                glare_y += xyz.y;
                glare_count += 1;
            }
            classes.push(class);
        }
        (glare_y, glare_count, classes)
    };
    let (full_y, full_count, full_classes) = run(1.0);
    let (none_y, none_count, none_classes) = run(0.0);
    assert!(full_count > 0, "the table reflection must occur");
    assert!(full_y > 0.0, "and deliver light under uniform lighting");
    assert!(none_y <= 1e-6, "glare 0.0 removes it: {none_y}");
    assert_eq!(full_count, none_count);
    assert_eq!(full_classes, none_classes);
}

/// A scattering, absorbing ruby at a 64-bounce budget ends paths by roulette and by
/// scattering absorption; a path that never exited is labelled with that reason.
#[test]
fn russian_roulette_and_scatter_are_reasons() {
    let environment = LightingPreset::IsoHemisphere.studio(1.0, 0.85, 0.95);
    let lighting = AttributionLighting::new(environment);
    let mut material = GemMaterial::by_name("Ruby").expect("built-in material");
    material.scattering_sigma_s = 3.0;
    material.scattering_g = 0.5;
    let (mut roulette, mut absorbed, mut scattered) = (0, 0, 0);
    for i in 0..3_000 {
        let ray = ray_for(i);
        let (_, _, events) = both(i, ray, &material, environment, 64);
        scattered += u32::from(events.scattered);
        let class = classify_path(&events, -ray.dir, &lighting);
        match events.termination {
            Some(PathTermination::RussianRoulette) => roulette += 1,
            Some(PathTermination::ScatterAbsorbed) => absorbed += 1,
            _ => {}
        }
        if events.first_exit.is_none() && events.first_facet.is_some_and(|(_, entered)| entered) {
            let expected = match events.termination {
                Some(PathTermination::RussianRoulette) => ExtinctionReason::RussianRoulette,
                Some(PathTermination::ScatterAbsorbed) => ExtinctionReason::ScatterAbsorbed,
                Some(PathTermination::HitCap) => ExtinctionReason::BounceBudget,
                _ => ExtinctionReason::NoIntersection,
            };
            assert_eq!(class, Some(SpectralClass::Extinct(expected)), "sample {i}");
        }
    }
    assert!(scattered > 0, "a scattering material must scatter");
    assert!(absorbed > 0, "scatter absorption must occur");
    assert!(roulette > 0, "roulette must occur at a 64-bounce budget");
}

/// Fails when a path that stopped in a cavity on its way back into the stone is labelled
/// by the surface it had just left, or one that stopped on its way out is not.
///
/// A plate of index 1.544 with half a ball of radius 0.6 cut out of its top is entered from
/// below, and the path has two bounces: the entry and the dimple. 40 degrees from the lowest
/// point of the dimple the light leaves at 82.9 degrees from the normal, and its chord of
/// `2 x 0.6 x cos 82.9 = 0.15` ends on the dimple again. At 30 degrees it leaves at 50.5
/// degrees, its chord of 0.76 passes the mouth of the dimple first, and it goes on 20 degrees
/// from `+y`, away from the observer below.
#[test]
fn a_path_stopped_on_its_way_back_in_has_not_escaped() {
    let planes: Vec<GpuFacetPlane> = [
        (Vec3::Y, 0.5),
        (Vec3::NEG_Y, 0.5),
        (Vec3::X, 2.0),
        (Vec3::NEG_X, 2.0),
        (Vec3::Z, 2.0),
        (Vec3::NEG_Z, 2.0),
    ]
    .into_iter()
    .map(|(normal, offset): (Vec3, f32)| GpuFacetPlane::new(normal, -offset))
    .collect();
    let tools = [ToolPrimitive::ball(Vec3::new(0.0, 0.5, 0.0), 0.6)];
    let prepared_tools = PreparedTools::new(&tools);
    let plane_soa = build_plane_soa(&planes);
    let geom = StoneGeometry {
        planes: &planes,
        tools: &tools,
    };
    let material = GemMaterial::new_custom("glass", 1.544, 0.0, 0.0, [0.0; 3]);
    let environment = LightingPreset::IsoHemisphere.studio(1.0, 0.85, 0.95);
    let lighting = AttributionLighting::new(environment);
    for (degrees, expected) in [
        (
            40.0_f32,
            SpectralClass::Extinct(ExtinctionReason::BounceBudget),
        ),
        (30.0, SpectralClass::Returned),
    ] {
        let ray = Ray {
            origin: Vec3::new(0.6 * degrees.to_radians().sin(), -5.0, 0.0),
            dir: Vec3::Y,
        };
        let mut left = 0;
        for i in 0..400 {
            let (rng_seed, hero_rand) = seeded(SEED_BASE, i);
            let sample = TraceRay {
                initial_ray: ray,
                max_bounces: 2,
                environment,
                rng_seed,
                hero_rand,
            };
            let request = TraceRequest::new(sample, geom, &plane_soa, &prepared_tools, &[]);
            let (_, events) = trace_spectral_ray_attributed_soa_geom(request, &material, None);
            if events.first_exit.is_none() {
                continue;
            }
            assert_eq!(events.termination, Some(PathTermination::HitCap));
            assert_eq!(
                classify_path(&events, -ray.dir, &lighting),
                Some(expected),
                "{degrees} degrees, sample {i}"
            );
            left += 1;
        }
        assert!(left > 40, "{degrees} degrees: {left} paths left the dimple");
    }
}

/// The events of a path through the facet events `steps`, each `(inside before, inside after,
/// up)`: the surface faces up and the ray goes 40 degrees from `+y`, or it faces down and the
/// ray goes straight down.
fn recorded(steps: &[(bool, bool, bool)]) -> PathEvents {
    let mut events = PathEvents::default();
    for (bounce, &(before, after, up)) in (0..).zip(steps) {
        let (sin, cos) = 40.0_f32.to_radians().sin_cos();
        let (normal, dir) = if up {
            (Vec3::Y, Vec3::new(sin, cos, 0.0))
        } else {
            (Vec3::NEG_Y, Vec3::NEG_Y)
        };
        let hit = HitRecord {
            t: 1.0,
            normal,
            facet_idx: bounce as usize,
        };
        events.facet(bounce, hit, before, after, dir, false);
    }
    events
}

/// The label of a recorded path is that of its final escape, never of a stale first one.
///
/// A first escape and a last one with opposite labels in both orders, a reflection off the
/// outside before the entry, a re-entry the path does not leave again, and one single
/// crossing. The observer is straight above, under the Grading tray. Fails when the first
/// exit, or an exit before a re-entry, still decides.
#[test]
fn the_label_is_that_of_the_final_escape() {
    const ENTER: (bool, bool, bool) = (false, true, true);
    const OUT_UP: (bool, bool, bool) = (true, false, true);
    const OUT_DOWN: (bool, bool, bool) = (true, false, false);
    const GLANCE: (bool, bool, bool) = (false, false, true);
    let lighting = AttributionLighting::new(LightingPreset::IsoHemisphere.studio(1.0, 0.85, 0.95));
    let label = |events: &PathEvents| classify_path(events, Vec3::Y, &lighting);
    let returned = Some(SpectralClass::Returned);
    let windowed = Some(SpectralClass::Windowed);

    let up_then_down = recorded(&[ENTER, OUT_UP, ENTER, OUT_DOWN]);
    assert_eq!(label(&up_then_down), windowed);
    let down_then_up = recorded(&[ENTER, OUT_DOWN, ENTER, OUT_UP]);
    assert_eq!(label(&down_then_up), returned);

    assert_eq!(label(&recorded(&[GLANCE, ENTER, OUT_UP])), returned);
    assert_eq!(
        label(&recorded(&[GLANCE])),
        Some(SpectralClass::SurfaceGlare)
    );

    let mut stopped = recorded(&[ENTER, OUT_UP, ENTER]);
    stopped.terminated(PathTermination::HitCap);
    assert_eq!(
        label(&stopped),
        Some(SpectralClass::Extinct(ExtinctionReason::BounceBudget))
    );

    assert_eq!(label(&recorded(&[ENTER, OUT_UP])), returned);
    assert_eq!(label(&recorded(&[ENTER, OUT_DOWN])), windowed);
}
