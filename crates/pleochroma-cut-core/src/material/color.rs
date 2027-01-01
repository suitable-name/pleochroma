//! Active color mode (Fantasy vs Physics), color mode storage, and recipe undo history.
//!
//! [`ColorMode`] is the one typed payload every store keeps for a custom material's color
//! (spec 5/6): the vault row's `color_recipe_json` and the native file's
//! [`pleochroma_formats::native::ColorRecipeDto::recipe_json`] both hold its JSON
//! ([`ColorMode::try_to_json`]), so switching modes keeps the inactive payload. The one exception
//! is a fantasy color that was never chosen and is still all zero: switching to Fantasy seeds it
//! from the recipe ([`ColorMode::switch_to_fantasy`]). A zero triple that was chosen on purpose
//! (a colorless fantasy color, [`ColorMode::fantasy_chosen`]) is kept.

use serde::{Deserialize, Serialize};

use pleochroma::{
    color::body_color::{Illuminant, body_colors},
    optics::{
        absorption::{AbsorptionBand, AbsorptionTensor, legacy_rgb_bands},
        chromophore::{
            ChromophoreCatalogue, ColorRecipe, FermiInput, PhysicsSolveError, ResolvedBands,
            SolveProgress, SolveRequest, SolveResult, resolve_fluorescence, solve_fantasy_lab,
            solve_physics_with,
        },
        fluorescence::Fluorescence,
        materials::variants::MAX_VARIANT_BANDS,
    },
};
use std::sync::atomic::AtomicBool;

/// The path (in model units) at which a fantasy color's three legacy bands are shown and
/// compared: the fantasy swatch convention of spec 3.5.
pub const FANTASY_PATH_UNITS: f64 = 1.0;

/// Active color mode in custom materials.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ActiveColor {
    /// Fantasy mode: three Gaussian bands parameterized by an `[R, G, B]` triple.
    #[default]
    Fantasy,
    /// Physically based mode: absorption derived from host crystal and chromophore concentrations.
    Physics,
}

/// Why a [`ColorMode`] is refused: it cannot be stored or accepted as it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ColorModeError {
    /// A number of the payload is NaN or infinite (JSON would write it as `null`, which no
    /// reader accepts). `field` names it.
    NonFinite {
        /// The field that holds the value, such as `last_recipe.strength`.
        field: &'static str,
    },
    /// The payload does not serialize, or its text does not read back as the same kind of
    /// payload.
    Unreadable(String),
}

impl std::fmt::Display for ColorModeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NonFinite { field } => {
                write!(f, "the color has a value that is not a number in {field}")
            }
            Self::Unreadable(reason) => write!(f, "the color cannot be stored: {reason}"),
        }
    }
}

impl std::error::Error for ColorModeError {}

/// Material color state holding both the fantasy payload and the physical recipe payload.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ColorMode {
    /// Active color mode.
    pub active: ActiveColor,
    /// Legacy fantasy [R, G, B] absorption triple.
    pub fantasy_rgb: [f32; 3],
    /// Whether `fantasy_rgb` was chosen, so an all-zero triple means "colorless" and not "never
    /// set". Stored only when true; a payload without it reads as not chosen.
    // `Not::not` of the reference is true for a flag that is false, which skips it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fantasy_chosen: bool,
    /// Last authored or solved physical color recipe (kept while fantasy is active).
    pub last_recipe: Option<ColorRecipe>,
}

impl Default for ColorMode {
    fn default() -> Self {
        Self {
            active: ActiveColor::Fantasy,
            fantasy_rgb: [0.0, 0.0, 0.0],
            fantasy_chosen: false,
            last_recipe: None,
        }
    }
}

