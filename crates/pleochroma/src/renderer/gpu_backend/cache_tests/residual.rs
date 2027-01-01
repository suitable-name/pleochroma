//! The host completion of corrupt fired entries beside valid ones
//! whose value is known from a direct trace.

use glam::Vec3;

use super::{
    super::{CacheTier, GpuPathCache, HostSlab},
    FRAME, Fixture, TILE, bits, coarse_frame, current_shader_of,
};
use crate::{
    geometry::tool::{PreparedTools, StoneGeometry},
    optics::raytracer::{
        Estimator, pixel_rotations, sample_draws,
        surface::SurfaceScene,
        transport::{
            PreparedMaterial, TraceRay, TraceRequest, trace_spectral_ray_attributed_prepared,
            trace_spectral_ray_prepared,
        },
        wrapped_hero_wavelengths,
    },
    renderer::{
        adaptive::LiveTiles,
        frame_scene::FrameScene,
        path_cache::{
            PathCacheFrame,
            shade::{RESIDUAL_FIRE_GAIN, RESIDUAL_FLOOR, is_covered},
        },
    },
};

/// The least luminance the direct trace of a chosen sample has.
const SIGNAL_FLOOR: f32 = 1.0e-3;

/// One valid fired entry and its completion, computed without the completion code.
#[derive(Clone, Copy)]
struct Known {
    virtual_pixel: u32,
    sample: u32,
    position: u32,
    positions: u32,
    value: Vec3,
}

/// The fired entry of `(virtual_pixel, sample, position)` if its direct path carries light that
/// no record of the position covers: its value is the plain tracer's divided by the probability
/// of tracing.
fn uncovered_entry(
    frame: &PathCacheFrame<'_, '_>,
    fixture: &Fixture,
    scene: &FrameScene<'_>,
    host: &HostSlab<'_>,
    (virtual_pixel, sample, local): (u32, u32, usize),
) -> Option<Known> {
    let pixel = host.pixels[virtual_pixel as usize];
    let (x, y) = (pixel % FRAME.0, pixel / FRAME.0);
    let tile = frame.tile(frame.tile_of((x, y))).expect("the tile");
    let positions = tile.pixel_positions(((y % TILE) * TILE + (x % TILE)) as usize);
    let position = positions.start + local;
    let residual = tile.position_residual(position);
    if residual < RESIDUAL_FLOOR {
        return None;
    }

    let rot = pixel_rotations(pixel);
    let jitter = sample_draws(pixel, u32::try_from(local).expect("a small index"), &rot);
    let ray = scene.camera.generate_ray(
        x as f32,
        y as f32,
        FRAME.0 as f32,
        FRAME.1 as f32,
        jitter.jitter_x,
        jitter.jitter_y,
    );
    let draws = sample_draws(pixel, sample, &rot);
    let lights = scene.environment.studio_lights();
    let request = TraceRequest::new(
        TraceRay {
            initial_ray: ray,
            max_bounces: scene.max_bounces,
            environment: scene.environment,
            rng_seed: draws.seed,
            hero_rand: draws.hero_rand,
        },
        StoneGeometry::planes_only(scene.planes),
        &fixture.soa,
        PreparedTools::none(),
        &[],
    )
    .with_studio_lights(lights.as_ref());
    let prepared = PreparedMaterial::new(&fixture.material).with_estimator(Estimator::Branching);
    let traced = trace_spectral_ray_prepared(request, &prepared, None, SurfaceScene::IDEAL);
    let (_, events) =
        trace_spectral_ray_attributed_prepared(request, &prepared, SurfaceScene::IDEAL);
    let hero = wrapped_hero_wavelengths::<8>(draws.hero_rand)[0];
    if traced.y <= SIGNAL_FLOOR || is_covered(tile.position_records(position), hero, &events) {
        return None;
    }
    Some(Known {
        virtual_pixel,
        sample,
        position: u32::try_from(local).expect("a small index"),
        positions: u32::try_from(positions.len()).expect("a small count"),
        value: traced / (residual * RESIDUAL_FIRE_GAIN).min(1.0),
    })
}

