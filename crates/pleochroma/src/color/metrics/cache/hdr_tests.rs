//! The metrics cache key and the HDR map: the key follows the whole map, not a sample of it.

use super::*;
use crate::{geometry::cuts::StandardGemCuts, renderer::env_map::EnvironmentMap};

const WIDTH: usize = 128;
const HEIGHT: usize = 64;

/// A map that differs from another in one texel is another key, wherever the texel is.
///
/// The metrics look the map up along every exit direction, so a small light moved or added
/// anywhere changes the scores. A key built from a few dozen probe directions would miss
/// almost all of these single-texel changes (96 probes against 8192 texels).
#[test]
fn metrics_cache_key_tells_apart_maps_that_differ_in_one_texel() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let diamond = GemMaterial::diamond();
    let key = |map: &EnvironmentMap| {
        MetricsCacheKey::new(&planes, &diamond, 0.60, 0.45, EnvironmentSource::hdr(map))
    };

    let texels = vec![[0.1_f32; 3]; WIDTH * HEIGHT];
    let plain = EnvironmentMap::from_rgb(WIDTH, HEIGHT, texels.clone()).expect("a valid map");
    let plain_key = key(&plain);
    for step in 0..64 {
        let index = 3 + step * 127;
        let mut changed = texels.clone();
        changed[index] = [40.0; 3];
        let map = EnvironmentMap::from_rgb(WIDTH, HEIGHT, changed).expect("a valid map");
        assert_ne!(
            key(&map),
            plain_key,
            "a light at texel {index} must change the key"
        );
    }
}

/// A map keeps its key between frames, and a clone (the same texels) shares it, so the
/// per-frame key costs no work on the texels.
#[test]
fn metrics_cache_key_of_one_map_and_its_clone_is_one_key() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let diamond = GemMaterial::diamond();
    let mut texels = vec![[0.1_f32; 3]; WIDTH * HEIGHT];
    texels[1234] = [40.0; 3];
    let map = EnvironmentMap::from_rgb(WIDTH, HEIGHT, texels).expect("a valid map");
    let copy = map.clone();
    let key = |map: &EnvironmentMap| {
        MetricsCacheKey::new(&planes, &diamond, 0.60, 0.45, EnvironmentSource::hdr(map))
    };
    assert_eq!(key(&map), key(&map));
    assert_eq!(key(&map), key(&copy));
}

/// An HDR map is part of the key by identity, and is not mistaken for a studio rig. Two maps
/// of one size that agree on most texels (one small light moved) are two keys.
#[test]
fn metrics_cache_key_follows_the_hdr_map() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let diamond = GemMaterial::diamond();
    let dim = EnvironmentMap::uniform(8, 4, [0.1, 0.1, 0.1]);
    let bright = EnvironmentMap::uniform(8, 4, [2.0, 2.0, 2.0]);
    let key = |environment| MetricsCacheKey::new(&planes, &diamond, 0.60, 0.45, environment);

    let mut texels = vec![[0.1_f32; 3]; 32];
    let plain = EnvironmentMap::from_rgb(8, 4, texels.clone()).expect("a valid map");
    texels[5] = [40.0; 3];
    let with_light = EnvironmentMap::from_rgb(8, 4, texels).expect("a valid map");
    assert_ne!(
        key(EnvironmentSource::hdr(&plain)),
        key(EnvironmentSource::hdr(&with_light))
    );

    let same_content = dim.clone();
    assert_eq!(
        key(EnvironmentSource::hdr(&dim)),
        key(EnvironmentSource::hdr(&same_content))
    );
    assert_ne!(
        key(EnvironmentSource::hdr(&dim)),
        key(EnvironmentSource::hdr(&bright))
    );
    assert_ne!(
        key(EnvironmentSource::hdr(&dim)),
        key(LightingPreset::RingLights.studio(1.0, 0.85, 0.95))
    );
}

/// The map's yaw is part of the key by its bits: a turn invalidates the metrics, while every
/// way of spelling no turn keeps the entry.
#[test]
fn metrics_cache_key_follows_the_hdr_rotation() {
    use crate::renderer::env_map::EnvRotation;

    let planes = StandardGemCuts::standard_round_brilliant();
    let diamond = GemMaterial::diamond();
    let map = EnvironmentMap::uniform(8, 4, [0.1, 0.1, 0.1]);
    let key = |rotation| {
        MetricsCacheKey::new(
            &planes,
            &diamond,
            0.60,
            0.45,
            EnvironmentSource::hdr(&map).with_hdr_rotation(rotation),
        )
    };

    let plain = MetricsCacheKey::new(&planes, &diamond, 0.60, 0.45, EnvironmentSource::hdr(&map));
    assert_eq!(key(EnvRotation::IDENTITY), plain);
    assert_eq!(key(EnvRotation::from_yaw(-0.0)), plain);
    assert_ne!(key(EnvRotation::from_yaw(0.5)), plain);
    assert_ne!(
        key(EnvRotation::from_yaw(0.5)),
        key(EnvRotation::from_yaw(0.6))
    );
    assert_eq!(
        key(EnvRotation::from_yaw(0.5)),
        key(EnvRotation::from_yaw(0.5))
    );
}
