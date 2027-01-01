//! Scenarios: the Angle Sweep dialog in the wired window. It keeps the keyboard when a part of
//! it goes away, keeps the footer of Two Tiers in the smallest window, and shows every figure
//! of a pair whole in the real font.

use super::{
    click_center,
    sweep_shared::{click_pair, in_dialog, metrics, open_dialog, open_small_dialog, pair_outcome, tier},
};
use crate::support::{
    Ctx,
    app::pump,
    driving,
};
use pleochroma::color::metrics::AsetAreaShares;
use pleochroma_cut::{KeyboardHolder, MainWindow, SweepModel, harness_routes::control::Control, harness_support};
use pleochroma_editor::sweep::{SweepOutcome, SweepRow, TiltAverages};
use slint::{
    ComponentHandle, LogicalPosition, Model,
    platform::WindowEvent,
};
use std::time::Duration;
use uiprobe::{AccessibleRole, ElementHandle};

/// The elements of `role` in the dialog labelled `label`, in drawing order.
fn labelled(ctx: &Ctx<'_>, role: AccessibleRole, label: &str) -> Vec<ElementHandle> {
    in_dialog(ctx, role)
        .into_iter()
        .filter(|element| element.accessible_label().as_deref() == Some(label))
        .collect()
}

/// Clicks the `nth` element of `role` labelled `label`; a missing one is a finding.
fn click_nth(ctx: &mut Ctx<'_>, role: AccessibleRole, label: &str, nth: usize) -> bool {
    let ui = ctx.app.ui().clone_strong();
    let found = labelled(ctx, role, label).into_iter().nth(nth);
    if let Some(element) = &found {
        click_center(&ui, element);
        pump(150);
    }
    ctx.expect(
        found.is_some(),
        "sweep-control",
        format!("the dialog has no {label:?}"),
    )
}

/// Whether something inside the sweep dialog has the keyboard.
fn dialog_holds_keyboard(ui: &MainWindow) -> bool {
    harness_support::keyboard_holder(ui.window()) != KeyboardHolder::Nothing
        && harness_support::focus_path(ui.window())
            .iter()
            .any(|name| name.as_str() == "SweepDialog")
}

/// After the change of a case: the dialog holds the keyboard, and Escape reaches it.
fn escape_reaches_the_dialog(ctx: &mut Ctx<'_>, case: &str) {
    let ui = ctx.app.ui().clone_strong();
    pump(150);
    ctx.expect(
        dialog_holds_keyboard(&ui),
        "sweep-keyboard-lost",
        format!("{case}: nothing in the dialog has the keyboard"),
    );
    ctx.press("Escape");
    pump(150);
}

/// Starts the real worker, then stops it using Escape once the old results have gone.
fn stop_with_escape(ctx: &mut Ctx<'_>, case: &str, start: &str, terminal: &str) {
    let hold = harness_support::ANGLE_SWEEPS.block();
    let ui = ctx.app.ui().clone_strong();
    let sweep = ui.global::<SweepModel>();
    if !click_nth(ctx, AccessibleRole::Button, start, 0)
        || !ctx.wait_for("the sweep worker is parked before measuring", Duration::from_secs(10), || {
            hold.waiting() == 1 && sweep.get_running()
                && !sweep.get_has_results() && !sweep.get_has_results_2d()
        })
    {
        return;
    }
    escape_reaches_the_dialog(ctx, case);
    ctx.expect(
        sweep.get_status_text() == "Stopping..." && sweep.get_running()
            && sweep.get_dialog_open() && hold.waiting() == 1,
        "sweep-escape-stops",
        format!("{case}: the held sweep after Escape reads {:?}", sweep.get_status_text()),
    );
    hold.release();
    let stopped = ctx.wait_for("the cancelled sweep ends", Duration::from_secs(180), || {
        !sweep.get_running()
    });
    ctx.expect(
        stopped && sweep.get_status_text() == terminal && sweep.get_dialog_open()
            && !sweep.get_has_results() && !sweep.get_has_results_2d(),
        "sweep-stopped",
        format!("{case}: expected {terminal:?}, saw {:?}", sweep.get_status_text()),
    );
    escape_reaches_the_dialog(ctx, case);
    expect_closed(ctx, case);
}

/// Escape closed the dialog.
fn expect_closed(ctx: &mut Ctx<'_>, case: &str) {
    let ui = ctx.app.ui().clone_strong();
    let sweep = ui.global::<SweepModel>();
    ctx.expect(
        !sweep.get_dialog_open(),
        "sweep-escape-closes",
        format!("{case}: the dialog is still open"),
    );
    sweep.invoke_close_dialog();
    pump(150);
}

