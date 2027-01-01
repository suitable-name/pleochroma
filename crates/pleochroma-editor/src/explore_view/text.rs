//! The words of Design Paths: sentences built from parts, never free text.
//!
//! Everything a user reads in the Paths view is a finished string made here: the weakness
//! sentences, the one sentence of a path, the result texts, the stage texts, the refusals of the
//! manual commands, the toasts of the view's actions and the fixed lines of the screens. The
//! texts are fixed templates; where a
//! template takes a number, the data's number is put in. US spelling ("color") throughout. A path
//! of several steps names its steps in its sentence, and the stage text of a deep run says which
//! step it is in.

mod path;
mod refusal;
mod result;
mod weakness;

pub use crate::words::{lower_first, upper_first};
#[cfg(test)]
pub(super) use path::factor_percent;
pub use path::{cost_phrase, effect_sentence, largest_cost, move_description, path_sentence};
pub(super) use path::{costs_by_size, whole_f64};
pub use refusal::{gate_failure_sentence, refusal_sentence};
pub use result::{
    TriedRowView, counter_text, gallery_summary, held_back_families, held_back_sentence,
    result_notice, scored_on_text, stage_text, tried_line, tried_rows,
};
pub(super) use weakness::fired;
pub use weakness::{
    default_region, weakness_is_reported_only, weakness_name, weakness_sentence, weakness_tooltip,
};

use pleochroma_cut_core::explore::{MoveFamily, MoveParams};

/// The suffix of a percentage.
const PERCENT: &str = " %";

/// The text of a path whose cost is below every free band.
pub const NOTHING_ELSE_TEXT: &str = "nothing else changes much";

/// The text of a path whose target did not fire and no figure improved.
pub const NO_GAIN_TEXT: &str = "the figures stay about the same";

/// The title of the first tile of the gallery.
pub const BASE_TILE_TITLE: &str = "Your design now";

/// The button before the first sensing.
pub const LOOK_BUTTON_TEXT: &str = "Look at This Design";

/// The line under that button.
pub const LOOK_NOTE_TEXT: &str = "Takes a few seconds. Rated under the grading tray.";

/// Why "Look at This Design" found nothing to show: "This design could not be looked at."
pub const NOT_LOOKED_AT: &str = "This design could not be looked at.";

/// Said when a path is applied or explored further on a design that changed since the run.
pub const STALE_TEXT: &str =
    "The design changed since this run. Undo the change, or run Explore Paths again.";

/// Said when a path is applied or explored further after the design's material changed.
pub const STALE_STONE_TEXT: &str =
    "The material of the design changed since this run. Run Explore Paths again.";

/// Said when a run is asked for again and its result is still kept.
pub const RUN_KEPT_TEXT: &str = "Same design, same options: these are the paths found before.";

/// The text of the bar over a previewed path: "Previewing: Culet facets".
#[must_use]
pub fn previewing_text(title: &str) -> String {
    format!("Previewing: {title}")
}

/// The text of the bar over a shown layer: "Showing: Viewer's Reflection".
#[must_use]
pub fn showing_layer_text(layer: super::RockLayer) -> String {
    format!("Showing: {}", layer.label())
}

/// Said when the editor state is borrowed by something else.
pub const BUSY_TEXT: &str = "The editor is busy. Try again in a moment.";

/// Said when the path or step an action names is no longer in the result.
pub const GONE_TEXT: &str = "That path or step is no longer in the result.";

/// Said when a preview cannot be drawn on the stone.
pub const PREVIEW_FAILED_TEXT: &str = "The preview could not be started.";

/// Said when a path is kept as a trial.
pub const KEPT_AS_TRIAL_TEXT: &str = "Kept as a trial.";

/// The sentence after a path is applied: "Applied \"{title}\"."
#[must_use]
pub fn applied_text(title: &str) -> String {
    format!("Applied \"{title}\".")
}

/// Why "Explore Paths" may not be pressed without a design that solves.
pub const OPEN_A_DESIGN_TEXT: &str = "Open a design that solves first.";

