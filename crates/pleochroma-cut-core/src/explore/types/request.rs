//! The request of a run: the config, the switches and options, the progress and the hooks.

use super::{ExploreBudget, GateRules, MoveFamily, SenseResult, TILT_RATING_WIDE_DEG};
use crate::optimize::CANONICAL_LIGHTING_PRESET;
use pleochroma::{
    color::metrics::PATHS_TILT_RATING_DEFAULT_DEG, geometry::meet_solver::Block,
    optics::raytracer::LightingPreset,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// The most paths a run returns.
pub const MAX_PATHS: usize = 10;

/// The paths a run returns when the caller asks for no number.
pub const DEFAULT_MAX_PATHS: usize = 8;

/// The request of one run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExploreConfig {
    /// The run seed; per-candidate seeds are derived from it (splitmix64 of seed, family, seed index).
    pub seed: u64,
    /// What the run may spend.
    pub budget: ExploreBudget,
    /// The most paths returned, 1 to [`MAX_PATHS`].
    pub max_paths: usize,
    /// The range of the rated tilt: 30 (the default) or 90 degrees from table-up.
    pub tilt_rating_range_deg: u16,
    /// The most lanes; `None` takes the count the app gives Optimize.
    pub max_lanes: Option<usize>,
    /// The lighting the run toned under. Every rating is under the standard, and a run weighs
    /// no tone, so this changes no result and is not part of the run key.
    pub lighting: LightingPreset,
}

impl ExploreConfig {
    /// A request with the given `budget`, the default path count and rating range, and the tray.
    #[must_use]
    pub const fn new(seed: u64, budget: ExploreBudget) -> Self {
        Self {
            seed,
            budget,
            max_paths: DEFAULT_MAX_PATHS,
            tilt_rating_range_deg: PATHS_TILT_RATING_DEFAULT_DEG,
            max_lanes: None,
            lighting: CANONICAL_LIGHTING_PRESET,
        }
    }

    /// The Quick run.
    #[must_use]
    pub const fn quick(seed: u64) -> Self {
        Self::new(seed, ExploreBudget::quick())
    }

    /// The Standard run, the default.
    #[must_use]
    pub const fn standard(seed: u64) -> Self {
        Self::new(seed, ExploreBudget::standard())
    }

    /// The Thorough run.
    #[must_use]
    pub const fn thorough(seed: u64) -> Self {
        Self::new(seed, ExploreBudget::thorough())
    }

    /// This request with the number of paths set, kept between 1 and [`MAX_PATHS`].
    #[must_use]
    pub const fn with_max_paths(mut self, max_paths: usize) -> Self {
        self.max_paths = if max_paths < 1 {
            1
        } else if max_paths > MAX_PATHS {
            MAX_PATHS
        } else {
            max_paths
        };
        self
    }

    /// This request with the rating range set: 90 stays 90, anything else is the default of 30.
    #[must_use]
    pub const fn with_tilt_rating_range(mut self, range_deg: u16) -> Self {
        self.tilt_rating_range_deg = if range_deg == TILT_RATING_WIDE_DEG {
            TILT_RATING_WIDE_DEG
        } else {
            PATHS_TILT_RATING_DEFAULT_DEG
        };
        self
    }
}

impl Default for ExploreConfig {
    fn default() -> Self {
        Self::standard(0)
    }
}

/// One of the five switches of "What may change", one per row the user sees.
///
/// May add facets (M1, M2, M4, M7), may remove or merge tiers (M9, M10), may change the table
/// and the crown (M3), keeps the girdle outline (M8 is not tried), keeps the meet points (the
/// gate refuses more floating tiers than the base has).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Switch {
    /// "Add Facets".
    AddFacets,
    /// "Remove or Merge Tiers".
    RemoveOrMerge,
    /// "Change the Table and Crown".
    ChangeTableAndCrown,
    /// "Keep the Outline".
    KeepOutline,
    /// "Keep Meet Points".
    KeepMeetPoints,
}

impl Switch {
    /// Every switch, in the order of the rows on screen.
    pub const ALL: [Self; 5] = [
        Self::AddFacets,
        Self::RemoveOrMerge,
        Self::ChangeTableAndCrown,
        Self::KeepOutline,
        Self::KeepMeetPoints,
    ];

    /// The label of the switch's row.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::AddFacets => "Add Facets",
            Self::RemoveOrMerge => "Remove or Merge Tiers",
            Self::ChangeTableAndCrown => "Change the Table and Crown",
            Self::KeepOutline => "Keep the Outline",
            Self::KeepMeetPoints => "Keep Meet Points",
        }
    }

    /// The bit of this switch inside [`Switches`].
    const fn bit(self) -> u8 {
        1 << self as u8
    }

    /// The switch that decides whether moves of `family` are tried, or `None` when the
    /// switches always allow the family (the controls M11, the index turn M12 and the pair).
    #[must_use]
    pub const fn of_family(family: MoveFamily) -> Option<Self> {
        match family {
            MoveFamily::Culet | MoveFamily::Split | MoveFamily::Star | MoveFamily::BreakFacets => {
                Some(Self::AddFacets)
            }
            MoveFamily::Merge | MoveFamily::Remove => Some(Self::RemoveOrMerge),
            MoveFamily::Table => Some(Self::ChangeTableAndCrown),
            MoveFamily::Girdle => Some(Self::KeepOutline),
            MoveFamily::Crown | MoveFamily::Pavilion | MoveFamily::Pair | MoveFamily::Turn => None,
        }
    }
}

