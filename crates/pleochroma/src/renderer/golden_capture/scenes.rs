//! Golden capture scenes: fixed list of 13 scenes used for GPU golden image capture
//! and equivalence verification against baseline megakernel runs.
//!
//! Every scene returns a [`SceneBundle`] specifying:
//! - 64x64 resolution
//! - 64 samples per pixel (spp)
//! - 12 maximum bounces (except Scene 10, which forces 3 max bounces to test survivors)
//! - Scene 11 is the only scene that combines an HDR environment with scattering: Studio
//!   scenes have next-event estimation off, so scenes 5 and 6 cannot see NEE or MIS bugs.
//! - Scenes 12 and 13 are scenes 1 and 3 with exit collection, the estimator every application
//!   runs by default; every other scene runs `Branching`, the library default.
//! - Sample offset 0
//! - Standard round brilliant cut (57 facets)
//! - Standard camera pose: `Camera::new(0.35, 0.28, 5.0, 18.0)`

use crate::{
    geometry::{GpuFacetPlane, StandardGemCuts, girdle_facet_finishes},
    optics::{
        materials::GemMaterial,
        raytracer::{Camera, EnvironmentSource, Estimator, FacetFinish, LightingPreset},
    },
    renderer::{env_map::EnvironmentMap, frame_scene::FrameScene, zoned_cases::ZonedImageCase},
};

/// Default image width for golden capture scenes.
pub const DEFAULT_WIDTH: u32 = 64;

/// Default image height for golden capture scenes.
pub const DEFAULT_HEIGHT: u32 = 64;

/// Default samples per pixel for golden capture scenes.
pub const DEFAULT_SPP: u32 = 64;

/// Default maximum internal bounces for golden capture scenes.
pub const DEFAULT_MAX_BOUNCES: u32 = 12;

/// Default starting sample offset.
pub const DEFAULT_SAMPLE_OFFSET: u32 = 0;

/// Standard camera pose shared by all capture scenes.
///
/// # Panics
///
/// Never in practice: the fixed pose is a valid camera.
#[must_use]
pub fn default_camera() -> Camera {
    Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera")
}

/// Environment kind for a capture scene: either an analytic studio rig preset or an HDR map.
pub enum SceneEnvironment {
    /// An analytic studio rig.
    Studio(LightingPreset),
    /// An equirectangular HDR map.
    Hdr(EnvironmentMap),
}

/// An owned scene bundle returning everything needed to render a frame with `accumulate`.
pub struct SceneBundle {
    /// Short identifier used for filenames (e.g. `<dir>/<name>.f32`).
    pub name: &'static str,
    /// Human-readable Title Case description.
    pub description: &'static str,
    /// Camera the frame is rendered from.
    pub camera: Camera,
    /// Frame width in pixels.
    pub width: u32,
    /// Frame height in pixels.
    pub height: u32,
    /// Facet planes of the stone.
    pub planes: Vec<GpuFacetPlane>,
    /// Per-plane finish. Empty slice defaults to all polished.
    pub facet_finishes: Vec<FacetFinish>,
    /// Gem material.
    pub material: GemMaterial,
    /// Maximum number of internal bounces per path.
    pub max_bounces: u32,
    /// Samples per pixel to accumulate.
    pub spp: u32,
    /// Starting sample offset index.
    pub sample_offset: u32,
    /// Lighting environment source.
    pub environment: SceneEnvironment,
    /// The estimator the renderer is asked for: the golden of `Branching` keeps its values,
    /// exit collection has its own scenes.
    pub estimator: Estimator,
}

impl SceneBundle {
    /// Borrows the bundle fields into a [`FrameScene`] for `GpuFrameRenderer::accumulate`.
    #[must_use]
    pub fn as_frame_scene(&self) -> FrameScene<'_> {
        let environment = match &self.environment {
            SceneEnvironment::Studio(preset) => preset.studio(1.0, 0.4, 0.35),
            SceneEnvironment::Hdr(hdr) => EnvironmentSource::hdr(hdr),
        };
        FrameScene {
            camera: &self.camera,
            width: self.width,
            height: self.height,
            planes: &self.planes,
            facet_finishes: &self.facet_finishes,
            material: &self.material,
            max_bounces: self.max_bounces,
            environment,
        }
    }
}

/// Builds the synthetic 16x8 HDR environment map used by the equivalence harness.
///
/// # Panics
///
/// Never in practice: the map is built from a fixed, well-formed pixel list.
#[must_use]
pub fn synthetic_harness_hdr_map() -> EnvironmentMap {
    let width = 16;
    let height = 8;
    let mut pixels = Vec::with_capacity(width * height);
    for y in 0..height {
        for x in 0..width {
            let r = (((x * 3 + y * 5) % 7) as f32).mul_add(0.4, 0.1);
            let g = (((x * 2 + y * 3) % 5) as f32).mul_add(0.3, 0.1);
            let b = (((x * 5 + y * 2) % 6) as f32).mul_add(0.5, 0.1);
            pixels.push([r, g, b]);
        }
    }
    EnvironmentMap::from_rgb(width, height, pixels).expect("synthetic harness HDR map is valid")
}

