//! The gemological-metrics cache: recomputing [`super::evaluate_gem_optical_metrics`] is
//! expensive (single-threaded analytical raytracing), and its result depends only on a handful
//! of inputs that do not change between progressive-accumulation samples -- see
//! [`compute_or_reuse_pose_metrics`].
//!
//! Shared by the desktop's metrics worker and the browser app's solve Worker, so both
//! recompute on exactly the same changes.

use super::{
    GemOpticalMetrics,
    evaluate::{MetricsWanted, observe_under},
    finished::FinishedStone,
    ledger::picture_has_head,
    model::{FACE_GRID, FIGURE_MODEL_VERSION},
};
use crate::{
    geometry::{plane::GpuFacetPlane, tool::StoneGeometry},
    optics::{
        materials::{GemMaterial, material_fingerprint},
        raytracer::{EnvironmentSource, FacetFinish, LightingPreset},
    },
    render_setup::hash_geometry,
};
use std::{
    collections::hash_map::DefaultHasher,
    hash::{Hash, Hasher},
};

/// The part of an [`EnvironmentSource`] the figures depend on.
///
/// In, because a figure reads it:
///
/// - the preset, which picks the sky ([`metric_sky`](super::metric_sky));
/// - the light yaw and pitch of a rig, which place its lights and set its white paper;
/// - the head-shadow angle where the lighting has a head (the dome of the Grading tray and of
///   the Contrast view, and the pictures of the light tent, the daylight dome and the daylight
///   sun), and 0 where it has none (the studio rigs);
/// - an HDR map, by its identity, and its turn.
///
/// Out, because no figure reads it:
///
/// - the exposure and the backdrop. A figure is a ratio to white: the white of a dome, or
///   white paper in the same light, and a rig is read at exposure 1 and without the tray. The
///   user's tray is no part of the light: a leaf through a down-facing facet reads nothing, so
///   a stone that is one big window has a low Brilliance on every tray;
/// - the stone's shadow on the tray and the glossy tray, for the same reason;
/// - the surface glare, which scales the glare of the picture; the figures report it in full;
/// - the sky axis, the zenith of one frame of the picture; a figure builds its dome about the
///   eye of the pose it rates;
/// - under the Grading tray and the Contrast view, the light yaw and pitch (their dome reads
///   none) and which of the two it is (both give the standard sky).
#[derive(Clone, Copy, PartialEq, Debug)]
enum EnvironmentKey {
    /// A lighting that stays with the viewer ([`LightingPreset::stays_with_viewer`]).
    Viewer {
        /// Bits of the scene's head-shadow angle in degrees.
        head_deg_bits: u32,
    },
    /// Any other analytic rig.
    Rig {
        preset: LightingPreset,
        light_yaw: f32,
        light_pitch: f32,
        /// Bits of the scene's head-shadow angle in degrees where the picture of the preset
        /// has a head, of 0 where it has none.
        head_deg_bits: u32,
    },
    /// A loaded HDR panorama, by [`EnvironmentMap::id`](crate::renderer::env_map::EnvironmentMap::id) (the map is immutable, so one id is
    /// one set of texels), turned by the bits of its
    /// [`EnvRotation`](crate::renderer::env_map::EnvRotation) (`[cos, sin]`; an unturned map
    /// carries the identity's bits), because the figures look the map up along rotated
    /// directions. A map has no head.
    Hdr {
        map_id: u64,
        rotation_bits: [u32; 2],
    },
}

impl EnvironmentKey {
    const fn new(environment: EnvironmentSource<'_>) -> Self {
        match environment {
            EnvironmentSource::Studio {
                preset,
                head_shadow_deg,
                ..
            } if preset.stays_with_viewer() => Self::Viewer {
                head_deg_bits: head_shadow_deg.to_bits(),
            },
            EnvironmentSource::Studio {
                preset,
                light_yaw,
                light_pitch,
                head_shadow_deg,
                ..
            } => Self::Rig {
                preset,
                light_yaw,
                light_pitch,
                head_deg_bits: if picture_has_head(preset) {
                    head_shadow_deg.to_bits()
                } else {
                    0.0_f32.to_bits()
                },
            },
            EnvironmentSource::HdrMap { map, rotation, .. } => Self::Hdr {
                map_id: map.id(),
                rotation_bits: rotation.bits(),
            },
        }
    }
}

