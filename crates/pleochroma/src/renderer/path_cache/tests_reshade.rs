//! Tests of the re-shade: it is deterministic, it equals the mean of phase B under the same
//! lighting, and a lighting or exposure change keeps the cache and changes the image.

use std::sync::atomic::AtomicBool;

use super::{
    BuildSettings, COMBS, CacheKey, CacheOptions, PathCacheFrame, ReshadeError, Reshaded,
    comb_hero_rand, reshade as reshade_with,
    tests_support::{MAX_BOUNCES, Rig, SIZE, STONE_PIXELS, glass, uniaxial_glass},
};
use crate::{
    optics::raytracer::{
        BACKDROP_GREY, EnvironmentSource, LightingPreset, pixel_rotations,
        transport::PreparedMaterial,
    },
    renderer::{
        frame_scene::{FrameScene, StoneExtras},
        test_stats::{assert_z_stats, smooth_environment},
    },
};

/// The scene of `rig` under `environment`.
fn scene_under<'a>(rig: &'a Rig, environment: EnvironmentSource<'a>) -> FrameScene<'a> {
    FrameScene {
        environment,
        ..rig.scene(SIZE, MAX_BOUNCES)
    }
}

/// The path cache of `scene` (an eligible plain stone).
fn cache_of<'s, 'a>(scene: &'s FrameScene<'a>, rig: &'s Rig) -> PathCacheFrame<'s, 'a> {
    PathCacheFrame::new(
        scene,
        &rig.soa,
        StoneExtras::plain(),
        CacheOptions::default(),
    )
    .expect("a plain glass stone may use the cache")
}

fn daylight(exposure: f32) -> EnvironmentSource<'static> {
    LightingPreset::Daylight
        .studio(exposure, 0.4, 0.35)
        .with_backdrop(BACKDROP_GREY)
}

fn light_tent(exposure: f32) -> EnvironmentSource<'static> {
    LightingPreset::LightTent
        .studio(exposure, 0.4, 0.35)
        .with_backdrop(BACKDROP_GREY)
}

fn never() -> AtomicBool {
    AtomicBool::new(false)
}

/// [`reshade_with`] for a plain stone (no tools, no fluorescence, the ideal surface).
fn reshade(
    frame: &PathCacheFrame<'_, '_>,
    scene: &FrameScene<'_>,
    threads: usize,
    cancel: &AtomicBool,
) -> Result<Reshaded, ReshadeError> {
    reshade_with(frame, scene, StoneExtras::plain(), threads, cancel)
}

fn bits(image: &Reshaded) -> Vec<Option<[u32; 3]>> {
    image
        .pixels
        .iter()
        .map(|value| value.map(|value| value.to_array().map(f32::to_bits)))
        .collect()
}

#[test]
fn the_wavelength_set_is_six_combs_of_eight_a_slice_apart() {
    assert_eq!(COMBS, 6);
    let heroes: Vec<f32> = (0..COMBS).map(comb_hero_rand).collect();
    for pair in heroes.windows(2) {
        assert!((pair[1] - pair[0] - 1.0 / 48.0).abs() < 1e-6, "{heroes:?}");
    }
    assert!((heroes[0] - 0.5 / 48.0).abs() < 1e-6);
    assert!(heroes.iter().all(|&h| (0.0..1.0 / 8.0).contains(&h)));
}

#[test]
fn reshade_is_deterministic_whatever_the_thread_count() {
    let rig = Rig::brilliant(glass());
    let build = scene_under(&rig, light_tent(1.0));
    let frame = cache_of(&build, &rig);
    let scene = scene_under(&rig, daylight(1.0));
    let first = reshade(&frame, &scene, 1, &never()).expect("a re-shade");
    let again = reshade(&frame, &scene, 1, &never()).expect("a second re-shade");
    let threaded = reshade(&frame, &scene, 3, &never()).expect("a threaded re-shade");
    assert_eq!(bits(&first), bits(&again), "two calls, the same bytes");
    assert_eq!(
        bits(&first),
        bits(&threaded),
        "the thread count is invisible"
    );
    assert_eq!(
        first.mean_residual.to_bits(),
        threaded.mean_residual.to_bits()
    );
    assert_eq!(first.pixels.len(), (SIZE * SIZE) as usize);
}