/// The swatch path (model units) for a stone of `stone_width_mm` (`0.0` = no size set).
///
/// It is the render's face-up path times its absorption scale at that size, so a swatch
/// darkens with the stone the way the render does. The constant cancels: the result is
/// `FANTASY_PATH_UNITS * width / 7`, exactly [`FANTASY_PATH_UNITS`] at 7 mm or unset.
///
/// [`fantasy_lab`] and [`nearest_legacy_rgb`] stay at [`FANTASY_PATH_UNITS`] so their
/// outputs remain comparable with stored triples.
#[must_use]
pub fn swatch_path_units(stone_width_mm: f32) -> f64 {
    // The constant is cancelled here, in f64, so 7 mm and unset give exactly
    // FANTASY_PATH_UNITS. The test `swatch_path_equals_face_up_path_times_render_scale` pins
    // this to the render's scale.
    let width_mm = pleochroma::render_setup::effective_stone_width_mm(stone_width_mm);
    FANTASY_PATH_UNITS * f64::from(width_mm)
        / f64::from(pleochroma::render_setup::PHYSICS_DEFAULT_STONE_WIDTH_MM)
}

/// The body color (D65, unpolarised, `Lab`) of a fantasy `rgb` triple at
/// [`FANTASY_PATH_UNITS`].
#[must_use]
pub fn fantasy_lab(rgb: [f32; 3]) -> [f64; 3] {
    let tensor = AbsorptionTensor::isotropic(legacy_rgb_bands(rgb));
    body_colors(&tensor, FANTASY_PATH_UNITS, Illuminant::D65)
        .unpolarised
        .lab
}

/// The legacy `absorption_rgb` triple closest to `target_lab`.
///
/// Closeness is measured in D65 at [`FANTASY_PATH_UNITS`], using the fantasy solver of spec 4.6
/// (the grid and Levenberg-Marquardt search shared with the physics solver). Three Gaussians
/// reach only a thin set of colors, so the result is the closest reachable one, not
/// necessarily exact.
#[must_use]
pub fn nearest_legacy_rgb(target_lab: [f64; 3]) -> [f32; 3] {
    let never = AtomicBool::new(false);
    solve_fantasy_lab(target_lab, &never).map_or([0.0; 3], |solution| solution.peaks)
}

/// What a color pick is solved with, beside the host, the target and the path.
#[derive(Debug, Clone, Copy)]
pub struct PickSearch<'a> {
    /// Entries the search keeps as they are: the id and the amount in the item's unit.
    pub locked: &'a [(String, f64)],
    /// The growth chemistry of the recipe being solved (a host with a Fermi model); the solver
    /// then settles the amounts and the Fermi level together. `None` keeps the fixed valence
    /// split.
    pub fermi: Option<FermiInput>,
    /// The evaluations one search may spend before it is cut short (`MAX_EVALS` of the solver is
    /// the usual budget); `usize::MAX` is no limit.
    pub max_evals: usize,
    /// The most items one candidate of the search combines (`DEFAULT_MAX_ITEMS` of the solver
    /// is the usual three; it takes one to eight).
    pub max_items: usize,
    /// Where the solve reports how far it is, and where its caller can end it with the closest
    /// recipe found so far (`SolveProgress::stop`); `None` for a solve nobody watches.
    pub progress: Option<&'a SolveProgress>,
}

/// Solves `host_id` for `target_lab` (D65) on the calling thread, with what `search` gives it.
///
/// Stopping through `search.progress` returns the closest recipe the solver had found.
///
/// # Errors
///
/// Returns [`PhysicsSolveError`] if the solve is cancelled or cannot produce a verified recipe.
pub fn solve_cancellable(
    catalogue: &ChromophoreCatalogue,
    host_id: &str,
    target_lab: [f64; 3],
    reference_path_mm: f32,
    search: PickSearch<'_>,
    cancel: &AtomicBool,
) -> Result<SolveResult, PhysicsSolveError> {
    let request = SolveRequest {
        locked: search.locked,
        fermi: search.fermi,
        max_evals: search.max_evals,
        max_items: search.max_items,
        progress: search.progress,
        ..SolveRequest::new(host_id, target_lab, reference_path_mm)
    };
    solve_physics_with(catalogue, &request, cancel)
}

