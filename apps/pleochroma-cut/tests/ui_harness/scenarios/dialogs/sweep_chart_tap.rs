//! Scenario: a tap on the Angle Sweep chart in a 720 by 480 window, with
//! the full list of ten figures.
//!
//! The samples are placed from the axis ends: five angles one degree apart sit at 0, 1/4, 1/2,
//! 3/4 and 1 of the plot. A tap is a press and a release at a place the pointer never moved to.

use super::sweep_shared::in_dialog;
use crate::scenarios::editor::{Card, signed_angles, template_design};
use crate::support::{
    Ctx, ElementHandle,
    app::{pump, wait_until},
};
use pleochroma_cut::{EditorModel, MainWindow, SweepModel};
use slint::{
    ComponentHandle, LogicalPosition, Model,
    platform::{PointerEventButton, WindowEvent},
};
use std::{cell::RefCell, rc::Rc, time::Duration};
use uiprobe::AccessibleRole;

/// The short window.
const SHORT: (u16, u16) = (720, 480);
/// The left and right edge of the dialog card's content in [`SHORT`]: the card is 48 px
/// narrower than the window and padded by 16 px.
const CONTENT_X: (f32, f32) = (40.0, 680.0);
/// The ten figures of a sweep with the tilt averages, as the table titles them.
const FIGURES: [&str; 10] = [
    "Brilliance %",
    "Windowing %",
    "Extinction %",
    "Fire %",
    "Scint. %",
    "Yield %",
    "Tilt brill. %",
    "Tilt wind. %",
    "Tilt ext. %",
    "Contrast",
];

/// The last element of `role` in the dialog labelled `label`.
fn labelled(ctx: &Ctx<'_>, role: AccessibleRole, label: &str) -> Option<ElementHandle> {
    in_dialog(ctx, role)
        .into_iter()
        .rfind(|e| e.accessible_label().as_deref() == Some(label))
}

/// The top and bottom of the scrolling body: under the header's title, above the footer.
fn body(ctx: &Ctx<'_>) -> Option<(f32, f32)> {
    let title = labelled(ctx, AccessibleRole::Text, "Angle Sweep")?;
    let close = labelled(ctx, AccessibleRole::Button, "Close")?;
    Some((
        title.absolute_position().y + title.size().height,
        close.absolute_position().y,
    ))
}

/// One wheel turn at `at`.
fn wheel(ui: &MainWindow, at: LogicalPosition, delta_x: f32, delta_y: f32) {
    let window = ui.window();
    window.dispatch_event(WindowEvent::PointerMoved { position: at });
    window.dispatch_event(WindowEvent::PointerScrolled {
        position: at,
        delta_x,
        delta_y,
    });
    pump(150);
}

/// The plot, when it lies whole between the header and the footer.
fn plot_in_view(ctx: &Ctx<'_>) -> Option<ElementHandle> {
    let (top, bottom) = body(ctx)?;
    labelled(ctx, AccessibleRole::Slider, "Angle on the Chart").filter(|plot| {
        let y = plot.absolute_position().y;
        y >= top && y + plot.size().height <= bottom && plot.size().height > 100.0
    })
}

/// Wheels the body from its top until the whole plot shows.
fn scroll_to_plot(ctx: &Ctx<'_>) -> Option<ElementHandle> {
    let ui = ctx.app.ui().clone_strong();
    let (top, _) = body(ctx)?;
    let at = LogicalPosition::new(CONTENT_X.0 + 20.0, top + 30.0);
    wheel(&ui, at, 0.0, 3000.0);
    for _ in 0..40 {
        if let Some(plot) = plot_in_view(ctx) {
            return Some(plot);
        }
        wheel(&ui, at, 0.0, -40.0);
    }
    None
}

/// Press and release at `at`, with no pointer move before them.
fn tap(ui: &MainWindow, at: LogicalPosition) {
    let window = ui.window();
    window.dispatch_event(WindowEvent::PointerPressed {
        position: at,
        button: PointerEventButton::Left,
    });
    window.dispatch_event(WindowEvent::PointerReleased {
        position: at,
        button: PointerEventButton::Left,
    });
    pump(150);
}