/// Opens the dialog in `mode`.
fn reopen(ctx: &Ctx<'_>, mode: i32) {
    let ui = ctx.app.ui().clone_strong();
    let sweep = ui.global::<SweepModel>();
    sweep.set_mode(0);
    sweep.invoke_open_dialog();
    sweep.set_mode(mode);
    sweep.invoke_mode_changed();
    pump(300);
}

/// Hands the open dialog a finished three-angle sweep of the pavilion main tier.
fn publish_rows(ctx: &mut Ctx<'_>) {
    let Some((pavilion, _)) = tier("Pavilion Main") else {
        ctx.expect(false, "sweep-rows", "the template has no Pavilion Main");
        return;
    };
    let row = |angle_deg: f64, is_current: bool| SweepRow {
        angle_deg,
        is_current,
        metrics: Some(metrics(70.0)),
        notes: Vec::new(),
    };
    let published = harness_support::publish_sweep(SweepOutcome {
        tier: pavilion,
        tier_name: "Pavilion Main".to_owned(),
        current_deg: -41.0,
        requested: 3,
        cancelled: false,
        tilt_average: false,
        rows: vec![row(-40.0, false), row(-41.0, true), row(-42.0, false)],
    });
    pump(300);
    ctx.expect(published, "sweep-rows", "no dialog took the rows");
}

/// Refine Around This with the pointer: the map with the keyboard goes away.
fn the_map_goes_away(ctx: &mut Ctx<'_>) {
    reopen(ctx, 1);
    let ui = ctx.app.ui().clone_strong();
    let sweep = ui.global::<SweepModel>();
    let Some(outcome) = pair_outcome() else {
        ctx.expect(false, "sweep-pairs", "the template gives no 5 by 3 grid");
        return;
    };
    ctx.expect(
        harness_support::publish_sweep_2d(outcome),
        "sweep-pairs",
        "no dialog took the cells",
    );
    pump(300);
    if !click_nth(ctx, AccessibleRole::Slider, "Angle Pair on the Heat Map", 0) {
        return;
    }
    click_pair(&sweep, 1, 1);
    stop_with_escape(
        ctx,
        "map gone",
        "Refine Around This",
        "Stopped: 0 of 15 angle pairs done.",
    );
}

/// Run Sweep after a click on the chart: the chart with the keyboard goes away.
fn the_chart_goes_away(ctx: &mut Ctx<'_>) {
    reopen(ctx, 0);
    publish_rows(ctx);
    if click_nth(ctx, AccessibleRole::Slider, "Angle on the Chart", 0) {
        stop_with_escape(ctx, "chart gone", "Run Sweep", "Stopped: 0 of 21 angles done.");
    }
}

/// The other mode pill while a field has the caret: the form goes away.
fn the_form_goes_away(ctx: &mut Ctx<'_>) {
    reopen(ctx, 0);
    if click_nth(ctx, AccessibleRole::TextInput, "From (degrees)", 0)
        && click_nth(ctx, AccessibleRole::RadioButton, "Two Tiers", 0)
    {
        escape_reaches_the_dialog(ctx, "form gone");
        expect_closed(ctx, "form gone");
    }
}

/// Space on the question's Cancel: the question with the keyboard goes away.
fn the_question_goes_away(ctx: &mut Ctx<'_>) {
    reopen(ctx, 1);
    let ui = ctx.app.ui().clone_strong();
    let sweep = ui.global::<SweepModel>();
    sweep.set_step_text("0.25".into());
    sweep.set_tilt_average(true);
    sweep.invoke_form_changed_2d();
    sweep.invoke_run_2d();
    pump(300);
    ctx.expect(
        !sweep.get_confirm_tilt_text().is_empty(),
        "sweep-question",
        "the long tilt sweep asked nothing",
    );
    // From the down tier's step: the tilt box, Run Anyway, Cancel.
    if !click_nth(ctx, AccessibleRole::TextInput, "Step (degrees)", 1) {
        return;
    }
    for _ in 0..3 {
        ctx.press("Tab");
    }
    ctx.press("Space");
    pump(150);
    ctx.expect(
        sweep.get_confirm_tilt_text().is_empty() && !sweep.get_running(),
        "sweep-question",
        "Space on Cancel did not drop the question",
    );
    escape_reaches_the_dialog(ctx, "question gone");
    expect_closed(ctx, "question gone");
}