/// The bands of `bands` the tracer can use: every number finite, a centre and a width above
/// zero and a peak of zero or more (the rule of a variant's rows), and at most
/// [`MAX_VARIANT_BANDS`] of them (the GPU limit). A stored recipe holds budgeted bands that
/// pass; a damaged file does not.
fn usable_bands(bands: &[AbsorptionBand]) -> Vec<AbsorptionBand> {
    bands
        .iter()
        .filter(|band| {
            [band.center_nm, band.width_nm, band.peak]
                .iter()
                .all(|v| v.is_finite())
                && band.center_nm > 0.0
                && band.width_nm > 0.0
                && band.peak >= 0.0
        })
        .take(MAX_VARIANT_BANDS)
        .copied()
        .collect()
}

/// The tensor of a recipe's stored `resolved_bands`, without the bands [`usable_bands`] refuses.
fn recipe_tensor(bands: &ResolvedBands) -> AbsorptionTensor {
    let o_ray = usable_bands(&bands.o_ray);
    let e_ray = usable_bands(&bands.e_ray);
    match &bands.beta_ray {
        Some(beta) => AbsorptionTensor::biaxial(o_ray, usable_bands(beta), e_ray),
        None if bands.is_pleochroic => AbsorptionTensor::uniaxial(o_ray, e_ray),
        None => AbsorptionTensor::isotropic(o_ray),
    }
}

impl ColorMode {
    /// Creates a fantasy color mode from an RGB triple (a chosen color, also when all zero).
    #[must_use]
    pub const fn fantasy(rgb: [f32; 3]) -> Self {
        Self {
            active: ActiveColor::Fantasy,
            fantasy_rgb: rgb,
            fantasy_chosen: true,
            last_recipe: None,
        }
    }

    /// Sets the fantasy triple as a chosen color: an all-zero `rgb` stays colorless when the
    /// mode switches to Fantasy.
    pub const fn set_fantasy_rgb(&mut self, rgb: [f32; 3]) {
        self.fantasy_rgb = rgb;
        self.fantasy_chosen = true;
    }

    /// Creates a physics color mode from a recipe and a fallback legacy RGB triple.
    #[must_use]
    pub const fn physics(recipe: ColorRecipe, fallback_rgb: [f32; 3]) -> Self {
        Self {
            active: ActiveColor::Physics,
            fantasy_rgb: fallback_rgb,
            fantasy_chosen: false,
            last_recipe: Some(recipe),
        }
    }

    /// Whether the material renders from its recipe: physics is active and a recipe exists.
    #[must_use]
    pub const fn is_physics(&self) -> bool {
        matches!(self.active, ActiveColor::Physics) && self.last_recipe.is_some()
    }

    /// The target color (D65 `Lab`) of the current fantasy payload.
    #[must_use]
    pub fn fantasy_target_lab(&self) -> [f64; 3] {
        fantasy_lab(self.fantasy_rgb)
    }

    /// The body color (D65, unpolarised, `Lab`) the stored recipe renders, from its
    /// `resolved_bands` (never a re-resolve) at its own reference path.
    #[must_use]
    pub fn recipe_lab(&self) -> Option<[f64; 3]> {
        let recipe = self.last_recipe.as_ref()?;
        let tensor = recipe_tensor(&recipe.resolved_bands);
        Some(
            body_colors(
                &tensor,
                f64::from(recipe.reference_path_mm),
                Illuminant::D65,
            )
            .unpolarised
            .lab,
        )
    }

    /// The fluorescence the material renders with: the emitters of the stored recipe while
    /// physics is active (`resolve_fluorescence`, from the recipe's elements and
    /// concentrations, the same ones that give the body color), empty for a fantasy color or
    /// a recipe without emitters.
    #[must_use]
    pub fn fluorescence(&self, catalogue: &ChromophoreCatalogue) -> Fluorescence {
        match (self.is_physics(), self.last_recipe.as_ref()) {
            (true, Some(recipe)) => resolve_fluorescence(catalogue, recipe),
            _ => Fluorescence::new(Vec::new()),
        }
    }