/// A 64-bit fingerprint of which facets are frosted; `0` when none is.
///
/// An empty list and an all-polished list give `0`, any other list a non-zero hash. Only the
/// frosted positions count, so lists that differ in length or in trailing polished entries but
/// mean the same stone hash alike. Callers that keep their own copy of a finish list (the live
/// metrics worker's request) compare this beside the list.
#[must_use]
pub fn finishes_hash(finishes: &[FacetFinish]) -> u64 {
    if !finishes.contains(&FacetFinish::Frosted) {
        return 0;
    }
    let mut hasher = DefaultHasher::new();
    for (index, finish) in finishes.iter().enumerate() {
        if *finish == FacetFinish::Frosted {
            index.hash(&mut hasher);
        }
    }
    // Zero is reserved for "nothing frosted".
    hasher.finish().max(1)
}

/// Inputs that fully determine the figures of one pose.
///
/// They are the camera pose, the lighting (the fields `EnvironmentKey` names), the material, the
/// stone with its tools and facet finishes, the figure model and the face grid. Nothing else
/// enters, so the figures only need recomputing when one of these changes.
#[derive(Clone, PartialEq, Debug)]
pub struct MetricsCacheKey {
    yaw: f32,
    pitch: f32,
    /// The lighting the figures were scored under.
    environment: EnvironmentKey,
    /// [`material_fingerprint`] of the resolved material itself, NOT just its name -- a
    /// custom material can be edited in place and re-saved under the same name, changing
    /// the refractive index while leaving the name untouched. A fingerprint rather than a
    /// clone keeps the key (and each comparison of keys) small.
    material_fingerprint: u64,
    planes_hash: u64,
    /// [`finishes_hash`] of the facet finishes, `0` for a stone with no frosted facet.
    ///
    /// [`hash_geometry`] is not changed to carry this: other caches share it.
    finishes_hash: u64,
    /// The number of the figure model ([`FIGURE_MODEL_VERSION`]).
    model: u32,
    /// The cells a side of the face grid the pose was rated on.
    grid: u16,
}

impl MetricsCacheKey {
    /// The key for one camera pose of a stone under `environment`.
    #[must_use]
    pub fn new(
        active_planes: &[GpuFacetPlane],
        material: &GemMaterial,
        yaw: f32,
        pitch: f32,
        environment: EnvironmentSource<'_>,
    ) -> Self {
        Self::new_geom(
            StoneGeometry::planes_only(active_planes),
            material,
            yaw,
            pitch,
            environment,
        )
    }

    /// [`Self::new`] for a stone with tools. [`hash_geometry`] feeds the tool bytes into
    /// the key only when there are tools, so a planar key is exactly what [`Self::new`]
    /// always produced.
    #[must_use]
    pub fn new_geom(
        geom: StoneGeometry<'_>,
        material: &GemMaterial,
        yaw: f32,
        pitch: f32,
        environment: EnvironmentSource<'_>,
    ) -> Self {
        Self::new_finished(
            FinishedStone::polished(geom),
            material,
            yaw,
            pitch,
            environment,
        )
    }

    /// [`Self::new_geom`] for a stone with facet finishes. A list with no frosted facet
    /// (including an empty one) gives exactly the key of [`Self::new_geom`].
    #[must_use]
    pub fn new_finished(
        stone: FinishedStone<'_>,
        material: &GemMaterial,
        yaw: f32,
        pitch: f32,
        environment: EnvironmentSource<'_>,
    ) -> Self {
        Rating::shown(stone, material, [yaw, pitch], environment).key()
    }
}