/// The place `fraction` of the way across the plot, at mid height.
fn across(plot: &ElementHandle, fraction: f32) -> LogicalPosition {
    let (origin, size) = (plot.absolute_position(), plot.size());
    LogicalPosition::new(
        (size.width - 2.0).mul_add(fraction, origin.x + 1.0),
        origin.y + size.height / 2.0,
    )
}

/// Runs a five-angle sweep with the tilt averages; its flattest angle, or `None` when it did
/// not finish.
///
/// A sweep always holds the tier's own angle as a row, so the range has to contain it, else it
/// is a sixth sample. The form's range starts five degrees under that angle: from one degree
/// above its start, the five angles end on the tier's own.
fn five_angle_sweep(ui: &MainWindow) -> Option<f64> {
    let sweep = ui.global::<SweepModel>();
    sweep.invoke_open_dialog();
    pump(300);
    let start: f64 = sweep.get_from_text().trim().parse().ok()?;
    let from = start + 1.0;
    sweep.set_from_text(format!("{from:.2}").into());
    sweep.set_to_text(format!("{:.2}", from + 4.0).into());
    sweep.set_step_text("1".into());
    sweep.set_tilt_average(true);
    sweep.invoke_form_changed();
    pump(100);
    if !sweep.get_form_ok() {
        return None;
    }
    sweep.invoke_run();
    wait_until(Duration::from_secs(300), || {
        sweep.get_has_results() && !sweep.get_running()
    })
    .then_some(from)
}

/// Hover on the second sample, then tap the fourth: the tap selects the fourth, and the
/// footer's button names it and can be pressed.
fn tap_another_sample(ctx: &mut Ctx<'_>, from: f64) -> Option<ElementHandle> {
    let ui = ctx.app.ui().clone_strong();
    let sweep = ui.global::<SweepModel>();
    let Some(plot) = scroll_to_plot(ctx) else {
        ctx.expect(
            false,
            "sweep-tap-plot",
            "the whole chart never came into view between header and footer",
        );
        return None;
    };
    ui.window().dispatch_event(WindowEvent::PointerMoved {
        position: across(&plot, 0.25),
    });
    pump(150);
    ctx.expect(
        sweep.get_hover_row() == 1 && sweep.get_selected_row() == -1,
        "sweep-tap-hover",
        format!(
            "hovering the second sample: hover {}, selected {}",
            sweep.get_hover_row(),
            sweep.get_selected_row()
        ),
    );
    tap(&ui, across(&plot, 0.75));
    let angle = format!("{:.2}\u{b0}", from + 3.0);
    ctx.expect(
        sweep.get_selected_row() == 3 && sweep.get_readout_text().starts_with(&angle),
        "sweep-tap-selects",
        format!(
            "a tap on {angle} selected row {} with readout {:?}",
            sweep.get_selected_row(),
            sweep.get_readout_text()
        ),
    );
    let button = labelled(ctx, AccessibleRole::Button, &format!("Use {angle}"));
    let reachable = button.as_ref().is_some_and(|button| {
        let (at, size) = (button.absolute_position(), button.size());
        button.accessible_enabled() == Some(true)
            && at.x >= 0.0
            && at.y >= 0.0
            && at.x + size.width <= f32::from(SHORT.0)
            && at.y + size.height <= f32::from(SHORT.1)
    });
    ctx.expect(
        reachable,
        "sweep-tap-use-button",
        format!("no enabled button \"Use {angle}\" inside the short window"),
    );
    for (fraction, row) in [(0.0, 0), (1.0, 4), (0.75, 3)] {
        tap(&ui, across(&plot, fraction));
        ctx.expect(
            sweep.get_selected_row() == row,
            "sweep-tap-edges",
            format!(
                "a tap {fraction} across selected row {}, expected {row} (plot from x {} over \
                 {} px, {} rows)",
                sweep.get_selected_row(),
                plot.absolute_position().x,
                plot.size().width,
                sweep.get_rows().row_count()
            ),
        );
    }
    button
}