    /// Switches mode to Fantasy without discarding the physics recipe.
    ///
    /// A fantasy payload that was never chosen and is still all zero is seeded from the physics
    /// color through the legacy solver (spec 5). Any other fantasy color, a chosen all-zero one
    /// included, is kept. The recipe is always kept.
    pub fn switch_to_fantasy(&mut self) {
        self.active = ActiveColor::Fantasy;
        // `abs() <= 0.0` is the exact "is zero" test, also for a negative zero.
        if !self.fantasy_chosen
            && self.fantasy_rgb.iter().all(|v| v.abs() <= 0.0)
            && let Some(lab) = self.recipe_lab()
        {
            self.fantasy_rgb = nearest_legacy_rgb(lab);
        }
    }

    /// Installs `recipe` as the physics payload and makes Physics active.
    pub fn install_recipe(&mut self, recipe: ColorRecipe) {
        self.active = ActiveColor::Physics;
        self.last_recipe = Some(recipe);
    }

    /// Resolves the effective absorption tensor for this color mode, always from the stored
    /// `resolved_bands` (never a silent re-resolve).
    #[must_use]
    pub fn resolve_tensor(&self) -> AbsorptionTensor {
        match (self.active, self.last_recipe.as_ref()) {
            (ActiveColor::Physics, Some(recipe)) => recipe_tensor(&recipe.resolved_bands),
            _ => AbsorptionTensor::isotropic(legacy_rgb_bands(self.fantasy_rgb)),
        }
    }

    /// The legacy `absorption_rgb` stored alongside the recipe: the fantasy triple itself, or,
    /// while physics is active, the nearest legacy color of the recipe's rendered color.
    #[must_use]
    pub fn fallback_rgb(&self) -> [f32; 3] {
        if self.is_physics() {
            self.recipe_lab()
                .map_or(self.fantasy_rgb, nearest_legacy_rgb)
        } else {
            self.fantasy_rgb
        }
    }

    /// Whether the stored recipe was built with older catalogue data than `catalogue`'s
    /// (drives the "color data updated" badge). Rendering still uses the stored `resolved_bands`.
    #[must_use]
    pub fn data_outdated(&self, catalogue: &ChromophoreCatalogue) -> bool {
        self.last_recipe
            .as_ref()
            .is_some_and(|r| r.data_version < catalogue.data_version)
    }

    /// Checks that every number of the payload is finite: the fantasy color and, when a recipe
    /// is kept, its strength, reference path, amounts and band numbers.
    ///
    /// # Errors
    ///
    /// [`ColorModeError::NonFinite`] naming the first field that holds a NaN or an infinity.
    pub fn validate(&self) -> Result<(), ColorModeError> {
        let refuse = |field| Err(ColorModeError::NonFinite { field });
        if !self.fantasy_rgb.iter().all(|v| v.is_finite()) {
            return refuse("fantasy_rgb");
        }
        let Some(recipe) = &self.last_recipe else {
            return Ok(());
        };
        if !recipe.strength.is_finite() {
            return refuse("last_recipe.strength");
        }
        if !recipe.reference_path_mm.is_finite() {
            return refuse("last_recipe.reference_path_mm");
        }
        if !recipe.entries.iter().all(|e| e.amount.is_finite()) {
            return refuse("last_recipe.entries.amount");
        }
        let bands = &recipe.resolved_bands;
        let rays = [&bands.o_ray, &bands.e_ray]
            .into_iter()
            .chain(bands.beta_ray.as_ref());
        let finite = |b: &AbsorptionBand| {
            [b.center_nm, b.width_nm, b.peak]
                .iter()
                .all(|v| v.is_finite())
        };
        if !rays.flatten().all(finite) {
            return refuse("last_recipe.resolved_bands");
        }
        Ok(())
    }

