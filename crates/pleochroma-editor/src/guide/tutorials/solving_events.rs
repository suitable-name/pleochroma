//! The UI events the solving, checking, optimizing and comparing tutorials wait for.
//!
//! Most of what these lessons check can be read from the design (a tier moved, the material
//! changed, a retarget or a sweep applied) or from the solve verdict. The rest happens only on
//! screen: the Solve button was pressed, the auto-solve list was changed, the verdict list was
//! opened, a Deep Solve ran, a result list appeared, a Baseline was set, a comparison opened.
//! The desktop reports each of those once, by name, through `GuideModel.event` (a Slint call or
//! `gui::tutorial_events::raise`), at the place the action succeeds; a step then waits for the
//! name with `Goal::Event`.
//!
//! Every name here is listed in [`ALL`], which `catalog::EVENTS` includes, so a step that waits
//! for a name nobody reports fails the registry test. The place that reports each one is named
//! in its doc line, and the desktop's `tests/rules/guide_hooks.rs` checks that every name
//! has a call site.

/// The Solve button was pressed (or F5): the solve ran, or a background solve was started.
///
/// Reported by `callbacks/tier_actions/lifecycle.rs` after the refresh, so the verdict and the
/// solve state a step reads are already current for a small design.
pub const SOLVE_REQUESTED: &str = "solve_requested";

/// The auto-solve list was set to Off (`editor_command_bar.slint`).
pub const AUTO_SOLVE_OFF: &str = "auto_solve_off";

/// The auto-solve list was set to a time: 150 ms, 300 ms, 1 s or 3 s
/// (`editor_command_bar.slint`).
pub const AUTO_SOLVE_ON: &str = "auto_solve_on";

/// The overall verdict badge was opened: its list of reasons is on screen
/// (`verdict_badge.slint`).
pub const VERDICT_OPENED: &str = "verdict_opened";

/// A Deep Solve run started (`callbacks/solve_actions/deep_solve_run.rs`).
pub const DEEP_SOLVE_STARTED: &str = "deep_solve_started";

/// A Deep Solve run completed and its verdict is on screen. A cancelled or failed run raises
/// nothing (`callbacks/solve_actions/deep_solve_run.rs`).
pub const DEEP_SOLVE_FINISHED: &str = "deep_solve_finished";

/// An entry of the Optimize tab's Objective list was chosen (`optimize_panel/mod.rs`).
pub const OPTIMIZE_PRESET_CHOSEN: &str = "optimize_preset_chosen";

/// The Optimize tab's angle ranges were opened (`optimize_panel/mod.rs`).
pub const OPTIMIZE_RANGES_OPENED: &str = "optimize_ranges_opened";

/// An Optimize run finished with a change the cutter can apply.
///
/// Not raised for a stale result or one that changes no tier: the lesson's next steps read and
/// apply a result, so they are only reached with one to apply. Raised by the desktop in
/// `callbacks/solve_actions/optimize_outcome.rs` and by the browser in `optimize::show_outcome`.
pub const OPTIMIZE_FINISHED: &str = "optimize_finished";

/// The event a finished run of the current design reports: [`OPTIMIZE_FINISHED`] only when it
/// leaves a change to apply.
#[must_use]
pub const fn optimize_run_event(can_apply: bool) -> Option<&'static str> {
    if can_apply {
        Some(OPTIMIZE_FINISHED)
    } else {
        None
    }
}

/// A "Look at This Design" sensing of the Paths mode landed and its result is shown: the weakness
/// rows, or the line that says none was found. Not raised for a stale result.
///
/// Reported by the desktop's Paths lane (`gui/editor/explore`) at the place the result is shown.
pub const PATHS_SENSED: &str = "paths_sensed";

/// A Design Paths run ended and its cards are shown, whether it found paths, found none or was
/// stopped with some. Not raised for a stale result.
///
/// Reported by the desktop's Paths lane (`gui/editor/explore`) at the place the result is shown.
pub const PATHS_FINISHED: &str = "paths_finished";

/// A path's preview is on the stone: its Preview button was pressed and the viewport now shows the
/// path's design.
///
/// Reported by the desktop's Paths lane (`gui/editor/explore`) once the preview is on.
pub const PATHS_PREVIEWED: &str = "paths_previewed";

/// A path was applied to the design, with Apply on its card, on the preview bar or on the detail
/// page.
///
/// Reported by the desktop's Paths lane (`gui/editor/explore`) after the edit went in.
pub const PATHS_APPLIED: &str = "paths_applied";

