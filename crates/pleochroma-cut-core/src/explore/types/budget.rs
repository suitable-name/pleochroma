//! What a run may spend: the numbers of the three presets and the budget.

use pleochroma::color::metrics::PATHS_TILT_RATING_DEFAULT_DEG;
use serde::{Deserialize, Serialize};

/// The wide rating range of a run: the range every other tool rates tilt on, in degrees.
pub const TILT_RATING_WIDE_DEG: u16 = 90;

/// Quick: the most families tried. Start value until the calibration sessions.
pub const QUICK_FAMILIES: usize = 6;
/// Quick: the most seeds per family.
pub const QUICK_SEEDS_PER_FAMILY: usize = 8;
/// Quick: seeds kept per family after screening.
pub const QUICK_KEEP_PER_FAMILY: usize = 1;
/// Quick: refinement evaluations per kept seed.
pub const QUICK_REFINE_EVALUATIONS: usize = 0;
/// Quick: seeds per family that get a probe refinement in step 1; 0 means none.
pub const QUICK_PROBE_PER_FAMILY: usize = 0;
/// Quick: evaluations of one probe refinement.
pub const QUICK_PROBE_EVALUATIONS: usize = 0;
/// Quick: the tiers a refinement may vary.
pub const QUICK_REFINE_SCOPE: RefineScope = RefineScope::Seed;
/// Quick: the most structural moves of one path in a run.
pub const QUICK_STEPS: usize = 1;
/// Quick: the designs carried on after steps 1 to 4.
pub const QUICK_CARRY: [usize; MAX_STEPS - 1] = [0, 0, 0, 0];
/// Quick: seeds per family when a carried design is expanded in step 2 or later.
pub const QUICK_LATER_SEEDS_PER_FAMILY: usize = 0;
/// Quick: probe refinements per carried design in step 2 or later.
pub const QUICK_LATER_PROBE_PER_DESIGN: usize = 0;
/// Quick: children kept per carried design in step 2 or later.
pub const QUICK_LATER_KEEP_PER_DESIGN: usize = 0;
/// Quick: the most gate checks (one solve and one meet walk each).
pub const QUICK_GATE_CHECKS: usize = 48;
/// Quick: the screening budget in units (one unit is one core pose, 900 traces).
pub const QUICK_SCREENING_UNITS: u32 = 670;
/// Quick: the refinement budget in units.
pub const QUICK_REFINEMENT_UNITS: u32 = 0;
/// Quick: the most solves refinement may spend.
pub const QUICK_REFINEMENT_SOLVES: u32 = 0;
/// Quick: the final scoring budget in units, at the default rating range.
pub const QUICK_FINAL_SCORING_UNITS: u32 = 2_030;
/// Quick: the total optics in units at the default rating range, base included.
pub const QUICK_TOTAL_UNITS: u32 = 3_000;
/// Quick: the total optics in units when the tilt is rated over the wide range.
pub const QUICK_TOTAL_UNITS_WIDE: u32 = 6_400;

