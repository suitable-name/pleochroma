//! What the cutter chose in the Optimize dialog and what a search needs: the settings with their
//! choices, the budget and the time estimate, the progress line and the inputs.

use crate::{
    material_lookup::StoneMaterial,
    retarget::{
        check::{CheckedShift, GirdleAllowance},
        plan::RetargetPlan,
        validity::InvalidReason,
    },
};
use pleochroma_cut_core::{
    Design, ObjectivePreset, ObjectiveWeights, OptimizeConfig,
    optimize::{SearchStage, inclusive_max_evaluations_for},
};

/// The angle ranges the dialog offers, in degrees either side of each start angle.
pub const RANGE_CHOICES_DEG: [f64; 4] = [3.0, 6.0, 10.0, 15.0];

/// The range chosen when the dialog opens (an index into [`RANGE_CHOICES_DEG`]): 6 degrees.
pub const DEFAULT_RANGE_INDEX: usize = 1;

/// The search budgets the dialog offers, in evaluations of one candidate stone. The polish
/// stage adds a few more (see [`SearchSettings::total_steps`]).
pub const EFFORT_CHOICES: [usize; 3] = [100, 300, 800];

/// The budget chosen when the dialog opens (an index into [`EFFORT_CHOICES`]): 300.
pub const DEFAULT_EFFORT_INDEX: usize = 1;

/// How many ranked alternatives the search keeps.
pub const CANDIDATES_KEPT: usize = 3;

/// The seed of the search. A constant, so the same inputs give the same candidates.
const SEARCH_SEED: u64 = 0;

/// What the cutter chose in the dialog.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SearchSettings {
    /// What the search favours.
    pub preset: ObjectivePreset,
    /// Weights the cutter typed, which replace the preset's (the browser searches with its
    /// Optimize tab's weights). `None` takes [`Self::preset`]'s.
    pub weights: Option<ObjectiveWeights>,
    /// How far each angle may move either side of its start angle, in degrees.
    pub range_deg: f64,
    /// The evaluation budget of the coordinate stage.
    pub evaluations: usize,
    /// The seed of the search.
    pub seed: u64,
    /// How many ranked alternatives to keep (the three named roles first, then the options
    /// nearest the ideal corner of the frontier).
    pub keep: usize,
    /// Keep the design's look. On by default.
    ///
    /// The search then only accepts stones in which every facet row keeps its share of its
    /// zone within a fifth and the rows keep their order of steepness, read against the live
    /// design ([`crate::retarget::look`]), and every option is penalised for drifting from the
    /// design's table size and crown-to-pavilion ratio ([`super::KEEP_LOOK_WEIGHT`]). When it
    /// finds none from a start that changes the look, it tries again from the largest part of
    /// the Shift change that keeps the look ([`super::SearchReport::look_start`]); when no valid
    /// option keeps the look even then, it runs without the first rule and the report says so
    /// ([`super::SearchReport::look_fallback`]).
    pub keep_look: bool,
    /// May the girdle band thicken (up to +10 %) when its corners would otherwise pinch? On by
    /// default. `None` keeps the band as it is.
    pub girdle: Option<GirdleAllowance>,
}

impl Default for SearchSettings {
    fn default() -> Self {
        Self::from_choices(0, DEFAULT_RANGE_INDEX, DEFAULT_EFFORT_INDEX)
    }
}

/// What a whole search may spend at most: the budget of one optimizer run and the most runs the
/// search can make ([`SearchSettings::search_budget`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SearchBudget {
    /// The most evaluations one optimizer run may spend
    /// ([`SearchSettings::total_steps`]).
    pub per_run: usize,
    /// The most optimizer runs the search can make.
    pub runs: usize,
}

impl SearchBudget {
    /// The most evaluations every run together may spend.
    #[must_use]
    pub const fn most_steps(self) -> usize {
        self.per_run.saturating_mul(self.runs)
    }
}

impl SearchSettings {
    /// The settings for the dialog's three combo boxes (a range or effort index past the end
    /// of its list takes the last entry; an objective index past the end takes Balanced).
    #[must_use]
    pub fn from_choices(objective_index: usize, range_index: usize, effort_index: usize) -> Self {
        Self {
            preset: ObjectivePreset::from_index(objective_index),
            weights: None,
            range_deg: RANGE_CHOICES_DEG[range_index.min(RANGE_CHOICES_DEG.len() - 1)],
            evaluations: EFFORT_CHOICES[effort_index.min(EFFORT_CHOICES.len() - 1)],
            seed: SEARCH_SEED,
            keep: CANDIDATES_KEPT,
            keep_look: true,
            girdle: Some(GirdleAllowance::standard()),
        }
    }

    /// The optimizer's configuration for these settings, scored under the grading tray
    /// (`RATING_LIGHTING`).
    #[must_use]
    pub fn config(&self) -> OptimizeConfig {
        OptimizeConfig {
            weights: self.weights.unwrap_or_else(|| self.preset.weights()),
            seed: self.seed,
            max_evaluations: self.evaluations,
            lighting: crate::rating::RATING_LIGHTING,
            ..OptimizeConfig::default()
        }
    }

