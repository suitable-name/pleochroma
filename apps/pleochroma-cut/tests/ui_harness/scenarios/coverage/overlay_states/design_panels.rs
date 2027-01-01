//! The later panel states over a design: running work, the parameters panel and the whole
//! window with its side panel.

use super::{
    Base, NONE, Scope, State, design_tab, edit_tab, fold_panel, inspector, parameters,
    parameters_stone_open, state, two_tiers_selected,
};
use crate::support::{app::pump, reach, waits::WORKER};
use pleochroma_cut::{EditorModel, harness_support};
use pleochroma_editor::long_jobs::LongJob;
use slint::ComponentHandle;
use std::time::Duration;

/// The second half of [`super::design_panel_states`].
pub(super) fn design_panel_states_rest() -> Vec<State> {
    vec![
        state(
            "Inspector: Optimize running",
            Base::Design,
            Scope::Component("EditorInspector"),
            NONE,
            |a| {
                inspector(a, 2)?;
                // The running-search controls (Cancel) show while the job runs; pressing them
                // with no search running is the harmless cancel the direct-invoke row covers.
                harness_support::hold_long_job(a.ui(), LongJob::Optimize).for_scenario();
                pump(200);
                Ok(())
            },
        ),
        state(
            "Design place, work running",
            Base::Design,
            Scope::Window,
            NONE,
            |a| {
                edit_tab(a);
                // The Cancel Solve, Cancel Deep Solve, optimize Cancel and Redo controls show or
                // enable only while their work or history exists, so the jobs are held by hand.
                // Compare needs a held snapshot, which a flag cannot fake; the snapshot
                // states cover it.
                let editor = a.ui().global::<EditorModel>();
                // The base design's own first solve must finish first.
                reach("no solve runs", Duration::from_secs(10), || {
                    !editor.get_solve_running()
                })?;
                // Auto-solve off (budget 0, the combo's "Off"), so the pass's own edits start no
                // solve whose end would end the held job.
                editor.set_auto_solve_budget_ms(0);
                pump(200);
                // One edit and its Undo leave something to redo.
                if !crate::scenarios::dialogs::nudge_first_tier(a.ui()) {
                    return Err("tier 0 could not be edited".to_owned());
                }
                editor.invoke_undo();
                reach("Redo is offered", WORKER, || editor.get_can_redo())?;
                for job in [LongJob::Solve, LongJob::DeepSolve, LongJob::Optimize] {
                    harness_support::hold_long_job(a.ui(), job).for_scenario();
                }
                pump(250);
                Ok(())
            },
        ),
        State {
            expects: &[super::super::states_reach::PIN_REFUSAL],
            ..state(
                "Status strip details",
                Base::Design,
                Scope::Popup("EditorLogPopup"),
                super::super::states_reach::DENY_PIN,
                super::super::states_reach::status_details_filled,
            )
        },
        state(
            "Parameters: Stone",
            Base::Design,
            Scope::Component("ParametersPanel"),
            NONE,
            parameters_stone_open,
        ),
        state(
            "Parameters: Lighting",
            Base::Design,
            Scope::Component("ParametersPanel"),
            NONE,
            |a| {
                parameters(a, 1);
                Ok(())
            },
        ),
        state(
            "Parameters: Render and Output",
            Base::Design,
            Scope::Component("ParametersPanel"),
            NONE,
            |a| {
                parameters(a, 2);
                Ok(())
            },
        ),
        state(
            "Design place, edited design",
            Base::Edited,
            Scope::Window,
            NONE,
            |a| {
                edit_tab(a);
                // Selects tier 1, so the inspector shows its tier form.
                let editor = a.ui().global::<EditorModel>();
                editor.set_selected_tier_index(1);
                reach("tier 2 is selected", WORKER, || {
                    editor.get_selected_tier_index() == 1
                })?;
                pump(200);
                Ok(())
            },
        ),
    ]
}

/// The whole-window states of [`super::design_panel_states`]: the side panel on each of its four
/// tabs, folded, and with two tiers selected.
pub(super) fn design_panel_states_window() -> Vec<State> {
    vec![
        // The whole window with the side panel on each of its four tabs: the segment bar's cells,
        // the manual's "?" of a look tab, the fold button and the picture's toolbar.
        state(
            "Design place",
            Base::Design,
            Scope::Window,
            NONE,
            |a| {
                design_tab(a);
                Ok(())
            },
        ),
        state(
            "Design place, side panel on Stone",
            Base::Design,
            Scope::Window,
            NONE,
            |a| {
                parameters(a, 0);
                Ok(())
            },
        ),
        state(
            "Design place, side panel on Lighting",
            Base::Design,
            Scope::Window,
            NONE,
            |a| {
                parameters(a, 1);
                Ok(())
            },
        ),
        state(
            "Design place, side panel on Render",
            Base::Design,
            Scope::Window,
            NONE,
            |a| {
                parameters(a, 2);
                Ok(())
            },
        ),
        // The folded panel: the rail's four buttons ("Show the tiers", "Show the stone
        // properties", "Show the lighting and environment", "Show the render and output
        // settings") each unfold it on their tab.
        state(
            "Design place, side panel folded to its rail",
            Base::Design,
            Scope::Window,
            NONE,
            |a| {
                edit_tab(a);
                fold_panel(a);
                Ok(())
            },
        ),
        State {
            // "Generate" is pressed with an empty tier count and says what it needs.
            expects: &["Tier count is empty."],
            ..state(
                "Design place, two tiers selected",
                Base::Edited,
                Scope::Component("EditorTierTable"),
                NONE,
                two_tiers_selected,
            )
        },
    ]
}
