//! The Tune view's timer values and the sentences it shows: the status lines, the action texts
//! and the toast messages.

use super::present::format_angle;

/// How often a front end's timer looks at the editor, the Tune view and the running small
/// sweep, milliseconds.
pub const TICK_MS: u64 = 250;

/// How long the design must stay still before a stale small sweep is drawn again,
/// milliseconds.
pub const SETTLE_MS: u64 = 500;

/// The heading of the Pair With combo.
pub const PAIR_HEADING: &str = "Pair With...";

/// The status line when no design is open.
pub const OPEN_DESIGN: &str = "Open a design to tune it.";

/// The status line when no tier of the design has an angle that can be tuned.
pub const NO_TUNABLE_TIER: &str = "No tier of this design has an angle that can be tuned.";

/// What an edit says when the editor is busy with another call.
pub const EDITOR_BUSY: &str = "The editor is busy. Try again in a moment.";

/// What an action says when the tier it was meant for cannot be tuned any more.
pub const TIER_GONE: &str =
    "This tier cannot be tuned any more: it was removed, or its angle follows a relation now.";

/// What a chart click, Jump to Best and Revert say when the chart is not the one for the design
/// now.
pub const CHART_NOT_READY: &str =
    "The chart is out of date or still being drawn. Wait for it, then try again.";

/// What an angle edit says when the angle already is what the box holds.
pub const NO_CHANGE: &str = "No change.";

/// What Accept says when the tier's trial could not be recorded, so nothing was accepted.
pub const ACCEPT_NOT_RECORDED: &str =
    "The tier was not accepted: its trial could not be recorded. Try again.";

/// What Revert This Tier says when there is no Baseline.
pub const NO_BASELINE: &str = "There is no Baseline to go back to.";

/// What Revert This Tier says when the Baseline has no tier at that position.
pub const NO_BASELINE_TIER: &str = "The Baseline has no such tier.";

/// What Revert This Tier says when the tier already has the Baseline's angle.
pub const TIER_AT_BASELINE: &str = "The tier already has the Baseline's angle.";

/// What Jump to Best says when the tier already sits at the best angle of the chart.
pub const TIER_AT_BEST: &str = "The tier is at the best angle of this chart.";

/// Why Jump to Best cannot be pressed when no row of the sweep gives a stone; the chart shows
/// the same sentence.
pub const NO_ANGLE_GIVES_STONE: &str = "No angle in this range gives a stone.";

/// What a chart click says when the angle under the pointer gives no stone.
pub const NO_STONE: &str = "That angle does not give a stone.";

/// The sentence after Jump to Best or a chart click set an angle: "Pavilion Main is now 40.75°.
/// Undo (Ctrl+Z) puts it back."
#[must_use]
pub fn now_text(name: &str, angle_deg: f64) -> String {
    format!(
        "{name} is now {}. Undo (Ctrl+Z) puts it back.",
        format_angle(angle_deg)
    )
}

/// The sentence after Revert This Tier put the tier back to the Baseline's angle: "Pavilion
/// Main is back to 40.00°. Undo (Ctrl+Z) puts it forward again."
#[must_use]
pub fn back_text(name: &str, angle_deg: f64) -> String {
    format!(
        "{name} is back to {}. Undo (Ctrl+Z) puts it forward again.",
        format_angle(angle_deg)
    )
}

/// The sentence after Accept kept the design as a trial: "Pavilion Main accepted and kept as a
/// trial."
#[must_use]
pub fn accepted_text(name: &str) -> String {
    format!("{name} accepted and kept as a trial.")
}