    /// The most evaluations one optimizer run with `free_tiers` free angles may spend: the
    /// budget plus the polish stage's own.
    #[must_use]
    pub fn total_steps(&self, free_tiers: usize) -> usize {
        inclusive_max_evaluations_for(&self.config(), self.keep, free_tiers)
    }

    /// What a search of a Shift plan of the part `plan_part` may spend at most: one run's
    /// budget ([`Self::total_steps`]) and the most optimizer runs the search can make.
    ///
    /// `plan_part` is [`RetargetPlan::part`], the part of the change of the critical angle. A
    /// search makes one run, up to two more when "Keep the design's look" is on (from the
    /// largest part that keeps the look, and without the gate), and one more when the part is
    /// under `1.0` (from the whole change).
    #[must_use]
    pub fn search_budget(&self, free_tiers: usize, plan_part: f64) -> SearchBudget {
        let mut runs = 1;
        if self.keep_look {
            runs += 2;
        }
        if plan_part < 1.0 {
            runs += 1;
        }
        SearchBudget {
            per_run: self.total_steps(free_tiers),
            runs,
        }
    }
}

/// One or two sentences on how long a search of `budget` evaluations may take, given the
/// measured cost of one step (`step_ms`, milliseconds; `None` before it is known).
///
/// A step is one projected proposal (the projection's solves plus one fast optical
/// measurement), which is what [`super::probe_evaluation`] times; the sentence is a guide, not
/// a bound, because the number of solves a projection needs depends on the proposal. A search
/// of one run bounds every step; a search that may run several times names the runs and says
/// what the time covers.
#[must_use]
pub fn estimate_text(budget: SearchBudget, step_ms: Option<f64>) -> String {
    let most = budget.most_steps();
    let runs = budget.runs;
    let per_run = budget.per_run;
    let scope = if runs > 1 {
        format!(" in up to {runs} runs of {per_run}")
    } else {
        String::new()
    };
    let Some(ms) = step_ms.filter(|ms| ms.is_finite() && *ms > 0.0) else {
        return format!(
            "Up to {most} steps{scope}. The time per step is measured once the change has been checked."
        );
    };
    let seconds = most as f64 * ms / 1000.0;
    let time = if seconds < 1.0 {
        "under a second".to_string()
    } else if seconds < 90.0 {
        format!("about {seconds:.0} s")
    } else {
        format!("about {:.0} min", seconds / 60.0)
    };
    if runs > 1 {
        format!(
            "Up to {most} steps{scope}, {time} at {ms:.0} ms a step, plus a few seconds to try starting points and to score the results. Most searches need only the first run."
        )
    } else {
        format!(
            "Up to {most} steps, {time} at {ms:.0} ms a step, plus a few seconds to score the results."
        )
    }
}

/// `seconds` as short words: `a second`, `40 s`, `3 min`.
fn duration_text(seconds: f64) -> String {
    if seconds < 1.5 {
        "a second".to_string()
    } else if seconds < 90.0 {
        format!("{seconds:.0} s")
    } else {
        format!("{:.0} min", seconds / 60.0)
    }
}

/// The progress line of a running search: the stage, the evaluation count out of `most_steps`,
/// and, once the pace is known, a ceiling of the time left.
///
/// `elapsed_secs` is the time the search has run so far; the crate keeps no clock.
#[must_use]
pub fn progress_text(
    stage: SearchStage,
    evaluations: usize,
    most_steps: usize,
    elapsed_secs: f64,
) -> String {
    let what = match stage {
        SearchStage::BaselineFull => "Scoring the starting stone",
        SearchStage::Coordinate => "Trying angles",
        SearchStage::Polish => "Fine-tuning",
        SearchStage::FinalFull => "Scoring the results",
        SearchStage::Screening => "Choosing starting points",
        SearchStage::Rows => "Moving the rows together",
    };
    let left = if evaluations >= 10 && elapsed_secs >= 2.0 && evaluations < most_steps {
        let remaining = elapsed_secs * (most_steps - evaluations) as f64 / evaluations as f64;
        format!(" At most about {} left.", duration_text(remaining))
    } else {
        String::new()
    };
    format!("{what}: step {evaluations} of up to {most_steps}.{left}")
}

/// Everything a search needs.
#[derive(Debug, Clone, Copy)]
pub struct SearchInputs<'a> {
    /// The live design.
    pub design: &'a Design,
    /// The Shift plan: the target material, the crown policy and the angles the start uses.
    pub plan: &'a RetargetPlan,
    /// The current material before sizing, for the live stone's first metrics column.
    pub current_gem: Option<&'a StoneMaterial>,
    /// What the cutter chose.
    pub settings: &'a SearchSettings,
    /// The Retarget check of the same design, plan and girdle allowance, from
    /// [`run_check_handing_over`](crate::retarget::check::run_check_handing_over): the search
    /// reuses its analysis of the live design and its Shift stone instead of computing them
    /// again, when the handover matches its own design, plan and girdle allowance. `None` to
    /// compute them here.
    pub checked: Option<&'a CheckedShift>,
}

impl SearchInputs<'_> {
    pub(super) fn target_material(&self) -> Result<&StoneMaterial, InvalidReason> {
        self.plan.target.material().ok_or_else(|| {
            InvalidReason::Optics("Choose a target material before running Optimize.".into())
        })
    }
}