/// A row of the Optimize tab's candidate list was clicked (`optimize_panel/mod.rs`).
pub const OPTIMIZE_CANDIDATE_PICKED: &str = "optimize_candidate_picked";

/// A variant was saved (`variants/actions.rs`).
pub const VARIANT_SAVED: &str = "variant_saved";

/// Two designs were compared from the Variants view, as pictures or as text
/// (`variants/actions.rs`).
pub const VARIANTS_COMPARED: &str = "variants_compared";

/// A Baseline was set: the design as it is now became the Baseline.
///
/// Raised by Set as Baseline in the command bar's Baseline menu, Set as Baseline in the figures
/// strip, or Set as Baseline on a trial. The name keeps its "snapshot" spelling
/// (`gui/editor/baseline/mod.rs`).
pub const SNAPSHOT_TAKEN: &str = "snapshot_taken";

/// The Compare to Baseline table opened (Compare... in the command bar's Baseline menu;
/// `callbacks/retarget_actions/snapshot.rs`).
pub const COMPARE_OPENED: &str = "compare_opened";

/// The visual compare window opened, from the Baseline table, the Retarget dialog, the Optimize
/// tab or the Variants view (`compare/wiring.rs`).
pub const COMPARE_WINDOW_OPENED: &str = "compare_window_opened";

/// The Edit as Text dialog showed a line-by-line comparison of its text with the saved file or
/// the Baseline (`raw_text/mod.rs`).
pub const RAW_TEXT_DIFF_SHOWN: &str = "raw_text_diff_shown";

/// A Two Tiers angle sweep finished and its heat map is on screen.
///
/// Reported by the desktop's sweep dialog (`gui/editor/sweep/control2d.rs`) and the browser's
/// (`apps/pleochroma-web/src/editor/sweep/two_tier.rs`).
pub const TWO_TIER_SWEEP_RUN: &str = "two_tier_sweep_run";

/// The pair of angles picked on the heat map was made the angles of the two tiers, with Use
/// These Angles.
///
/// Reported by the desktop's sweep dialog (`gui/editor/sweep/control2d.rs`) and the browser's
/// (`apps/pleochroma-web/src/editor/sweep/two_tier.rs`).
pub const TWO_TIER_APPLIED: &str = "two_tier_applied";

/// The design was kept as a trial with Keep as Trial, or with Ctrl+Shift+K
/// (`gui/editor/trials/actions.rs`).
pub const TRIAL_KEPT: &str = "trial_kept";

/// A trial's design was restored with Restore (`gui/editor/trials/actions.rs`).
pub const TRIAL_RESTORED: &str = "trial_restored";

/// A tier's angle was nudged in the Tune view (`gui/editor/tune_panel/actions.rs`).
pub const TUNE_NUDGED: &str = "tune_nudged";

/// A tier was accepted in the Tune view (`gui/editor/tune_panel/actions.rs`).
pub const TUNE_ACCEPTED: &str = "tune_accepted";

/// Every event above, for `catalog::EVENTS` and for the tests of this area.
pub const ALL: &[&str] = &[
    SOLVE_REQUESTED,
    AUTO_SOLVE_OFF,
    AUTO_SOLVE_ON,
    VERDICT_OPENED,
    DEEP_SOLVE_STARTED,
    DEEP_SOLVE_FINISHED,
    OPTIMIZE_PRESET_CHOSEN,
    OPTIMIZE_RANGES_OPENED,
    OPTIMIZE_FINISHED,
    PATHS_SENSED,
    PATHS_FINISHED,
    PATHS_PREVIEWED,
    PATHS_APPLIED,
    OPTIMIZE_CANDIDATE_PICKED,
    VARIANT_SAVED,
    VARIANTS_COMPARED,
    SNAPSHOT_TAKEN,
    COMPARE_OPENED,
    COMPARE_WINDOW_OPENED,
    RAW_TEXT_DIFF_SHOWN,
    TWO_TIER_SWEEP_RUN,
    TWO_TIER_APPLIED,
    TRIAL_KEPT,
    TRIAL_RESTORED,
    TUNE_NUDGED,
    TUNE_ACCEPTED,
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_name_is_listed_once_and_is_lower_case_words() {
        for (index, name) in ALL.iter().enumerate() {
            assert!(!ALL[..index].contains(name), "{name} is listed twice");
            assert!(
                name.chars().all(|c| c.is_ascii_lowercase() || c == '_'),
                "{name} is not lower_snake_case"
            );
        }
    }
}