/// One rating of a pose: what is rated, under which lighting and by which figures.
#[derive(Clone, Copy)]
struct Rating<'a> {
    stone: FinishedStone<'a>,
    material: &'a GemMaterial,
    yaw: f32,
    pitch: f32,
    environment: EnvironmentSource<'a>,
    /// The number of the figure model the figures are computed by.
    model: u32,
    /// The cells a side of the face grid.
    grid: u16,
}

impl<'a> Rating<'a> {
    /// The rating this process shows: its figure model, on [`FACE_GRID`].
    const fn shown(
        stone: FinishedStone<'a>,
        material: &'a GemMaterial,
        [yaw, pitch]: [f32; 2],
        environment: EnvironmentSource<'a>,
    ) -> Self {
        Self {
            stone,
            material,
            yaw,
            pitch,
            environment,
            model: FIGURE_MODEL_VERSION,
            grid: FACE_GRID,
        }
    }

    fn key(self) -> MetricsCacheKey {
        MetricsCacheKey {
            yaw: self.yaw,
            pitch: self.pitch,
            environment: EnvironmentKey::new(self.environment),
            material_fingerprint: material_fingerprint(self.material),
            planes_hash: hash_geometry(self.stone.geometry()),
            finishes_hash: finishes_hash(self.stone.finishes()),
            model: self.model,
            grid: self.grid,
        }
    }

    /// The figures, computed: the full set.
    fn evaluate(self) -> GemOpticalMetrics {
        observe_under(
            self.stone,
            self.material,
            (self.yaw, self.pitch),
            self.grid,
            self.environment,
            MetricsWanted::ALL,
        )
        .into_display()
    }
}

/// Cached result of the (expensive, single-threaded) gemological metrics evaluation.
///
/// Keyed on the inputs that determine it, and reused across progressive-accumulation
/// frames where the camera, light, material, and geometry haven't moved.
pub struct MetricsCache {
    key: MetricsCacheKey,
    metrics: GemOpticalMetrics,
}

/// The figures of `rating`: those on hand when the entry in `slot` was computed for the same
/// key, else what `evaluate` gives, which then replaces the entry.
fn reuse_or_evaluate<'a>(
    slot: &mut Option<MetricsCache>,
    rating: Rating<'a>,
    evaluate: impl FnOnce(Rating<'a>) -> GemOpticalMetrics,
) -> GemOpticalMetrics {
    let key = rating.key();
    if let Some(cache) = slot.as_ref().filter(|cache| cache.key == key) {
        return cache.metrics;
    }
    let metrics = evaluate(rating);
    *slot = Some(MetricsCache { key, metrics });
    metrics
}

/// Evaluates (or reuses, from `metrics_cache`) the gemological metrics for one pose under
/// `environment`.
pub fn compute_or_reuse_pose_metrics(
    metrics_cache: &mut Option<MetricsCache>,
    active_planes: &[GpuFacetPlane],
    current_mat: &GemMaterial,
    yaw: f32,
    pitch: f32,
    environment: EnvironmentSource<'_>,
) -> GemOpticalMetrics {
    compute_or_reuse_pose_metrics_geom(
        metrics_cache,
        StoneGeometry::planes_only(active_planes),
        current_mat,
        yaw,
        pitch,
        environment,
    )
}

/// [`compute_or_reuse_pose_metrics`] for a stone with tools.
pub fn compute_or_reuse_pose_metrics_geom(
    metrics_cache: &mut Option<MetricsCache>,
    geom: StoneGeometry<'_>,
    current_mat: &GemMaterial,
    yaw: f32,
    pitch: f32,
    environment: EnvironmentSource<'_>,
) -> GemOpticalMetrics {
    compute_or_reuse_pose_metrics_finished(
        metrics_cache,
        FinishedStone::polished(geom),
        current_mat,
        yaw,
        pitch,
        environment,
    )
}

