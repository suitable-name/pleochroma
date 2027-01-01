//! The Angle Sweep dialog's form, without a window: which tiers the combo offers, the
//! range a tier starts with, and what the three number fields add up to.

use crate::{
    retarget::plan::tier_display_name,
    solve_policy::SolveCostEstimate,
    sweep::{
        DEFAULT_SWEEP_STEP_DEG, SweepError, SweepPlan, default_range, estimate_seconds,
        format_angle_input, format_duration_estimate, parse_sweep_range, plan_summary, plan_sweep,
        sweepable_tiers,
    },
};
use pleochroma_cut_core::{Design, TierId};

/// One entry of the tier combo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TierChoice {
    /// The tier's position in the design.
    pub tier: usize,
    /// The tier's own id, by which a choice follows its tier through a changed list.
    pub id: Option<TierId>,
    /// What the combo shows: `3. Crown Main (34.50°)`.
    pub label: String,
}

/// The three number fields of the form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fields {
    /// The flattest end of the range, as typed.
    pub from: String,
    /// The steepest end of the range, as typed.
    pub to: String,
    /// The distance between angles, as typed.
    pub step: String,
}

/// What the form comes to.
#[derive(Debug, Clone, PartialEq)]
pub enum Checked {
    /// A sweep that can run, with the line that tells the cutter what it will do.
    Ready { plan: SweepPlan, summary: String },
    /// Why it cannot run, in a sentence for the dialog.
    Refused(String),
}

/// Everything the dialog shows when it opens.
#[derive(Debug, Clone, PartialEq)]
pub struct Opening {
    /// The combo's entries.
    pub choices: Vec<TierChoice>,
    /// The entry the combo starts on.
    pub chosen: usize,
    /// The range of that tier.
    pub fields: Fields,
    /// The hint about tiers left out; empty for none.
    pub notice: String,
    /// What the starting form comes to.
    pub checked: Checked,
}

/// The dialog's first view of `design`; `None` when no tier can be swept.
///
/// `selected_tier` is the tier selected in the tier table, if any. `workers` is the number
/// of threads a sweep runs on, for the time estimate.
#[must_use]
pub fn open(
    design: &Design,
    selected_tier: Option<usize>,
    tilt_average: bool,
    workers: usize,
) -> Option<Opening> {
    let choices = tier_choices(design);
    let chosen = default_choice(&choices, selected_tier);
    let tier = choices.get(chosen)?.tier;
    let fields = default_fields(design.tiers.get(tier)?.angle_deg);
    let checked = check(design, tier, &fields, tilt_average, workers);
    Some(Opening {
        choices,
        chosen,
        fields,
        notice: left_out_notice(design),
        checked,
    })
}

/// The range a tier starts with and what that comes to; `None` for a tier the design lacks.
#[must_use]
pub fn retier(
    design: &Design,
    tier: usize,
    tilt_average: bool,
    workers: usize,
) -> Option<(Fields, Checked)> {
    let fields = default_fields(design.tiers.get(tier)?.angle_deg);
    let checked = check(design, tier, &fields, tilt_average, workers);
    Some((fields, checked))
}

/// The tiers the combo offers, in design order.
#[must_use]
pub fn tier_choices(design: &Design) -> Vec<TierChoice> {
    sweepable_tiers(design)
        .into_iter()
        .map(|tier| TierChoice {
            tier,
            id: design.tier_id_at(tier),
            label: choice_label(design, tier),
        })
        .collect()
}

/// `3. Crown Main (34.50°)`: the row number the tier table shows, the name, the angle (a
/// magnitude: a pavilion tier stored at -41 reads `41.00°`).
#[must_use]
pub fn choice_label(design: &Design, tier: usize) -> String {
    let angle_deg = design.tiers.get(tier).map_or(0.0, |t| t.angle_deg.abs());
    format!(
        "{}. {} ({angle_deg:.2}\u{b0})",
        tier + 1,
        tier_display_name(design, tier)
    )
}

/// Which combo entry the dialog opens on: the tier selected in the tier table when it can
/// be swept, else the first.
#[must_use]
pub fn default_choice(choices: &[TierChoice], selected_tier: Option<usize>) -> usize {
    selected_tier
        .and_then(|tier| choices.iter().position(|choice| choice.tier == tier))
        .unwrap_or(0)
}

/// The range and step a tier starts with: five degrees either side of its angle, in
/// half-degree steps.
///
/// The numbers are magnitudes, flattest first (`36` to `46` for a pavilion tier stored at
/// -41): the side of the girdle comes from the tier.
#[must_use]
pub fn default_fields(angle_deg: f64) -> Fields {
    let (low, high) = default_range(angle_deg);
    Fields {
        from: format_angle_input(low),
        to: format_angle_input(high),
        step: format_angle_input(DEFAULT_SWEEP_STEP_DEG),
    }
}

/// The hint under the form naming the tiers the combo leaves out, because their angles
/// follow a relation; empty when there are none.
#[must_use]
pub fn left_out_notice(design: &Design) -> String {
    let driven: Vec<String> = (0..design.tiers.len())
        .filter(|&tier| design.is_tier_driven(tier))
        .map(|tier| tier_display_name(design, tier))
        .collect();
    if driven.is_empty() {
        String::new()
    } else {
        format!(
            "Not listed, because their angles follow a relation: {}.",
            driven.join(", ")
        )
    }
}

/// Reads the form: the three fields, then the plan of the sweep, then the line that says
/// how many angles it tries and how long that takes.
///
/// Cheap (it never solves), so the dialog calls it on every keystroke. `workers` is the
/// number of threads a sweep runs on, for the time estimate.
#[must_use]
pub fn check(
    design: &Design,
    tier: usize,
    fields: &Fields,
    tilt_average: bool,
    workers: usize,
) -> Checked {
    if tier >= design.tiers.len() {
        return Checked::Refused(
            SweepError::NoSuchTier {
                tier,
                tier_count: design.tiers.len(),
            }
            .to_string(),
        );
    }
    let range = match parse_sweep_range(&fields.from, &fields.to, &fields.step) {
        Ok(range) => range,
        Err(error) => return Checked::Refused(error.to_string()),
    };
    plan_sweep(design, tier, range).map_or_else(
        |error| Checked::Refused(error.to_string()),
        |plan| {
            let seconds = estimate_seconds(
                plan.angles.len(),
                tilt_average,
                workers,
                SolveCostEstimate::of(design),
            );
            let summary = plan_summary(&plan, &format_duration_estimate(seconds));
            Checked::Ready { plan, summary }
        },
    )
}

/// The combo position of `tier` among the sweepable `tiers`, `None` when it is not offered.
///
/// Refine puts the combos back on the pair the shown results were run for, by tier id, and
/// refuses when a tier is gone.
#[must_use]
pub fn combo_index_of(tiers: &[usize], tier: usize) -> Option<usize> {
    tiers.iter().position(|&offered| offered == tier)
}

/// The two combo positions Refine sets for the pair `(tier_a, tier_b)` the shown cells were run
/// for; `None` when either tier is no longer offered (the results are then refused).
///
/// This is the decision the Two Tiers mode's Refine takes, so the seam test pins the wiring.
#[must_use]
pub fn refine_combos(tiers: &[usize], tier_a: usize, tier_b: usize) -> Option<(i32, i32)> {
    let across = i32::try_from(combo_index_of(tiers, tier_a)?).ok()?;
    let down = i32::try_from(combo_index_of(tiers, tier_b)?).ok()?;
    Some((across, down))
}
