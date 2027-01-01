//! The material editor's physics-color state: the recipe being edited, its undo stack,
//! the locks, the picked color and everything derived from them (rows, swatches, banner).
//!
//! Pure Rust, no Slint: [`PhysicsState`] is edited by the callbacks in [`super::physics_ui`] and
//! turned into plain [`PhysicsView`] data, so every rule here -- the log sliders, the
//! fractions, "impossible" items, the undo stack, the dirty test, mode switching -- is unit
//! tested without a window. Rendering always uses the recipe's stored `resolved_bands`
//! (never a silent re-resolve): an edit re-resolves with the current catalogue, which is the
//! only way the stored bands change.

use std::{
    collections::BTreeSet,
    sync::{Arc, atomic::AtomicBool},
};

use pleochroma::optics::chromophore::{
    ChromophoreCatalogue, ColorRecipe, DEFAULT_MAX_ITEMS, MAX_EVALS, SolveProgress,
    fermi::FermiInput,
};
#[cfg(test)]
use pleochroma_cut_core::material::RecipeHistory;
use pleochroma_cut_core::material::{ActiveColor, ColorMode, ColorModeError};

use self::failure::Failure;

/// Reference path (mm) when no design with a size is open.
pub const DEFAULT_PATH_MM: f32 = 5.0;
/// `reference_path_mm` defaults to this multiple of the open design's girdle width, a rough
/// proxy for the table-to-culet path plus return.
pub const GIRDLE_PATH_FACTOR: f32 = 1.5;
/// The equivalent path that can be set, in mm: the default of every girdle width from 0.4 to
/// 66 mm lies in it.
pub const PATH_RANGE_MM: (f32, f32) = (0.5, 100.0);
/// An amount of 0 sits at the left end of a log slider; the smallest non-zero amount is
/// `LOG_SPAN * max` (the solver's own `c_min`).
pub const LOG_SPAN: f64 = 1e-3;
/// The slider strength bounds.
pub const STRENGTH_RANGE: (f64, f64) = (0.05, 10.0);
/// D65 delta-E above which a pick counts as "closest reachable" (`SolveResult::reachable`).
pub const REACHABLE_DELTA_E: f64 = 1.0;
/// D65 delta-E above which the mismatch is shown in the warning color.
pub const WARN_DELTA_E: f64 = 2.0;
/// Delta-E above which a color change is labeled.
pub const COLOR_CHANGE_DELTA_E: f64 = 5.0;

/// Whether this build shows the physics-based color editor: the `physical-color` cargo feature.
///
/// UI only. The data layer (a material's stored color mode and recipe, its rendering, the
/// save path) is compiled and active in every build, so a physics material keeps rendering
/// exactly as before and is saved back unchanged; only the controls that edit a recipe are
/// hidden when this is `false`. Pushed to Slint once as `PhysicscolorModel.ui_enabled`.
pub const PHYSICS_COLOR_UI: bool = cfg!(feature = "physical-color");

/// What the Gem Material Editor's color area shows (see [`color_section_view`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorSectionView {
    /// Feature on, Fantasy mode: the mode toggle and the preset swatches with the free picker.
    Fantasy,
    /// Feature on, Physics mode: the mode toggle and the host/element recipe section.
    Physics,
    /// Feature off, Fantasy mode: the preset swatches and the free picker, no mode toggle.
    FantasyOnly,
    /// Feature off, but the material's color comes from a physics recipe: the same controls as
    /// [`Self::FantasyOnly`] plus a note. Picking a color switches the material to Fantasy; the
    /// recipe stays parked in the stored payload.
    FantasyOverRecipe,
}

impl ColorSectionView {
    /// The "Fantasy | Physics" toggle is shown.
    #[must_use]
    pub const fn shows_mode_toggle(self) -> bool {
        matches!(self, Self::Fantasy | Self::Physics)
    }

    /// The host/element recipe section is shown.
    #[must_use]
    pub const fn shows_physics_section(self) -> bool {
        matches!(self, Self::Physics)
    }

    /// The preset swatches and the free picker are shown.
    #[must_use]
    pub const fn shows_fantasy_section(self) -> bool {
        !matches!(self, Self::Physics)
    }

    /// The "color comes from a physics recipe" note is shown. Also the one state in which
    /// choosing a fixed color must first replace the recipe's color (see
    /// [`PhysicsState::choose_fixed_color`]).
    #[must_use]
    pub const fn shows_recipe_note(self) -> bool {
        matches!(self, Self::FantasyOverRecipe)
    }
}