    /// [`Self::fantasy`] for a color that comes from outside: refused when it is not finite.
    ///
    /// # Errors
    ///
    /// As [`Self::validate`].
    pub fn try_fantasy(rgb: [f32; 3]) -> Result<Self, ColorModeError> {
        let mode = Self::fantasy(rgb);
        mode.validate()?;
        Ok(mode)
    }

    /// [`Self::physics`] for a recipe that comes from outside: refused when a number of it is
    /// not finite.
    ///
    /// # Errors
    ///
    /// As [`Self::validate`].
    pub fn try_physics(
        recipe: ColorRecipe,
        fallback_rgb: [f32; 3],
    ) -> Result<Self, ColorModeError> {
        let mode = Self::physics(recipe, fallback_rgb);
        mode.validate()?;
        Ok(mode)
    }

    /// [`Self::install_recipe`] for a recipe that comes from outside: the mode is left as it was
    /// when a number of the recipe is not finite.
    ///
    /// # Errors
    ///
    /// As [`Self::validate`].
    pub fn try_install_recipe(&mut self, recipe: ColorRecipe) -> Result<(), ColorModeError> {
        let mut next = self.clone();
        next.install_recipe(recipe);
        next.validate()?;
        *self = next;
        Ok(())
    }

    /// The JSON kept by the vault row and the native file.
    ///
    /// The payload is checked first ([`Self::validate`]): `serde_json` writes a NaN or infinite
    /// number as `null`, which [`Self::from_json`] refuses, so such a payload is an error and
    /// never a row that no longer opens. The text must read back as a [`ColorMode`] too (an
    /// empty text would read back as "no color mode").
    ///
    /// # Errors
    ///
    /// [`ColorModeError::NonFinite`] naming the field, or [`ColorModeError::Unreadable`] when the
    /// payload does not serialize or does not read back.
    pub fn try_to_json(&self) -> Result<String, ColorModeError> {
        self.validate()?;
        let unreadable = |error: serde_json::Error| ColorModeError::Unreadable(error.to_string());
        let json = serde_json::to_string(self).map_err(unreadable)?;
        serde_json::from_str::<Self>(&json).map_err(unreadable)?;
        Ok(json)
    }

    /// Parses stored JSON: a [`ColorMode`], or a bare [`ColorRecipe`] (read as active physics).
    /// `None` for blank or unreadable text.
    #[must_use]
    pub fn from_json(json: &str) -> Option<Self> {
        let json = json.trim();
        if json.is_empty() {
            return None;
        }
        serde_json::from_str::<Self>(json).ok().or_else(|| {
            serde_json::from_str::<ColorRecipe>(json)
                .ok()
                .map(|recipe| Self::physics(recipe, [0.0; 3]))
        })
    }
}

/// History stack for the material editor dialog (cap 50).
#[derive(Debug, Clone, Default)]
pub struct RecipeHistory {
    undo_stack: Vec<ColorRecipe>,
    redo_stack: Vec<ColorRecipe>,
}

impl RecipeHistory {
    /// Maximum capacity of the undo stack.
    pub const CAPACITY: usize = 50;

    /// Builds a new empty history stack.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Pushes a recipe before modification, clearing the redo stack.
    pub fn push(&mut self, recipe: ColorRecipe) {
        if self.undo_stack.len() >= Self::CAPACITY {
            self.undo_stack.remove(0);
        }
        self.undo_stack.push(recipe);
        self.redo_stack.clear();
    }

    /// Undoes to the previous state, saving `current` to the redo stack.
    pub fn undo(&mut self, current: ColorRecipe) -> Option<ColorRecipe> {
        if let Some(prev) = self.undo_stack.pop() {
            self.redo_stack.push(current);
            Some(prev)
        } else {
            None
        }
    }

    /// Redoes to the next state, saving `current` to the undo stack.
    pub fn redo(&mut self, current: ColorRecipe) -> Option<ColorRecipe> {
        if let Some(next) = self.redo_stack.pop() {
            self.undo_stack.push(current);
            Some(next)
        } else {
            None
        }
    }