/// Space twice on a figure pill: the pill stays and keeps the keyboard.
fn the_pill_stays(ctx: &mut Ctx<'_>) {
    reopen(ctx, 0);
    publish_rows(ctx);
    let ui = ctx.app.ui().clone_strong();
    let sweep = ui.global::<SweepModel>();
    if !click_nth(ctx, AccessibleRole::TextInput, "Step (degrees)", 0) {
        return;
    }
    // Run, the tilt box, Brilliance, Windowing, Extinction, Fire.
    for _ in 0..6 {
        ctx.press("Tab");
    }
    let path = harness_support::focus_path(ui.window());
    let lines = sweep.get_legend().row_count();
    for expected in [lines + 1, lines] {
        ctx.press("Space");
        pump(150);
        ctx.expect(
            sweep.get_legend().row_count() == expected
                && harness_support::focus_path(ui.window()) == path,
            "sweep-pill-keyboard",
            format!(
                "{} lines, expected {expected}; the keyboard is at {:?}",
                sweep.get_legend().row_count(),
                harness_support::focus_path(ui.window())
            ),
        );
    }
    escape_reaches_the_dialog(ctx, "pill");
    expect_closed(ctx, "pill");
}

/// The five ways a part of the dialog takes the keyboard with it.
pub(super) fn the_sweep_dialog_keeps_the_keyboard(ctx: &mut Ctx<'_>) {
    ctx.app.set_size(1600, 1400);
    let Some(ui) = open_dialog(ctx) else {
        return;
    };
    ui.global::<SweepModel>().invoke_close_dialog();
    the_map_goes_away(ctx);
    the_chart_goes_away(ctx);
    the_form_goes_away(ctx);
    the_question_goes_away(ctx);
    the_pill_stays(ctx);
    ctx.check_health("Angle Sweep keyboard");
}

/// Turns the wheel over the dialog's body to its end.
fn scroll_to_the_end(ctx: &Ctx<'_>) {
    let Some(title) = labelled(ctx, AccessibleRole::Text, "Angle Sweep")
        .into_iter()
        .next()
    else {
        return;
    };
    let at = LogicalPosition::new(
        title.absolute_position().x + 20.0,
        title.absolute_position().y + title.size().height + 40.0,
    );
    let window = ctx.app.ui().window();
    window.dispatch_event(WindowEvent::PointerMoved { position: at });
    window.dispatch_event(WindowEvent::PointerScrolled {
        position: at,
        delta_x: 0.0,
        delta_y: -3000.0,
    });
    pump(500);
}

/// The five footer buttons lie inside the card of the 720 by 480 window and Close still
/// closes; the readout of the selected pair can be scrolled into view above them.
pub(super) fn the_two_tier_footer_stays_in_the_smallest_window(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_small_dialog(ctx) else {
        return;
    };
    let sweep = ui.global::<SweepModel>();
    sweep.set_mode(1);
    sweep.invoke_mode_changed();
    pump(200);
    let Some(outcome) = pair_outcome() else {
        ctx.expect(false, "sweep-pairs", "the template gives no 5 by 3 grid");
        return;
    };
    ctx.expect(
        harness_support::publish_sweep_2d(outcome),
        "sweep-pairs",
        "no dialog took the cells",
    );
    click_pair(&sweep, 1, 1);
    // The injected click also hovers the cell. End that hover so the chart displays the
    // selected-pair sentence after the pointer has left the heat map.
    sweep.invoke_heat_pointer(0.0, 0.0, 2);
    let readout = sweep.get_selected_pair_text();
    let mut first_top = f32::MAX;
    for label in [
        "Use These Angles",
        "Refine Around This",
        "Copy CSV",
        "Save CSV...",
        "Close",
    ] {
        let inside = labelled(ctx, AccessibleRole::Button, label)
            .first()
            .map(|button| (button.absolute_position(), button.size()))
            .is_some_and(|(at, size)| {
                first_top = first_top.min(at.y);
                at.x >= 40.0
                    && at.x + size.width <= 680.0
                    && at.y >= 40.0
                    && at.y + size.height <= 440.0
            });
        ctx.expect(
            inside,
            "sweep-footer",
            format!("{label:?} is not inside the card"),
        );
    }
    let line = Control::named(readout.as_str())
        .role(AccessibleRole::Text)
        .inside_component("SweepTwoTier");
    let reached = driving::scroll_to(ctx.app, "SweepTwoTier", line);
    let view = ctx.app.main_view();
    let selected = line.find_all(&view).into_iter().any(|text| {
        let spot = view.spot(&text);
        spot.visible_rect().is_some_and(|visible| {
            spot.h > 0.0 && (visible.h - spot.h).abs() < 0.5 && visible.bottom() <= first_top
        })
    });
    ctx.expect(
        sweep.get_cell_selected() && sweep.get_selected_cell_text() == readout
            && readout.starts_with("Selected: ") && reached.is_ok() && selected,
        "sweep-readout",
        format!("the selected readout {readout:?} is not whole above the footer: {reached:?}"),
    );
    if click_nth(ctx, AccessibleRole::Button, "Close", 0) {
        ctx.expect(
            !sweep.get_dialog_open(),
            "overlay-closes",
            "Close did not close the dialog",
        );
    }
    ctx.check_health("Two Tiers in the smallest window");
}