/// The view of the dialog's color area for a build and a color mode.
///
/// `feature_on` is [`PHYSICS_COLOR_UI`]; `mode_is_physics` is whether physics is the active
/// color mode (when the dialog opens: the stored mode).
///
/// With the feature off the dialog always shows the Fantasy controls, even for a stored
/// physics mode: otherwise nothing would be editable.
#[must_use]
pub const fn color_section_view(feature_on: bool, mode_is_physics: bool) -> ColorSectionView {
    match (feature_on, mode_is_physics) {
        (true, false) => ColorSectionView::Fantasy,
        (true, true) => ColorSectionView::Physics,
        (false, false) => ColorSectionView::FantasyOnly,
        (false, true) => ColorSectionView::FantasyOverRecipe,
    }
}

mod amounts;
mod edit;
mod failure;
mod growth;
mod history;
pub(super) use history::{DraftOptics, DraftOpticsParts};
use history::{History, Snapshot};
mod growth_edit;
mod prefill;
mod readouts;
mod rules;
mod save;
mod solve;
mod view;
mod view_types;

pub use self::{amounts::*, growth::*, prefill::*, readouts::*, rules::*, view_types::*};

/// What a solver request is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SolveKind {
    /// The user picked a color.
    Pick,
    /// The first switch to physics: solve the current fantasy color into the host.
    InitialFromFantasy,
}

/// One solver job, handed to the worker (see [`super::physics_solver`]).
#[derive(Debug, Clone)]
pub struct SolveJob {
    /// Generation stamp: only the state's latest generation may write back.
    pub generation: u64,
    /// Host id to solve in.
    pub host: String,
    /// Target color (D65 `Lab`).
    pub target_lab: [f64; 3],
    /// Reference path (mm).
    pub reference_path_mm: f32,
    /// Locked `(id, amount)` entries the solver keeps.
    pub locked: Vec<(String, f64)>,
    /// The growth chemistry the solved recipe gets (`None`: the fixed valence split).
    pub fermi: Option<FermiInput>,
    /// The evaluations one search may spend: the Search Budget (`usize::MAX` is no limit).
    pub max_evals: usize,
    /// The most elements one recipe of the search combines: the Maximum Elements setting.
    pub max_items: usize,
    /// Set when a newer job superseded this one.
    pub cancel: Arc<AtomicBool>,
    /// Where the solve reports how far it is, and where Stop reaches it.
    pub progress: Arc<SolveProgress>,
}

/// The picked color.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Target {
    /// D65 `Lab`.
    pub lab: [f64; 3],
    /// sRGB for the swatch.
    pub srgb: [u8; 3],
}

/// How the last solve ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SolveSummary {
    /// Whether the search hit its evaluation cap.
    pub capped: bool,
    /// Whether the user stopped the search: the recipe is the closest it had found.
    pub stopped: bool,
}

/// What the user asked of the dialog that its state must remember: the fantasy pick and the
/// stop of the solve in flight.
#[derive(Debug, Default, Clone, Copy)]
struct Asks {
    /// The user picked fantasy color, so a save keeps the fantasy payload active.
    fantasy_picked: bool,
    /// The user asked the solve in flight to stop with the closest recipe so far.
    stop_asked: bool,
}

/// The dialog's physics state.
#[derive(Debug)]
pub struct PhysicsState {
    /// Both color payloads and the active one.
    pub mode: ColorMode,
    /// The host the recipe (or the next recipe) is for.
    pub host_id: String,
    /// Strength + fractions view (`true`) or absolute amounts.
    pub view_fractions: bool,
    /// Items whose amounts the solver keeps.
    pub locked: BTreeSet<String>,
    /// The picked color, if any.
    pub target: Option<Target>,
    /// How the last solve ended.
    pub summary: Option<SolveSummary>,
    failure: Option<Failure>,
    /// A solver job is in flight.
    pub solving: bool,
    /// The recipe undo/redo stack (50 entries).
    history: History,
    /// The open design's girdle width (mm); `0.0` when none.
    pub stone_width_mm: f32,
    /// The evaluations one search of a pick may spend: the app's Search Budget, which the
    /// dialog sets (`crate::color_search`); `usize::MAX` is no limit.
    pub search_evals: usize,
    /// The most elements one recipe of a pick combines: the app's Maximum Elements, which the
    /// dialog sets (`crate::color_search`).
    pub search_max_items: usize,
    /// Latest solver generation; results of older generations are dropped.
    pub generation: u64,
    cancel: Option<Arc<AtomicBool>>,
    /// The progress of the solve in flight, shared with its job.
    progress: Option<Arc<SolveProgress>>,
    asks: Asks,
    /// The recipes of the last solve as the editor applies them: its answer first, then the
    /// other recipes that came about as close. Empty until a solve ends and once the next begins.
    found: Vec<ColorRecipe>,
    solving_kind: Option<SolveKind>,
    pending_history: Option<Snapshot>,
    drag_origin: Option<Snapshot>,
    shown_optics: Option<DraftOptics>,
    pending_restore: Option<DraftOptics>,
    baseline: ColorMode,
    /// The stored color text the dialog opened with (trimmed); see [`Self::mode_json`].
    opened_json: String,
    pending_prefill: Option<OpticsProposal>,
    view_cache: std::cell::RefCell<view::ViewCache>,
}