    /// Whether an undo operation is available.
    #[must_use]
    pub const fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    /// Whether a redo operation is available.
    #[must_use]
    pub const fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::material::test_fixtures::ruby;
    use pleochroma::{color::body_color::delta_e_2000, optics::chromophore::resolve};

    /// The swatch path is the face-up path times the render's scale for the same size: exactly
    /// the 1-unit reference at 7 mm or unset, `width / 7` otherwise.
    #[test]
    fn swatch_path_equals_face_up_path_times_render_scale() {
        use pleochroma::{
            optics::materials::AbsorptionUnit,
            render_setup::{MODEL_UNIT_FACE_UP_PATH, absorption_path_scale_for},
        };
        assert_eq!(swatch_path_units(0.0), FANTASY_PATH_UNITS);
        assert_eq!(swatch_path_units(7.0), FANTASY_PATH_UNITS);
        for mm in [0.0_f32, 5.0, 7.0, 10.87] {
            let scale = absorption_path_scale_for(AbsorptionUnit::ModelUnit, mm, None)
                .expect("a model-unit scale always exists");
            let through_scale = f64::from(MODEL_UNIT_FACE_UP_PATH) * f64::from(scale);
            assert!(
                (swatch_path_units(mm) - through_scale).abs() < 1e-6,
                "{mm} mm: {} vs {through_scale}",
                swatch_path_units(mm)
            );
        }
    }

