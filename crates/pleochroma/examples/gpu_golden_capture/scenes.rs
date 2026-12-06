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

use pleochroma::{
    geometry::{GpuFacetPlane, StandardGemCuts, girdle_facet_finishes},
    optics::{
        materials::GemMaterial,
        raytracer::{Camera, EnvironmentSource, Estimator, FacetFinish, LightingPreset},
    },
    renderer::{env_map::EnvironmentMap, frame_scene::FrameScene},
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
#[must_use]
pub fn default_camera() -> Camera {
    Camera::new(0.35, 0.28, 5.0, 18.0)
}

/// Environment kind for a capture scene: either an analytic studio rig preset or an HDR map.
pub enum SceneEnvironment {
    Studio(LightingPreset),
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

/// Scene 1: Diamond, studio daylight.
#[must_use]
pub fn scene_01_diamond_daylight() -> SceneBundle {
    SceneBundle {
        name: "scene01_diamond_daylight",
        estimator: Estimator::Branching,
        description: "Diamond, Studio Daylight",
        camera: default_camera(),
        width: DEFAULT_WIDTH,
        height: DEFAULT_HEIGHT,
        planes: StandardGemCuts::standard_round_brilliant(),
        facet_finishes: Vec::new(),
        material: GemMaterial::by_name("Diamond").expect("Diamond is a built-in material"),
        max_bounces: DEFAULT_MAX_BOUNCES,
        spp: DEFAULT_SPP,
        sample_offset: DEFAULT_SAMPLE_OFFSET,
        environment: SceneEnvironment::Studio(LightingPreset::Daylight),
    }
}

/// Scene 2: Spinel, studio lit preset 4 (`WindowDaylight`).
#[must_use]
pub fn scene_02_spinel_preset4() -> SceneBundle {
    SceneBundle {
        name: "scene02_spinel_preset4",
        estimator: Estimator::Branching,
        description: "Spinel, Studio Preset 4 (Window Daylight)",
        camera: default_camera(),
        width: DEFAULT_WIDTH,
        height: DEFAULT_HEIGHT,
        planes: StandardGemCuts::standard_round_brilliant(),
        facet_finishes: Vec::new(),
        material: GemMaterial::by_name("Spinel").expect("Spinel is a built-in material"),
        max_bounces: DEFAULT_MAX_BOUNCES,
        spp: DEFAULT_SPP,
        sample_offset: DEFAULT_SAMPLE_OFFSET,
        environment: SceneEnvironment::Studio(LightingPreset::WindowDaylight),
    }
}

/// Scene 3: Zircon (uniaxial material).
#[must_use]
pub fn scene_03_zircon() -> SceneBundle {
    SceneBundle {
        name: "scene03_zircon",
        estimator: Estimator::Branching,
        description: "Zircon (Uniaxial)",
        camera: default_camera(),
        width: DEFAULT_WIDTH,
        height: DEFAULT_HEIGHT,
        planes: StandardGemCuts::standard_round_brilliant(),
        facet_finishes: Vec::new(),
        material: GemMaterial::by_name("Zircon").expect("Zircon is a built-in material"),
        max_bounces: DEFAULT_MAX_BOUNCES,
        spp: DEFAULT_SPP,
        sample_offset: DEFAULT_SAMPLE_OFFSET,
        environment: SceneEnvironment::Studio(LightingPreset::Daylight),
    }
}

/// Scene 4: Biaxial material (Topaz).
#[must_use]
pub fn scene_04_biaxial() -> SceneBundle {
    SceneBundle {
        name: "scene04_topaz_biaxial",
        estimator: Estimator::Branching,
        description: "Topaz (Biaxial)",
        camera: default_camera(),
        width: DEFAULT_WIDTH,
        height: DEFAULT_HEIGHT,
        planes: StandardGemCuts::standard_round_brilliant(),
        facet_finishes: Vec::new(),
        material: GemMaterial::by_name("Topaz").expect("Topaz is a built-in material"),
        max_bounces: DEFAULT_MAX_BOUNCES,
        spp: DEFAULT_SPP,
        sample_offset: DEFAULT_SAMPLE_OFFSET,
        environment: SceneEnvironment::Studio(LightingPreset::Daylight),
    }
}

/// Scene 5: One scattering material (Ruby with `scattering_sigma_s` = 1.0, g = 0.3).
#[must_use]
pub fn scene_05_scattering() -> SceneBundle {
    SceneBundle {
        name: "scene05_ruby_scattering",
        estimator: Estimator::Branching,
        description: "Ruby with Scattering (sigma_s = 1.0, g = 0.3)",
        camera: default_camera(),
        width: DEFAULT_WIDTH,
        height: DEFAULT_HEIGHT,
        planes: StandardGemCuts::standard_round_brilliant(),
        facet_finishes: Vec::new(),
        material: GemMaterial::by_name("Ruby")
            .expect("Ruby is a built-in material")
            .with_scattering(1.0, 0.3),
        max_bounces: DEFAULT_MAX_BOUNCES,
        spp: DEFAULT_SPP,
        sample_offset: DEFAULT_SAMPLE_OFFSET,
        environment: SceneEnvironment::Studio(LightingPreset::Daylight),
    }
}

/// Scene 6: Spinel with a frosted girdle.
#[must_use]
pub fn scene_06_spinel_frosted_girdle() -> SceneBundle {
    let planes = StandardGemCuts::standard_round_brilliant();
    let facet_finishes = girdle_facet_finishes(&planes);
    SceneBundle {
        name: "scene06_spinel_frosted_girdle",
        estimator: Estimator::Branching,
        description: "Spinel with Frosted Girdle",
        camera: default_camera(),
        width: DEFAULT_WIDTH,
        height: DEFAULT_HEIGHT,
        planes,
        facet_finishes,
        material: GemMaterial::by_name("Spinel").expect("Spinel is a built-in material"),
        max_bounces: DEFAULT_MAX_BOUNCES,
        spp: DEFAULT_SPP,
        sample_offset: DEFAULT_SAMPLE_OFFSET,
        environment: SceneEnvironment::Studio(LightingPreset::Daylight),
    }
}

/// Scene 7: Diamond under the harness's synthetic HDR map.
#[must_use]
pub fn scene_07_diamond_hdr() -> SceneBundle {
    SceneBundle {
        name: "scene07_diamond_hdr",
        estimator: Estimator::Branching,
        description: "Diamond under Synthetic HDR Map",
        camera: default_camera(),
        width: DEFAULT_WIDTH,
        height: DEFAULT_HEIGHT,
        planes: StandardGemCuts::standard_round_brilliant(),
        facet_finishes: Vec::new(),
        material: GemMaterial::by_name("Diamond").expect("Diamond is a built-in material"),
        max_bounces: DEFAULT_MAX_BOUNCES,
        spp: DEFAULT_SPP,
        sample_offset: DEFAULT_SAMPLE_OFFSET,
        environment: SceneEnvironment::Hdr(synthetic_harness_hdr_map()),
    }
}

/// Scene 8: Synthetic Moissanite (strong dispersion, exit splits occur).
#[must_use]
pub fn scene_08_moissanite_dispersion() -> SceneBundle {
    SceneBundle {
        name: "scene08_moissanite_dispersion",
        estimator: Estimator::Branching,
        description: "Synthetic Moissanite (Dispersion and Exit Splits)",
        camera: default_camera(),
        width: DEFAULT_WIDTH,
        height: DEFAULT_HEIGHT,
        planes: StandardGemCuts::standard_round_brilliant(),
        facet_finishes: Vec::new(),
        material: GemMaterial::by_name("Synthetic Moissanite")
            .expect("Synthetic Moissanite is a built-in material"),
        max_bounces: DEFAULT_MAX_BOUNCES,
        spp: DEFAULT_SPP,
        sample_offset: DEFAULT_SAMPLE_OFFSET,
        environment: SceneEnvironment::Studio(LightingPreset::Daylight),
    }
}

/// Scene 9: Zoned stone (a bicolor half space).
#[must_use]
pub fn scene_09_zoned() -> SceneBundle {
    SceneBundle {
        name: "scene09_zoned_bicolor",
        estimator: Estimator::Branching,
        description: "Zoned Stone (Bicolor)",
        camera: default_camera(),
        width: DEFAULT_WIDTH,
        height: DEFAULT_HEIGHT,
        planes: StandardGemCuts::standard_round_brilliant(),
        facet_finishes: Vec::new(),
        material: pleochroma::renderer::gpu::zoned_cases::ZonedImageCase::Bicolour.material(),
        max_bounces: DEFAULT_MAX_BOUNCES,
        spp: DEFAULT_SPP,
        sample_offset: DEFAULT_SAMPLE_OFFSET,
        environment: SceneEnvironment::Studio(LightingPreset::Daylight),
    }
}

/// Scene 10: Diamond with `max_bounces = 3` (forces survivor rays).
#[must_use]
pub fn scene_10_diamond_max_bounces_3() -> SceneBundle {
    SceneBundle {
        name: "scene10_diamond_max_bounces_3",
        estimator: Estimator::Branching,
        description: "Diamond with Max Bounces 3 (Forces Survivors)",
        camera: default_camera(),
        width: DEFAULT_WIDTH,
        height: DEFAULT_HEIGHT,
        planes: StandardGemCuts::standard_round_brilliant(),
        facet_finishes: Vec::new(),
        material: GemMaterial::by_name("Diamond").expect("Diamond is a built-in material"),
        max_bounces: 3,
        spp: DEFAULT_SPP,
        sample_offset: DEFAULT_SAMPLE_OFFSET,
        environment: SceneEnvironment::Studio(LightingPreset::Daylight),
    }
}

/// Scene 11: Ruby with scattering under the synthetic HDR map. HDR turns next-event
/// estimation on, so this is the only scene that exercises the scattering NEE deposit
/// and its MIS carry (Studio scenes have NEE off).
#[must_use]
pub fn scene_11_scattering_hdr() -> SceneBundle {
    SceneBundle {
        name: "scene11_ruby_scattering_hdr",
        estimator: Estimator::Branching,
        description: "Ruby with Scattering under Synthetic HDR Map (sigma_s = 1.0, g = 0.3)",
        camera: default_camera(),
        width: DEFAULT_WIDTH,
        height: DEFAULT_HEIGHT,
        planes: StandardGemCuts::standard_round_brilliant(),
        facet_finishes: Vec::new(),
        material: GemMaterial::by_name("Ruby")
            .expect("Ruby is a built-in material")
            .with_scattering(1.0, 0.3),
        max_bounces: DEFAULT_MAX_BOUNCES,
        spp: DEFAULT_SPP,
        sample_offset: DEFAULT_SAMPLE_OFFSET,
        environment: SceneEnvironment::Hdr(synthetic_harness_hdr_map()),
    }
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
}
