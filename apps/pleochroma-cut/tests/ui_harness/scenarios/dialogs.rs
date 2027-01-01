//! Scenarios: the overlays and dialogs of the main window. Every overlay opens by its normal
//! route (see `Overlay::open`), sweeps clean at both sizes, and closes with Esc and (separate run) with its own close
//! button, handing the keyboard back to the main window; the confirm questions, the header
//! popups and the first-run questions are driven the way a user meets them.
//!
//! This file also holds the helpers the other scenario files share (`pub(super)`): editing a
//! design, pressing a button by label prefix and clicking an element with the pointer.
//!
//! The command palette has no close button: Escape and a click beside it close it.

mod confirm;
mod disk_limit;
mod job_overlays;
mod new_design_calculation;
mod new_design_material;
mod overlays;
mod popups;
mod sweep_chart_tap;
mod sweep_frame;
mod sweep_shared;
mod sweep_two_tier;
mod sweep_use;

pub(super) use self::overlays::{
    Overlay, click_backdrop, close_preview_offer, keyboard_questions,
    open_overlay, overlay_sets, prepare_behind, scroll_dialog_until_visible,
};

use self::{
    confirm::{confirm_dialogs, dialogs_first_run_buttons, dialogs_first_run_escape},
    new_design_calculation::new_design_accepts_what_its_reader_accepts,
    new_design_material::a_removed_material_leaves_no_choice_and_create_is_off,
    disk_limit::typing_a_longer_limit_never_applies_its_first_digits,
    overlays::{
        dialogs_app_overlays, dialogs_editor_overlays, dialogs_library_overlays,
        the_tilt_batch_offer_says_no_current_curves,
    },
    popups::popups_open_and_close,
    sweep_chart_tap::dialogs_sweep_chart_tap,
    sweep_frame::{
        every_figure_of_a_pair_is_readable, the_sweep_dialog_keeps_the_keyboard,
        the_two_tier_footer_stays_in_the_smallest_window,
    },
    sweep_shared::{
        a_click_beside_the_sweep_keeps_its_results, each_mode_shows_its_own_status_line,
        dialogs_sweep_published_pairs, dialogs_sweep_published_rows, dialogs_sweep_table_columns,
        dialogs_sweep_ten_columns_in_the_smallest_window,
    },
    sweep_two_tier::dialogs_sweep_two_tiers,
    sweep_use::{dialogs_sweep_use_captured_pair, the_sweep_dialog_follows_undo},
};
use super::{Scenario, existing_install, first_run};
use crate::support::{
    Control, Ctx, HarnessApp, WindowView,
    app::{pump, wait_until},
    effects::Credit,
};
use pleochroma_cut::{EditorModel, MainWindow, harness_support};
use slint::{
    ComponentHandle, Model,
    platform::{PointerEventButton, WindowEvent},
};
use std::time::Duration;
use uiprobe::{AccessibleRole, ElementHandle};

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    let mut all = editor_and_sweep_scenarios();
    all.extend(overlay_and_question_scenarios());
    all
}

/// The editor's overlays and the angle sweep.
fn editor_and_sweep_scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "dialogs_editor_overlays",
            seed: existing_install,
            run: dialogs_editor_overlays,
        },
        Scenario {
            name: "dialogs_sweep_two_tiers",
            seed: existing_install,
            run: dialogs_sweep_two_tiers,
        },
        Scenario {
            name: "dialogs_sweep_use_captured_pair",
            seed: existing_install,
            run: dialogs_sweep_use_captured_pair,
        },
        Scenario {
            name: "the_sweep_dialog_follows_undo",
            seed: existing_install,
            run: the_sweep_dialog_follows_undo,
        },
        Scenario {
            name: "dialogs_sweep_published_rows",
            seed: existing_install,
            run: dialogs_sweep_published_rows,
        },
        Scenario {
            name: "dialogs_sweep_table_columns",
            seed: existing_install,
            run: dialogs_sweep_table_columns,
        },
        Scenario {
            name: "dialogs_sweep_ten_columns_in_the_smallest_window",
            seed: existing_install,
            run: dialogs_sweep_ten_columns_in_the_smallest_window,
        },
        Scenario {
            name: "each_mode_shows_its_own_status_line",
            seed: existing_install,
            run: each_mode_shows_its_own_status_line,
        },
        Scenario {
            name: "a_click_beside_the_sweep_keeps_its_results",
            seed: existing_install,
            run: a_click_beside_the_sweep_keeps_its_results,
        },
        Scenario {
            name: "dialogs_sweep_published_pairs",
            seed: existing_install,
            run: dialogs_sweep_published_pairs,
        },
        Scenario {
            name: "dialogs_sweep_chart_tap_in_a_short_window",
            seed: existing_install,
            run: dialogs_sweep_chart_tap,
        },
        Scenario {
            name: "the_sweep_dialog_keeps_the_keyboard",
            seed: existing_install,
            run: the_sweep_dialog_keeps_the_keyboard,
        },
        Scenario {
            name: "the_two_tier_footer_stays_in_the_smallest_window",
            seed: existing_install,
            run: the_two_tier_footer_stays_in_the_smallest_window,
        },
        Scenario {
            name: "every_figure_of_a_pair_is_readable",
            seed: existing_install,
            run: every_figure_of_a_pair_is_readable,
        },
    ]
}

