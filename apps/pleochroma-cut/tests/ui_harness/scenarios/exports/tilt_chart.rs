//! Scenarios: the tilt chart and the controls under it follow the pointer and the sweep.

use crate::scenarios::{
    Scenario,
    editor::{Card, show_edit_tab, template_design},
    existing_install,
    tilt_dialog_figures::press_for_effect,
};
use crate::support::{
    Ctx, HarnessApp,
    app::{DEFAULT_SIZE, pump},
    reach,
    waits::WORKER,
};
use pleochroma_cut::{MainWindow, TiltModel, harness_support};
use slint::{ComponentHandle, Model, ModelRc, VecModel, platform::WindowEvent};
use uiprobe::AccessibleRole;

/// The labels under the tilt chart as a screen reader hears them, from left to right.
const TICK_LABELS: [&str; 7] = [
    "-90° (edge-on)",
    "-60°",
    "-30°",
    "0° (table-up)",
    "30°",
    "60°",
    "90° (edge-on)",
];

/// The scenarios of this file.
pub(super) fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "tilt_chart_readout_gives_three_values_at_the_pole",
            seed: existing_install,
            run: chart_readout_gives_three_values_at_the_pole,
        },
        Scenario {
            name: "tilt_chart_tick_labels_sit_at_the_plot_edges",
            seed: existing_install,
            run: chart_tick_labels_sit_at_the_plot_edges,
        },
        Scenario {
            name: "tilt_dialog_copy_and_inspect_wait_for_a_ready_result",
            seed: existing_install,
            run: copy_and_inspect_wait_for_a_ready_result,
        },
        Scenario {
            name: "tilt_chart_the_first_hover_request_names_its_pose",
            seed: existing_install,
            run: the_first_hover_request_names_its_pose,
        },
        Scenario {
            name: "tilt_chart_axis_switch_requests_the_preview_again",
            seed: existing_install,
            run: axis_switch_requests_the_preview_again,
        },
        Scenario {
            name: "tilt_chart_an_open_inspection_stays_in_place",
            seed: existing_install,
            run: an_open_inspection_stays_in_place_over_real_pictures,
        },
    ]
}

/// Four axes of 181 samples: axis 0 is `first`, the others a constant 5.
fn axes(first: &[f32; 181]) -> ModelRc<ModelRc<f32>> {
    let rows: Vec<ModelRc<f32>> = (0..4)
        .map(|axis| {
            let samples = if axis == 0 {
                first.to_vec()
            } else {
                vec![5.0; 181]
            };
            ModelRc::new(VecModel::from(samples))
        })
        .collect();
    ModelRc::new(VecModel::from(rows))
}

/// Opens the tilt dialog on a finished, current sweep whose axis-0 brilliance is 0 everywhere
/// except 10 % at +89 deg and 90 % at +90 deg.
fn open_ready_dialog(ctx: &Ctx<'_>) -> MainWindow {
    ctx.app.set_size(1400, 1100);
    let ui: MainWindow = ctx.app.ui().clone_strong();
    let tilt = ui.global::<TiltModel>();
    let mut brilliance = [0.0_f32; 181];
    brilliance[179] = 10.0;
    brilliance[180] = 90.0;
    tilt.set_graph_brilliance_extra_axes(axes(&brilliance));
    tilt.set_graph_extinction_extra_axes(axes(&[0.0; 181]));
    tilt.set_graph_windowing_extra_axes(axes(&[0.0; 181]));
    tilt.set_extra_axes_loading(false);
    tilt.set_curves_stale(false);
    tilt.set_dialog_open(true);
    pump(400);
    ui
}

/// The chart's rectangle in window coordinates: `(x, y, width, height)`.
pub(in crate::scenarios) fn chart_rect(app: &HarnessApp) -> Option<(f32, f32, f32, f32)> {
    app.main_view()
        .elements()
        .into_iter()
        .find(|e| {
            e.accessible_role() == Some(AccessibleRole::Image)
                && e.accessible_label()
                    .is_some_and(|label| label.starts_with("Tilt performance chart"))
        })
        .map(|e| {
            let at = e.absolute_position();
            let size = e.size();
            (at.x, at.y, size.width, size.height)
        })
}