impl PhysicsState {
    /// The state a freshly opened dialog starts from: every piece of physics state is rebuilt
    /// (nothing leaks from a previous open). `stored_json` is the material's stored color JSON,
    /// `fantasy_rgb` its fantasy color when there is none, `material_name` the name used to
    /// preselect a host.
    #[must_use]
    pub fn open(
        stored_json: &str,
        fantasy_rgb: [f32; 3],
        material_name: &str,
        stone_width_mm: f32,
        catalogue: &ChromophoreCatalogue,
        previous_generation: u64,
    ) -> Self {
        let mode =
            ColorMode::from_json(stored_json).unwrap_or_else(|| ColorMode::fantasy(fantasy_rgb));
        let host_id = mode
            .last_recipe
            .as_ref()
            .map(|r| r.host.clone())
            .filter(|h| catalogue.host(h).is_some())
            .or_else(|| {
                catalogue
                    .host_for_material(material_name)
                    .map(|h| h.id.clone())
            })
            .or_else(|| catalogue.hosts.first().map(|h| h.id.clone()))
            .unwrap_or_default();
        Self::fresh(
            mode,
            stored_json,
            host_id,
            stone_width_mm,
            previous_generation + 1,
        )
    }

    /// A state over `mode` as the dialog opens it, with no choice, history or search yet.
    fn fresh(
        mode: ColorMode,
        opened_json: &str,
        host_id: String,
        stone_width_mm: f32,
        generation: u64,
    ) -> Self {
        Self {
            baseline: mode.clone(),
            opened_json: opened_json.trim().to_string(),
            mode,
            host_id,
            view_fractions: true,
            locked: BTreeSet::new(),
            target: None,
            summary: None,
            failure: None,
            solving: false,
            history: History::default(),
            stone_width_mm,
            search_evals: MAX_EVALS,
            search_max_items: DEFAULT_MAX_ITEMS,
            generation,
            cancel: None,
            progress: None,
            asks: Asks::default(),
            found: Vec::new(),
            solving_kind: None,
            pending_history: None,
            drag_origin: None,
            shown_optics: None,
            pending_restore: None,
            pending_prefill: None,
            view_cache: std::cell::RefCell::default(),
        }
    }

    /// Whether physics is the active mode.
    #[must_use]
    pub const fn is_physics(&self) -> bool {
        matches!(self.mode.active, ActiveColor::Physics)
    }

    /// The recipe, if the material has one.
    #[must_use]
    pub const fn recipe(&self) -> Option<&ColorRecipe> {
        self.mode.last_recipe.as_ref()
    }

    /// The reference path currently in force.
    #[must_use]
    pub fn reference_path_mm(&self) -> f32 {
        self.recipe().map_or_else(
            || default_reference_path_mm(self.stone_width_mm),
            |r| r.reference_path_mm,
        )
    }

    fn default_fermi(host_id: &str, catalogue: &ChromophoreCatalogue) -> Option<FermiInput> {
        catalogue.host(host_id)?.fermi.as_ref()?;
        Some(FermiInput::default())
    }

    /// The recipe without items of `host_id`; `None` when the color data do not know the host.
    fn blank_recipe(
        &self,
        host_id: &str,
        catalogue: &ChromophoreCatalogue,
    ) -> Option<ColorRecipe> {
        let mut recipe = ColorRecipe::new(host_id.to_string(), catalogue.data_version);
        recipe.reference_path_mm = default_reference_path_mm(self.stone_width_mm);
        // A new recipe of a host with a Fermi model starts with growth chemistry.
        recipe.fermi = Self::default_fermi(host_id, catalogue);
        refresh(&mut recipe, catalogue).ok()?;
        Some(recipe)
    }

    /// Pushes the current recipe on the undo stack (call before changing it).
    fn push_history(&mut self) {
        if let Some(snapshot) = self.snapshot() {
            self.history.push(snapshot);
        }
    }
}

#[cfg(test)]
mod tests;