#[test]
fn a_refused_helper_changes_no_result() {
    let rig = Rig::brilliant(glass());
    let build = scene_under(&rig, light_tent(1.0));
    let frame = cache_of(&build, &rig);
    let scene = scene_under(&rig, daylight(1.0));
    let expected = reshade(&frame, &scene, 3, &never()).expect("a re-shade");
    let refused = crate::share_out::refuse_helpers(0);
    let alone = reshade(&frame, &scene, 3, &never()).expect("a re-shade without helpers");
    assert_eq!(bits(&alone), bits(&expected));
    assert_eq!(
        alone.mean_residual.to_bits(),
        expected.mean_residual.to_bits()
    );
    assert_eq!(refused.refused(), 1);
}

#[test]
fn the_stone_is_covered_and_the_background_is_not() {
    let rig = Rig::brilliant(glass());
    let build = scene_under(&rig, light_tent(1.0));
    let frame = cache_of(&build, &rig);
    let image = reshade(&frame, &build, 2, &never()).expect("a re-shade");
    let at = |x: u32, y: u32| (y * SIZE + x) as usize;
    assert_eq!(image.pixels.len(), (SIZE * SIZE) as usize);
    let value = image.pixels[at(8, 8)].expect("the middle is stone");
    assert!(value.y > 0.0, "and it has light");
    assert_eq!(
        image.pixels[at(0, 0)],
        None,
        "the corner sees only the background"
    );
    assert!(image.pixels.iter().flatten().all(|value| value.is_finite()));
    // What the build dropped is a fraction of the light, not most of it.
    assert!(image.mean_residual >= 0.0 && image.mean_residual < 0.25);
}

/// The re-shade of a pixel is the mean of phase B's samples of it (without the residual
/// completion, which the re-shade leaves out): every pixel within a z score of the sample mean.
#[test]
fn reshade_equals_the_mean_of_phase_b_under_the_same_lighting() {
    let rig = Rig::brilliant(glass());
    let scene = scene_under(&rig, smooth_environment());
    let frame = cache_of(&scene, &rig);
    let image = reshade(&frame, &scene, 2, &never()).expect("a re-shade");
    let shader = frame
        .current_shader(
            &scene,
            &rig.soa,
            StoneExtras::plain(),
            &PreparedMaterial::new(&rig.material),
        )
        .expect("the cache serves its own scene");
    let samples = 3000_u32;
    let mut zs = Vec::new();
    for (x, y) in STONE_PIXELS {
        let index = (y * SIZE + x) as usize;
        let Some(value) = image.pixels[index] else {
            continue;
        };
        let rot = pixel_rotations(y * SIZE + x);
        let mut sum = [0.0_f64; 3];
        let mut squares = [0.0_f64; 3];
        for sample in 0..samples {
            let kept = frame
                .shade_sample(&shader, (x, y), sample, &rot)
                .expect("a covered pixel shades")
                .kept;
            for (i, v) in kept.to_array().into_iter().enumerate() {
                let v = f64::from(v);
                sum[i] += v;
                squares[i] = v.mul_add(v, squares[i]);
            }
        }
        let n = f64::from(samples);
        let reshaded = value.to_array();
        for ((total, square), value) in sum.iter().zip(&squares).zip(reshaded) {
            let mean = total / n;
            let mean_of_squares = square / n;
            let variance = mean.mul_add(-mean, mean_of_squares).max(0.0) * n / (n - 1.0);
            let error = (variance / n).sqrt();
            if error > 0.0 {
                zs.push((mean - f64::from(value)) / error);
            }
        }
    }
    assert!(zs.len() >= 9, "only {} values compared", zs.len());
    assert_z_stats(&zs, 4.0, "reshade against phase B");
}