/// Puts the pointer on the plot at the fraction `frac` of its width (0 = -90 deg, 1 = +90 deg).
pub(in crate::scenarios) fn hover_plot(ui: &MainWindow, chart: (f32, f32, f32, f32), frac: f32) {
    let plot_width = chart.2 - 44.0;
    // The very edge belongs to the next element: stay half a pixel inside, which is far less than
    // the half degree the readout snaps to.
    let inside = if frac >= 1.0 { 0.5 } else { 0.0 };
    let x = chart.0 + 32.0 + plot_width.mul_add(frac, -inside);
    let y = chart.1 + 10.0 + 70.0;
    let window = ui.window();
    window.dispatch_event(WindowEvent::PointerExited);
    pump(50);
    for step in [0.0_f32, 1.0] {
        window.dispatch_event(WindowEvent::PointerMoved {
            position: slint::LogicalPosition::new(step.mul_add(0.001, x), y),
        });
        pump(150);
    }
}

/// The brilliance row of the hover card ("Brilliance 50%"), if shown.
fn brilliance_readout(app: &HarnessApp) -> Option<String> {
    app.main_view().labels().into_iter().find(|label| {
        label.strip_prefix("Brilliance ").is_some_and(|rest| {
            rest.ends_with('%') && rest.starts_with(|c: char| c.is_ascii_digit())
        })
    })
}

/// The readout at +89, +89.5 and +90 deg gives three different values (10, 50 and 90 percent on
/// the planted samples). Fails when the pointer snaps to whole degrees or +89 is answered with
/// sample 180.
fn chart_readout_gives_three_values_at_the_pole(ctx: &mut Ctx<'_>) {
    let ui = open_ready_dialog(ctx);
    let Some(chart) = chart_rect(ctx.app) else {
        ctx.expect(false, "chart-shown", "the tilt chart is not shown");
        return;
    };
    let mut seen = Vec::new();
    for (degrees, wanted) in [(89.0_f32, 10), (89.5, 50), (90.0, 90)] {
        hover_plot(&ui, chart, (degrees + 90.0) / 180.0);
        let readout = brilliance_readout(ctx.app);
        ctx.expect(
            readout.as_deref() == Some(format!("Brilliance {wanted}%").as_str()),
            "pole-readout",
            format!("at {degrees} deg the readout is {readout:?}, not {wanted} percent"),
        );
        seen.push(readout);
    }
    ctx.expect(
        seen[0] != seen[1] && seen[1] != seen[2] && seen[0] != seen[2],
        "three-distinct-values",
        format!("the readouts at +89, +89.5 and +90 are not three distinct values: {seen:?}"),
    );
    ui.window().dispatch_event(WindowEvent::PointerExited);
    ui.global::<TiltModel>().set_dialog_open(false);
    pump(200);
}

/// The left edge and the width of the first text of the main window labelled `text`.
fn label_span(app: &HarnessApp, text: &str) -> Option<(f32, f32)> {
    app.main_view()
        .elements()
        .into_iter()
        .find(|e| {
            e.accessible_role() == Some(AccessibleRole::Text)
                && e.accessible_label().as_deref() == Some(text)
        })
        .map(|e| (e.absolute_position().x, e.size().width))
}

/// The first tick label starts at the plot's left edge and the last one ends at its right edge.
/// Fails when the labels float at the centres of equal-width cells.
fn chart_tick_labels_sit_at_the_plot_edges(ctx: &mut Ctx<'_>) {
    let ui = open_ready_dialog(ctx);
    let Some(chart) = chart_rect(ctx.app) else {
        ctx.expect(false, "chart-shown", "the tilt chart is not shown");
        return;
    };
    let first = label_span(ctx.app, TICK_LABELS[0]);
    let last = label_span(ctx.app, TICK_LABELS[6]);
    if !ctx.expect(
        first.is_some() && last.is_some(),
        "tick-labels-shown",
        "the end tick labels are not shown",
    ) {
        return;
    }
    if let (Some((first_x, _)), Some((last_x, last_width))) = (first, last) {
        ctx.expect(
            (first_x - (chart.0 + 32.0)).abs() <= 1.5,
            "first-tick-at-left-edge",
            format!(
                "the first label starts at {first_x}, the plot's left edge is {}",
                chart.0 + 32.0
            ),
        );
        let right_edge = chart.0 + chart.2 - 12.0;
        ctx.expect(
            (last_x + last_width - right_edge).abs() <= 1.5,
            "last-tick-at-right-edge",
            format!(
                "the last label ends at {}, the plot's right edge is {right_edge}",
                last_x + last_width
            ),
        );
    }
    // The smallest width: the end labels drop their words, so no label runs into the next. The
    // captions wrap there, so the chart's foot is only in view at the end of the body.
    ctx.app.set_size(640, 1100);
    pump(300);
    crate::scenarios::tilt_dialog_figures::scroll_body(ctx, true);
    let spans: Vec<(f32, f32)> = TICK_LABELS
        .into_iter()
        .filter_map(|label| label_span(ctx.app, label))
        .map(|(x, width)| (x, x + width))
        .collect();
    ctx.expect(
        spans.len() == TICK_LABELS.len()
            && spans.windows(2).all(|pair| pair[0].1 + 2.0 <= pair[1].0),
        "tick-labels-apart",
        format!("at 640 px the labels span {spans:?}"),
    );
    ctx.app.set_size(DEFAULT_SIZE.0, DEFAULT_SIZE.1);
    ui.global::<TiltModel>().set_dialog_open(false);
    pump(200);
}