/// The built-in material called `name`.
fn built_in(name: &str) -> GemMaterial {
    GemMaterial::by_name(name).unwrap_or_else(|| panic!("{name} is a built-in material"))
}

/// A scene of the standard round brilliant with the default size, samples, bounces and offset,
/// the standard camera, polished facets and `Branching`; the scenes below change what differs.
fn standard_scene(
    name: &'static str,
    description: &'static str,
    material: GemMaterial,
    environment: SceneEnvironment,
) -> SceneBundle {
    SceneBundle {
        name,
        description,
        camera: default_camera(),
        width: DEFAULT_WIDTH,
        height: DEFAULT_HEIGHT,
        planes: StandardGemCuts::standard_round_brilliant(),
        facet_finishes: Vec::new(),
        material,
        max_bounces: DEFAULT_MAX_BOUNCES,
        spp: DEFAULT_SPP,
        sample_offset: DEFAULT_SAMPLE_OFFSET,
        environment,
        estimator: Estimator::Branching,
    }
}

/// The daylight studio rig most scenes use.
const fn daylight() -> SceneEnvironment {
    SceneEnvironment::Studio(LightingPreset::Daylight)
}

/// Scene 1: Diamond, studio daylight.
#[must_use]
pub fn scene_01_diamond_daylight() -> SceneBundle {
    standard_scene(
        "scene01_diamond_daylight",
        "Diamond, Studio Daylight",
        built_in("Diamond"),
        daylight(),
    )
}

/// Scene 2: Spinel, studio lit preset 4 (`WindowDaylight`).
#[must_use]
pub fn scene_02_spinel_preset4() -> SceneBundle {
    standard_scene(
        "scene02_spinel_preset4",
        "Spinel, Studio Preset 4 (Window Daylight)",
        built_in("Spinel"),
        SceneEnvironment::Studio(LightingPreset::WindowDaylight),
    )
}

/// Scene 3: Zircon (uniaxial material).
#[must_use]
pub fn scene_03_zircon() -> SceneBundle {
    standard_scene(
        "scene03_zircon",
        "Zircon (Uniaxial)",
        built_in("Zircon"),
        daylight(),
    )
}

/// Scene 4: Biaxial material (Topaz).
#[must_use]
pub fn scene_04_biaxial() -> SceneBundle {
    standard_scene(
        "scene04_topaz_biaxial",
        "Topaz (Biaxial)",
        built_in("Topaz"),
        daylight(),
    )
}

/// Scene 5: One scattering material (Ruby with `scattering_sigma_s` = 1.0, g = 0.3).
#[must_use]
pub fn scene_05_scattering() -> SceneBundle {
    standard_scene(
        "scene05_ruby_scattering",
        "Ruby with Scattering (sigma_s = 1.0, g = 0.3)",
        built_in("Ruby").with_scattering(1.0, 0.3),
        daylight(),
    )
}

/// Scene 6: Spinel with a frosted girdle.
#[must_use]
pub fn scene_06_spinel_frosted_girdle() -> SceneBundle {
    let planes = StandardGemCuts::standard_round_brilliant();
    let facet_finishes = girdle_facet_finishes(&planes);
    SceneBundle {
        planes,
        facet_finishes,
        ..standard_scene(
            "scene06_spinel_frosted_girdle",
            "Spinel with Frosted Girdle",
            built_in("Spinel"),
            daylight(),
        )
    }
}

/// Scene 7: Diamond under the harness's synthetic HDR map.
#[must_use]
pub fn scene_07_diamond_hdr() -> SceneBundle {
    standard_scene(
        "scene07_diamond_hdr",
        "Diamond under Synthetic HDR Map",
        built_in("Diamond"),
        SceneEnvironment::Hdr(synthetic_harness_hdr_map()),
    )
}

/// Scene 8: Synthetic Moissanite (strong dispersion, exit splits occur).
#[must_use]
pub fn scene_08_moissanite_dispersion() -> SceneBundle {
    standard_scene(
        "scene08_moissanite_dispersion",
        "Synthetic Moissanite (Dispersion and Exit Splits)",
        built_in("Synthetic Moissanite"),
        daylight(),
    )
}

/// Scene 9: Zoned stone (a bicolor half space).
#[must_use]
pub fn scene_09_zoned() -> SceneBundle {
    standard_scene(
        "scene09_zoned_bicolor",
        "Zoned Stone (Bicolor)",
        ZonedImageCase::Bicolor.material(),
        daylight(),
    )
}