/// Every figure's column and the Notes column can be scrolled into the card.
fn every_column_is_reachable(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let listed: Vec<String> = ui
        .global::<SweepModel>()
        .get_columns()
        .iter()
        .map(|column| column.title.to_string())
        .collect();
    ctx.expect(
        listed == FIGURES,
        "sweep-columns-complete",
        format!("the sweep lists {listed:?}"),
    );
    let Some((top, _)) = body(ctx) else {
        return;
    };
    wheel(
        &ui,
        LogicalPosition::new(CONTENT_X.0 + 20.0, top + 30.0),
        0.0,
        -3000.0,
    );
    let Some(header_y) =
        labelled(ctx, AccessibleRole::Text, "Status").map(|e| e.absolute_position().y)
    else {
        ctx.expect(
            false,
            "sweep-columns-header",
            "the table header is not in view",
        );
        return;
    };
    let at = LogicalPosition::new(f32::midpoint(CONTENT_X.0, CONTENT_X.1), header_y + 4.0);
    wheel(&ui, at, 3000.0, 0.0);
    let mut missing: Vec<&str> = FIGURES.into_iter().chain(["Notes"]).collect();
    for _ in 0..20 {
        let shown = in_dialog(ctx, AccessibleRole::Text);
        missing.retain(|title| {
            !shown.iter().any(|e| {
                let (origin, size) = (e.absolute_position(), e.size());
                e.accessible_label().as_deref() == Some(*title)
                    && (origin.y - header_y).abs() < 2.0
                    && origin.x >= CONTENT_X.0 - 0.5
                    && origin.x + size.width <= CONTENT_X.1 + 0.5
            })
        });
        wheel(&ui, at, -100.0, 0.0);
    }
    ctx.expect(
        missing.is_empty(),
        "sweep-columns-reachable",
        format!("these columns never scrolled into the card: {missing:?}"),
    );
}

/// Use takes the tapped angle, and one tap is one selection callback.
fn use_and_count(ctx: &mut Ctx<'_>, button: &ElementHandle, from: f64) {
    let ui = ctx.app.ui().clone_strong();
    let before = signed_angles();
    button.invoke_accessible_default_action();
    pump(300);
    let after = signed_angles();
    let changed: Vec<f64> = before
        .iter()
        .zip(&after)
        .filter(|(old, new)| (**old - **new).abs() > 1e-9)
        .map(|(_, new)| new.abs())
        .collect();
    ctx.expect(
        matches!(changed.as_slice(), [angle] if (angle - (from + 3.0)).abs() < 1e-6),
        "sweep-tap-used",
        format!(
            "Use changed {changed:?}, expected one tier at {}",
            from + 3.0
        ),
    );
    let Some(plot) = scroll_to_plot(ctx) else {
        ctx.expect(
            false,
            "sweep-tap-plot",
            "the chart did not come back into view",
        );
        return;
    };
    let calls: Rc<RefCell<Vec<i32>>> = Rc::default();
    let seen = Rc::clone(&calls);
    ui.global::<SweepModel>()
        .on_select_row(move |row| seen.borrow_mut().push(row));
    tap(&ui, across(&plot, 0.5));
    ctx.expect(
        *calls.borrow() == [2],
        "sweep-tap-one-callback",
        format!(
            "one tap on the third sample called select_row with {:?}",
            calls.borrow()
        ),
    );
}

/// A tap on the second sample, then Right with the pointer resting there: the sentence names
/// the angle the key chose. A tap on the fourth sample then puts the selection back.
fn the_keys_take_the_readout(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let sweep = ui.global::<SweepModel>();
    let Some(plot) = scroll_to_plot(ctx) else {
        ctx.expect(false, "sweep-tap-plot", "the chart did not come into view");
        return;
    };
    ui.window().dispatch_event(WindowEvent::PointerMoved {
        position: across(&plot, 0.25),
    });
    tap(&ui, across(&plot, 0.25));
    ctx.press("Right");
    pump(150);
    let angle = usize::try_from(sweep.get_selected_row())
        .ok()
        .and_then(|row| sweep.get_rows().row_data(row))
        .map_or_default(|row| row.angle.to_string());
    let readout = sweep.get_readout_text();
    ctx.expect(
        sweep.get_selected_row() == 2
            && readout.starts_with("Selected: ")
            && readout.contains(&angle),
        "sweep-keys-readout",
        format!("after Right the sentence reads {readout:?} for {angle}"),
    );
    tap(&ui, across(&plot, 0.75));
}