const COPY_TILT: &str = "Copy Measured Tilt Data";
const DIAGNOSTICS: &str = "Optical Diagnostics at Hovered Pose";

/// Copy, Inspect and the diagnostics option are enabled for a finished, current sweep and
/// disabled while the sweep reloads or its inputs changed. Fails when they are enabled as soon
/// as the first axes arrive.
fn copy_and_inspect_wait_for_a_ready_result(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    ctx.app.set_size(1400, 1100);
    let ui = ctx.app.ui().clone_strong();
    let tilt = ui.global::<TiltModel>();
    tilt.invoke_toggle_dialog();
    if !ctx.wait_for("a current measured tilt sweep is ready", WORKER, || {
        !tilt.get_extra_axes_loading()
            && !tilt.get_curves_stale()
            && measured_axes(&tilt).iter().all(|axes| axes.row_count() == 4)
    }) {
        return;
    }
    let controls = [
        (COPY_TILT, AccessibleRole::Button),
        ("Inspect This Angle", AccessibleRole::Button),
        (DIAGNOSTICS, AccessibleRole::Checkbox),
    ];
    for (label, role) in controls {
        let state = enabled_in_graph(ctx.app, label, role);
        ctx.expect(
            state == Some(true),
            "ready-enabled",
            format!("{label:?} is {state:?} on a ready sweep"),
        );
    }
    verify_copy(ctx, &tilt);
    verify_diagnostics(ctx, &tilt);
    tilt.set_curves_stale(true);
    pump(250);
    for (label, role) in controls {
        let state = enabled_in_graph(ctx.app, label, role);
        ctx.expect(
            state == Some(false),
            "stale-disabled",
            format!("{label:?} is {state:?} on a stale sweep"),
        );
    }
    tilt.set_curves_stale(false);
    tilt.set_extra_axes_loading(true);
    pump(250);
    for (label, role) in controls {
        let state = enabled_in_graph(ctx.app, label, role);
        ctx.expect(
            state == Some(false),
            "loading-disabled",
            format!("{label:?} is {state:?} while the sweep reloads"),
        );
    }
    tilt.set_extra_axes_loading(false);
    tilt.set_dialog_open(false);
    pump(200);
}

fn enabled_in_graph(app: &HarnessApp, label: &str, role: AccessibleRole) -> Option<bool> {
    let view = app.main_view();
    let graph = view
        .root
        .query_descendants()
        .match_inherits("PerformanceGraphDialog")
        .find_first()?;
    let mut matching = graph.query_descendants().find_all().into_iter().filter(|element| {
        element.accessible_role() == Some(role)
            && element.accessible_label().as_deref() == Some(label)
            && view.spot(element).click_point().is_some()
    });
    let enabled = matching.next()?.accessible_enabled() != Some(false);
    matching.next().is_none().then_some(enabled)
}

fn measured_axes(tilt: &TiltModel<'_>) -> [ModelRc<ModelRc<f32>>; 3] {
    [
        tilt.get_graph_brilliance_extra_axes(),
        tilt.get_graph_windowing_extra_axes(),
        tilt.get_graph_extinction_extra_axes(),
    ]
}