/// Standard: the most families tried.
pub const STANDARD_FAMILIES: usize = 12;
/// Standard: the most seeds per family.
pub const STANDARD_SEEDS_PER_FAMILY: usize = 20;
/// Standard: seeds kept per family after screening.
pub const STANDARD_KEEP_PER_FAMILY: usize = 2;
/// Standard: refinement evaluations per kept seed.
pub const STANDARD_REFINE_EVALUATIONS: usize = 60;
/// Standard: seeds per family that get a probe refinement in step 1.
///
/// Start value until the calibration.
pub const STANDARD_PROBE_PER_FAMILY: usize = 4;
/// Standard: evaluations of one probe refinement.
///
/// Start value until the calibration.
pub const STANDARD_PROBE_EVALUATIONS: usize = 20;
/// Standard: the tiers a refinement may vary.
///
/// Start value until the calibration.
pub const STANDARD_REFINE_SCOPE: RefineScope = RefineScope::Blocks;
/// Standard: the most structural moves of one path in a run.
///
/// Start value until the calibration.
pub const STANDARD_STEPS: usize = 3;
/// Standard: the designs carried on after steps 1 to 4.
///
/// Start value until the calibration.
pub const STANDARD_CARRY: [usize; MAX_STEPS - 1] = [6, 4, 0, 0];
/// Standard: seeds per family when a carried design is expanded in step 2 or later.
///
/// Start value until the calibration.
pub const STANDARD_LATER_SEEDS_PER_FAMILY: usize = 8;
/// Standard: probe refinements per carried design in step 2 or later.
///
/// Start value until the calibration.
pub const STANDARD_LATER_PROBE_PER_DESIGN: usize = 6;
/// Standard: children kept per carried design in step 2 or later.
///
/// Start value until the calibration.
pub const STANDARD_LATER_KEEP_PER_DESIGN: usize = 2;
/// Standard: the most gate checks.
///
/// Start value until the calibration. Step 1 keeps 18 seeds per family at 12 families: the
/// earlier 240 checks less a reserve of 12 * 2 = 24 for the kept seeds leave 216. Each probe result
/// and each finished refinement is gated once, so the reserve is now 12 * (4 + 2) = 72, and 216 + 72
/// = 288.
pub const STANDARD_GATE_CHECKS: usize = 288;
/// Standard: the screening budget in units.
pub const STANDARD_SCREENING_UNITS: u32 = 3_360;
/// Standard: the refinement budget in units, step 1 with its probes.
///
/// 1,920 solves of 14 units: 12 * 4 probes of 20 evaluations and 12 * 2 kept seeds of 40 more.
pub const STANDARD_REFINEMENT_UNITS: u32 = 26_880;
/// Standard: the most solves refinement may spend in step 1.
pub const STANDARD_REFINEMENT_SOLVES: u32 = 1_920;
/// Standard: the final scoring budget in units, at the default rating range (30 finalists).
pub const STANDARD_FINAL_SCORING_UNITS: u32 = 10_140;
/// Standard: the total optics in units at the default rating range, every step included.
///
/// [`ExploreBudget::estimated_units`] gives 86,896.
pub const STANDARD_TOTAL_UNITS: u32 = 87_000;
/// Standard: the total optics in units when the tilt is rated over the wide range.
///
/// [`ExploreBudget::estimated_units`] gives 106,699.
pub const STANDARD_TOTAL_UNITS_WIDE: u32 = 107_000;

/// Thorough: the most families tried.
pub const THOROUGH_FAMILIES: usize = 12;
/// Thorough: the most seeds per family.
pub const THOROUGH_SEEDS_PER_FAMILY: usize = 40;
/// Thorough: seeds kept per family after screening.
pub const THOROUGH_KEEP_PER_FAMILY: usize = 3;
/// Thorough: refinement evaluations per kept seed.
pub const THOROUGH_REFINE_EVALUATIONS: usize = 150;
/// Thorough: seeds per family that get a probe refinement in step 1.
///
/// Start value until the calibration.
pub const THOROUGH_PROBE_PER_FAMILY: usize = 6;
/// Thorough: evaluations of one probe refinement.
///
/// Start value until the calibration.
pub const THOROUGH_PROBE_EVALUATIONS: usize = 30;
/// Thorough: the tiers a refinement may vary.
///
/// Start value until the calibration.
pub const THOROUGH_REFINE_SCOPE: RefineScope = RefineScope::Blocks;
/// Thorough: the most structural moves of one path in a run.
///
/// Start value until the calibration.
pub const THOROUGH_STEPS: usize = 5;
/// Thorough: the designs carried on after steps 1 to 4.
///
/// Start value until the calibration.
pub const THOROUGH_CARRY: [usize; MAX_STEPS - 1] = [8, 6, 4, 2];
/// Thorough: seeds per family when a carried design is expanded in step 2 or later.
///
/// Start value until the calibration.
pub const THOROUGH_LATER_SEEDS_PER_FAMILY: usize = 12;
/// Thorough: probe refinements per carried design in step 2 or later.
///
/// Start value until the calibration.
pub const THOROUGH_LATER_PROBE_PER_DESIGN: usize = 8;
/// Thorough: children kept per carried design in step 2 or later.
///
/// Start value until the calibration.
pub const THOROUGH_LATER_KEEP_PER_DESIGN: usize = 2;
/// Thorough: the most gate checks.
///
/// Start value until the calibration. Step 1 keeps 37 seeds per family at 12 families: the earlier
/// 480 checks less a reserve of 12 * 3 = 36 leave 444. The reserve is now 12 * (6 + 3) = 108, and
/// 444 + 108 = 552.
pub const THOROUGH_GATE_CHECKS: usize = 552;
/// Thorough: the screening budget in units.
pub const THOROUGH_SCREENING_UNITS: u32 = 6_720;
/// Thorough: the refinement budget in units, step 1 with its probes.
///
/// 6,480 solves of 14 units: 12 * 6 probes of 30 evaluations and 12 * 3 kept seeds of 120 more.
pub const THOROUGH_REFINEMENT_UNITS: u32 = 90_720;
/// Thorough: the most solves refinement may spend in step 1.
pub const THOROUGH_REFINEMENT_SOLVES: u32 = 6_480;
/// Thorough: the final scoring budget in units, at the default rating range (48 finalists).
pub const THOROUGH_FINAL_SCORING_UNITS: u32 = 16_224;
/// Thorough: the total optics in units at the default rating range, every step included.
///
/// [`ExploreBudget::estimated_units`] gives 297,876.
pub const THOROUGH_TOTAL_UNITS: u32 = 298_000;
/// Thorough: the total optics in units when the tilt is rated over the wide range.
///
/// [`ExploreBudget::estimated_units`] gives 331,203.
pub const THOROUGH_TOTAL_UNITS_WIDE: u32 = 331_000;

