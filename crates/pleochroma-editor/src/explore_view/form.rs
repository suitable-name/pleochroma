//! The run form of Design Paths: what the user sets before a run, and what it costs.
//!
//! [`RunForm`] holds the choices of screen A (the run size, "Rate Tilt Over", the "What may change"
//! switches, the Advanced run card). It turns into the core's [`ExploreConfig`] and
//! [`ExploreOptions`], and prints the labels and the estimate line from a measured rate. The run
//! card's steps (how many moves one path may hold) are part of the budget and of the estimate.

use super::text::upper_first;
use crate::{
    material_lookup::{EditorMaterialLookup, resolve_stone_material},
    optimize_view::format_duration,
    rating::PreparedStone,
};
use pleochroma::{
    color::metrics::PATHS_TILT_RATING_DEFAULT_DEG, geometry::meet_solver::Block,
    optics::materials::GemMaterial,
};
use pleochroma_cut_core::{
    Design, MaterialSelection,
    explore::{
        BudgetPreset, DEFAULT_MAX_PATHS, ExploreBudget, ExploreConfig, ExploreOptions, MAX_PATHS,
        MAX_STEPS, MoveFamily, TILT_RATING_WIDE_DEG,
    },
};

/// The fewest paths the Advanced run card lets the user ask for.
pub const MIN_PATHS_TO_SHOW: u32 = 3;

/// The shortest run, in seconds, a measured rate is taken from; shorter ones say too little.
/// A start value.
pub const MIN_RATE_SECONDS: f64 = 1.0;

/// The hint of the "Rate Tilt Over" row.
pub const TILT_RATING_HINT: &str = "\u{b1}30\u{b0} rates the stone as it is worn and looked at. \u{b1}90\u{b0} also counts the views from the side and from below, as Optimize does, and takes longer.";

/// The estimate line when no run has measured this computer yet.
pub const NO_RATE_TEXT: &str = "The time is shown once a run has measured this computer.";

/// The summary of "What may change" when nothing differs from the defaults.
pub const ALL_CHANGES_TEXT: &str = "all changes allowed";

/// The run sizes: the three tiles of "HOW FAR TO LOOK".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RunSize {
    /// At most six families, no refinement.
    Quick,
    /// All families; the default.
    #[default]
    Standard,
    /// All families, more seeds and a longer refinement.
    Thorough,
}

impl RunSize {
    /// The three sizes in the order of the tiles.
    pub const ALL: [Self; 3] = [Self::Quick, Self::Standard, Self::Thorough];

    /// The tile's title.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Quick => "Quick",
            Self::Standard => "Standard",
            Self::Thorough => "Thorough",
        }
    }

    /// The tile's position, 0 to 2.
    #[must_use]
    pub const fn index(self) -> usize {
        self as usize
    }

    /// The size at tile position `index`.
    #[must_use]
    pub fn from_index(index: usize) -> Option<Self> {
        Self::ALL.get(index).copied()
    }

    /// The core's preset of this size.
    #[must_use]
    pub const fn preset(self) -> BudgetPreset {
        match self {
            Self::Quick => BudgetPreset::Quick,
            Self::Standard => BudgetPreset::Standard,
            Self::Thorough => BudgetPreset::Thorough,
        }
    }

    /// The numbers of this size.
    #[must_use]
    pub const fn budget(self) -> ExploreBudget {
        self.preset().budget()
    }

    /// The tile's detail line: "About 1250 designs", from the size's own preset: its gate checks
    /// and the seeds of its later steps. The run card's numbers are not in it.
    #[must_use]
    pub fn detail_line(self) -> String {
        format!("About {} designs", designs_about(&self.budget()))
    }

    /// The tile's tooltip: what the size does.
    #[must_use]
    pub const fn hint(self) -> &'static str {
        match self {
            Self::Quick => {
                "Tries the most promising kinds of change, one change per path, and refines nothing."
            }
            Self::Standard => {
                "Paths of up to three changes. The promising ones are refined a little."
            }
            Self::Thorough => "Paths of up to five changes, with more tries and more refinement.",
        }
    }
}

/// The detail lines of the three size tiles, in the order of the tiles.
#[must_use]
pub fn size_details() -> [String; 3] {
    RunSize::ALL.map(RunSize::detail_line)
}

/// The tooltips of the three size tiles, in the order of the tiles.
#[must_use]
pub fn size_hints() -> [&'static str; 3] {
    RunSize::ALL.map(RunSize::hint)
}

/// The designs a run tries, about, rounded to ten (48 reads 50): the gate checks of the first step
/// plus the seeds of every later step, which are the carried designs of steps 1 to `steps - 1`
/// times every family times the seeds per family of a later step.
fn designs_about(budget: &ExploreBudget) -> usize {
    let later_steps = budget.steps.clamp(1, MAX_STEPS) - 1;
    let carried: usize = budget.carry.iter().take(later_steps).sum();
    let later = carried
        .saturating_mul(MoveFamily::ALL.len())
        .saturating_mul(budget.later_seeds_per_family);
    budget.gate_checks.saturating_add(later).saturating_add(5) / 10 * 10
}

