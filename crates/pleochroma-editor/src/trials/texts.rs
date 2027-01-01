//! The Trials view's wording: the toasts, labels and refusals of its actions, word for word.

/// The toast when the editor state is in use.
pub const EDITOR_BUSY_TEXT: &str = "The editor is busy. Try again in a moment.";

/// The toast when no design is open.
pub const NO_DESIGN_TEXT: &str = "Open or create a design first.";

/// The toast when no trial is selected.
pub const NO_SELECTION_TEXT: &str = "Click a trial first.";

/// The longest note a trial takes, in characters. The note field shows it.
pub const NOTE_LIMIT: usize = 200;

/// The toast when the selected trial is already the current design.
pub const CURRENT_TRIAL_TEXT: &str = "This trial is the current design.";

/// The toast when a measured pattern belongs to a design that does not close into a stone.
pub const NO_STONE_PATTERN_TEXT: &str =
    "This design does not close into a stone, so it has no pattern to measure.";

/// The refusal when a pattern measurement is already under way.
pub const PATTERN_BUSY_TEXT: &str = "A pattern is being measured. Try again when it is done.";

/// The refusal when every trial is already scored.
pub const ALL_SCORED_TEXT: &str = "Every trial is scored already.";

/// The trials a re-score could not score, without a full stop (a reason follows):
/// `Trials 3, 5 and 7 could not be scored`. Empty for no number.
#[must_use]
pub fn unscored_text(numbers: &[u32]) -> String {
    let Some((last, head)) = numbers.split_last() else {
        return String::new();
    };
    if head.is_empty() {
        return format!("Trial {last} could not be scored");
    }
    let head: Vec<String> = head.iter().map(u32::to_string).collect();
    format!("Trials {} and {last} could not be scored", head.join(", "))
}

/// The toast when the picked trial's design cannot be drawn on the stone, with the reason:
/// `Trial 3 cannot be shown. ...`.
#[must_use]
pub fn preview_failed_text(number: u32, reason: &str) -> String {
    format!("Trial {number} cannot be shown. {reason}")
}

/// The card of the picked trial while the stone shows it.
pub const PREVIEW_SHOWN_TEXT: &str = "shown on the stone";

/// The card while the trial's design is being solved for the stone.
pub const PREVIEW_SOLVING_TEXT: &str = "being solved";

/// The card while a traced view is on screen: that view shows the open design.
pub const PREVIEW_OTHER_VIEW_TEXT: &str = "shown in the Solid view and the Diagram";

/// The hint of the picked row while the stone shows its trial.
pub const PICKED_SHOWN_HINT: &str =
    "Selected. The stone shows this trial. Click it again to put the design back.";

/// The hint of the picked row while the stone shows something else.
pub const PICKED_HINT: &str = "Selected. Click it again to clear the selection.";

/// The side label of the design now in the Compare view beside a trial.
pub const CURRENT_DESIGN_LABEL: &str = "Current design";

/// The toast for a trial kept by hand: `Kept as Trial 3.`.
#[must_use]
pub fn kept_text(number: u32) -> String {
    format!("Kept as Trial {number}.")
}

/// The undo label of a restore: `Restore Trial 3`.
#[must_use]
pub fn restore_label(number: u32) -> String {
    format!("Restore Trial {number}")
}

/// The toast after a restore: `Restored Trial 3. Undo takes it back in one step.`.
#[must_use]
pub fn restored_text(number: u32) -> String {
    format!("Restored Trial {number}. Undo takes it back in one step.")
}

/// The refusal when a design cannot take a trial, with the reason `error`.
#[must_use]
pub fn cannot_take_text(error: &str) -> String {
    format!("The design cannot take this trial. {error}")
}

/// The name a trial goes by as a Baseline, a variant or a Compare side: `Trial 3`.
#[must_use]
pub fn trial_side_label(number: u32) -> String {
    format!("Trial {number}")
}

/// The selected trial's heading: `Trial 3: P1 40.75 → 41.25`.
#[must_use]
pub fn selected_label(number: u32, label: &str) -> String {
    format!("Trial {number}: {label}")
}

/// The answer when a note is typed for a trial that is not in the list any more.
pub const TRIAL_GONE_TEXT: &str = "The trial is not in the list any more.";

/// The note as a trial keeps it (trimmed).
///
/// # Errors
/// The sentence for the cutter when the trimmed text has more than [`NOTE_LIMIT`] characters.
pub fn checked_note(text: &str) -> Result<String, String> {
    let note = text.trim();
    let count = note.chars().count();
    if count > NOTE_LIMIT {
        return Err(format!(
            "Use a shorter note: a trial note holds {NOTE_LIMIT} characters, this one has {count}."
        ));
    }
    Ok(note.to_owned())
}

/// The line under the list: how to read its chips.
pub const LEGEND_TEXT: &str = "Click a trial to see it on the stone. Chips show the change since the Baseline: green is better, red is worse, gray is about the same; the arrow says up or down. The best figure of each column has an outline.";

/// Heading of the changes of a trial that is read against the Baseline.
pub const VS_BASELINE: &str = "VS BASELINE";

/// Heading of the changes of a trial of a Design Paths run: read against the design it started from.
pub const VS_START: &str = "VS START";