/// The three run sizes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum BudgetPreset {
    /// At most six families, no refinement.
    Quick,
    /// All families, the default.
    Standard,
    /// All families, more seeds and a longer refinement.
    Thorough,
}

impl BudgetPreset {
    /// The numbers of the preset.
    #[must_use]
    pub const fn budget(self) -> ExploreBudget {
        match self {
            Self::Quick => ExploreBudget::quick(),
            Self::Standard => ExploreBudget::standard(),
            Self::Thorough => ExploreBudget::thorough(),
        }
    }
}

/// The most structural moves one path may hold in a run.
pub const MAX_STEPS: usize = 5;

/// The designs carried on after step 1 when a budget without any asks for more steps.
///
/// Start value until the calibration.
pub const CARRY_START: usize = 6;

/// The fewest designs a deeper step carries on while the carry shrinks.
///
/// Start value until the calibration.
pub const CARRY_FLOOR: usize = 2;

/// `units` rounded to the nearest 1,000.
const fn round_to_thousand(units: u32) -> u32 {
    units.saturating_add(500) / 1_000 * 1_000
}

/// Which tiers a refinement may vary.
///
/// The tiers a move made or changed keep the full span of the refinement; the other tiers a wider
/// scope adds get a narrower one. Anchored tiers vary about their hinges in every scope.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum RefineScope {
    /// The seed's own refinement tiers: the new or changed tiers and their direct meet partners.
    Seed,
    /// The seed's tiers plus every variable tier of the blocks the move touched (crown, pavilion,
    /// girdle).
    Blocks,
    /// Every variable tier of the stone; Advanced only, no preset uses it.
    Stone,
}

/// How much one run may spend. The Advanced interface shows and edits the numbers.
///
/// A unit is one core pose of 900 traces. All figures are start values until the owner's
/// calibration sessions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExploreBudget {
    /// The most move families tried.
    pub families: usize,
    /// The most seeds per family.
    pub seeds_per_family: usize,
    /// Seeds kept per family after screening (never fewer than one per family with a survivor).
    pub keep_per_family: usize,
    /// Seeds per family that get a probe refinement in step 1; 0 means none.
    pub probe_per_family: usize,
    /// Evaluations of one probe refinement.
    pub probe_evaluations: usize,
    /// Refinement evaluations per kept seed in total, the probe included; 0 skips refinement.
    pub refine_evaluations: usize,
    /// The tiers a refinement may vary.
    pub refine_scope: RefineScope,
    /// The most structural moves of one path in this run, 1 to [`MAX_STEPS`].
    pub steps: usize,
    /// The designs carried on after steps 1 to 4; entries past `steps - 1` are 0.
    pub carry: [usize; MAX_STEPS - 1],
    /// Seeds per family of a carried design in step 2 and later.
    pub later_seeds_per_family: usize,
    /// Probe refinements per carried design in step 2 and later.
    pub later_probe_per_design: usize,
    /// Children kept per carried design in step 2 and later.
    pub later_keep_per_design: usize,
    /// The most gate checks, one solve and one meet walk each.
    pub gate_checks: usize,
    /// The screening budget in units.
    pub screening_units: u32,
    /// The refinement budget in units, step 1 with its probes.
    pub refinement_units: u32,
    /// The most solves refinement may spend in step 1.
    pub refinement_solves: u32,
    /// The final scoring budget in units, at the default rating range.
    pub final_scoring_units: u32,
    /// The total optics in units at the default rating range, the base design included.
    pub total_units: u32,
    /// The total optics in units when the tilt is rated over the wide range.
    pub total_units_wide: u32,
}