/// Wheels the body down until every text of the legend is found.
fn scroll_to_legend(ctx: &Ctx<'_>, texts: &[String]) -> Vec<ElementHandle> {
    let ui = ctx.app.ui().clone_strong();
    let Some((top, _)) = scroll_to_plot(ctx).and_then(|_| body(ctx)) else {
        return Vec::new();
    };
    let left = f32::midpoint(CONTENT_X.0, CONTENT_X.1);
    for _ in 0..40 {
        let Some((_, bottom)) = body(ctx) else {
            break;
        };
        let found: Vec<ElementHandle> = texts
            .iter()
            .filter_map(|text| labelled(ctx, AccessibleRole::Text, text))
            .filter(|element| {
                let y = element.absolute_position().y;
                y >= top && y + element.size().height <= bottom
            })
            .collect();
        if found.len() == texts.len() {
            return found;
        }
        wheel(&ui, LogicalPosition::new(left, top + 30.0), 0.0, -40.0);
    }
    Vec::new()
}

/// Ten lines on: each legend entry is whole, none covers another, and the pills and the chart
/// stay inside the card.
fn every_line_shows_its_range(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let sweep = ui.global::<SweepModel>();
    for (width, height) in [(1600_u16, 1000_u16), SHORT] {
        ctx.app.set_size(u32::from(width), u32::from(height));
        pump(300);
        let hidden: Vec<i32> = sweep
            .get_columns()
            .iter()
            .filter(|column| !column.shown)
            .map(|column| column.series)
            .collect();
        for series in hidden {
            sweep.invoke_toggle_series(series);
        }
        pump(300);
        let card = (f32::from(width) - 48.0).min(1000.0);
        let right = f32::midpoint(f32::from(width), card) - 16.0;
        let left = right - card + 32.0;
        let texts: Vec<String> = sweep
            .get_legend()
            .iter()
            .map(|item| item.text.to_string())
            .collect();
        let shown = scroll_to_legend(ctx, &texts);
        ctx.expect(
            texts.len() == 10 && shown.len() == 10,
            "sweep-legend",
            format!("{} of the entries {texts:?} are shown", shown.len()),
        );
        let mut boxes: Vec<(f32, f32, f32, f32)> = Vec::new();
        for element in &shown {
            let (at, size) = (element.absolute_position(), element.size());
            let overlaps = boxes.iter().any(|&(x, y, w, h)| {
                at.x < x + w && x < at.x + size.width && at.y < y + h && y < at.y + size.height
            });
            ctx.expect(
                (100.0..=186.0).contains(&size.width)
                    && !overlaps
                    && at.x >= left - 0.5
                    && at.x + size.width <= right + 0.5,
                "sweep-legend-place",
                format!("an entry at x {} is {} px wide", at.x, size.width),
            );
            boxes.push((at.x, at.y, size.width, size.height));
        }
        let mut parts: Vec<ElementHandle> = FIGURES
            .iter()
            .filter_map(|title| labelled(ctx, AccessibleRole::Button, title))
            .collect();
        parts.extend(labelled(ctx, AccessibleRole::Slider, "Angle on the Chart"));
        for element in parts {
            let end = element.absolute_position().x + element.size().width;
            ctx.expect(
                end <= right + 0.5,
                "sweep-chart-inside",
                format!("an element ends at x {end}, the card at {right}"),
            );
        }
    }
}

/// Fails when the tap reuses a cached hover (the hovered second sample is
/// selected), when the footer is clipped, or when a column cannot be scrolled to.
pub(super) fn dialogs_sweep_chart_tap(ctx: &mut Ctx<'_>) {
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    ctx.wait_for(
        "the new design's first solve ends",
        Duration::from_secs(60),
        || !editor.get_solve_running(),
    );
    ctx.app.set_size(u32::from(SHORT.0), u32::from(SHORT.1));
    pump(300);
    let Some(from) = five_angle_sweep(&ui) else {
        ctx.expect(false, "sweep-tap-run", "the five-angle sweep did not run");
        return;
    };
    pump(300);
    if let Some(button) = tap_another_sample(ctx, from) {
        every_column_is_reachable(ctx);
        // Before `use_and_count`, which puts a recorder in the place of the selection handler.
        the_keys_take_the_readout(ctx);
        use_and_count(ctx, &button, from);
        every_line_shows_its_range(ctx);
    }
    ctx.press("Escape");
    pump(200);
    ctx.check_health("Angle Sweep chart tapped in a short window");
}