/// The two choices of "Rate Tilt Over".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TiltRating {
    /// ±30°, the default.
    #[default]
    Narrow,
    /// ±90°, all tilts.
    Wide,
}

impl TiltRating {
    /// The range in degrees from table-up.
    #[must_use]
    pub const fn degrees(self) -> u16 {
        match self {
            Self::Narrow => PATHS_TILT_RATING_DEFAULT_DEG,
            Self::Wide => TILT_RATING_WIDE_DEG,
        }
    }

    /// The choice for a range in degrees: 90 is wide, anything else narrow.
    #[must_use]
    pub const fn from_degrees(degrees: u16) -> Self {
        if degrees == TILT_RATING_WIDE_DEG {
            Self::Wide
        } else {
            Self::Narrow
        }
    }

    /// The segment's text: "±30°" or "±90° (all tilts)".
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Narrow => "\u{b1}30\u{b0}",
            Self::Wide => "\u{b1}90\u{b0} (all tilts)",
        }
    }
}

/// Which block a run may change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BlockChoice {
    /// Crown and pavilion both.
    #[default]
    Whole,
    /// "Only the Pavilion".
    PavilionOnly,
    /// "Only the Crown".
    CrownOnly,
}

impl BlockChoice {
    /// The block the core restricts the run to.
    #[must_use]
    pub const fn block(self) -> Option<Block> {
        match self {
            Self::Whole => None,
            Self::PavilionOnly => Some(Block::Pavilion),
            Self::CrownOnly => Some(Block::Crown),
        }
    }
}

pub use pleochroma_cut_core::explore::{Switch, Switches};

/// What the user set on screen A: one value per control.
///
/// The Simple interface shows only the size; the rest keep their defaults there. The numbers of the
/// Advanced run card start at the size's own and are reset by [`RunForm::with_size`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RunForm {
    /// The size tile.
    pub size: RunSize,
    /// "Rate Tilt Over".
    pub tilt_rating: TiltRating,
    /// The five switches of "What may change".
    pub switches: Switches,
    /// "Only the Pavilion" and "Only the Crown".
    pub block: BlockChoice,
    /// The run card's "paths to show", 3 to 10.
    pub max_paths: u32,
    /// The run card's seeds per move.
    pub seeds_per_family: u32,
    /// The run card's refine evaluations.
    pub refine_evaluations: u32,
    /// The run card's steps: the structural moves one path may hold, 1 to 5.
    pub steps: u32,
    /// The run card's seed.
    pub seed: u32,
}

impl Default for RunForm {
    fn default() -> Self {
        Self::new(RunSize::default())
    }
}

/// A count of the form as the core's count.
fn widen(value: u32) -> usize {
    usize::try_from(value).unwrap_or(usize::MAX)
}

