//! The opens `overlay_states.rs` uses for the Optimize tab and the verdict popover.

use super::super::{
    common,
    overlay_states::{
        edit_tab, inspector, list_of, press_until, seen, shows, slider, text_mark, to_mark,
    },
};
use crate::support::{HarnessApp, app::pump, coverage, reach, waits::WORKER};
use pleochroma_cut::{
    OptimizeCandidateRow, OptimizeModel, VerdictModel, harness_routes::control::Control,
};
use slint::{ComponentHandle, Model};

/// The Optimize tab with the custom objective (the last preset: the three weight boxes and the
/// Yield and Tone sliders) and the angle ranges open. Rust builds the ranges table in
/// `ranges_toggled`, which the button calls after flipping `ranges_open`; the flag alone leaves
/// the table empty and the Min and Max fields absent.
///
/// # Errors
///
/// The inspector was not reached, or a Min field or the Yield Weight slider is not on screen.
pub fn optimize_ranges_custom(a: &HarnessApp) -> Result<(), String> {
    inspector(a, 2)?;
    let optimize = a.ui().global::<OptimizeModel>();
    let last = i32::try_from(optimize.get_preset_labels().row_count()).unwrap_or(0) - 1;
    if last >= 0 {
        optimize.set_preset_index(last);
        optimize.invoke_preset_changed(last);
    }
    optimize.set_ranges_open(true);
    optimize.invoke_ranges_toggled(true);
    pump(250);
    let lowest = Control::starting("Lowest Angle for Tier ").role(uiprobe::AccessibleRole::TextInput);
    seen(a, lowest)?;
    seen(a, slider("Yield Weight"))
}

/// The Optimize tab in the Advanced interface with "Keep the Design's Look (Angles Only)" ticked,
/// the first row of WHAT MAY CHANGE. The model flag is set the way the session start sets it.
pub fn optimize_look_kept(a: &HarnessApp) -> Result<(), String> {
    inspector(a, 2)?;
    let optimize = a.ui().global::<OptimizeModel>();
    if !optimize.get_keep_look() {
        press_until(
            a,
            Control::named("Keep the Design's Look (Angles Only)"),
            "the look is kept",
            || optimize.get_keep_look(),
        )?;
    }
    seen(a, Control::named("Keep the Design's Look (Angles Only)"))
}

/// One candidate row of a finished run, already formatted, with the look chip of `look_state`
/// (1 kept, 2 changed).
fn look_candidate_row(
    rank: &str,
    look_state: i32,
    look_label: &str,
    look_tooltip: &str,
) -> OptimizeCandidateRow {
    OptimizeCandidateRow {
        rank: rank.into(),
        score: "0.512".into(),
        windowing: "4.1".into(),
        brilliance: "81.2".into(),
        extinction: "9.0".into(),
        yield_loss: "21.0".into(),
        changed: "2 tiers".into(),
        look_state,
        look_label: look_label.into(),
        look_tooltip: look_tooltip.into(),
        ..OptimizeCandidateRow::default()
    }
}

/// The Optimize tab of a free run (the switch off) with a finished result list: a candidate that
/// keeps the look and one that changed it, whose chip says "Look changed" and whose tooltip lists
/// what moved. The rows are set through the model, as the list is filled by a long search on the
/// render thread; no run is behind them, so picking a row selects nothing.
pub fn optimize_look_changed_badge(a: &HarnessApp) -> Result<(), String> {
    inspector(a, 2)?;
    let optimize = a.ui().global::<OptimizeModel>();
    optimize.set_keep_look(false);
    optimize.set_baseline_row(look_candidate_row("Start", 0, "", ""));
    optimize.set_candidate_rows(list_of(vec![
        look_candidate_row(
            "1",
            1,
            "Look kept",
            "Every facet keeps its share within a fifth and the rows keep their order.",
        ),
        look_candidate_row(
            "2",
            2,
            "Look changed",
            "Girdle Mains: share +46 %\nRows reordered: Break and Main\nTable +9 points",
        ),
    ]));
    optimize.set_has_results(true);
    pump(300);
    seen(a, text_mark("Look changed"))
}

/// The verdict popover of a design with one index between two teeth: a reason with Show and with
/// a Fix.
///
/// # Errors
///
/// The design did not take the index, the verdict offers no Fix, or the popover did not open.
pub fn verdict_with_reasons(a: &HarnessApp) -> Result<(), String> {
    let fix = Control::starting("Snap to Teeth for Reason ");
    to_mark(a, fix, |a| {
        edit_tab(a);
        common::index_between_teeth(a.ui())?;
        common::settle_design(a.ui())?;
        let verdict = a.ui().global::<VerdictModel>();
        reach("the verdict offers a Fix", WORKER, || {
            verdict
                .get_reasons()
                .iter()
                .any(|reason| !reason.fix_label.is_empty())
        })?;
        press_until(
            a,
            Control::starting("Overall Verdict: "),
            "the verdict popover shows the Fix",
            || shows(a, fix),
        )?;
        coverage::record_site_id("EditorStatusStrip::verdict-badge-l628");
        pump(300);
        Ok(())
    })
}