/// Checks the single clipboard write against the measured values and their axis and angle.
fn measured_copy_matches(csv: &str, tilt: &TiltModel<'_>) -> bool {
    const HEADER: &str =
        "Tilt from table-up (\u{b0}),Axis azimuth (\u{b0}),Brilliance (%),Windowing (%),Extinction (%)";
    let mut lines = csv.lines();
    let Some(header) = lines.next() else {
        return false;
    };
    if header != HEADER && !header.strip_prefix(HEADER).is_some_and(|rest| rest.starts_with(',')) {
        return false;
    }
    let axes = measured_axes(tilt);
    for (axis, azimuth) in [0, 45, 90, 135].into_iter().enumerate() {
        let [Some(brilliance), Some(windowing), Some(extinction)] =
            axes.each_ref().map(|channel| channel.row_data(axis))
        else {
            return false;
        };
        if [brilliance.row_count(), windowing.row_count(), extinction.row_count()] != [181; 3] {
            return false;
        }
        for (offset, angle) in (-90..=90).enumerate() {
            let [Some(b), Some(w), Some(e)] =
                [&brilliance, &windowing, &extinction].map(|channel| channel.row_data(offset))
            else {
                return false;
            };
            let Some(line) = lines.next() else {
                return false;
            };
            let expected = format!("{angle},{azimuth},{b:.1},{w:.1},{e:.1}");
            if line != expected
                && !line.strip_prefix(expected.as_str()).is_some_and(|rest| rest.starts_with(','))
            {
                return false;
            }
        }
    }
    lines.next().is_none()
}

fn verify_copy(ctx: &mut Ctx<'_>, tilt: &TiltModel<'_>) {
    drop(harness_support::take_clipboard_writes());
    let press = match press_for_effect(ctx.app, COPY_TILT, AccessibleRole::Button) {
        Ok(press) => press,
        Err(why) => {
            ctx.expect(false, "tilt-copy-pressed", why);
            return;
        }
    };
    let mut writes = Vec::new();
    let received = reach("Copy Measured Tilt Data writes to the clipboard", WORKER, || {
        writes.extend(harness_support::take_clipboard_writes());
        !writes.is_empty()
    });
    pump(250);
    writes.extend(harness_support::take_clipboard_writes());
    if ctx.expect(
        received.is_ok() && matches!(writes.as_slice(), [csv] if measured_copy_matches(csv, tilt)),
        "tilt-copy-matches-sweep",
        format!(
            "clipboard outcome {received:?}, {} writes, line counts {:?}; wanted one copy of all 724 current readings",
            writes.len(),
            writes.iter().map(|csv| csv.lines().count()).collect::<Vec<_>>(),
        ),
    ) {
        press.verified();
    }
}

fn verify_diagnostics(ctx: &mut Ctx<'_>, tilt: &TiltModel<'_>) {
    const STATUS: &str = "Draft optical diagnostics model ";
    if !ctx.expect(
        !tilt.get_hover_diagnostics() && !tilt.get_hover_status().starts_with(STATUS),
        "tilt-diagnostics-before",
        "the hovered pose must start without optical diagnostics",
    ) {
        return;
    }
    let before = (tilt.get_hover_axis(), tilt.get_hover_tilt());
    let press = match press_for_effect(ctx.app, DIAGNOSTICS, AccessibleRole::Checkbox) {
        Ok(press) => press,
        Err(why) => {
            ctx.expect(false, "tilt-diagnostics-pressed", why);
            return;
        }
    };
    let result = reach("the hovered pose with optical diagnostics answers", WORKER, || {
        !tilt.get_hover_pending() && !tilt.get_hover_status().is_empty()
    });
    let shown = (tilt.get_hover_axis(), tilt.get_hover_tilt());
    let status = tilt.get_hover_status();
    if ctx.expect(
        result.is_ok()
            && tilt.get_hover_diagnostics()
            && tilt.get_hover_ready()
            && status.starts_with(STATUS)
            && tilt.get_hover_preview_image().to_rgba8().is_some_and(|image| !image.as_bytes().is_empty())
            && before.0 == shown.0
            && before.1.to_bits() == shown.1.to_bits(),
        "tilt-diagnostics-picture",
        format!("the diagnostic preview was {result:?}, hover {before:?} then {shown:?}, status {status:?}"),
    ) {
        press.verified();
    }
}

/// The first move onto the plot asks for the picture of the hovered axis and angle. Fails when
/// the hover card asks only after a change.
fn the_first_hover_request_names_its_pose(ctx: &mut Ctx<'_>) {
    let ui = open_ready_dialog(ctx);
    let Some(chart) = chart_rect(ctx.app) else {
        ctx.expect(false, "chart-shown", "the tilt chart is not shown");
        return;
    };
    let tilt = ui.global::<TiltModel>();
    // Values no hover at 45 degrees on the first axis can leave behind.
    tilt.set_hover_axis(3);
    tilt.set_hover_tilt(77.0);
    ui.window().dispatch_event(WindowEvent::PointerMoved {
        position: slint::LogicalPosition::new(
            (chart.2 - 44.0).mul_add(0.75, chart.0 + 32.0),
            chart.1 + 80.0,
        ),
    });
    pump(150);
    let readout = brilliance_readout(ctx.app);
    ctx.expect(readout.is_some(), "card-shown", "the hover card is not shown");
    ctx.expect(
        tilt.get_hover_axis() == 0 && (tilt.get_hover_tilt() - 45.0).abs() < 0.01,
        "first-request-names-its-pose",
        format!(
            "the hover request named axis {} at {} degrees, not axis 0 at 45",
            tilt.get_hover_axis(),
            tilt.get_hover_tilt()
        ),
    );
    ui.window().dispatch_event(WindowEvent::PointerExited);
    tilt.set_dialog_open(false);
    pump(200);
}

