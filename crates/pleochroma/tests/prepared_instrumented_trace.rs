//! The instrumented prepared trace that the `bounce_cost` example measures with.

use glam::Vec3;
use pleochroma::{
    geometry::{
        cuts::StandardGemCuts,
        tool::{PreparedTools, StoneGeometry},
    },
    optics::{
        materials::GemMaterial,
        raytracer::{
            Camera, Estimator, LightingPreset, PathTermination, build_plane_soa, hash_u32,
            surface::SurfaceScene,
            transport::{
                PreparedMaterial, TraceRay, TraceRequest, trace_spectral_ray_prepared,
                trace_spectral_ray_prepared_instrumented,
            },
        },
    },
};

const SIZE: u32 = 24;
const SAMPLES: u32 = 6;
const CAP: u32 = 64;

/// Per sample: the production entry's radiance, the instrumented entry's radiance and its bounce
/// count and reason, for one estimator.
fn trace_all(estimator: Estimator) -> Vec<(Vec3, Vec3, u32, PathTermination)> {
    let camera = Camera::new(0.6, 0.45, 2.4, 42.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let plane_soa = build_plane_soa(&planes);
    let material = GemMaterial::diamond();
    let prepared = PreparedMaterial::try_new(&material)
        .expect("diamond prepares")
        .with_estimator(estimator);
    let environment = LightingPreset::RingLights.studio(1.0, 0.85, 0.95);
    let mut out = Vec::new();
    for y in 0..SIZE {
        for x in 0..SIZE {
            for sample in 0..SAMPLES {
                let seed = hash_u32(y * SIZE + x).wrapping_add(sample.wrapping_mul(0x9e37_79b9));
                let hero = pleochroma::optics::raytracer::unit_from_u32(hash_u32(seed));
                let ray =
                    camera.generate_ray(x as f32, y as f32, SIZE as f32, SIZE as f32, 0.0, 0.0);
                let geom = StoneGeometry {
                    planes: &planes,
                    tools: &[],
                };
                let plain = trace_spectral_ray_prepared(
                    TraceRequest::new(
                        TraceRay {
                            initial_ray: ray,
                            max_bounces: CAP,
                            environment,
                            rng_seed: seed,
                            hero_rand: hero,
                        },
                        geom,
                        &plane_soa,
                        PreparedTools::none(),
                        &[],
                    ),
                    &prepared,
                    None,
                    SurfaceScene::IDEAL,
                );
                let (xyz, bounces, reason) = trace_spectral_ray_prepared_instrumented(
                    ray,
                    geom,
                    (&plane_soa, PreparedTools::none()),
                    &prepared,
                    CAP,
                    (environment, None),
                    (seed, hero),
                );
                out.push((plain, xyz, bounces, reason));
            }
        }
    }
    out
}

/// The bounce-cost histogram follows the estimator the applications run. The instrumented
/// entry gives the production entry's radiance bit for bit under each estimator, and exit
/// collection leaves paths of other lengths than branching does (a histogram of
/// the branching paths alone could not describe the shipped estimator).
#[test]
fn the_instrumented_prepared_trace_follows_the_estimator_it_is_given() {
    let branching = trace_all(Estimator::Branching);
    let collecting = trace_all(Estimator::ExitCollection);
    for (plain, xyz, _, _) in branching.iter().chain(&collecting) {
        assert_eq!(
            plain.to_array().map(f32::to_bits),
            xyz.to_array().map(f32::to_bits),
            "the instrumented trace must be the production trace plus a record"
        );
    }
    assert!(
        branching.iter().any(|s| s.2 > 0),
        "the fixture must hit the stone"
    );
    let lengths = |frame: &[(Vec3, Vec3, u32, PathTermination)]| -> Vec<(u32, bool)> {
        frame
            .iter()
            .map(|s| (s.2, s.3 == PathTermination::HitCap))
            .collect()
    };
    assert_ne!(
        lengths(&branching),
        lengths(&collecting),
        "exit collection must report its own path lengths"
    );
}
