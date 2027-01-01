//! The texts one page of cutting mode shows, and the progress line under it.
//!
//! Plain strings and flags, so the desktop maps them straight onto its Slint rows and the
//! wording is pinned by tests rather than by eye.

use super::{
    CuttingStep,
    fingerprint::{fixed, fixed_signed},
    progress::{Progress, StepCounts, StepState, next_position, previous_position},
};

/// One index chip: the position and whether it is ticked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChipFace {
    /// The position as the printed sheet writes it on this gear.
    pub text: String,
    /// Whether it is ticked, or the whole step is done.
    pub ticked: bool,
}

/// Everything one page shows about its step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepPage {
    /// `Step 3 of 12`.
    pub heading: String,
    /// The page heading: the tier's code (`P1`, `T`), as the cutting sheet's label column
    /// shows it. The tier's own name is at the front of [`Self::meet`].
    pub tier_name: String,
    /// `Crown`, `Pavilion` or `Girdle`.
    pub side: String,
    /// The angle, huge on the page: `42.50°`, unsigned and never `-0.00°`.
    pub angle: String,
    /// The schedule's index cell. With no positions it reads `Table` for the table or `-` otherwise.
    pub index_cell: String,
    /// The index chips. Empty when the step needs no wheel setting.
    pub chips: Vec<ChipFace>,
    /// The instruction: the tier's name, then what it meets (`Crown Main: Meet P1, P2`).
    pub meet: String,
    /// The cutting depth, `2.81 mm`; empty without a girdle width and for a concave tier.
    pub depth: String,
    /// The mast reading, `0.6700`; empty for a concave tier.
    pub mast: String,
    /// `+1.50°`, with no sign when the offset rounds to zero (`0.00°`); empty without one.
    pub cheater: String,
    /// The cutter's note; empty without one.
    pub notes: String,
    /// A concave tier's tool line; empty for a flat tier.
    pub tool: String,
    /// Whether the step is done, not done or changed since it was marked.
    pub state: StepState,
    /// `Done`, `Changed since you marked it`, or empty.
    pub state_text: String,
    /// Whether a step comes before this one.
    pub has_previous: bool,
    /// Whether a step comes after this one.
    pub has_next: bool,
}

impl StepPage {
    /// The page of the step at `position` among `steps`, or `None` past the end.
    #[must_use]
    pub fn new(steps: &[CuttingStep], position: usize, progress: &Progress) -> Option<Self> {
        let step = steps.get(position)?;
        let state = progress.state(step);
        Some(Self {
            heading: format!("Step {} of {}", step.number, steps.len()),
            tier_name: step.code.clone(),
            side: step.side.label().to_owned(),
            angle: angle_text(step),
            index_cell: index_cell(step),
            chips: step
                .indices
                .iter()
                .enumerate()
                .map(|(chip, index)| ChipFace {
                    text: index.text.clone(),
                    ticked: progress.chip_ticked(step, chip),
                })
                .collect(),
            meet: step.meet.clone(),
            depth: depth_text(step),
            mast: mast_text(step),
            cheater: step
                .cheater_offset_deg
                .map_or_else(String::new, |deg| format!("{}°", fixed_signed(deg, 2))),
            notes: step.notes.clone(),
            tool: step.tool_line.clone().unwrap_or_default(),
            state,
            state_text: state_text(state).to_owned(),
            has_previous: previous_position(position).is_some(),
            has_next: next_position(position, steps.len()).is_some(),
        })
    }
}

/// The angle of `step` as the page shows it: `42.50°`, unsigned and never `-0.00°`.
#[must_use]
pub fn angle_text(step: &CuttingStep) -> String {
    format!("{}°", fixed(step.angle_deg, 2))
}

/// The index cell of `step` in the schedule. With no positions it reads `Table` for the table
/// or `-` otherwise.
#[must_use]
pub fn index_cell(step: &CuttingStep) -> String {
    match step.indices.as_slice() {
        [] if step.code == "T" => "Table".to_owned(),
        [] => "-".to_owned(),
        indices => indices
            .iter()
            .map(|index| index.text.as_str())
            .collect::<Vec<_>>()
            .join(", "),
    }
}

/// The depth of a flat step in millimetres; empty without a girdle width. Every figure goes
/// through [`fixed`], so one that rounds to zero prints `0.00` without a sign. Empty for a
/// concave step, whose cut is bounded by its tool.
fn depth_text(step: &CuttingStep) -> String {
    step.mast
        .and(step.depth_mm)
        .map_or_else(String::new, |mm| format!("{} mm", fixed(mm, 2)))
}

/// The mast reading of a flat step; empty for a concave step.
fn mast_text(step: &CuttingStep) -> String {
    step.mast
        .map_or_else(String::new, |mast| fixed(mast, 4))
}

/// The badge text of a step state.
#[must_use]
pub const fn state_text(state: StepState) -> &'static str {
    match state {
        StepState::NotDone => "",
        StepState::Done => "Done",
        StepState::Changed => "Changed since you marked it",
    }
}

/// The progress line: `4 of 12 steps done`, with the number of steps that changed since they
/// were marked when there are any.
#[must_use]
pub fn progress_line(steps: &[CuttingStep], progress: &Progress) -> String {
    progress_line_of(progress.counts(steps), steps.len())
}

/// How many of `total` steps are done: `4 of 12 steps done`.
#[must_use]
pub fn done_line(counts: StepCounts, total: usize) -> String {
    let noun = if total == 1 { "step" } else { "steps" };
    format!("{} of {total} {noun} done", counts.done)
}

/// How many marked steps have changed since they were marked, as a sentence; empty for none.
#[must_use]
pub fn changed_line(counts: StepCounts) -> String {
    match counts.changed {
        0 => String::new(),
        1 => "1 step changed since you marked it".to_owned(),
        many => format!("{many} steps changed since you marked them"),
    }
}

/// [`progress_line`] from the counts of `total` steps.
#[must_use]
pub fn progress_line_of(counts: StepCounts, total: usize) -> String {
    let done = done_line(counts, total);
    let changed = changed_line(counts);
    if changed.is_empty() {
        done
    } else {
        format!("{done}  ·  {changed}")
    }
}

/// How much of the progress bar is full, from 0 to 1.
#[must_use]
pub fn progress_fraction(steps: &[CuttingStep], progress: &Progress) -> f32 {
    if steps.is_empty() {
        return 0.0;
    }
    progress.done_count(steps) as f32 / steps.len() as f32
}

/// The caption under the picture of the stone after a step.
#[must_use]
pub fn stone_caption(step: &CuttingStep, step_count: usize) -> String {
    format!(
        "The stone after step {} of {step_count}, {} highlighted",
        step.number, step.code
    )
}

/// The caption under the index wheel.
#[must_use]
pub fn wheel_caption(gear_teeth: u32, step: &CuttingStep) -> String {
    marked_caption(gear_teeth, step.indices.len())
}

/// The caption of a wheel with `count` indices marked.
#[must_use]
pub fn marked_caption(gear_teeth: u32, count: usize) -> String {
    if count == 0 {
        return format!("{gear_teeth}-tooth index wheel, no index for this step");
    }
    let noun = if count == 1 { "index" } else { "indices" };
    format!("{gear_teeth}-tooth index wheel, {count} {noun} marked")
}