/// A grid with tilt averages, yield and zone figures; the pair at the top left has the
/// longest values against the design's own.
fn publish_long_figures(ctx: &mut Ctx<'_>) {
    let Some(mut outcome) = pair_outcome() else {
        ctx.expect(false, "sweep-pairs", "the template gives no 5 by 3 grid");
        return;
    };
    outcome.tilt_average = true;
    for cell in &mut outcome.cells {
        let longest = (cell.col, cell.row) == (0, 0);
        let Some(figures) = &mut cell.metrics else {
            continue;
        };
        figures.yield_pct = Some(if longest { 100.0 } else { 10.0 });
        figures.tilt = Some(TiltAverages {
            brilliance_pct: if longest { 100.0 } else { 10.0 },
            windowing_pct: if longest { 100.0 } else { 10.0 },
            extinction_pct: if longest { 100.0 } else { 10.0 },
        });
        figures.aset = Some(AsetAreaShares {
            red_pct: 44.0,
            green_pct: 19.0,
            blue_pct: 16.0,
            leak_pct: 9.0,
            lost_pct: 12.0,
            contrast: if longest { 100.0 } else { 10.0 },
        });
    }
    ctx.expect(
        harness_support::publish_sweep_2d(outcome),
        "sweep-pairs",
        "no dialog took the cells",
    );
    pump(300);
}

/// Every figure of the pair under the pointer lies in the card, fits its column and covers no
/// other.
fn expect_whole_figures(ctx: &mut Ctx<'_>, width: u16) {
    let ui = ctx.app.ui().clone_strong();
    let card = (f32::from(width) - 48.0).min(1000.0);
    let left = (f32::from(width) - card) / 2.0 + 16.0;
    let right = left + card - 32.0;
    let mut boxes: Vec<(f32, f32, f32, f32)> = Vec::new();
    for item in ui.global::<SweepModel>().get_readout_items().iter() {
        let Some(text) = labelled(ctx, AccessibleRole::Text, item.as_str())
            .into_iter()
            .next()
        else {
            ctx.expect(false, "sweep-figures", format!("{item:?} is not shown"));
            continue;
        };
        let (at, size) = (text.absolute_position(), text.size());
        ctx.expect(
            at.x >= left - 0.5 && at.x + size.width <= right + 0.5 && size.width <= 172.0,
            "sweep-figures",
            format!("{item:?} at x {} is {} px wide", at.x, size.width),
        );
        let overlaps = boxes.iter().any(|&(x, y, w, h)| {
            at.x < x + w && x < at.x + size.width && at.y < y + h && y < at.y + size.height
        });
        ctx.expect(
            !overlaps,
            "sweep-figures",
            format!("{item:?} covers another figure"),
        );
        boxes.push((at.x, at.y, size.width, size.height));
    }
    ctx.expect(!boxes.is_empty(), "sweep-figures", "the readout has no figure");
}

/// The real texts in the real font, in a wide and a narrow window.
pub(super) fn every_figure_of_a_pair_is_readable(ctx: &mut Ctx<'_>) {
    ctx.app.set_size(1600, 1000);
    let Some(ui) = open_dialog(ctx) else {
        return;
    };
    let sweep = ui.global::<SweepModel>();
    sweep.set_mode(1);
    sweep.invoke_mode_changed();
    pump(200);
    publish_long_figures(ctx);
    for (width, height) in [(1600_u16, 1000_u16), (720, 600)] {
        ctx.app.set_size(u32::from(width), u32::from(height));
        pump(300);
        sweep.invoke_heat_pointer(0.1, 1.0 / 6.0, 0);
        pump(200);
        scroll_to_the_end(ctx);
        expect_whole_figures(ctx, width);
    }
    ctx.press("Escape");
    ctx.check_health("Angle Sweep figures of a pair");
}
