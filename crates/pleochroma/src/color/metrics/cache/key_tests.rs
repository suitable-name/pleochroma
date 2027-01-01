//! The key of the metrics cache holds what the figures depend on and nothing else. The
//! evaluations the cache runs are counted where they run, and what it serves is compared with
//! figures computed on other paths.

use super::*;
use crate::{
    color::metrics::{
        FIGURE_MODEL_VERSION, Head, SCREEN_GRID, Sky, canonical_environment,
        evaluate_gem_optical_metrics_finished, evaluate_pose_figures,
    },
    geometry::cuts::StandardGemCuts,
    optics::raytracer::{camera::FACE_UP_PITCH, environment::MAX_HEAD_SHADOW_DEG},
    renderer::env_map::EnvironmentMap,
};
use glam::Vec3;

const POSE: (f32, f32) = (0.6, 1.2);

/// The rating on the face grid under the standard, at [`POSE`].
fn standard<'a>(planes: &'a [GpuFacetPlane], material: &'a GemMaterial) -> Rating<'a> {
    Rating {
        stone: FinishedStone::polished(StoneGeometry::planes_only(planes)),
        material,
        yaw: POSE.0,
        pitch: POSE.1,
        environment: canonical_environment(),
        model: FIGURE_MODEL_VERSION,
        grid: FACE_GRID,
    }
}

/// The figures of `rating` through the cache, counting the evaluations it runs.
fn counted<'a>(
    slot: &mut Option<MetricsCache>,
    rating: Rating<'a>,
    evaluations: &mut usize,
) -> GemOpticalMetrics {
    reuse_or_evaluate(slot, rating, |rating: Rating<'a>| {
        *evaluations += 1;
        rating.evaluate()
    })
}

/// The figures under the standard sky with the head `head_deg`, from the public pose figures.
fn under_the_standard(rating: Rating<'_>, grid: u16, head_deg: f32) -> GemOpticalMetrics {
    evaluate_pose_figures(
        rating.stone,
        rating.material,
        (rating.yaw, rating.pitch),
        grid,
        &Sky::standard(),
        Head::soft(head_deg),
        MetricsWanted::ALL,
    )
    .into_display()
}

fn bits(m: &GemOpticalMetrics) -> [u32; 6] {
    [
        m.brilliance_pct.to_bits(),
        m.fire_index.to_bits(),
        m.scintillation_pct.to_bits(),
        m.windowing_pct.to_bits(),
        m.extinction_pct.to_bits(),
        m.doubling_arcmin.to_bits(),
    ]
}

/// Fails when the key leaves the grid out, so a figure rated on the screen grid is served
/// for the face grid or the other way round.
#[test]
fn a_screen_grid_result_is_never_served_for_the_face_grid() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let diamond = GemMaterial::diamond();
    let face = standard(&planes, &diamond);
    let screen = Rating {
        grid: SCREEN_GRID,
        ..face
    };
    let fresh_face = under_the_standard(face, FACE_GRID, 16.0);
    let fresh_screen = under_the_standard(face, SCREEN_GRID, 16.0);
    assert_ne!(
        bits(&fresh_face),
        bits(&fresh_screen),
        "test premise: the two grids rate differently"
    );

    let (mut slot, mut evaluations) = (None, 0);
    for (rating, expected, total) in [
        (screen, &fresh_screen, 1),
        (face, &fresh_face, 2),
        (face, &fresh_face, 2),
        (screen, &fresh_screen, 3),
    ] {
        let served = counted(&mut slot, rating, &mut evaluations);
        assert_eq!(bits(&served), bits(expected), "grid {}", rating.grid);
        assert_eq!(evaluations, total, "grid {}", rating.grid);
    }
}

/// Fails when two keys that differ only in the figure model are equal, or when the key of
/// the public constructor names another model than [`FIGURE_MODEL_VERSION`].
#[test]
fn the_figure_model_is_in_the_key() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let diamond = GemMaterial::diamond();
    let shown = standard(&planes, &diamond);
    let other = Rating { model: 1, ..shown };

    assert_eq!(shown.key().model, 2);
    assert_ne!(other.key(), shown.key());
    assert_eq!(
        other.key(),
        MetricsCacheKey {
            model: 1,
            ..shown.key()
        },
        "the model is all that differs"
    );
    let public = MetricsCacheKey::new(&planes, &diamond, POSE.0, POSE.1, canonical_environment());
    assert_eq!(public.model, FIGURE_MODEL_VERSION);
}