impl ExploreBudget {
    /// The Quick preset.
    #[must_use]
    pub const fn quick() -> Self {
        Self {
            families: QUICK_FAMILIES,
            seeds_per_family: QUICK_SEEDS_PER_FAMILY,
            keep_per_family: QUICK_KEEP_PER_FAMILY,
            probe_per_family: QUICK_PROBE_PER_FAMILY,
            probe_evaluations: QUICK_PROBE_EVALUATIONS,
            refine_evaluations: QUICK_REFINE_EVALUATIONS,
            refine_scope: QUICK_REFINE_SCOPE,
            steps: QUICK_STEPS,
            carry: QUICK_CARRY,
            later_seeds_per_family: QUICK_LATER_SEEDS_PER_FAMILY,
            later_probe_per_design: QUICK_LATER_PROBE_PER_DESIGN,
            later_keep_per_design: QUICK_LATER_KEEP_PER_DESIGN,
            gate_checks: QUICK_GATE_CHECKS,
            screening_units: QUICK_SCREENING_UNITS,
            refinement_units: QUICK_REFINEMENT_UNITS,
            refinement_solves: QUICK_REFINEMENT_SOLVES,
            final_scoring_units: QUICK_FINAL_SCORING_UNITS,
            total_units: QUICK_TOTAL_UNITS,
            total_units_wide: QUICK_TOTAL_UNITS_WIDE,
        }
    }

    /// The Standard preset, the default.
    #[must_use]
    pub const fn standard() -> Self {
        Self {
            families: STANDARD_FAMILIES,
            seeds_per_family: STANDARD_SEEDS_PER_FAMILY,
            keep_per_family: STANDARD_KEEP_PER_FAMILY,
            probe_per_family: STANDARD_PROBE_PER_FAMILY,
            probe_evaluations: STANDARD_PROBE_EVALUATIONS,
            refine_evaluations: STANDARD_REFINE_EVALUATIONS,
            refine_scope: STANDARD_REFINE_SCOPE,
            steps: STANDARD_STEPS,
            carry: STANDARD_CARRY,
            later_seeds_per_family: STANDARD_LATER_SEEDS_PER_FAMILY,
            later_probe_per_design: STANDARD_LATER_PROBE_PER_DESIGN,
            later_keep_per_design: STANDARD_LATER_KEEP_PER_DESIGN,
            gate_checks: STANDARD_GATE_CHECKS,
            screening_units: STANDARD_SCREENING_UNITS,
            refinement_units: STANDARD_REFINEMENT_UNITS,
            refinement_solves: STANDARD_REFINEMENT_SOLVES,
            final_scoring_units: STANDARD_FINAL_SCORING_UNITS,
            total_units: STANDARD_TOTAL_UNITS,
            total_units_wide: STANDARD_TOTAL_UNITS_WIDE,
        }
    }