/// [`compute_or_reuse_pose_metrics_geom`] for a stone with facet finishes.
///
/// The finishes are part of the cache key (see [`finishes_hash`]), so frosting or unfrosting a
/// facet recomputes the entry; a list with no frosted facet keys and scores exactly as the
/// polished call does.
pub fn compute_or_reuse_pose_metrics_finished(
    metrics_cache: &mut Option<MetricsCache>,
    stone: FinishedStone<'_>,
    current_mat: &GemMaterial,
    yaw: f32,
    pitch: f32,
    environment: EnvironmentSource<'_>,
) -> GemOpticalMetrics {
    let rating = Rating::shown(stone, current_mat, [yaw, pitch], environment);
    reuse_or_evaluate(metrics_cache, rating, Rating::evaluate)
}

#[cfg(test)]
mod hdr_tests;

#[cfg(test)]
mod key_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{color::metrics::evaluate_gem_optical_metrics, geometry::cuts::StandardGemCuts};

    /// The environment the cache tests score under unless a test varies it.
    const fn studio() -> EnvironmentSource<'static> {
        LightingPreset::RingLights.studio(1.0, 0.85, 0.95)
    }

    fn key_for(material: &GemMaterial, planes: &[GpuFacetPlane]) -> MetricsCacheKey {
        MetricsCacheKey::new(planes, material, 0.60, 0.45, studio())
    }

    /// The same stone and pose under another preset scores differently, so it must not
    /// be served from the entry of the first; exposure and backdrop change no score and
    /// must not invalidate it.
    #[test]
    fn metrics_cache_key_follows_the_lighting_preset_but_not_exposure_or_backdrop() {
        let planes = StandardGemCuts::standard_round_brilliant();
        let diamond = GemMaterial::diamond();
        let key = |environment| MetricsCacheKey::new(&planes, &diamond, 0.60, 0.45, environment);

        assert_ne!(
            key(LightingPreset::RingLights.studio(1.0, 0.85, 0.95)),
            key(LightingPreset::LightTent.studio(1.0, 0.85, 0.95)),
            "a different lighting preset must invalidate the metrics cache"
        );
        assert_ne!(
            key(LightingPreset::RingLights.studio(1.0, 0.85, 0.95)),
            key(LightingPreset::RingLights.studio(1.0, 0.80, 0.95)),
            "a moved light must invalidate the metrics cache"
        );
        assert_eq!(
            key(LightingPreset::RingLights.studio(1.0, 0.85, 0.95)),
            key(LightingPreset::RingLights
                .studio(3.0, 0.85, 0.95)
                .with_backdrop(0.23)
                .with_surface_glare(0.0)),
            "exposure, backdrop and surface glare do not change the metrics"
        );
    }

    /// A custom material can be edited in place and re-saved under the SAME name. The
    /// refractive index drives the trace, so a key capturing only the material name
    /// would hit the cache and serve stale numbers after such an edit.
    #[test]
    fn metrics_cache_key_distinguishes_same_named_material_with_different_optics() {
        let planes = StandardGemCuts::standard_round_brilliant();
        let low = GemMaterial::new_custom("MyGem", 1.50, 0.010, 0.0, [0.0, 0.0, 0.0]);
        let high = GemMaterial::new_custom("MyGem", 2.42, 0.044, 0.0, [0.0, 0.0, 0.0]);

        assert_eq!(
            low.name, high.name,
            "test premise: the names must be identical"
        );
        assert_ne!(
            key_for(&low, &planes),
            key_for(&high, &planes),
            "editing a custom material's refractive index under the same name must invalidate the metrics cache"
        );
    }

    /// A color variant replaces only the absorption tensor (the name, the indices and the
    /// geometry stay), so the key must follow the tensor itself: a stone recolored by another
    /// variant, or by the same variant with one band amplitude moved, is another stone, while an
    /// identical variant keeps the entry.
    #[test]
    fn metrics_cache_key_follows_the_color_variant_tensor() {
        use crate::optics::{
            absorption::{AbsorptionBand, AbsorptionTensor},
            materials::AbsorptionUnit,
        };

        let planes = StandardGemCuts::standard_round_brilliant();
        let recolored = |peak: f32| {
            GemMaterial::sapphire().with_color_variant_tensor(
                AbsorptionTensor::uniaxial(
                    vec![AbsorptionBand::new(550.0, 40.0, peak)],
                    vec![AbsorptionBand::new(430.0, 40.0, 0.12)],
                ),
                AbsorptionUnit::PerMm,
            )
        };
        let plain = GemMaterial::sapphire();
        assert_eq!(
            recolored(0.35).name,
            plain.name,
            "test premise: a variant keeps the material's name"
        );

        assert_ne!(
            key_for(&recolored(0.35), &planes),
            key_for(&plain, &planes),
            "a stone with a color variant must not reuse the metrics of the plain material"
        );
        assert_ne!(
            key_for(&recolored(0.35), &planes),
            key_for(&recolored(0.36), &planes),
            "a different variant tensor must invalidate the metrics cache"
        );
        assert_eq!(
            key_for(&recolored(0.35), &planes),
            key_for(&recolored(0.35), &planes),
            "the same variant must keep hitting the cache"
        );
    }

    /// The cache must still hit when nothing has changed, or the per-frame saving is lost.
    #[test]
    fn metrics_cache_key_is_stable_for_identical_inputs() {
        let planes = StandardGemCuts::standard_round_brilliant();
        let a = key_for(&GemMaterial::diamond(), &planes);
        let b = key_for(&GemMaterial::diamond(), &planes);
        assert_eq!(a, b, "identical inputs must produce an identical cache key");
    }

    /// Changing the cut must invalidate the cache even when the material is unchanged.
    #[test]
    fn metrics_cache_key_changes_with_the_facet_geometry() {
        let srb = StandardGemCuts::standard_round_brilliant();
        let emerald = StandardGemCuts::emerald_cut();
        assert_ne!(
            key_for(&GemMaterial::diamond(), &srb),
            key_for(&GemMaterial::diamond(), &emerald),
            "different cutting instructions must invalidate the metrics cache"
        );
    }

    fn metric_bits(m: &GemOpticalMetrics) -> [u32; 5] {
        [
            m.brilliance_pct.to_bits(),
            m.fire_index.to_bits(),
            m.scintillation_pct.to_bits(),
            m.windowing_pct.to_bits(),
            m.extinction_pct.to_bits(),
        ]
    }

    /// Whatever the cache reuses, the answer is what the direct call gives -- across an
    /// orbit, a light move and a repeated pose.
    #[test]
    fn cached_answers_equal_the_direct_calls() {
        let planes = StandardGemCuts::standard_round_brilliant();
        let material = GemMaterial::diamond();
        let mut cache = None;
        for &(yaw, pitch, preset, light_yaw, light_pitch) in &[
            (0.60, 0.45, LightingPreset::RingLights, 0.85, 0.95),
            (0.61, 0.46, LightingPreset::RingLights, 0.85, 0.95),
            (0.61, 0.46, LightingPreset::RingLights, 0.80, 0.90),
            (0.61, 0.46, LightingPreset::RingLights, 0.80, 0.90),
            (0.61, 0.46, LightingPreset::LightTent, 0.80, 0.90),
            (0.60, 0.45, LightingPreset::RingLights, 0.85, 0.95),
        ] {
            let environment = preset.studio(1.0, light_yaw, light_pitch);
            let cached = compute_or_reuse_pose_metrics(
                &mut cache,
                &planes,
                &material,
                yaw,
                pitch,
                environment,
            );
            let direct = evaluate_gem_optical_metrics(&planes, &material, yaw, pitch, environment);
            assert_eq!(metric_bits(&cached), metric_bits(&direct));
        }
    }
}