/// The other overlays, the questions, the popups and the New Design dialog.
fn overlay_and_question_scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "dialogs_library_overlays",
            seed: existing_install,
            run: dialogs_library_overlays,
        },
        Scenario {
            name: "the_tilt_batch_offer_says_no_current_curves",
            seed: existing_install,
            run: the_tilt_batch_offer_says_no_current_curves,
        },
        Scenario {
            name: "dialogs_app_overlays",
            seed: existing_install,
            run: dialogs_app_overlays,
        },
        Scenario {
            name: "typing_a_longer_limit_never_applies_its_first_digits",
            seed: existing_install,
            run: typing_a_longer_limit_never_applies_its_first_digits,
        },
        Scenario {
            name: "dialogs_first_run_buttons",
            seed: first_run,
            run: dialogs_first_run_buttons,
        },
        Scenario {
            name: "dialogs_first_run_escape",
            seed: first_run,
            run: dialogs_first_run_escape,
        },
        Scenario {
            name: "confirm_dialogs",
            seed: existing_install,
            run: confirm_dialogs,
        },
        Scenario {
            name: "popups_open_and_close",
            seed: existing_install,
            run: popups_open_and_close,
        },
        Scenario {
            name: "a_removed_material_leaves_no_choice_and_create_is_off",
            seed: existing_install,
            run: a_removed_material_leaves_no_choice_and_create_is_off,
        },
        Scenario {
            name: "new_design_accepts_what_its_reader_accepts",
            seed: existing_install,
            run: new_design_accepts_what_its_reader_accepts,
        },
    ]
}

// ---------------------------------------------------------------------------------------------
// Helpers shared with other scenario files
// ---------------------------------------------------------------------------------------------

/// Edits the first tier that can take an upward nudge (an undoable edit) and waits until the
/// design changes. `true` when it did; otherwise a finding.
pub(super) fn edit_design(ctx: &mut Ctx<'_>) -> bool {
    let ui = ctx.app.ui().clone_strong();
    let changed = nudge_first_tier(&ui);
    ctx.expect(
        changed,
        "edit-design",
        "nudging a tier did not change the design (setup of the scenario failed)",
    )
}

/// [`edit_design`] without a [`Ctx`].
pub(super) fn nudge_first_tier(ui: &MainWindow) -> bool {
    let before = harness_support::editor_design_dump();
    if before.is_none() {
        return false;
    }
    // An upward nudge cannot move a vertical facet, and a girdle is the first tier of many
    // design files.
    let tiers = ui.global::<EditorModel>().get_tiers();
    let Some(tier) = (0..tiers.row_count())
        .filter_map(|at| tiers.row_data(at))
        .find(|tier| tier.angle_full.parse::<f64>().is_ok_and(|angle| angle.abs() <= 89.5))
    else {
        return false;
    };
    let credit = Credit::callback("EditorModel.nudge_angle");
    ui.global::<EditorModel>().invoke_nudge_angle(tier.index, 0.5);
    let changed = wait_until(Duration::from_secs(5), || {
        harness_support::editor_design_dump() != before
    });
    credit.judge(changed);
    changed
}

/// Activates the last enabled button whose label starts with one of `prefixes`, tried in order.
///
/// The last one, because overlays come after the window's own content. Gives its label and the
/// credit to end after the check of the effect.
///
/// # Errors
///
/// No such button; the sentence names the prefixes and similar labels.
pub(in crate::scenarios) fn press_last(
    app: &HarnessApp,
    prefixes: &[&str],
) -> Result<(String, Credit), String> {
    let view = app.main_view();
    let controls: Vec<Control> = view.controls();
    for prefix in prefixes {
        let hit = controls
            .iter()
            .rev()
            .find(|c| c.role == AccessibleRole::Button && c.enabled && c.label.starts_with(prefix));
        if let Some(control) = hit {
            let credit = Credit::pressed(&view.root, &control.handle);
            control.handle.invoke_accessible_default_action();
            return Ok((control.label.clone(), credit));
        }
    }
    let near = labels_like(&view, prefixes);
    Err(format!(
        "no enabled Button labelled {prefixes:?}; similar labels: {near:?}"
    ))
}

/// [`press_last`] on the running app; a button that is not there is the finding `check`.
pub(in crate::scenarios) fn press_last_or_report(
    ctx: &mut Ctx<'_>,
    prefixes: &[&str],
    check: &str,
) -> Option<Credit> {
    match press_last(ctx.app, prefixes) {
        Ok((_, credit)) => Some(credit),
        Err(why) => {
            ctx.expect(false, check, why);
            None
        }
    }
}

/// The labels in `view` that contain one of `words` (case-insensitive): what a failed lookup
/// reports.
pub(super) fn labels_like(view: &WindowView, words: &[&str]) -> Vec<String> {
    view.labels()
        .into_iter()
        .filter(|label| {
            let lower = label.to_lowercase();
            words.iter().any(|w| lower.contains(&w.to_lowercase()))
        })
        .take(15)
        .collect()
}

/// Clicks the middle of `element` with the pointer (move, press, release), as a user would.
pub(super) fn click_center(ui: &MainWindow, element: &ElementHandle) {
    let position = element.absolute_position();
    let size = element.size();
    let at = slint::LogicalPosition::new(
        position.x + size.width / 2.0,
        position.y + size.height / 2.0,
    );
    let window = ui.window();
    window.dispatch_event(WindowEvent::PointerMoved { position: at });
    window.dispatch_event(WindowEvent::PointerPressed {
        position: at,
        button: PointerEventButton::Left,
    });
    window.dispatch_event(WindowEvent::PointerReleased {
        position: at,
        button: PointerEventButton::Left,
    });
    pump(50);
}

/// Asks the main window to close (the title-bar button).
pub(super) fn request_main_close(ui: &MainWindow) {
    ui.window().dispatch_event(WindowEvent::CloseRequested);
    pump(150);
}