/// Fails when the head slider leaves the key where the picture has a head (the Grading
/// tray, the Contrast view, the light tent and the two daylight lightings), or enters it where
/// the picture has none (the studio rigs and an HDR map).
#[test]
fn the_head_slider_is_in_the_key_where_the_picture_has_a_head() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let diamond = GemMaterial::diamond();
    let key = |environment| MetricsCacheKey::new(&planes, &diamond, POSE.0, POSE.1, environment);

    for preset in [
        LightingPreset::IsoHemisphere,
        LightingPreset::Aset,
        LightingPreset::LightTent,
        LightingPreset::DaylightDome,
        LightingPreset::DaylightSun,
    ] {
        let scene = preset.studio(1.0, 0.85, 0.95);
        for other in [0.0, 30.0, MAX_HEAD_SHADOW_DEG] {
            assert_ne!(
                key(scene),
                key(scene.with_head_shadow(other)),
                "{preset:?} at {other}"
            );
        }
    }
    for preset in [
        LightingPreset::Daylight,
        LightingPreset::Incandescent,
        LightingPreset::RingLights,
        LightingPreset::DarkSpotlight,
    ] {
        let scene = preset.studio(1.0, 0.85, 0.95);
        for other in [0.0, 30.0] {
            assert_eq!(
                key(scene),
                key(scene.with_head_shadow(other)),
                "{preset:?} at {other}"
            );
        }
    }
    let map = EnvironmentMap::uniform(8, 4, [0.5, 0.5, 0.5]);
    let scene = EnvironmentSource::hdr(&map);
    assert_eq!(key(scene), key(scene.with_head_shadow(30.0)));
}

/// Fails when the key of a viewer lighting holds its light pose or which of the two it
/// is. Neither is read: the figures computed afresh have the same bits.
#[test]
fn the_viewer_lightings_share_one_key_and_read_no_light_pose() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let diamond = GemMaterial::diamond();
    let stone = FinishedStone::polished(StoneGeometry::planes_only(&planes));
    let key = |environment| MetricsCacheKey::new(&planes, &diamond, POSE.0, POSE.1, environment);
    let fresh = |environment| {
        bits(&evaluate_gem_optical_metrics_finished(
            stone,
            &diamond,
            POSE.0,
            POSE.1,
            environment,
        ))
    };
    let tray = LightingPreset::IsoHemisphere.studio(1.0, 0.85, 0.95);
    for other in [
        LightingPreset::IsoHemisphere.studio(1.0, 0.2, 0.3),
        LightingPreset::Aset.studio(1.0, 2.0, 0.4),
    ] {
        assert_eq!(key(tray), key(other));
        assert_eq!(fresh(tray), fresh(other));
    }
}

/// Fails when a camera or head change serves the entry on hand, or when a change no
/// figure reads (exposure, backdrop, surface glare, the sky axis of a frame) evaluates again.
#[test]
fn the_cached_pose_is_recomputed_only_for_what_a_figure_reads() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let diamond = GemMaterial::diamond();
    let first = Rating {
        pitch: FACE_UP_PITCH,
        ..standard(&planes, &diamond)
    };
    let shown_otherwise = Rating {
        environment: first
            .environment
            .with_backdrop(0.23)
            .with_surface_glare(0.0)
            .for_viewer(Vec3::NEG_Z),
        ..first
    };
    let brighter = Rating {
        environment: LightingPreset::IsoHemisphere.studio(3.0, 0.85, 0.95),
        ..first
    };
    let moved = Rating {
        pitch: 1.0,
        ..first
    };
    let wider_head = Rating {
        environment: moved.environment.with_head_shadow(30.0),
        ..moved
    };

    let (mut slot, mut evaluations) = (None, 0);
    for (name, rating, head_deg, total) in [
        ("first", first, 16.0, 1),
        ("tray and glare", shown_otherwise, 16.0, 1),
        ("exposure", brighter, 16.0, 1),
        ("camera", moved, 16.0, 2),
        ("head", wider_head, 30.0, 3),
    ] {
        let served = counted(&mut slot, rating, &mut evaluations);
        let fresh = under_the_standard(rating, FACE_GRID, head_deg);
        assert_eq!(bits(&served), bits(&fresh), "{name}");
        assert_eq!(evaluations, total, "{name}");
    }
    assert_ne!(
        bits(&under_the_standard(moved, FACE_GRID, 16.0)),
        bits(&under_the_standard(moved, FACE_GRID, 30.0)),
        "test premise: the head changes the figures"
    );
}