#[test]
fn changing_the_lighting_keeps_the_cache_key_and_changes_the_image() {
    let rig = Rig::brilliant(glass());
    let tent = scene_under(&rig, light_tent(1.0));
    let day = scene_under(&rig, daylight(1.0));
    let bright = scene_under(&rig, light_tent(2.0));
    let settings = BuildSettings::default();
    let key = CacheKey::from_scene(&tent, &settings);
    assert_eq!(key, CacheKey::from_scene(&day, &settings));
    assert_eq!(key, CacheKey::from_scene(&bright, &settings));

    let frame = cache_of(&tent, &rig);
    let under_tent = reshade(&frame, &tent, 2, &never()).expect("a re-shade");
    let built = (frame.built_tiles(), frame.built_bytes());
    assert!(built.0 > 0, "the first re-shade built the tiles");
    let under_day = reshade(&frame, &day, 2, &never()).expect("a re-shade");
    let under_bright = reshade(&frame, &bright, 2, &never()).expect("a re-shade");
    assert_eq!(
        (frame.built_tiles(), frame.built_bytes()),
        built,
        "new lighting builds nothing"
    );

    let changed = |a: &Reshaded, b: &Reshaded| {
        a.pixels
            .iter()
            .zip(&b.pixels)
            .filter(|pair| {
                matches!(pair, (Some(p), Some(q)) if (p.y - q.y).abs() > 1.0e-3 * p.y.max(1.0e-6))
            })
            .count()
    };
    assert!(changed(&under_tent, &under_day) > 10, "another preset");
    assert!(changed(&under_tent, &under_bright) > 10, "another exposure");
    let centre = (8 * SIZE + 8) as usize;
    let brightness = |image: &Reshaded| image.pixels[centre].expect("the middle is stone").y;
    assert!(
        brightness(&under_bright) > brightness(&under_tent),
        "twice the exposure is brighter"
    );
}

#[test]
fn a_raised_cancel_and_a_wrong_size_are_refused() {
    let rig = Rig::brilliant(glass());
    let scene = scene_under(&rig, light_tent(1.0));
    let frame = cache_of(&scene, &rig);
    let cancelled = AtomicBool::new(true);
    assert_eq!(
        reshade(&frame, &scene, 2, &cancelled),
        Err(ReshadeError::Cancelled)
    );
    let other = FrameScene {
        width: SIZE + 1,
        ..scene_under(&rig, light_tent(1.0))
    };
    assert_eq!(
        reshade(&frame, &other, 2, &never()),
        Err(ReshadeError::SizeMismatch)
    );
}

#[test]
fn a_cache_of_another_material_is_refused_and_a_relit_scene_is_not() {
    let rig = Rig::brilliant(glass());
    let scene = scene_under(&rig, light_tent(1.0));
    let frame = cache_of(&scene, &rig);

    let other_rig = Rig::brilliant(uniaxial_glass());
    let other = scene_under(&other_rig, light_tent(1.0));
    assert_eq!(
        reshade(&frame, &other, 2, &never()),
        Err(ReshadeError::SceneMismatch)
    );

    // The lighting and the exposure are not in the key: only the geometry is compared.
    let relit = scene_under(&rig, light_tent(2.0));
    assert!(reshade(&frame, &relit, 2, &never()).is_ok());
}