    /// `swatch_path_units` has no NaN special case of its own; `effective_stone_width_mm`
    /// alone maps a NaN, an infinite, a negative or a zero width to "no size set", so each gives
    /// exactly the 1-unit reference path.
    #[test]
    fn a_swatch_path_for_a_non_finite_or_non_positive_width_is_the_reference_path() {
        for width in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -3.0, 0.0] {
            assert_eq!(
                swatch_path_units(width).to_bits(),
                FANTASY_PATH_UNITS.to_bits(),
                "{width}"
            );
        }
    }

    #[test]
    fn mode_switching_preserves_both_payloads() {
        let mut mode = ColorMode::fantasy([0.1, 0.2, 0.3]);
        assert_eq!(mode.active, ActiveColor::Fantasy);
        assert_eq!(mode.fantasy_rgb, [0.1, 0.2, 0.3]);

        mode.install_recipe(ruby());
        assert_eq!(mode.active, ActiveColor::Physics);
        assert!(mode.last_recipe.is_some());
        assert_eq!(mode.fantasy_rgb, [0.1, 0.2, 0.3]);

        mode.switch_to_fantasy();
        assert_eq!(mode.active, ActiveColor::Fantasy);
        assert_eq!(mode.fantasy_rgb, [0.1, 0.2, 0.3]);
        assert!(
            mode.last_recipe.is_some(),
            "the recipe survives a switch to fantasy"
        );
    }

    /// Saving while fantasy is active keeps the recipe in the JSON both stores hold.
    #[test]
    fn json_round_trip_keeps_both_payloads_in_fantasy_mode() {
        let mut mode = ColorMode::physics(ruby(), [0.4, 0.9, 1.8]);
        mode.switch_to_fantasy();
        let back = ColorMode::from_json(&mode.try_to_json().expect("serialises")).expect("parses");
        assert_eq!(back, mode);
        assert_eq!(back.active, ActiveColor::Fantasy);
        assert!(back.last_recipe.is_some());
        assert_eq!(ColorMode::from_json("  "), None);
        assert_eq!(ColorMode::from_json("{not json"), None);
    }

    /// A bare recipe JSON, without the mode wrapper, reads as active physics.
    #[test]
    fn a_bare_recipe_json_reads_as_physics() {
        let recipe = ruby();
        let json = serde_json::to_string(&recipe).expect("serialises");
        let mode = ColorMode::from_json(&json).expect("parses");
        assert!(mode.is_physics());
        assert_eq!(mode.last_recipe, Some(recipe));
    }

    #[test]
    fn data_outdated_compares_the_recipe_version_with_the_catalogue() {
        let cat = ChromophoreCatalogue::global();
        let mut recipe = ruby();
        let mode = ColorMode::physics(recipe.clone(), [0.0; 3]);
        assert!(!mode.data_outdated(cat));
        recipe.data_version = cat.data_version.saturating_sub(1);
        let old = ColorMode::physics(recipe, [0.0; 3]);
        assert!(old.data_outdated(cat));
        assert!(!ColorMode::fantasy([0.0; 3]).data_outdated(cat));
    }

    /// A recipe saved at `data_version` 5 loads through `from_json` without being
    /// rewritten, reports the "color data updated" badge against the current catalogue, and still
    /// renders from its stored `resolved_bands`: the same tensor as before the version changed.
    #[test]
    fn a_recipe_saved_at_data_version_5_loads_outdated_and_renders_from_its_stored_bands() {
        let cat = ChromophoreCatalogue::global();
        assert!(
            cat.data_version > 5,
            "the catalogue is newer than version 5"
        );
        let mut recipe = ruby();
        let current = ColorMode::physics(recipe.clone(), [0.0; 3]);
        assert!(!current.data_outdated(cat));
        recipe.data_version = 5;
        let saved = ColorMode::physics(recipe, [0.0; 3]);
        let json = saved.try_to_json().expect("serialises");
        let loaded = ColorMode::from_json(&json).expect("a version 5 recipe parses");
        assert_eq!(loaded, saved, "loading does not rewrite the recipe");
        assert_eq!(loaded.last_recipe.as_ref().map(|r| r.data_version), Some(5));
        assert!(loaded.data_outdated(cat), "the badge shows for version 5");
        assert_eq!(loaded.resolve_tensor(), current.resolve_tensor());
        assert_eq!(loaded.recipe_lab(), current.recipe_lab());
    }

    /// A reader that only knows the top-level `absorption_rgb` (the fallback) must show a
    /// color near the physics color (spec 11.9, `DeltaE00` <= 15).
    #[test]
    fn the_fallback_rgb_is_close_to_the_physics_color() {
        let cat = ChromophoreCatalogue::global();
        let mut recipes = vec![ruby()];
        for (host, id, amount) in [("corundum", "Fe", 1000.0), ("beryl", "Cr", 0.2)] {
            let mut r = ColorRecipe::new(host, cat.data_version);
            r.set_amount(id, amount);
            if host == "corundum" {
                r.set_amount("Ti", 200.0);
            }
            let (t, _) = resolve(&r, cat).expect("resolves");
            r.resolved_bands = pleochroma::optics::chromophore::ResolvedBands::from_tensor(&t);
            recipes.push(r);
        }
        for recipe in recipes {
            let host = recipe.host.clone();
            let mode = ColorMode::physics(recipe, [0.0; 3]);
            let fallback = mode.fallback_rgb();
            let physics = mode.recipe_lab().expect("has a recipe");
            let de = delta_e_2000(physics, fantasy_lab(fallback));
            assert!(
                de <= 15.0,
                "{host}: fallback {fallback:?} is DeltaE {de:.1} from the recipe"
            );
        }
    }

    /// A non-default fantasy color is never overwritten by a switch; a default one is seeded
    /// from the physics color.
    #[test]
    fn switching_to_fantasy_seeds_only_a_default_payload() {
        let mut fresh = ColorMode::physics(ruby(), [0.0; 3]);
        fresh.switch_to_fantasy();
        assert_ne!(fresh.fantasy_rgb, [0.0; 3]);
        let mut set = ColorMode::physics(ruby(), [0.1, 0.2, 0.3]);
        set.switch_to_fantasy();
        assert_eq!(set.fantasy_rgb, [0.1, 0.2, 0.3]);
    }

    /// The cap is tested by undoing until empty (exactly 50 undos, the oldest kept is 10).
    #[test]
    fn recipe_history_undo_redo_and_capacity() {
        let mut history = RecipeHistory::new();
        assert!(!history.can_undo());
        assert!(!history.can_redo());

        // Push 60 recipes to test capacity cap of 50
        for i in 0..60 {
            let mut r = ColorRecipe::new("corundum", 1);
            r.strength = f64::from(i);
            history.push(r);
        }

        assert!(history.can_undo());
        let mut current = ColorRecipe::new("corundum", 1);
        current.strength = 100.0;
        let undone = history.undo(current).expect("undo available");
        // Oldest 10 dropped, so top of undo was 59
        assert_eq!(undone.strength, 59.0);
        assert!(history.can_redo());

        let redone = history.redo(undone).expect("redo available");
        assert_eq!(redone.strength, 100.0); // original current passed into undo

        // The cap itself: of the 60 pushed recipes only the newest 50 can be undone, so 59
        // pushes back down to the 10th recipe (strength 10).
        let mut history = RecipeHistory::new();
        for i in 0..60 {
            let mut r = ColorRecipe::new("corundum", 1);
            r.strength = f64::from(i);
            history.push(r);
        }
        let mut count = 0;
        let mut last = None;
        let mut current = ColorRecipe::new("corundum", 1);
        while let Some(previous) = history.undo(current.clone()) {
            count += 1;
            current = previous.clone();
            last = Some(previous);
        }
        assert_eq!(count, RecipeHistory::CAPACITY);
        assert_eq!(last.expect("undone").strength, 10.0);
    }

    /// A damaged recipe renders only the bands the tracer can use: a width of zero, a negative
    /// peak and a ninth band are dropped, and the usable ones stay.
    #[test]
    fn a_recipe_with_unusable_bands_renders_only_the_usable_ones() {
        let band = |center_nm, width_nm, peak| AbsorptionBand::new(center_nm, width_nm, peak);
        let mut recipe = ColorRecipe::new("corundum", 1);
        let mut bands = vec![
            band(450.0, 0.0, 0.1),
            band(500.0, 30.0, -0.1),
            band(f32::NAN, 30.0, 0.1),
        ];
        // Twelve usable bands, more than the limit.
        bands.extend((0..12_u8).map(|i| band(f32::from(i).mul_add(10.0, 400.0), 30.0, 0.1)));
        recipe.resolved_bands = ResolvedBands {
            o_ray: bands,
            e_ray: Vec::new(),
            beta_ray: None,
            is_pleochroic: false,
        };
        let tensor = ColorMode::physics(recipe, [0.0; 3]).resolve_tensor();
        assert_eq!(tensor.o_ray.len(), MAX_VARIANT_BANDS);
        assert!(
            tensor
                .o_ray
                .iter()
                .all(|b| b.width_nm > 0.0 && b.peak >= 0.0 && b.center_nm.is_finite())
        );
    }

    /// A colorless fantasy color that was chosen stays colorless over a switch; it survives
    /// the JSON round trip, and a stored payload without the flag reads as not chosen.
    #[test]
    fn a_chosen_zero_fantasy_color_is_never_seeded() {
        let mut mode = ColorMode::physics(ruby(), [0.5, 0.5, 0.5]);
        mode.set_fantasy_rgb([0.0; 3]);
        mode.switch_to_fantasy();
        assert_eq!(mode.fantasy_rgb, [0.0; 3]);

        let json = mode.try_to_json().expect("serialises");
        let back = ColorMode::from_json(&json).expect("parses");
        assert!(back.fantasy_chosen);
        let mut back = back;
        back.switch_to_fantasy();
        assert_eq!(back.fantasy_rgb, [0.0; 3]);

        let unset = ColorMode::physics(ruby(), [0.0; 3]);
        let json = unset.try_to_json().expect("serialises");
        assert!(
            !json.contains("fantasy_chosen"),
            "an unset flag is not stored"
        );
        let mut read = ColorMode::from_json(&json).expect("parses");
        assert!(!read.fantasy_chosen);
        read.switch_to_fantasy();
        assert_ne!(read.fantasy_rgb, [0.0; 3]);
    }
}

#[cfg(test)]
mod validation_tests;
