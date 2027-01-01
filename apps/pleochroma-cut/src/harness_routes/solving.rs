//! Solving: solve, auto-solve, Deep Solve, Optimize, paths, sweep, tune, trials, verdict,
//! compare, raw text, variants and the tier edits of those lessons that no recipe can do.
//!
//! A step waiting for several things has a route for each part; each route does nothing that is
//! already done, so the parts can run in any order the goal lists them.

pub mod history;
pub mod retarget;
pub mod solve;
pub mod tuning;

mod imported;
mod optimize;
pub mod paths;
pub mod raw_text;

use super::{
    control::Control,
    operator::Operator,
    scroll,
    table::{Route, event, goal},
};
use crate::{EditorModel, MainWindow, ViewportModel};
use pleochroma_editor::guide::solving_events::{
    AUTO_SOLVE_OFF, AUTO_SOLVE_ON, COMPARE_OPENED, COMPARE_WINDOW_OPENED, DEEP_SOLVE_FINISHED,
    DEEP_SOLVE_STARTED, OPTIMIZE_CANDIDATE_PICKED, OPTIMIZE_FINISHED, OPTIMIZE_PRESET_CHOSEN,
    OPTIMIZE_RANGES_OPENED, PATHS_APPLIED, PATHS_FINISHED, PATHS_PREVIEWED, PATHS_SENSED,
    RAW_TEXT_DIFF_SHOWN, SNAPSHOT_TAKEN, TRIAL_KEPT, TRIAL_RESTORED, TUNE_ACCEPTED, TUNE_NUDGED,
    TWO_TIER_APPLIED, TWO_TIER_SWEEP_RUN, VARIANT_SAVED, VARIANTS_COMPARED, VERDICT_OPENED,
};
use slint::{ComponentHandle, Model};
use uiprobe::AccessibleRole;

/// The step that moves the pavilion main by hand.
const NUDGE_PAVILION: &[(&str, &str)] = &[("optimizing-tune-by-hand", "Nudge the pavilion")];
/// The step that moves the crown main by hand.
const NUDGE_CROWN: &[(&str, &str)] = &[("optimizing-tune-by-hand", "Go on to the crown")];
/// The step of the Retarget Shift lesson.
const SHIFT: &[(&str, &str)] = &[("optimizing-retarget-shift", "Retarget to quartz")];
/// The step of the Retarget Optimize lesson.
const OPTIMIZE: &[(&str, &str)] = &[("optimizing-retarget-optimize", "Search and apply")];

/// The routes of this group.
pub const ROUTES: &[Route] = &[
    event(AUTO_SOLVE_OFF, solve::auto_solve_off),
    event(AUTO_SOLVE_ON, solve::auto_solve_on),
    event(VERDICT_OPENED, solve::verdict_opened),
    event(DEEP_SOLVE_STARTED, solve::deep_solve_started),
    event(DEEP_SOLVE_FINISHED, solve::deep_solve_finished),
    event(OPTIMIZE_PRESET_CHOSEN, optimize::choose_objective),
    event(OPTIMIZE_RANGES_OPENED, optimize::open_ranges),
    event(OPTIMIZE_FINISHED, optimize::run_search),
    event(OPTIMIZE_CANDIDATE_PICKED, optimize::pick_candidate),
    event(PATHS_SENSED, paths::sense),
    event(PATHS_FINISHED, paths::explore),
    event(PATHS_PREVIEWED, paths::preview),
    event(PATHS_APPLIED, paths::apply),
    event(VARIANT_SAVED, history::save_variant_step),
    event(VARIANTS_COMPARED, history::compare_variants),
    event(SNAPSHOT_TAKEN, history::set_trial_baseline)
        .for_steps(&[("solving-trials", "Make a trial the Baseline")]),
    event(COMPARE_OPENED, history::compare_table),
    event(COMPARE_WINDOW_OPENED, history::compare_window),
    event(RAW_TEXT_DIFF_SHOWN, raw_text::show_diff),
    event(TWO_TIER_SWEEP_RUN, tuning::run_two_tier_sweep),
    event(TWO_TIER_APPLIED, tuning::use_two_tier_pair),
    event(TRIAL_KEPT, tuning::keep_trial),
    event(TRIAL_RESTORED, tuning::restore_first_trial),
    event(TUNE_NUDGED, tuning::nudge_pavilion).for_steps(NUDGE_PAVILION),
    event(TUNE_NUDGED, tuning::nudge_crown).for_steps(NUDGE_CROWN),
    event(TUNE_ACCEPTED, tuning::accept),
    goal("SolvedClosed", solve::solved),
    goal("TierExists", solve::add_table_fix)
        .for_steps(&[("solving-verdict-fixes", "Add a table with a Fix")]),
    goal("a crown index between two teeth", solve::index_between_teeth),
    goal("every crown index on a gear tooth", solve::snap_to_teeth_fix),
    goal("a rough half-width of 1.8", solve::widen_rough),
    goal("YieldApplied", solve::apply_yield),
    goal("DeepSolveAvailable", imported::make_deep_solve_usable)
        .for_steps(&[("optimizing-deep-solve", "Make Deep Solve usable")]),
    goal("a tier with a new angle", optimize::apply_candidate),
    goal("Material", retarget::shift_material).for_steps(SHIFT),
    goal("Material", retarget::optimize_material).for_steps(OPTIMIZE),
    goal("pavilion mains moved", retarget::shift_material).for_steps(SHIFT),
    goal("pavilion mains moved", retarget::optimize_material).for_steps(OPTIMIZE),
    goal("pavilion mains moved", retarget::sweep_pavilion_and_use)
        .for_steps(&[("optimizing-sweep", "Run a sweep and use an angle")]),
    goal("TierMatches", raw_text::apply)
        .for_steps(&[("solving-raw-text", "Edit the instructions as text")]),
    goal(
        "the crown at 36 and the pavilion at 41",
        history::forward_to_newest,
    ),
    goal(
        "the template's own crown and pavilion",
        history::open_first_variant,
    )
    .for_steps(&[("solving-variants", "Go back to the first variant")]),
    goal(
        "the template's own crown and pavilion",
        history::restore_template_angles,
    )
    .for_steps(&[("solving-trials", "Restore the first trial")]),
    goal("the pavilion main moved", tuning::nudge_pavilion).for_steps(NUDGE_PAVILION),
    goal("the crown main moved", tuning::nudge_crown).for_steps(NUDGE_CROWN),
];

