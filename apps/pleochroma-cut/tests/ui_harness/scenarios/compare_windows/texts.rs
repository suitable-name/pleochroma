//! Scenarios: what the compare window says about its sides, under its figures and on the
//! "Rate the Pattern" row, with real figures and in the real font; and what the Optimize
//! comparison says on its apply button.

use super::{super::design_helpers::open_tier_form, Scenario, existing_install, open_snapshot_compare};
use crate::support::{Ctx, HarnessApp, SecondaryWindow, app::pump};
use pleochroma_cut::{CompareModel, EditorModel, harness_support};
use slint::{ComponentHandle, LogicalSize, Model};
use std::time::Duration;
use uiprobe::{AccessibleRole, ElementHandle};

slint::slint! {
    #[edition = "1.19"]
    // The width the short line of the pattern row wants, in the face its row draws it.
    export component RateRowProbe inherits Window {
        in property <string> text;
        out property <length> wanted: label.preferred-width;
        default-font-family: "Segoe UI";
        label := Text { text: root.text; font-size: 11px; }
    }
}

/// The first sentence under the figures of a comparison.
const FOOTNOTE: &str = "Table up under the grading tray, head shadow 16\u{b0}, each side in its \
                        own material.";

/// The line of the pattern row after a rating that could not run.
const FAILED: &str = "Pattern: rating failed";

/// The scenarios of this file.
pub(super) fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "the_footnote_says_that_each_side_has_its_own_material",
            seed: existing_install,
            run: the_footnote_says_that_each_side_has_its_own_material,
        },
        Scenario {
            name: "the_rate_row_is_not_cut",
            seed: existing_install,
            run: the_rate_row_is_not_cut,
        },
        Scenario {
            name: "the_apply_button_waits_for_both_stones",
            seed: existing_install,
            run: the_apply_button_waits_for_both_stones,
        },
    ]
}

/// The elements of the open compare window.
fn elements() -> Vec<ElementHandle> {
    Ctx::secondary_view(SecondaryWindow::Compare)
        .map_or_default(|view| view.root.query_descendants().find_all())
}

/// With a Baseline comparison open, the divider names the Baseline on its left and the current
/// design on its right. Leaves the window side by side.
pub(super) fn the_divider_names_the_sides_of_a_baseline_comparison(ctx: &mut Ctx<'_>) {
    let Some(window) = harness_support::compare_window() else {
        ctx.expect(false, "compare-window", "no compare window to read");
        return;
    };
    let model = window.global::<CompareModel>();
    model.set_mode_index(1);
    pump(300);
    let said = Ctx::secondary_view(SecondaryWindow::Compare)
        .and_then(|view| {
            view.by_label("Split Divider")
                .into_iter()
                .find_map(|divider| divider.accessible_description())
        })
        .unwrap_or_default();
    ctx.expect(
        said.contains("Left of it: Before, Baseline")
            && said.contains("Right of it: After, Current Design"),
        "divider-names-the-sides",
        format!("the divider says {said:?}"),
    );
    model.set_mode_index(0);
    pump(300);
}

/// Whether the apply button of the Optimize pane is on, and what it says.
fn apply_button(app: &HarnessApp) -> Option<(Option<bool>, String)> {
    app.main_view()
        .by_label("Apply This Candidate")
        .into_iter()
        .find(|element| element.accessible_role() == Some(AccessibleRole::Button))
        .map(|button| {
            let said = button.accessible_description().unwrap_or_default();
            (button.accessible_enabled(), said.to_string())
        })
}

/// A real comparison: the apply button is off with its reason until both stones are solved.
fn the_apply_button_waits_for_both_stones(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_tier_form(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    ctx.wait_for("the template is solved", Duration::from_secs(60), || {
        !editor.get_solve_running()
    });
    editor.invoke_optimize(
        editor.get_optimize_weight_windowing(),
        editor.get_optimize_weight_extinction(),
        editor.get_optimize_weight_tilt_brilliance(),
        editor.get_optimize_weight_yield(),
        editor.get_optimize_weight_tone(),
    );
    ctx.wait_for("Optimize ends", Duration::from_mins(20), || {
        !editor.get_optimize_running()
    });
    let main = ui.global::<CompareModel>();
    main.invoke_open_optimize();
    // Read before the event loop runs again: the solved sides land through it.
    let waiting = apply_button(ctx.app);
    ctx.expect(
        waiting
            == Some((
                Some(false),
                "Available when both stones are solved.".to_owned(),
            )),
        "apply-waits",
        format!("the button reads {waiting:?}"),
    );
    ctx.wait_for("both stones are solved", Duration::from_secs(60), || {
        main.get_keep_problem().is_empty()
    });
    pump(300);
    let ready = apply_button(ctx.app);
    ctx.expect(
        ready
            == Some((
                Some(true),
                "Apply this candidate to the design as one undo step.".to_owned(),
            )),
        "apply-ready",
        format!("the button reads {ready:?}"),
    );
    ctx.check_health("the apply button of a comparison");
}

/// The footnote of the figures a real comparison measured.
fn the_footnote_says_that_each_side_has_its_own_material(ctx: &mut Ctx<'_>) {
    if let Err(why) = open_snapshot_compare(ctx.app) {
        ctx.expect(false, "compare-opens", why);
        return;
    }
    let Some(window) = harness_support::compare_window() else {
        ctx.expect(false, "compare-window", "no compare window to read");
        return;
    };
    let model = window.global::<CompareModel>();
    if !ctx.wait_for("the figures are in", Duration::from_secs(60), || {
        model.get_metric_rows().row_count() > 0
    }) {
        return;
    }
    pump(300);
    let said = elements()
        .iter()
        .filter_map(ElementHandle::accessible_label)
        .any(|label| label.starts_with(FOOTNOTE));
    ctx.expect(said, "footnote-names-each-material", "no text starts with the footnote");
    model.invoke_close();
    pump(400);
    ctx.check_health("the footnote of a comparison");
}

/// In a window 700 px wide the line of a failed rating has the width it wants, and it reads the
/// reason out.
fn the_rate_row_is_not_cut(ctx: &mut Ctx<'_>) {
    let fault = harness_support::refuse_next_thread("compare-pattern");
    if let Err(why) = open_snapshot_compare(ctx.app) {
        ctx.expect(false, "compare-opens", why);
        return;
    }
    let Some(window) = harness_support::compare_window() else {
        ctx.expect(false, "compare-window", "no compare window to read");
        return;
    };
    let model = window.global::<CompareModel>();
    if !ctx.wait_for("the rating is refused", Duration::from_secs(60), || {
        model.get_pattern_missing() == FAILED
    }) {
        return;
    }
    window.window().set_size(LogicalSize::new(700.0, 700.0));
    pump(300);
    let probe = match RateRowProbe::new() {
        Ok(probe) => probe,
        Err(error) => {
            ctx.expect(false, "rate-row-probe", format!("no probe window: {error}"));
            return;
        }
    };
    probe.set_text(FAILED.into());
    let wanted = probe.get_wanted();
    let row = elements().into_iter().find_map(|element| {
        let label = element.accessible_label()?;
        label
            .starts_with(&format!("{FAILED}. "))
            .then(|| (element.size().width, label.to_string()))
    });
    ctx.expect(
        fault.reached()
            && row.as_ref().is_some_and(|(width, label)| {
                *width >= wanted && label.contains("could not start")
            }),
        "rate-row-whole",
        format!("the row is {row:?} and wants {wanted} px"),
    );
    model.invoke_close();
    pump(400);
    ctx.check_health("a failed pattern rating");
}