/// Two uncovered samples with light of two different pixels of the slab.
fn two_known_entries(
    frame: &PathCacheFrame<'_, '_>,
    fixture: &Fixture,
    scene: &FrameScene<'_>,
    host: &HostSlab<'_>,
) -> [Known; 2] {
    let mut found: Vec<Known> = Vec::new();
    for virtual_pixel in 0..u32::try_from(host.pixels.len()).expect("a small slab") {
        let pixel = host.pixels[virtual_pixel as usize];
        let (x, y) = (pixel % FRAME.0, pixel / FRAME.0);
        let tile = frame.tile(frame.tile_of((x, y))).expect("the tile");
        let count = tile
            .pixel_positions(((y % TILE) * TILE + (x % TILE)) as usize)
            .len();
        let first = (0..count)
            .flat_map(|local| (0..64_u32).map(move |sample| (virtual_pixel, sample, local)))
            .find_map(|entry| uncovered_entry(frame, fixture, scene, host, entry));
        found.extend(first);
        if let [a, b] = found[..] {
            return [a, b];
        }
    }
    panic!("the fixture has no two pixels with an uncovered sample above {SIGNAL_FLOOR}");
}

/// Fired entries with a position equal to the pixel's count or `u32::MAX`, or with a
/// pixel outside the slab, mixed in several orders with two valid entries: the valid rows equal
/// the direct trace (above the signal floor), the corrupt positions are exactly zero, the pixels
/// outside the slab give no row, and every row keeps its sample. A completion that is zero
/// everywhere, or that lets a corrupt entry take or change a valid row, fails.
#[test]
fn a_fired_entry_with_a_position_the_pixel_does_not_have_completes_to_zero() {
    let fixture = Fixture::new();
    let scene = fixture.scene();
    let cache_frame = coarse_frame(&scene, &fixture.soa);
    let cache = GpuPathCache::new(&cache_frame, CacheTier::Vram);
    let live = LiveTiles::all(FRAME.0, FRAME.1, TILE);
    let host = cache.prepare_slab(0, &live).expect("slab 0");
    let shader = current_shader_of(&cache_frame, &scene, &fixture);
    let known = two_known_entries(&cache_frame, &fixture, &scene, &host);
    let past_the_end = u32::try_from(host.pixels.len()).expect("a small slab");

    // The kept rows in key order, `None` for one that must be exactly zero.
    let mut rows: Vec<([u32; 4], Option<Vec3>)> = Vec::new();
    for k in known {
        rows.push(([k.virtual_pixel, k.sample, k.position, 0], Some(k.value)));
        rows.push(([k.virtual_pixel, k.sample, k.positions, 0], None));
        rows.push(([k.virtual_pixel, k.sample, u32::MAX, 0], None));
    }
    rows.sort_by_key(|&(key, _)| key);
    let mut entries: Vec<[u32; 4]> = rows.iter().map(|&(key, _)| key).collect();
    entries.push([past_the_end, known[0].sample, 0, 0]);
    entries.push([u32::MAX, known[0].sample, 0, 0]);

    let mut reversed = entries.clone();
    reversed.reverse();
    let mut rotated = entries.clone();
    rotated.rotate_left(3);
    for mut fired in [entries, reversed, rotated] {
        let completed = cache.complete_residuals(&shader, &host, FRAME.0, &mut fired);
        assert_eq!(completed.len(), rows.len(), "{completed:?}");
        for (&(virtual_pixel, sample, value), &(key, expected)) in completed.iter().zip(&rows) {
            assert_eq!((virtual_pixel, sample), (key[0] as usize, key[1]));
            match expected {
                Some(want) => assert!(
                    (value - want).abs().max_element() <= want.max_element() * 1.0e-6,
                    "{key:?}: {value} against the direct trace {want}"
                ),
                None => assert_eq!(bits(value), [0; 3], "{key:?}"),
            }
        }
    }
}