/// With the inspection open a press on the plot asks for a new picture, and the chart stays where
/// it is while it is traced and when it lands. Fails when the picture leaves the dialog for the
/// time of the trace.
fn an_open_inspection_stays_in_place_over_real_pictures(ctx: &mut Ctx<'_>) {
    let ui = open_ready_dialog(ctx);
    let tilt = ui.global::<TiltModel>();
    let pressed = crate::scenarios::color_intent::press_any(ctx.app, "Inspect This Angle");
    if !ctx.expect(pressed, "inspect-pressed", "Inspect This Angle is not there") {
        return;
    }
    if !ctx.wait_for(
        "the inspected picture is ready",
        std::time::Duration::from_secs(120),
        || tilt.get_hover_ready(),
    ) {
        return;
    }
    // The frame pushes the chart below the fold: bring its foot into view.
    crate::scenarios::dialogs::scroll_dialog_until_visible(
        ctx.app,
        "PerformanceGraphDialog",
        TICK_LABELS[0],
    );
    let Some(before) = chart_rect(ctx.app) else {
        ctx.expect(false, "chart-shown", "the tilt chart is not shown");
        return;
    };
    let position = slint::LogicalPosition::new(
        (before.2 - 44.0).mul_add(0.6, before.0 + 32.0),
        before.1 + 80.0,
    );
    let button = slint::platform::PointerEventButton::Left;
    let window = ui.window();
    window.dispatch_event(WindowEvent::PointerMoved { position });
    window.dispatch_event(WindowEvent::PointerPressed { position, button });
    window.dispatch_event(WindowEvent::PointerReleased { position, button });

    let asked = chart_rect(ctx.app).map(|rect| rect.1);
    ctx.expect(
        !tilt.get_hover_ready() && tilt.get_hover_status() == "Updating",
        "inspect-updating",
        format!(
            "at once: ready {}, status {:?}",
            tilt.get_hover_ready(),
            tilt.get_hover_status()
        ),
    );
    ctx.expect(
        asked == Some(before.1),
        "chart-stands-while-tracing",
        format!("the chart was at {} and is at {asked:?}", before.1),
    );
    if !ctx.wait_for(
        "the next inspected picture is ready",
        std::time::Duration::from_secs(120),
        || tilt.get_hover_ready(),
    ) {
        return;
    }
    pump(200);
    let landed = chart_rect(ctx.app).map(|rect| rect.1);
    ctx.expect(
        landed == Some(before.1) && !tilt.get_hover_pending(),
        "chart-stands-after-landing",
        format!("the chart was at {} and is at {landed:?}", before.1),
    );
    window.dispatch_event(WindowEvent::PointerExited);
    tilt.set_dialog_open(false);
    pump(200);
}

/// With the pointer still on the plot, switching the plotted axis asks for the preview of the
/// new axis. Fails when the request follows a change of angle only.
fn axis_switch_requests_the_preview_again(ctx: &mut Ctx<'_>) {
    let ui = open_ready_dialog(ctx);
    let Some(chart) = chart_rect(ctx.app) else {
        ctx.expect(false, "chart-shown", "the tilt chart is not shown");
        return;
    };
    hover_plot(&ui, chart, 0.75);
    let tilt = ui.global::<TiltModel>();
    let pressed = crate::scenarios::color_intent::press_any(ctx.app, "45°");
    ctx.expect(pressed, "axis-chip", "the 45 degree axis chip is not there");
    pump(300);
    ctx.expect(
        tilt.get_hover_axis() == 1,
        "axis-switch-requests-again",
        format!(
            "after the axis switch the last hover request names axis {}",
            tilt.get_hover_axis()
        ),
    );
    ui.window().dispatch_event(WindowEvent::PointerExited);
    tilt.set_dialog_open(false);
    pump(200);
}