/// The sentence for a design that refuses a path; `error` says why.
#[must_use]
pub fn refused_text(error: &str) -> String {
    format!("The design cannot take this path. {error}")
}

/// The weakness list when no detector fired.
pub const NO_WEAKNESS_TEXT: &str =
    "No weakness found. Explore anyway to see what else this design could be.";

/// The link on the weakness rows that have a layer of Optical Diagnostics.
pub const SHOW_LAYER_TEXT: &str = "Show in Path-Traced";

/// The line the inspector shows while an inline gallery carries the run line.
pub const INSPECTOR_RUNNING_TEXT: &str = "Exploring. Progress and Cancel are above the cards.";

/// The pinned footer's first line.
pub const PICTURES_FOOTER_TEXT: &str =
    "Pictures use your current light. Figures are rated under the grading tray.";

/// The footer's button when the viewport's light changed since the run started.
pub const REFRESH_PICTURES_TEXT: &str = "Refresh Pictures";

/// The footer's left text when a render server scored the run (Advanced).
pub const SCORED_ON_SERVER_TEXT: &str = "Scored on Render Server";

/// The sentence above the bar after the render server was given up and the run was scored again
/// here.
pub const SERVER_FALLBACK_TEXT: &str =
    "Render Server could not score the paths. Scored on this computer.";

/// The tag of a picture that this computer is still tracing.
pub const PICTURE_TRACING_TAG: &str = "Tracing...";

/// The tag of a picture that could not be made: the stand-in stays and the tile says so.
pub const PICTURE_FAILED_TAG: &str = "Picture unavailable";

/// The label on the rocked picture while it shows the base design instead.
pub const HOVER_LABEL_TEXT: &str = "Your design, rocked 10\u{b0}";

/// The mark of a result that was cancelled.
pub const STOPPED_EARLY_TEXT: &str = "Stopped early";

/// The link after the held-back sentence.
pub const EXPLORE_WITHOUT_MEET_POINTS_TEXT: &str = "Explore Again Without Meet Points";

/// The tag of the one control that is admitted when nothing else is positive.
pub const ANGLES_ONLY_TEXT: &str = "Angles only";

/// The muted line of the rocked group of the detail page.
pub const ROCKED_NOTE: &str = "Pattern rows are rated table up and rocked under the grading tray.";

/// The line under the rated tilt group of the detail page.
pub const RATED_TILT_LINE: &str = "What this run rated the paths on.";

/// The same line when the display range is the run's range and the second group is not shown.
pub const RATED_TILT_LINE_SAME: &str =
    "What this run rated the paths on. Your Tilt Average Range is the same.";

/// The line under the displayed tilt group of the detail page.
pub const TILT_AVERAGE_LINE: &str =
    "Your Tilt Average Range in Preferences. Not used to rate the paths.";

/// The sentence of an empty result.
pub const NO_PATH_TEXT: &str = "No path found.";

/// The sentence of a stopped run that tried no designs.
pub const STOPPED_BEFORE_DESIGNS_TEXT: &str =
    "No path found. The run was stopped before any design was tried.";

/// The sentence of a run in which no move type could make a design.
pub const NO_DESIGNS_TEXT: &str =
    "No path found. No move type could make a design from this one with these options.";

/// The sentence of a stopped run that tried designs but found no path.
pub const NO_PATH_STOPPED_TEXT: &str = "No path found before the run was stopped.";

/// A result with fewer paths than this carries a short-result sentence.
pub const SHORT_RESULT_LIMIT: usize = 3;

/// The caption of the figure a run rated on: "Rated tilt, to ±30°".
#[must_use]
pub fn rated_tilt_caption(range_deg: u16) -> String {
    format!("Rated tilt, to \u{b1}{range_deg}\u{b0}")
}

/// The caption of the displayed tilt average: "Tilt average to ±90°".
#[must_use]
pub fn tilt_average_caption(range_deg: u16) -> String {
    format!("Tilt average to \u{b1}{range_deg}\u{b0}")
}

/// Why a control is disabled while `busy` is running: "Disabled while {busy} is running."
#[must_use]
pub fn disabled_while(busy: &str) -> String {
    format!("Disabled while {busy} is running.")
}