#[test]
fn shared_tiles_follow_equal_size_scene_changes_and_allow_relighting() {
    use crate::optics::{
        dispersion::DispersionModel,
        raytracer::{Camera, build_plane_soa},
    };

    let rig = Rig::brilliant(glass());
    let a = scene_under(&rig, daylight(1.0));
    let options = CacheOptions {
        settings: BuildSettings {
            tile: 8,
            k0: 1,
            k_max: 1,
            ..BuildSettings::default()
        },
        ..CacheOptions::default()
    };
    let original = PathCacheFrame::new(&a, &rig.soa, StoneExtras::plain(), options).expect("A");
    let a_image = reshade(&original, &a, 1, &never()).expect("A renders");
    assert!(a_image.pixels.iter().any(Option::is_some));
    assert_eq!(original.builds(), original.tile_count());

    let saved = original.shared_tiles();
    let equivalent_material = rig.material.clone();
    let restored = FrameScene {
        material: &equivalent_material,
        ..a
    };
    let mut planes = rig.planes.clone();
    planes[0].d -= 0.1;
    let mut material = rig.material.clone();
    material.dispersion = DispersionModel::Cauchy {
        a: 2.2,
        b: 0.003,
        c: 0.0,
    };
    let camera = Camera::new(0.9, 0.28, 5.0, 18.0).expect("valid camera");
    let replacements = [
        FrameScene {
            planes: &planes,
            ..a
        },
        FrameScene {
            material: &material,
            ..a
        },
        FrameScene {
            camera: &camera,
            ..a
        },
        FrameScene {
            max_bounces: 2,
            ..a
        },
    ];
    for replacement in replacements {
        let soa = build_plane_soa(replacement.planes);
        let b = PathCacheFrame::new(&replacement, &soa, StoneExtras::plain(), options).expect("B");
        assert_ne!(b.source(), original.source());
        assert_eq!(b.preload(&saved), Err(super::PathCacheOff::SourceMismatch));
        assert_eq!(b.built_tiles(), 0);
        let cold_b = PathCacheFrame::new(&replacement, &soa, StoneExtras::plain(), options)
            .expect("fresh B");
        assert_eq!(
            reshade(&b, &replacement, 1, &never()).expect("B renders"),
            reshade(&cold_b, &replacement, 1, &never()).expect("cold B renders")
        );
        assert_eq!(b.builds(), b.tile_count());

        let a_again = PathCacheFrame::new(&restored, &rig.soa, StoneExtras::plain(), options)
            .expect("A prepares again");
        assert_eq!(a_again.source(), original.source());
        assert_eq!(a_again.preload(&saved), Ok(original.tile_count()));
        assert!(std::ptr::eq(
            a_again.tile(0).expect("shared tile"),
            original.tile(0).expect("original tile"),
        ));
        assert_eq!(
            reshade(&a_again, &restored, 1, &never()).expect("A renders again"),
            a_image
        );
        assert_eq!(a_again.builds(), 0);
    }

    let more_positions = CacheOptions {
        settings: BuildSettings {
            k_max: 2,
            ..options.settings
        },
        ..options
    };
    let changed_settings = PathCacheFrame::new(&a, &rig.soa, StoneExtras::plain(), more_positions)
        .expect("A with different phase A settings");
    assert_eq!(
        changed_settings.preload(&saved),
        Err(super::PathCacheOff::SourceMismatch)
    );

    assert_relight_reuses_the_source(&rig, &original, &a_image, options);
}

/// Relighting `rig` keeps the cache source of `original`, changes the image against
/// `a_image` and equals a cold build under the new lighting.
fn assert_relight_reuses_the_source(
    rig: &Rig,
    original: &PathCacheFrame<'_, '_>,
    a_image: &Reshaded,
    options: CacheOptions,
) {
    let relit = scene_under(rig, light_tent(0.5));
    let cold = PathCacheFrame::new(&relit, &rig.soa, StoneExtras::plain(), options)
        .expect("fresh relit frame");
    assert_eq!(cold.source(), original.source());
    let relit_image = reshade(original, &relit, 1, &never()).expect("original source relights");
    assert_ne!(bits(&relit_image), bits(a_image));
    assert_eq!(
        relit_image,
        reshade(&cold, &relit, 1, &never()).expect("cold relight")
    );
    assert_eq!(original.builds(), original.tile_count());
}

#[test]
fn a_shader_refuses_a_prepared_material_from_another_borrow() {
    use crate::optics::raytracer::transport::PreparedMaterial;

    let rig = Rig::brilliant(glass());
    let scene = scene_under(&rig, daylight(1.0));
    let frame = cache_of(&scene, &rig);
    let cloned = rig.material.clone();
    assert_eq!(
        frame
            .current_shader(
                &scene,
                &rig.soa,
                StoneExtras::plain(),
                &PreparedMaterial::new(&cloned)
            )
            .err(),
        Some(super::PathCacheOff::SourceMismatch)
    );
    let prepared = PreparedMaterial::new(&rig.material);
    assert!(
        frame
            .current_shader(&scene, &rig.soa, StoneExtras::plain(), &prepared.clone())
            .is_ok()
    );
    let mode = match prepared.optics_tables() {
        crate::optics::tables::OpticsTables::Off => crate::optics::tables::OpticsTables::On,
        crate::optics::tables::OpticsTables::On => crate::optics::tables::OpticsTables::Off,
    };
    assert_eq!(
        frame
            .current_shader(
                &scene,
                &rig.soa,
                StoneExtras::plain(),
                &prepared.with_optics_tables(mode),
            )
            .err(),
        Some(super::PathCacheOff::SourceMismatch)
    );
}
