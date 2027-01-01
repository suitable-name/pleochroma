//! The key of the run cache: what two runs must share to be one result.

use crate::{
    design::Design,
    explore::{
        EXPLORE_MODEL_VERSION,
        types::{ExploreConfig, ExploreOptions, ScoredOn},
    },
    optimize::{CANONICAL_LIGHTING_PRESET, authoring_identity},
};
use pleochroma::{
    color::metrics::{FIGURE_MODEL_VERSION, PATTERN_MODEL_VERSION},
    optics::materials::GemMaterial,
};
use std::hash::{DefaultHasher, Hash, Hasher};

/// The key of the run cache for a final scoring on this computer.
///
/// It names the authoring identity of the design, the material, the specific gravity the carat
/// estimate uses, the figure model, the request, the options and the two model versions.
/// The lane count and the tone lighting are not part of the key: the result depends on neither.
/// A run rates under the standard and its refinements weigh no tone.
#[must_use]
pub fn run_cache_key(
    design: &Design,
    material: &GemMaterial,
    specific_gravity: Option<f64>,
    config: &ExploreConfig,
    options: &ExploreOptions,
) -> u64 {
    run_cache_key_on(
        design,
        material,
        specific_gravity,
        config,
        options,
        &ScoredOn::ThisComputer,
    )
}

/// [`run_cache_key`] for a final scoring at `place`: a result scored on a render server is another
/// result.
#[must_use]
pub fn run_cache_key_on(
    design: &Design,
    material: &GemMaterial,
    specific_gravity: Option<f64>,
    config: &ExploreConfig,
    options: &ExploreOptions,
    place: &ScoredOn,
) -> u64 {
    run_cache_key_in_model(
        (FIGURE_MODEL_VERSION, EXPLORE_MODEL_VERSION),
        design,
        material,
        specific_gravity,
        config,
        options,
        place,
    )
}

/// [`run_cache_key_on`] with explicit versions of the figure and Design Paths models.
/// A result must match both models to be reused.
pub(in crate::explore) fn run_cache_key_in_model(
    (figure_model, explore_model): (u32, u32),
    design: &Design,
    material: &GemMaterial,
    specific_gravity: Option<f64>,
    config: &ExploreConfig,
    options: &ExploreOptions,
    place: &ScoredOn,
) -> u64 {
    let mut hasher = DefaultHasher::new();
    authoring_identity(design)
        .unwrap_or_default()
        .hash(&mut hasher);
    format!("{material:?}").hash(&mut hasher);
    specific_gravity.map(f64::to_bits).hash(&mut hasher);
    figure_model.hash(&mut hasher);
    let config = ExploreConfig {
        max_lanes: None,
        lighting: CANONICAL_LIGHTING_PRESET,
        ..*config
    };
    format!("{config:?}").hash(&mut hasher);
    format!("{options:?}").hash(&mut hasher);
    explore_model.hash(&mut hasher);
    PATTERN_MODEL_VERSION.hash(&mut hasher);
    format!("{place:?}").hash(&mut hasher);
    hasher.finish()
}