/// A count as a word up to twelve ("five", "ten"), else as digits.
#[must_use]
pub fn number_word(count: usize) -> String {
    const WORDS: [&str; 13] = [
        "no", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten",
        "eleven", "twelve",
    ];
    WORDS
        .get(count)
        .map_or_else(|| count.to_string(), |word| (*word).to_owned())
}

/// A value rounded to a whole number as text; a value that rounds to zero has no sign.
fn whole(value: f32) -> String {
    whole_f64(f64::from(value))
}

/// The short title of a move family: "Culet facets". The title of a card and of a stage text.
#[must_use]
pub const fn family_title(family: MoveFamily) -> &'static str {
    match family {
        MoveFamily::Culet => "Culet facets",
        MoveFamily::Split => "Split tier",
        MoveFamily::Table => "Table size",
        MoveFamily::Star => "Star tier",
        MoveFamily::Crown => "Crown angles",
        MoveFamily::Pavilion => "Pavilion angles",
        MoveFamily::BreakFacets => "Break facets",
        MoveFamily::Girdle => "Girdle facets",
        MoveFamily::Merge => "Merged tiers",
        MoveFamily::Remove => "Removed tier",
        MoveFamily::Pair => "Tier pair",
        MoveFamily::Turn => "Index turn",
    }
}

/// A count with its noun: "1 path", "8 paths". Only a count of exactly one is singular.
pub(super) fn counted(count: usize, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

/// A count given as a number with its noun: "1 more facet", "8 more facets". The count is
/// printed as a whole number and is singular when it rounds to one.
pub(super) fn counted_f64(count: f64, one: &str, many: &str) -> String {
    let rounded = count.abs().round();
    let noun = if rounded == 1.0 { one } else { many };
    format!("{} {noun}", whole_f64(rounded))
}

/// Whether a factor on tan(angle) is within the rounding of 0 %: its percent change is below 0.5
/// in size. Such a change reads as no change of that kind.
fn factor_percent_is_zero(factor: f64) -> bool {
    ((factor - 1.0) * 100.0).round() == 0.0
}

/// What a move did, as a lower-case phrase for a chain: "smaller table", "culet facets".
///
/// A table change that rounds to zero percent reads "table size"; a crown or pavilion factor
/// whose percent change rounds to zero reads "crown angles" or "pavilion angles".
#[must_use]
pub fn move_phrase(params: &MoveParams) -> String {
    match (params.family, params.amount) {
        (MoveFamily::Table, Some(change)) if change.round() == 0.0 => "table size".to_owned(),
        (MoveFamily::Table, Some(change)) if change < 0.0 => "smaller table".to_owned(),
        (MoveFamily::Table, Some(_)) => "larger table".to_owned(),
        (MoveFamily::Crown, Some(factor)) if factor_percent_is_zero(factor) => {
            "crown angles".to_owned()
        }
        (MoveFamily::Crown, Some(factor)) if factor > 1.0 => "higher crown".to_owned(),
        (MoveFamily::Crown, Some(_)) => "lower crown".to_owned(),
        (MoveFamily::Pavilion, Some(factor)) if factor_percent_is_zero(factor) => {
            "pavilion angles".to_owned()
        }
        (MoveFamily::Pavilion, Some(factor)) if factor > 1.0 => "deeper pavilion".to_owned(),
        (MoveFamily::Pavilion, Some(_)) => "shallower pavilion".to_owned(),
        (family, _) => lower_first(family_title(family)),
    }
}

/// Said when a run ended without an answer of its own.
pub const RUN_FAILED_TEXT: &str = "The run stopped unexpectedly. Try again.";

/// The title of a card: the family's title, or the chain of a second-level path
/// ("Culet facets, then smaller table").
#[must_use]
pub fn path_title(chain: &[MoveParams], family: MoveFamily) -> String {
    if chain.len() > 1 {
        let phrases: Vec<String> = chain.iter().map(move_phrase).collect();
        upper_first(&phrases.join(", then "))
    } else {
        family_title(family).to_owned()
    }
}