/// A count of the core as the form's count.
fn narrow(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

impl RunForm {
    /// The form of a run size with every other control at its default.
    #[must_use]
    pub fn new(size: RunSize) -> Self {
        let budget = size.budget();
        Self {
            size,
            tilt_rating: TiltRating::default(),
            switches: Switches::ALL_ON,
            block: BlockChoice::default(),
            max_paths: narrow(DEFAULT_MAX_PATHS),
            seeds_per_family: narrow(budget.seeds_per_family),
            refine_evaluations: narrow(budget.refine_evaluations),
            steps: narrow(budget.steps),
            seed: 0,
        }
    }

    /// This form with another size; the run card's numbers go back to the size's own.
    #[must_use]
    pub fn with_size(self, size: RunSize) -> Self {
        let budget = size.budget();
        Self {
            size,
            seeds_per_family: narrow(budget.seeds_per_family),
            refine_evaluations: narrow(budget.refine_evaluations),
            steps: narrow(budget.steps),
            ..self
        }
    }

    /// The budget of the run: the size's, with the run card's three numbers (the steps last, so the
    /// carried designs and the totals follow them).
    #[must_use]
    pub fn budget(&self) -> ExploreBudget {
        let mut budget = self.size.budget();
        budget.seeds_per_family = widen(self.seeds_per_family).max(1);
        budget.refine_evaluations = widen(self.refine_evaluations);
        budget.with_steps(widen(self.steps))
    }

    /// The size's budget with the run card's steps and nothing else of the card: what the estimate
    /// line prices.
    #[must_use]
    pub fn priced_budget(&self) -> ExploreBudget {
        self.size.budget().with_steps(widen(self.steps))
    }

    /// The core's request: seed, budget, path count (kept between 3 and 10) and rating range.
    #[must_use]
    pub fn config(&self) -> ExploreConfig {
        let shown = self.max_paths.clamp(MIN_PATHS_TO_SHOW, narrow(MAX_PATHS));
        ExploreConfig::new(u64::from(self.seed), self.budget())
            .with_max_paths(widen(shown))
            .with_tilt_rating_range(self.tilt_rating.degrees())
    }

    /// The core's options: the switches and the block.
    #[must_use]
    pub const fn options(&self) -> ExploreOptions {
        ExploreOptions {
            switches: self.switches,
            block: self.block.block(),
            families: None,
        }
    }

    /// Whether a control the Simple interface hides is not at its default, so the
    /// `AdvancedNote` says a hidden option is in use.
    #[must_use]
    pub fn hidden_in_use(&self) -> bool {
        *self != Self::new(self.size)
    }

    /// The one-line summary of "What may change": "all changes allowed", or what differs.
    #[must_use]
    pub fn changes_summary(&self) -> String {
        let mut parts: Vec<&str> = Vec::new();
        for switch in Switch::ALL {
            if !self.switches.is_on(switch) {
                parts.push(match switch {
                    Switch::AddFacets => "no added facets",
                    Switch::RemoveOrMerge => "no removing or merging",
                    Switch::ChangeTableAndCrown => "table and crown kept",
                    Switch::KeepOutline => "outline may change",
                    Switch::KeepMeetPoints => "meet points optional",
                });
            }
        }
        match self.block {
            BlockChoice::Whole => {}
            BlockChoice::PavilionOnly => parts.push("pavilion only"),
            BlockChoice::CrownOnly => parts.push("crown only"),
        }
        if parts.is_empty() {
            ALL_CHANGES_TEXT.to_owned()
        } else {
            upper_first(&parts.join(", "))
        }
    }

    /// The summary line of the Advanced run card: the paths to show, seeds per move, refine
    /// steps, steps and seed.
    #[must_use]
    pub fn run_card_summary(&self) -> String {
        format!(
            "{} paths \u{b7} {} seeds per move \u{b7} {} refine steps \u{b7} {} steps \u{b7} seed {}",
            self.max_paths,
            self.seeds_per_family,
            self.refine_evaluations,
            self.steps,
            self.seed
        )
    }

    /// The one-line summary of the run while its section is folded: "Standard", or
    /// "Standard · tilt rated to ±90°" when the wide range is chosen.
    #[must_use]
    pub fn run_summary(&self) -> String {
        match self.tilt_rating {
            TiltRating::Narrow => self.size.label().to_owned(),
            TiltRating::Wide => format!(
                "{} \u{b7} tilt rated to \u{b1}{}\u{b0}",
                self.size.label(),
                self.tilt_rating.degrees()
            ),
        }
    }
}

/// The seconds a run takes at `units_per_second`, or `None` without a usable rate.
#[must_use]
pub fn estimate_seconds(
    budget: &ExploreBudget,
    tilt_rating_range_deg: u16,
    units_per_second: Option<f64>,
) -> Option<f64> {
    let rate = units_per_second.filter(|rate| rate.is_finite() && *rate > 0.0)?;
    Some(f64::from(budget.total_units_for(tilt_rating_range_deg)) / rate)
}

/// The estimate line under the tiles.
///
/// "About 1250 designs tried, about 5 minutes on this computer", from the optics units of the budget
/// at the chosen rating range and a rate in units per second that a run measured. With no rate yet
/// it says so ([`NO_RATE_TEXT`]) after the designs. The steps of the run card are priced (hand over
/// [`RunForm::priced_budget`]); its other numbers are not: the time is that of the size's own budget.
#[must_use]
pub fn estimate_text(
    budget: &ExploreBudget,
    tilt_rating_range_deg: u16,
    units_per_second: Option<f64>,
) -> String {
    let designs = designs_about(budget);
    estimate_seconds(budget, tilt_rating_range_deg, units_per_second).map_or_else(
        || format!("About {designs} designs tried. {NO_RATE_TEXT}"),
        |seconds| {
            format!(
                "About {designs} designs tried, {} on this computer.",
                format_duration(seconds)
            )
        },
    )
}

/// The rate a finished run measured, in optics units per second.
///
/// `units` are the units the run spent (the budget's total for its rating range); `None` for a run
/// shorter than [`MIN_RATE_SECONDS`] or with a time that is not a number. Hand a stopped run's
/// counted units, not its budget.
#[must_use]
pub fn measured_rate(units: u32, elapsed_seconds: f64) -> Option<f64> {
    (elapsed_seconds.is_finite() && elapsed_seconds >= MIN_RATE_SECONDS && units > 0)
        .then(|| f64::from(units) / elapsed_seconds)
}

/// The material a Paths run rates in.
///
/// `selection` resolved against the catalogue and `custom` materials and sized for the starting
/// stone, as Optimize's run does ([`crate::optimize_view::prepare_optimize_material`]). Solves
/// the design, so a worker calls it.
///
/// # Errors
///
/// The sentence for a material that cannot be resolved or a design that does not solve.
pub fn run_material(
    design: &Design,
    selection: &MaterialSelection,
    custom: &[GemMaterial],
) -> Result<GemMaterial, String> {
    let solved = design
        .solve()
        .map_err(|_| "The design does not solve yet, so it cannot be rated.".to_owned())?;
    let material = resolve_stone_material(
        selection,
        design.meta.refractive_index,
        &EditorMaterialLookup::new(custom),
    )
    .map_err(|error| error.sentence())?;
    let stone = PreparedStone::new(design, &solved)?;
    Ok(material.rated(design, stone.finished().geometry().planes))
}