    /// The Thorough preset.
    #[must_use]
    pub const fn thorough() -> Self {
        Self {
            families: THOROUGH_FAMILIES,
            seeds_per_family: THOROUGH_SEEDS_PER_FAMILY,
            keep_per_family: THOROUGH_KEEP_PER_FAMILY,
            probe_per_family: THOROUGH_PROBE_PER_FAMILY,
            probe_evaluations: THOROUGH_PROBE_EVALUATIONS,
            refine_evaluations: THOROUGH_REFINE_EVALUATIONS,
            refine_scope: THOROUGH_REFINE_SCOPE,
            steps: THOROUGH_STEPS,
            carry: THOROUGH_CARRY,
            later_seeds_per_family: THOROUGH_LATER_SEEDS_PER_FAMILY,
            later_probe_per_design: THOROUGH_LATER_PROBE_PER_DESIGN,
            later_keep_per_design: THOROUGH_LATER_KEEP_PER_DESIGN,
            gate_checks: THOROUGH_GATE_CHECKS,
            screening_units: THOROUGH_SCREENING_UNITS,
            refinement_units: THOROUGH_REFINEMENT_UNITS,
            refinement_solves: THOROUGH_REFINEMENT_SOLVES,
            final_scoring_units: THOROUGH_FINAL_SCORING_UNITS,
            total_units: THOROUGH_TOTAL_UNITS,
            total_units_wide: THOROUGH_TOTAL_UNITS_WIDE,
        }
    }

    /// This budget with `steps` structural moves per path, kept between 1 and [`MAX_STEPS`].
    ///
    /// Carry entries past the preset's last non-zero one continue the shrink with
    /// `max(2, previous * 2 / 3)`; a preset without any (Quick) starts at 6. Entries at or past
    /// `steps - 1` are 0. Later-step counts that are 0 take Standard's values when `steps` is
    /// above 1. When the depth changes, the stored totals follow [`Self::estimated_units`],
    /// rounded to the nearest 1,000.
    #[must_use]
    pub fn with_steps(mut self, steps: usize) -> Self {
        let before = self;
        let steps = steps.clamp(1, MAX_STEPS);
        self.steps = steps;
        let last = MAX_STEPS - 1;
        let mut filled = 0;
        let mut at = 0;
        while at < last {
            if self.carry[at] > 0 {
                filled = at + 1;
            }
            at += 1;
        }
        if filled == 0 && steps > 1 {
            self.carry[0] = CARRY_START;
            filled = 1;
        }
        if filled > 0 {
            let mut at = filled;
            while at < last {
                let shrunk = self.carry[at - 1] * 2 / 3;
                self.carry[at] = if shrunk < CARRY_FLOOR {
                    CARRY_FLOOR
                } else {
                    shrunk
                };
                at += 1;
            }
        }
        let mut at = 0;
        while at < last {
            if at + 1 >= steps {
                self.carry[at] = 0;
            }
            at += 1;
        }
        if steps > 1 {
            if self.later_seeds_per_family == 0 {
                self.later_seeds_per_family = STANDARD_LATER_SEEDS_PER_FAMILY;
            }
            if self.later_probe_per_design == 0 {
                self.later_probe_per_design = STANDARD_LATER_PROBE_PER_DESIGN;
            }
            if self.later_keep_per_design == 0 {
                self.later_keep_per_design = STANDARD_LATER_KEEP_PER_DESIGN;
            }
        }
        if !self.same_depth(&before) {
            self.total_units =
                round_to_thousand(self.estimated_units(PATHS_TILT_RATING_DEFAULT_DEG));
            self.total_units_wide = round_to_thousand(self.estimated_units(TILT_RATING_WIDE_DEG));
        }
        self
    }

    /// Whether `other` has the same depth: steps, carry and the later-step counts.
    const fn same_depth(&self, other: &Self) -> bool {
        if self.steps != other.steps
            || self.later_seeds_per_family != other.later_seeds_per_family
            || self.later_probe_per_design != other.later_probe_per_design
            || self.later_keep_per_design != other.later_keep_per_design
        {
            return false;
        }
        let mut at = 0;
        while at < MAX_STEPS - 1 {
            if self.carry[at] != other.carry[at] {
                return false;
            }
            at += 1;
        }
        true
    }

    /// The total optics in units for a run that rates the tilt over `tilt_rating_range_deg`.
    #[must_use]
    pub const fn total_units_for(&self, tilt_rating_range_deg: u16) -> u32 {
        if tilt_rating_range_deg >= TILT_RATING_WIDE_DEG {
            self.total_units_wide
        } else {
            self.total_units
        }
    }
}
