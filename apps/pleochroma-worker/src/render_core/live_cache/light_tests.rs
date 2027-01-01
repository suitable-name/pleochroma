//! The light of a cached pass over a tilted frame: the description the cache key, the frame and
//! the card's scene read, and the pixels it shades.

use super::{tests::SERIAL, *};
use crate::test_support::{
    tilted_scene, to_the_eye, trace::picture_distance, unique_hdr, with_sky_axis,
};
use pleochroma::{
    optics::raytracer::LightingPreset,
    renderer::{
        cpu_frame::trace_live_tiles_surface_cached,
        env_map::{HdrLimits, environment_from_hdr_bytes},
        frame_scene::SampleRange,
    },
};

/// The pass of `scene` over `live` shaded from a path cache of its own under the studio light
/// with its zenith written to `axis`, one sum per live pixel in payload order.
///
/// It is the estimator of the cached pass, so the two agree but for the last bits of the axis;
/// the plain path tracer draws other samples and differs from it by its noise. The light is
/// written here and does not go through `environment_for`.
fn cached_reference(scene: &SceneState, live: &LiveTiles, axis: Vec3) -> Vec<Vec3> {
    let camera = super::super::scene_camera(scene).unwrap();
    let finishes = resolve_facet_finishes(scene);
    let material = scene.traced_material();
    let frame = FrameScene {
        camera: &camera,
        width: scene.width,
        height: scene.height,
        planes: &scene.planes,
        facet_finishes: &finishes,
        material: &material,
        max_bounces: scene.max_bounces,
        environment: with_sky_axis(crate::assets::environment_source(scene, None), axis),
    };
    let surfaces = scene.effects.surfaces();
    let extras = StoneExtras {
        tools: &scene.tools,
        fluorescence: &scene.fluorescence,
        surface: scene.effects.surface_scene(&surfaces),
    };
    let soa = build_plane_soa(&scene.planes);
    let options = CacheOptions {
        settings: BuildSettings::default(),
        budget_bytes: Some(WORKER_CACHE_CAP_BYTES),
    };
    let cache = PathCacheFrame::new(&frame, &soa, extras, options).expect("the stone is cached");
    let pixels = (scene.width * scene.height) as usize;
    let (mut sum, mut half_b) = (vec![Vec3::ZERO; pixels], vec![Vec3::ZERO; pixels]);
    trace_live_tiles_surface_cached(
        &frame,
        extras,
        &soa,
        live,
        SampleRange {
            offset: 0,
            count: 96,
        },
        (&mut sum, &mut half_b),
        Some(&cache),
    )
    .expect("the test scene is a valid frame");
    gather_live(live, &sum, &half_b)
        .into_iter()
        .map(|(sum, _)| sum)
        .collect()
}

/// The lighting of a cached pass has its zenith at the viewer under the Grading
/// tray and in the Contrast view, and over the table under a lighting that describes a room.
/// Fails if the cache path hands out the light fixed to the stone.
#[test]
fn a_tilted_frame_is_lit_about_its_camera() {
    for (preset, turns) in [
        (LightingPreset::IsoHemisphere, true),
        (LightingPreset::Aset, true),
        (LightingPreset::LightTent, false),
    ] {
        let scene = tilted_scene(preset);
        let camera = super::super::scene_camera(&scene).unwrap();
        let axis = cache_lighting(&scene, None, &camera).sky_axis();
        let want = if turns {
            to_the_eye(scene.yaw, scene.pitch)
        } else {
            Vec3::Y
        };
        assert!((axis - want).length() < 1e-6, "{preset:?}: {axis}");
    }
    let bytes = unique_hdr(16, 8);
    let map = environment_from_hdr_bytes(&bytes, HdrLimits::DEFAULT).unwrap();
    let scene = tilted_scene(LightingPreset::Aset);
    let camera = super::super::scene_camera(&scene).unwrap();
    let axis = cache_lighting(&scene, Some(&map), &camera).sky_axis();
    assert_eq!(axis, Vec3::Y, "an HDR map does not turn");
}

/// The pixels of a cached pass are those of the turned light, and not those of the light
/// fixed to the stone. Fails if the cache shades under the unturned light.
#[test]
fn a_cached_pass_draws_the_turned_sky() {
    let _turn = crate::blocks::lock::lock(&SERIAL);
    clear_resident();
    let live = LiveTiles::all(16, 16, 8);
    let gpu = GpuBackend::disabled();
    let never = AtomicBool::new(false);
    for preset in [LightingPreset::IsoHemisphere, LightingPreset::Aset] {
        for pitch in [0.9, 0.72] {
            let mut scene = tilted_scene(preset);
            scene.pitch = pitch;
            let tray = TrayRef::default();
            let cached = trace_live_pass_cached(&gpu, &scene, &live, (0, 96), 2, &never, tray)
                .expect("not cancelled");
            let drawn: Vec<Vec3> = cached.into_iter().map(|(sum, _)| sum).collect();
            let want = cached_reference(&scene, &live, to_the_eye(scene.yaw, pitch));
            let total: f32 = want.iter().copied().map(Vec3::element_sum).sum();
            let fixed = cached_reference(&scene, &live, Vec3::Y);
            let stale = picture_distance(&want, &fixed);
            assert!(
                stale > 1e-2 * total,
                "{preset:?} at {pitch}: premise: the light shows the turn, {stale} of {total}"
            );
            let off = picture_distance(&drawn, &want);
            assert!(
                off <= 1e-3 * total,
                "{preset:?} at {pitch}: {off} of {total}"
            );
        }
    }
    clear_resident();
}