/// The set of switches that are on: a bit set over [`Switch`].
///
/// A request holds one value for the five rows instead of five loose flags.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Switches(u8);

impl Switches {
    /// Every switch on: the default of a run.
    pub const ALL_ON: Self = Self(0b1_1111);

    /// Whether `switch` is on.
    #[must_use]
    pub const fn is_on(self, switch: Switch) -> bool {
        self.0 & switch.bit() != 0
    }

    /// Turns `switch` on or off.
    pub const fn set(&mut self, switch: Switch, on: bool) {
        if on {
            self.0 |= switch.bit();
        } else {
            self.0 &= !switch.bit();
        }
    }

    /// These switches with `switch` turned on or off.
    #[must_use]
    pub const fn with(mut self, switch: Switch, on: bool) -> Self {
        self.set(switch, on);
        self
    }
}

impl Default for Switches {
    fn default() -> Self {
        Self::ALL_ON
    }
}

/// What a run may do to the design; the switches of the Paths form.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExploreOptions {
    /// The five switches of "What may change", one per option the user sees.
    pub switches: Switches,
    /// Only this block: pavilion or crown.
    pub block: Option<Block>,
    /// Only these families (the CLI and tests); `None` lets the other options decide.
    pub families: Option<BTreeSet<MoveFamily>>,
}

impl Default for ExploreOptions {
    fn default() -> Self {
        Self {
            switches: Switches::ALL_ON,
            block: None,
            families: None,
        }
    }
}

impl ExploreOptions {
    /// Whether the switches and the family list allow `family` to be tried.
    ///
    /// The controls (M5, M6, M11) and the index turn (M12) are always allowed by the switches; M8
    /// needs "Keep the outline" off. A family list, when set, is the last word.
    #[must_use]
    pub fn allows(&self, family: MoveFamily) -> bool {
        if self
            .families
            .as_ref()
            .is_some_and(|only| !only.contains(&family))
        {
            return false;
        }
        match Switch::of_family(family) {
            Some(Switch::KeepOutline) => !self.switches.is_on(Switch::KeepOutline),
            Some(switch) => self.switches.is_on(switch),
            None => true,
        }
    }

    /// The gate rules these options ask for.
    #[must_use]
    pub const fn gate_rules(&self) -> GateRules {
        GateRules {
            keep_meet_points: self.switches.is_on(Switch::KeepMeetPoints),
        }
    }
}

/// The stage a run is in, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ExploreStage {
    /// "Looking at your design": sensing the base.
    Sensing,
    /// "Trying moves": seeds are built, gated and screened.
    Trying,
    /// "Refining": the kept seeds are refined.
    Refining,
    /// "Scoring": the finalists are scored in full.
    Scoring,
    /// "Choosing paths": the selection.
    Choosing,
}

/// Counted progress of a run: the stage and how far it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExploreProgress {
    /// The stage.
    pub stage: ExploreStage,
    /// The family at work, when the stage is about one.
    pub family: Option<MoveFamily>,
    /// Work done in this stage.
    pub done: usize,
    /// Work in this stage; known per stage.
    pub total: usize,
    /// The step of the run this report belongs to, counted from 1.
    pub step: usize,
    /// The steps the run goes up to; 1 for a run of single moves.
    pub steps: usize,
}

/// What the caller hands a run to watch and to stop it.
#[derive(Clone, Copy)]
pub struct ExploreHooks<'a> {
    /// Polled between seeds, refine evaluations and poses; `true` stops the run.
    pub cancel: &'a (dyn Fn() -> bool + Sync),
    /// Called with counted progress.
    pub on_progress: &'a (dyn Fn(ExploreProgress) + Sync),
    /// Called when stage 1 ended: the weakness rows and the base tile can show.
    pub on_base: &'a (dyn Fn(&SenseResult) + Sync),
}

/// A hook that never cancels.
const fn never_cancelled() -> bool {
    false
}

/// A progress hook that ignores its argument.
const fn ignore_progress(_progress: ExploreProgress) {}

/// A base hook that ignores its argument.
const fn ignore_base(_base: &SenseResult) {}

/// The cancel hook of [`ExploreHooks::none`].
const NEVER: &(dyn Fn() -> bool + Sync) = &never_cancelled;

/// The progress hook of [`ExploreHooks::none`].
const NO_PROGRESS: &(dyn Fn(ExploreProgress) + Sync) = &ignore_progress;

/// The base hook of [`ExploreHooks::none`].
const NO_BASE: &(dyn Fn(&SenseResult) + Sync) = &ignore_base;

impl ExploreHooks<'static> {
    /// Hooks that never cancel and report nowhere, for the CLI and tests.
    #[must_use]
    pub const fn none() -> Self {
        Self {
            cancel: NEVER,
            on_progress: NO_PROGRESS,
            on_base: NO_BASE,
        }
    }
}
