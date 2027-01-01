//! `states_and_series_are_not_interchangeable`: the binding of each series to its name, stroke,
//! color, hover row and switch, and the state without further curves.

use super::{
    ADDED, BOXES, added_value, close_dialog, dialog, drawn, expect_drawn, hover, listed,
    model_curves, open_dialog, press, rated_value, scroll_body, set_switches, stroke_of,
};
use crate::{
    scenarios::color_intent::tile_enabled,
    support::{Ctx, app::pump},
};
use pleochroma_cut::{MainWindow, TiltExtraCurves, TiltModel, TiltToWindowState};
use slint::{ComponentHandle, Model, platform::WindowEvent};

/// The model's twelve entries hold their own name, stroke and color.
fn model_binding(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let curves = model_curves(ui);
    ctx.expect(
        curves.len() == ADDED.len(),
        "tilt-series-count",
        "not 12 series",
    );
    for (added, curve) in ADDED.iter().zip(&curves) {
        let strokes: Vec<String> = curve.curve.strokes.iter().map(Into::into).collect();
        let want: Vec<String> = (0..4).map(|axis| stroke_of(added.column, axis)).collect();
        ctx.expect(
            curve.name.as_str() == added.name && strokes == want && curve.curve.dash == added.dash,
            "tilt-series-bound",
            format!("{:?} holds {:?} {strokes:?}", added.name, curve.name),
        );
    }
    let ink = |name: &str| {
        curves
            .iter()
            .find(|curve| curve.name.as_str() == name)
            .map(|curve| curve.ink)
    };
    // A variant of a line has its color.
    for (one, other) in [
        ("Brilliance, walk-around", "Brilliance, table"),
        ("Windowing, walk-around", "Windowing, table"),
        ("Head Shadow", "Head Shadow, table"),
        (
            "Brightness, even dome, 10\u{b0} head",
            "Brightness, even dome, table",
        ),
        (
            "Brightness, fading dome, 10\u{b0} head",
            "Brightness, fading dome, table",
        ),
    ] {
        ctx.expect(
            ink(one).is_some() && ink(one) == ink(other),
            "tilt-series-ink",
            format!("{one:?} and {other:?} differ in color"),
        );
    }
    let own: Vec<_> = [
        "Head Shadow",
        "Brilliance, walk-around",
        "Windowing, walk-around",
        "Extinction, walk-around",
        "Brilliance, no head",
        "Brightness, even dome, 10\u{b0} head",
        "Brightness, fading dome, 10\u{b0} head",
    ]
    .into_iter()
    .map(ink)
    .collect();
    for (index, color) in own.iter().enumerate() {
        ctx.expect(
            !own[..index].contains(color),
            "tilt-series-ink-distinct",
            format!("two families of curves share a color: {own:?}"),
        );
    }
}

/// Every hover row on both halves of all four axes, and the badges of the axis.
fn hover_rows(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let chips = [
        "0\u{b0} (length)",
        "45\u{b0}",
        "90\u{b0} (width)",
        "135\u{b0}",
    ];
    for (axis, chip) in chips.into_iter().enumerate() {
        scroll_body(ctx, false);
        press(ctx, chip);
        // The badges read index 90, which belongs to the negative half of the fed curves.
        for (channel, name) in ["Brilliance", "Windowing", "Extinction"].iter().enumerate() {
            let value = format!("{}%", rated_value(channel, axis, 0));
            ctx.expect(
                dialog(ctx).has(&value),
                "tilt-series-badge",
                format!("axis {chip}: the {name} badge does not read {value}"),
            );
        }
        scroll_body(ctx, true);
        for (degrees, half) in [(-30.0, 0), (30.0, 1)] {
            hover(ctx, ui, degrees);
            let view = dialog(ctx);
            let rated = ["Brilliance", "Windowing", "Extinction"]
                .iter()
                .enumerate()
                .map(|(channel, name)| format!("{name} {}%", rated_value(channel, axis, half)));
            let further = ADDED.iter().enumerate().map(|(index, added)| {
                format!("{} {}%", added.name, added_value(index, axis, half))
            });
            let missing: Vec<String> = rated.chain(further).filter(|row| !view.has(row)).collect();
            ctx.expect(
                missing.is_empty(),
                "tilt-series-hover",
                format!("axis {chip} at {degrees} degrees lacks the rows {missing:?}"),
            );
        }
        ui.window().dispatch_event(WindowEvent::PointerExited);
        pump(100);
    }
}

/// A sweep without further curves: the switches are off duty with a reason, nothing is drawn.
fn without_further_curves(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let tilt = ui.global::<TiltModel>();
    set_switches(ui, [true; 4]);
    tilt.set_extra_curves(TiltExtraCurves::default());
    tilt.set_tilt_to_window_state(TiltToWindowState::Unavailable);
    scroll_body(ctx, false);
    for (loading, stale, reason) in [
        (false, false, "This sweep has no further curves."),
        (
            true,
            false,
            "Available once the sweep of the current stone has finished.",
        ),
        (
            false,
            true,
            "The curves shown belong to an earlier stone. Recompute to get these.",
        ),
    ] {
        tilt.set_extra_axes_loading(loading);
        tilt.set_curves_stale(stale);
        pump(250);
        ctx.expect(
            dialog(ctx).has(reason),
            "tilt-series-reason",
            format!("loading {loading}, stale {stale}: no line says {reason:?}"),
        );
        for label in BOXES {
            let enabled = tile_enabled(ctx.app, label);
            ctx.expect(
                enabled == Some(false),
                "tilt-series-disabled",
                format!("{label:?} is {enabled:?} without further curves"),
            );
        }
        ctx.expect(
            drawn(ui).is_empty() && listed(ctx).is_empty(),
            "tilt-series-empty",
            format!("curves stay without data: {:?}", drawn(ui)),
        );
    }
}

/// The scenario: the model, the sixteen switch combinations, the hover rows and the state
/// without further curves.
pub(super) fn run(ctx: &mut Ctx<'_>) {
    let ui = open_dialog(ctx, None);
    model_binding(ctx, &ui);
    for bits in 0..16_u8 {
        let on = [0, 1, 2, 3].map(|bit| bits & (1 << bit) != 0);
        set_switches(&ui, on);
        expect_drawn(ctx, &ui, on, "tilt-series-combination");
    }
    set_switches(&ui, [true; 4]);
    hover_rows(ctx, &ui);
    without_further_curves(ctx, &ui);
    close_dialog(&ui);
}