/// Scene 10: Diamond with `max_bounces = 3` (forces survivor rays).
#[must_use]
pub fn scene_10_diamond_max_bounces_3() -> SceneBundle {
    SceneBundle {
        max_bounces: 3,
        ..standard_scene(
            "scene10_diamond_max_bounces_3",
            "Diamond with Max Bounces 3 (Forces Survivors)",
            built_in("Diamond"),
            daylight(),
        )
    }
}

/// Scene 11: Ruby with scattering under the synthetic HDR map.
///
/// HDR turns next-event
/// estimation on, so this is the only scene that exercises the scattering NEE deposit
/// and its MIS carry (Studio scenes have NEE off).
#[must_use]
pub fn scene_11_scattering_hdr() -> SceneBundle {
    standard_scene(
        "scene11_ruby_scattering_hdr",
        "Ruby with Scattering under Synthetic HDR Map (sigma_s = 1.0, g = 0.3)",
        built_in("Ruby").with_scattering(1.0, 0.3),
        SceneEnvironment::Hdr(synthetic_harness_hdr_map()),
    )
}

/// Scene 12: scene 1 with exit collection, the estimator the applications run by default. A
/// convex stone under a studio rig takes the collect variant of every pipeline.
#[must_use]
pub fn scene_12_diamond_collect() -> SceneBundle {
    SceneBundle {
        name: "scene12_diamond_collect",
        description: "Diamond, Studio Daylight, Exit Collection",
        estimator: Estimator::ExitCollection,
        ..scene_01_diamond_daylight()
    }
}

/// Scene 13: scene 3 (Zircon, uniaxial) with exit collection.
#[must_use]
pub fn scene_13_zircon_collect() -> SceneBundle {
    SceneBundle {
        name: "scene13_zircon_collect",
        description: "Zircon (Uniaxial), Exit Collection",
        estimator: Estimator::ExitCollection,
        ..scene_03_zircon()
    }
}

/// Returns the fixed list of all 13 scenes.
#[must_use]
pub fn all_scenes() -> Vec<SceneBundle> {
    vec![
        scene_01_diamond_daylight(),
        scene_02_spinel_preset4(),
        scene_03_zircon(),
        scene_04_biaxial(),
        scene_05_scattering(),
        scene_06_spinel_frosted_girdle(),
        scene_07_diamond_hdr(),
        scene_08_moissanite_dispersion(),
        scene_09_zoned(),
        scene_10_diamond_max_bounces_3(),
        scene_11_scattering_hdr(),
        scene_12_diamond_collect(),
        scene_13_zircon_collect(),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scene_names_are_unique_and_count_matches_the_documentation() {
        let scenes = all_scenes();
        assert_eq!(scenes.len(), 13);
        let mut names: Vec<_> = scenes.iter().map(|s| s.name).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), scenes.len(), "scene names must be unique");
    }

    #[test]
    fn hdr_scattering_scene_really_combines_hdr_and_scattering() {
        let s = scene_11_scattering_hdr();
        assert!(matches!(s.environment, SceneEnvironment::Hdr(_)));
        assert!(s.material.scattering_sigma_s > 0.0);
    }

    #[test]
    fn zoned_scene_really_has_zones() {
        let s = scene_09_zoned();
        assert!(s.material.zoning.is_some());
        assert!(s.material.gpu_supported());
    }

    /// Pins that exactly the two collect scenes carry `Estimator::ExitCollection` and
    /// every other scene stays branching, so the golden set covers the default estimator.
    #[test]
    fn exit_collection_has_its_own_scenes_and_the_rest_stay_branching() {
        let scenes = all_scenes();
        let collecting: Vec<&str> = scenes
            .iter()
            .filter(|s| s.estimator == Estimator::ExitCollection)
            .map(|s| s.name)
            .collect();
        assert_eq!(
            collecting,
            ["scene12_diamond_collect", "scene13_zircon_collect"]
        );
    }

    #[test]
    fn event_comparison_covers_frosted_and_uniaxial_scenes() {
        let scenes = all_scenes();
        assert!(scenes.iter().any(|s| !s.facet_finishes.is_empty()));
        assert!(scenes.iter().any(|s| s.name == "scene03_zircon"));
    }

    /// Every scene keeps the size, samples, bounces, offset and camera of the
    /// capture standard (the golden files are 64x64 at 64 samples), except the one scene that
    /// forces three bounces.
    #[test]
    fn every_scene_keeps_the_capture_standard() {
        for scene in all_scenes() {
            assert_eq!(
                (scene.width, scene.height, scene.spp, scene.sample_offset),
                (64, 64, 64, 0),
                "{}",
                scene.name
            );
            let bounces = if scene.name == "scene10_diamond_max_bounces_3" {
                3
            } else {
                DEFAULT_MAX_BOUNCES
            };
            assert_eq!(scene.max_bounces, bounces, "{}", scene.name);
            assert_eq!(
                scene.planes.len(),
                StandardGemCuts::standard_round_brilliant().len()
            );
        }
    }
}