/// The angle (its size, without the sign) the tier table shows for the tier called `name`.
fn tier_angle(ui: &MainWindow, name: &str) -> Option<f64> {
    ui.global::<EditorModel>()
        .get_tiers()
        .iter()
        .find(|row| row.name.as_str() == name)
        .and_then(|row| row.angle_full.trim().parse::<f64>().ok())
        .map(f64::abs)
}

/// Whether the tier called `name` shows `wanted` degrees.
fn tier_is_at(ui: &MainWindow, name: &str, wanted: f64) -> bool {
    tier_angle(ui, name).is_some_and(|angle| (angle - wanted).abs() < 0.05)
}

/// Every tier's name and angle, to tell whether an edit changed the design.
fn tier_angles(ui: &MainWindow) -> Vec<(String, String)> {
    ui.global::<EditorModel>()
        .get_tiers()
        .iter()
        .map(|row| (row.name.to_string(), row.angle_full.to_string()))
        .collect()
}

/// Brings up the Design place with the open design's own Tiers tab. A material preview stays.
///
/// # Errors
///
/// The Design place or the Tiers tab cannot be shown, or the view-only list does not hand the
/// picture back.
pub fn show_editor(op: &mut dyn Operator) -> Result<(), String> {
    op.design_place()?;
    let tiers = Control::named("Tiers").role(AccessibleRole::RadioButton);
    if op.shows(tiers) {
        op.press(tiers)?;
    }
    let ui = op.ui();
    let viewport = ui.global::<ViewportModel>();
    // A job's view can lie over a library design that is itself held view-only: two steps back.
    for _ in 0..2 {
        let back = Control::starting("Back to ").inside_component("LibraryTiersView");
        let Some(found) = op.find(back).into_iter().next() else {
            break;
        };
        let before = viewport.get_view_owner();
        op.press(back)?;
        op.wait_for(
            &format!("{} did not hand the picture back", found.label),
            &mut || viewport.get_view_owner() != before,
        )?;
    }
    Ok(())
}

/// Shows inspector tab `tab` (1 Preform, 2 Optimize, 4 History) with its pill.
///
/// # Errors
///
/// The pill cannot be pressed, or the tab is not shown afterwards.
pub fn open_inspector_tab(op: &mut dyn Operator, tab: i32) -> Result<(), String> {
    let label = match tab {
        0 => "Tier",
        1 => "Preform",
        2 => "Optimize",
        4 => "History",
        _ => return Err(format!("there is no inspector tab {tab}")),
    };
    show_editor(op)?;
    let ui = op.ui();
    let editor = ui.global::<EditorModel>();
    if editor.get_inspector_collapsed() {
        op.press(Control::named("INSPECTOR"))?;
    }
    if editor.get_inspector_tab() != tab {
        scroll::press(
            op,
            Control::named(label).kind("InspectorTabPill"),
            scroll::Area::InspectorHead,
        )?;
    }
    if editor.get_inspector_tab() == tab {
        Ok(())
    } else {
        Err(format!("the {label} pill did not show its tab"))
    }
}

/// Runs the command palette's row `title` (Ctrl+K, the query, Return).
///
/// # Errors
///
/// The palette does not open, or the highlighted row is not `title`.
pub fn palette_command(op: &mut dyn Operator, query: &str, title: &str) -> Result<(), String> {
    let ui = op.ui();
    let palette = ui.global::<crate::CommandPaletteModel>();
    op.keys("Ctrl+K")?;
    op.wait_for("Ctrl+K did not open the command palette", &mut || {
        palette.get_open()
    })?;
    op.type_text(None, query)?;
    op.wait_for(
        "the palette's first row is not the wanted command",
        &mut || {
            palette
                .get_rows()
                .row_data(0)
                .is_some_and(|row| row.title == title)
        },
    )?;
    op.pause(super::operator::Pause::Menu)?;
    op.keys("Return")?;
    op.wait_for("Return did not run the palette row", &mut || {
        !palette.get_open()
    })
}

/// Picks entry `wanted` of the open drop-down with its own keys, `current` being the one shown.
///
/// # Errors
///
/// A key cannot be sent.
pub fn pick_in_open_list(op: &mut dyn Operator, current: i32, wanted: i32) -> Result<(), String> {
    let key = if wanted < current { "Up" } else { "Down" };
    for _ in 0..wanted.abs_diff(current) {
        op.keys(key)?;
    }
    op.keys("Return")
}
