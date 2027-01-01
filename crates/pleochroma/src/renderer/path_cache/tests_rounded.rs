//! On a stone with rounded edges under an environment that differs from
//! direction to direction, the branching estimator, exit collection and the path cache give the
//! same mean. A bent normal can send a ray behind the sharp facet; an estimator that traced such
//! a ray back into the stone while another let its leaf escape would show here.

use super::{
    tests_shade::equivalence_zs,
    tests_support::{MAX_BOUNCES, Rig, STONE_PIXELS, centre_ray},
};
use crate::{
    geometry::tool::{PreparedTools, StoneGeometry},
    optics::{
        materials::GemMaterial,
        raytracer::{
            Estimator,
            surface::SurfaceScene,
            transport::{PreparedMaterial, TraceRay, TraceRequest, trace_spectral_ray_prepared},
        },
    },
    renderer::test_stats::{
        Stats, ZScores, assert_z_stats, component_zs, draw, smooth_environment,
    },
};

/// The rounding radius: large enough that many hits use a bent normal.
const RADIUS: f32 = 0.1;

/// Samples per position of each traced estimator, as the path cache's equivalence tests.
const SAMPLES: u32 = 6000;

/// The z scores of the branching estimator against exit collection on the rays of the stone
/// pixels.
fn branching_against_collected(rig: &Rig) -> ZScores {
    let environment = smooth_environment();
    let lights = environment.studio_lights();
    let geom = StoneGeometry::planes_only(&rig.planes);
    let mut zs = ZScores::default();
    for pixel in STONE_PIXELS {
        let ray = centre_ray(rig, pixel);
        let stats = |estimator: Estimator, salt: u32| {
            let prepared = PreparedMaterial::new(&rig.material).with_estimator(estimator);
            let mut stats = Stats::default();
            for i in 0..SAMPLES {
                let (seed, hero) = draw(i, salt);
                stats.add(trace_spectral_ray_prepared(
                    TraceRequest::new(
                        TraceRay {
                            initial_ray: ray,
                            max_bounces: MAX_BOUNCES,
                            environment,
                            rng_seed: seed,
                            hero_rand: hero,
                        },
                        geom,
                        &rig.soa,
                        PreparedTools::none(),
                        &[],
                    )
                    .with_studio_lights(lights.as_ref()),
                    &prepared,
                    None,
                    SurfaceScene::IDEAL,
                ));
            }
            stats
        };
        let branching = stats(Estimator::Branching, 0xB0A1);
        let collected = stats(Estimator::ExitCollection, 0xC011);
        let scores = component_zs(&branching, &collected, &format!("pixel {pixel:?}"))
            .unwrap_or_else(|error| panic!("{error}"));
        zs.extend(&scores);
    }
    zs
}

fn assert_estimators_agree(index: f32, birefringence: f32, label: &str) {
    let material = GemMaterial::new_custom(label, index, 0.0, birefringence, [0.0; 3])
        .with_edge_rounding(RADIUS);
    let rig = Rig::brilliant(material);
    assert_z_stats(&branching_against_collected(&rig), 4.0, label);
    let (zs, positions) = equivalence_zs(&rig, smooth_environment(), (1500, SAMPLES));
    assert!(
        positions >= 3,
        "{label}: only {positions} positions on the stone"
    );
    assert_z_stats(&zs, 4.0, label);
}

#[test]
fn the_estimators_agree_on_a_rounded_isotropic_stone() {
    assert_estimators_agree(1.7695, 0.0, "rounded isotropic");
}

#[test]
fn the_estimators_agree_on_a_rounded_crystal() {
    assert_estimators_agree(1.7695, -0.0081, "rounded sapphire");
}
