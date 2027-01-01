//! Scenarios: the figures of the tilt dialog.
//!
//! The dialog's model is fed by hand: every curve, axis and signed half holds its own number, so
//! a row, a legend entry or a stroke that reads another series shows another number or text.
//!
//! - `tilt_dialog_labels_and_hints_have_their_wording`: the three pill labels, their hints and
//!   "Face-Up Extinction".
//! - `the_caption_names_the_rated_motion`: the sentence on the motion and the one on the hover
//!   picture.
//! - `head_shadow_is_advanced_only_and_adds_one_curve`,
//!   `compare_motions_is_advanced_only_and_adds_three_dashed_curves`,
//!   `compare_skies_is_advanced_only_and_adds_three_dashed_curves`: each switch, its curves, and
//!   leaving Advanced.
//! - `table_only_adds_a_dotted_twin_for_each_shown_curve_that_has_one`: two twins alone, five
//!   with the head shadow and the skies, and the channel pills.
//! - `a_table_curve_leaves_a_gap_where_the_value_is_minus_one`: no hover row without a reading,
//!   a measured zero stays.
//! - `tilt_to_window_badge_distinguishes_never_and_a_crossing_at_ninety`.
//! - `states_and_series_are_not_interchangeable`: every series on both halves of all four axes,
//!   the sixteen combinations of the switches, and a sweep without further curves.

mod every_series;

use super::{
    Scenario,
    aset_figures::set_interface,
    existing_install,
    exports::{chart_rect, hover_plot},
};
use crate::support::{Ctx, HarnessApp, WindowView, app::pump, driving, effects::Credit};
use pleochroma_cut::{
    MainWindow, TiltExtraCurve, TiltExtraCurves, TiltModel, TiltOverlayCurve, TiltOverlayModel,
    TiltToWindowState,
};
use slint::{
    ComponentHandle, LogicalPosition, Model, ModelRc, SharedString, VecModel, platform::WindowEvent,
};
use uiprobe::{AccessibleRole, ElementHandle, targeting::scroll_into_view_plan};

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    let scenario = |name, run: fn(&mut Ctx<'_>)| Scenario {
        name,
        seed: existing_install,
        run,
    };
    vec![
        scenario("tilt_dialog_labels_and_hints_have_their_wording", labels),
        scenario("the_caption_names_the_rated_motion", caption),
        scenario(
            "head_shadow_is_advanced_only_and_adds_one_curve",
            head_shadow,
        ),
        scenario(
            "compare_motions_is_advanced_only_and_adds_three_dashed_curves",
            motions,
        ),
        scenario(
            "compare_skies_is_advanced_only_and_adds_three_dashed_curves",
            skies,
        ),
        scenario(
            "table_only_adds_a_dotted_twin_for_each_shown_curve_that_has_one",
            table_twins,
        ),
        scenario(
            "a_table_curve_leaves_a_gap_where_the_value_is_minus_one",
            table_gap,
        ),
        scenario(
            "tilt_to_window_badge_distinguishes_never_and_a_crossing_at_ninety",
            badge,
        ),
        scenario(
            "states_and_series_are_not_interchangeable",
            every_series::run,
        ),
    ]
}

/// One added curve: its name, its column of the sixteen, its line style and the switches it
/// needs (head shadow, motions, skies, table).
struct Added {
    name: &'static str,
    column: usize,
    dash: i32,
    needs: [bool; 4],
}

const fn added(name: &'static str, column: usize, dash: i32, needs: [bool; 4]) -> Added {
    Added {
        name,
        column,
        dash,
        needs,
    }
}

const HEAD: [bool; 4] = [true, false, false, false];
const MOTIONS: [bool; 4] = [false, true, false, false];
const SKIES: [bool; 4] = [false, false, true, false];
const TABLE: [bool; 4] = [false, false, false, true];
const TABLE_HEAD: [bool; 4] = [true, false, false, true];
const TABLE_SKIES: [bool; 4] = [false, false, true, true];

/// The twelve curves the switches can add, in the order of the dialog's model.
const ADDED: [Added; 12] = [
    added("Head Shadow", 1, 0, HEAD),
    added("Brilliance, walk-around", 6, 1, MOTIONS),
    added("Windowing, walk-around", 7, 1, MOTIONS),
    added("Extinction, walk-around", 8, 1, MOTIONS),
    added("Brilliance, no head", 5, 2, SKIES),
    added("Brightness, even dome, 10\u{b0} head", 9, 3, SKIES),
    added("Brightness, fading dome, 10\u{b0} head", 10, 4, SKIES),
    added("Brilliance, table", 11, 5, TABLE),
    added("Windowing, table", 12, 5, TABLE),
    added("Head Shadow, table", 13, 5, TABLE_HEAD),
    added("Brightness, even dome, table", 14, 5, TABLE_SKIES),
    added("Brightness, fading dome, table", 15, 5, TABLE_SKIES),
];

const BOXES: [&str; 4] = [
    "Head Shadow %",
    "Compare Motions",
    "Compare Skies",
    "Table Only",
];

/// The percentage of added curve `index` on `axis` and half `half` (0 negative tilts, 1
/// positive): `8 * index + 2 * axis + half + 1`, so all 96 numbers differ.
fn added_value(index: usize, axis: usize, half: usize) -> u16 {
    u16::try_from(8 * index + 2 * axis + half + 1).expect("below 100")
}

/// The percentage of rated channel `channel` (0 Brilliance, 1 Windowing, 2 Extinction).
fn rated_value(channel: usize, axis: usize, half: usize) -> u16 {
    u16::try_from(11 + 20 * channel + 2 * axis + half).expect("below 100")
}

fn rows<T: Clone + 'static>(values: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(values))
}

/// The stroke of one column and axis in the fed model: a path that names both.
fn stroke_of(column: usize, axis: usize) -> String {
    format!("M {column} {axis} L {column} 100")
}

/// The fed curve of one column: `value(axis, offset)` over the 181 tilts.
fn curve(column: usize, dash: i32, value: &dyn Fn(usize, usize) -> f32) -> TiltExtraCurve {
    let values = (0..4)
        .map(|axis| rows((0..181).map(|offset| value(axis, offset)).collect()))
        .collect();
    let strokes: Vec<SharedString> = (0..4).map(|axis| stroke_of(column, axis).into()).collect();
    TiltExtraCurve {
        values: rows(values),
        strokes: rows(strokes),
        dash,
    }
}

/// The twelve fed curves. `lack` names a tilt of the first table curve without a reading.
fn fed_extras(lack: Option<usize>) -> TiltExtraCurves {
    let of = |column: usize| {
        let index = ADDED.iter().position(|added| added.column == column);
        let dash = index.map_or(0, |index| ADDED[index].dash);
        curve(column, dash, &move |axis, offset| {
            if column == 11 && lack == Some(offset) {
                return -1.0;
            }
            if column == 11 && lack.is_some() && offset == 60 {
                return 0.0;
            }
            index.map_or(99.0, |index| {
                f32::from(added_value(index, axis, usize::from(offset > 90)))
            })
        })
    };
    TiltExtraCurves {
        head_shadow: of(1),
        open_brilliance: of(5),
        other_brilliance: of(6),
        other_windowing: of(7),
        other_extinction: of(8),
        even_brightness: of(9),
        fading_brightness: of(10),
        table_brilliance: of(11),
        table_windowing: of(12),
        table_head_shadow: of(13),
        even_table_brightness: of(14),
        fading_table_brightness: of(15),
    }
}

/// The three rated curves of the four axes.
fn rated_axes(channel: usize) -> ModelRc<ModelRc<f32>> {
    rows(
        (0..4)
            .map(|axis| {
                rows(
                    (0..181)
                        .map(|offset| {
                            f32::from(rated_value(channel, axis, usize::from(offset > 90)))
                        })
                        .collect(),
                )
            })
            .collect(),
    )
}

/// Opens the dialog on a finished, current sweep with the further curves.
fn open_dialog(ctx: &Ctx<'_>, lack: Option<usize>) -> MainWindow {
    ctx.app.set_size(1400, 1100);
    let ui: MainWindow = ctx.app.ui().clone_strong();
    let tilt = ui.global::<TiltModel>();
    tilt.set_graph_brilliance_extra_axes(rated_axes(0));
    tilt.set_graph_windowing_extra_axes(rated_axes(1));
    tilt.set_graph_extinction_extra_axes(rated_axes(2));
    tilt.set_extra_curves(fed_extras(lack));
    tilt.set_tilt_to_window_state(TiltToWindowState::Never);
    tilt.set_extra_axes_loading(false);
    tilt.set_curves_stale(false);
    tilt.set_dialog_open(true);
    pump(400);
    ui
}

/// The dialog's own elements: the window behind it has a "Head Shadow" of its own.
fn dialog(ctx: &Ctx<'_>) -> WindowView {
    let root = ctx
        .app
        .main_view()
        .root
        .query_descendants()
        .match_inherits("PerformanceGraphDialog")
        .find_first()
        .expect("the tilt dialog is shown");
    WindowView::subtree("PerformanceGraphDialog", root, (1400.0, 1100.0))
}

/// The dialog containing the controls whose effects are asserted below.
const GRAPH_DIALOG: &str = "PerformanceGraphDialog";

/// A real accessibility press waiting for independent evidence of its effect.
pub(super) struct DialogPress {
    root: ElementHandle,
    element: ElementHandle,
}

impl DialogPress {
    pub(super) fn verified(self) {
        Credit::pressed(&self.root, &self.element).verified();
    }
}

/// Finds and presses the scoped, enabled control without recording a touch.
pub(super) fn press_for_effect(
    app: &HarnessApp,
    label: &str,
    role: AccessibleRole,
) -> Result<DialogPress, String> {
    for step in 0..=8 {
        let view = app.main_view();
        let root = view
            .root
            .query_descendants()
            .match_inherits(GRAPH_DIALOG)
            .find_first()
            .ok_or("the performance graph dialog is missing")?;
        let controls = root.query_descendants().find_all();
        let mut matches = controls.into_iter().filter(|element| {
            element.accessible_role() == Some(role)
                && element.accessible_label().as_deref() == Some(label)
        });
        let element = matches.next().ok_or_else(|| format!("{label:?} is missing"))?;
        if matches.next().is_some() {
            return Err(format!("{label:?} is ambiguous in the performance graph dialog"));
        }
        if element.accessible_enabled() == Some(false) {
            return Err(format!("{label:?} is disabled"));
        }
        let spot = view.spot(&element);
        if spot.click_point().is_some() {
            element.invoke_accessible_default_action();
            return Ok(DialogPress { root, element });
        }
        let Some((_, delta)) = scroll_into_view_plan(&spot) else {
            break;
        };
        if step < 8 {
            driving::wheel_in(app, GRAPH_DIALOG, delta.clamp(-120.0, 120.0))?;
        }
    }
    Err(format!("{label:?} stayed clipped in the performance graph dialog"))
}

/// Activates the first enabled element of the dialog labelled `label`.
fn press(ctx: &Ctx<'_>, label: &str) -> bool {
    let element = dialog(ctx)
        .by_label(label)
        .into_iter()
        .find(|element| element.accessible_enabled() != Some(false));
    element.is_some_and(|element| {
        element.invoke_accessible_default_action();
        pump(300);
        true
    })
}

fn close_dialog(ui: &MainWindow) {
    ui.window().dispatch_event(WindowEvent::PointerExited);
    ui.global::<TiltModel>().set_dialog_open(false);
    pump(200);
}

/// Scrolls the dialog's body to its end (`down`) or back to its start; the dialog stands in the
/// middle of the window.
pub(super) fn scroll_body(ctx: &Ctx<'_>, down: bool) {
    let ui = ctx.app.ui();
    let window = ui.window();
    let size = window.size().to_logical(window.scale_factor());
    let at = LogicalPosition::new(size.width / 2.0, size.height / 2.0);
    window.dispatch_event(WindowEvent::PointerMoved { position: at });
    window.dispatch_event(WindowEvent::PointerScrolled {
        position: at,
        delta_x: 0.0,
        delta_y: if down { -3000.0 } else { 3000.0 },
    });
    pump(250);
    window.dispatch_event(WindowEvent::PointerExited);
    pump(100);
}

fn set_switches(ui: &MainWindow, on: [bool; 4]) {
    let overlay = ui.global::<TiltOverlayModel>();
    overlay.set_head_shadow_on(on[0]);
    overlay.set_motions_on(on[1]);
    overlay.set_skies_on(on[2]);
    overlay.set_table_on(on[3]);
    pump(250);
}

fn switches(ui: &MainWindow) -> [bool; 4] {
    let overlay = ui.global::<TiltOverlayModel>();
    [
        overlay.get_head_shadow_on(),
        overlay.get_motions_on(),
        overlay.get_skies_on(),
        overlay.get_table_on(),
    ]
}

fn model_curves(ui: &MainWindow) -> Vec<TiltOverlayCurve> {
    ui.global::<TiltOverlayModel>()
        .get_curves()
        .iter()
        .collect()
}

/// The names of the added curves the model draws.
fn drawn(ui: &MainWindow) -> Vec<String> {
    model_curves(ui)
        .into_iter()
        .filter(|curve| curve.shown)
        .map(|curve| curve.name.to_string())
        .collect()
}

/// The names the switches `on` draw, written from [`ADDED`].
fn wanted(on: [bool; 4]) -> Vec<String> {
    ADDED
        .iter()
        .filter(|added| added.needs.iter().zip(on).all(|(need, on)| !need || on))
        .map(|added| added.name.to_owned())
        .collect()
}

/// The names of the added curves the legend lists, in the order of [`ADDED`].
fn listed(ctx: &Ctx<'_>) -> Vec<String> {
    let view = dialog(ctx);
    ADDED
        .iter()
        .filter(|added| view.has(added.name))
        .map(|added| added.name.to_owned())
        .collect()
}

fn expect_drawn(ctx: &mut Ctx<'_>, ui: &MainWindow, on: [bool; 4], code: &'static str) -> bool {
    let model = drawn(ui);
    let want = wanted(on);
    let correct_model = ctx.expect(
        model == want,
        code,
        format!("switches {on:?} draw {model:?}, wanted {want:?}"),
    );
    scroll_body(ctx, true);
    let legend = listed(ctx);
    let correct_legend = ctx.expect(
        legend == want,
        code,
        format!("switches {on:?} list {legend:?}, wanted {want:?}"),
    );
    scroll_body(ctx, false);
    correct_model && correct_legend
}

/// The sentence a control carries, and whether it is shown at all.
fn said_by(ctx: &Ctx<'_>, label: &str) -> Option<String> {
    dialog(ctx)
        .by_label(label)
        .into_iter()
        .next()
        .map(|element| {
            element
                .accessible_description()
                .map_or_else(String::new, Into::into)
        })
}

fn any_label_contains(ctx: &Ctx<'_>, part: &str) -> bool {
    dialog(ctx)
        .labels()
        .iter()
        .any(|label| label.contains(part))
}

fn labels(ctx: &mut Ctx<'_>) {
    let ui = open_dialog(ctx, None);
    for (label, hint) in [
        (
            "Brilliance % (Light Returned)",
            "Show or hide the brilliance line: the light that comes back through the stone to \
             your eye.",
        ),
        (
            "Windowing % (See-Through Area)",
            "Show or hide the windowing line: the part of the face that is see-through.",
        ),
        (
            "Extinction % (Dark Area)",
            "Show or hide the extinction line: the part of the face that reads dark and is not \
             a window.",
        ),
    ] {
        let said = said_by(ctx, label);
        ctx.expect(
            said.as_deref() == Some(hint),
            "tilt-pill",
            format!("{label:?} says {said:?}"),
        );
    }
    let badge = "Face-Up Extinction (0\u{b0}, 0\u{b0} (length))";
    ctx.expect(
        dialog(ctx).has(badge),
        "tilt-badge-name",
        format!("no badge labeled {badge:?}"),
    );
    for earlier in [
        "Light Return)",
        "TIR Leakage",
        "(Shadows)",
        "Extinction Shadow",
    ] {
        ctx.expect(
            !any_label_contains(ctx, earlier),
            "tilt-earlier-wording",
            format!("a label still reads {earlier:?}"),
        );
    }
    close_dialog(&ui);
}

fn caption(ctx: &mut Ctx<'_>) {
    let ui = open_dialog(ctx, None);
    for part in [
        "The stone is rocked under a light that stays with you.",
        "The hover picture shows your current lighting; its classes are scored like the curves.",
    ] {
        ctx.expect(
            any_label_contains(ctx, part),
            "tilt-caption",
            format!("no caption says {part:?}"),
        );
    }
    close_dialog(&ui);
}

/// The switch of index `index`: absent in Simple, off at first, adding exactly its curves when
/// pressed, and off and gone after a trip to Simple.
fn one_switch(ctx: &mut Ctx<'_>, index: usize, hint: &str, count: usize) {
    let ui = open_dialog(ctx, None);
    let label = BOXES[index];
    let mut on = [false; 4];
    expect_drawn(ctx, &ui, on, "tilt-switch-off");
    let said = said_by(ctx, label);
    ctx.expect(
        said.as_deref() == Some(hint),
        "tilt-switch-hint",
        format!("{label:?} says {said:?}"),
    );
    let sound_press = toggle_switch(ctx, &ui, index, on);
    on[index] = true;
    ctx.expect(
        wanted(on).len() == count,
        "tilt-switch-count",
        format!("{label:?} adds {count} curves"),
    );
    let curves = expect_drawn(ctx, &ui, on, "tilt-switch-curves");
    verify_switch(sound_press, curves);
    let only = "Only the Brilliance, Windowing and Extinction curves feed scores, filters and the \
                verdict.";
    ctx.expect(
        dialog(ctx).has(only),
        "tilt-switch-caption",
        "the line on what feeds the scores is missing",
    );

    set_interface(ctx, true);
    let view = dialog(ctx);
    ctx.expect(
        BOXES.iter().all(|label| !view.has(label)) && !view.has(only),
        "tilt-switch-simple",
        "the Simple interface still shows the switches or their line",
    );
    ctx.expect(
        switches(&ui) == [false; 4] && drawn(&ui).is_empty() && listed(ctx).is_empty(),
        "tilt-switch-cleared",
        format!("leaving Advanced left {:?} {:?}", switches(&ui), drawn(&ui)),
    );
    set_interface(ctx, false);
    ctx.expect(
        switches(&ui) == [false; 4] && drawn(&ui).is_empty(),
        "tilt-switch-stays-off",
        "a switch came back on by itself",
    );
    close_dialog(&ui);
}

fn toggle_switch(
    ctx: &mut Ctx<'_>,
    ui: &MainWindow,
    index: usize,
    before: [bool; 4],
) -> Option<DialogPress> {
    let label = BOXES[index];
    let actual = switches(ui);
    if !ctx.expect(
        actual == before && !before[index],
        "tilt-switch-before",
        format!("{label:?}: switches are {actual:?}, expected {before:?} with the target off"),
    ) {
        return None;
    }
    let press = match press_for_effect(ctx.app, label, AccessibleRole::Checkbox) {
        Ok(press) => press,
        Err(why) => {
            ctx.expect(false, "tilt-switch-press", why);
            return None;
        }
    };
    pump(300);
    let mut after = before;
    after[index] = true;
    let actual = switches(ui);
    ctx.expect(
        actual == after,
        "tilt-switch-bound",
        format!("pressing {label:?} set {actual:?}, expected {after:?}"),
    )
    .then_some(press)
}

fn verify_switch(press: Option<DialogPress>, curves: bool) {
    if let Some(press) = press.filter(|_| curves) {
        press.verified();
    }
}

fn head_shadow(ctx: &mut Ctx<'_>) {
    one_switch(
        ctx,
        0,
        "Where this curve is high, the stone mirrors your head.",
        1,
    );
}

fn motions(ctx: &mut Ctx<'_>) {
    one_switch(
        ctx,
        1,
        "The same three curves for a stone that keeps its light while you walk around it, as a \
         set stone in an evenly lit room does.",
        3,
    );
}

fn skies(ctx: &mut Ctx<'_>) {
    one_switch(
        ctx,
        2,
        "Brightness is Brilliance plus Glare. These two skies have a hard-edged head; they are \
         for comparing with curves from elsewhere.",
        3,
    );
}

fn table_twins(ctx: &mut Ctx<'_>) {
    let ui = open_dialog(ctx, None);
    let twins = |ctx: &Ctx<'_>| {
        listed(ctx)
            .into_iter()
            .filter(|name| name.ends_with(", table"))
            .count()
    };
    let mut table_press = toggle_switch(ctx, &ui, 3, [false; 4]);
    for (on, count) in [(TABLE, 2), ([true, false, true, true], 5)] {
        if on != TABLE {
            set_switches(&ui, on);
        }
        let curves = expect_drawn(ctx, &ui, on, "tilt-table-curves");
        scroll_body(ctx, true);
        let shown = twins(ctx);
        let exact = ctx.expect(
            shown == count,
            "tilt-table-count",
            format!("{on:?} lists {shown} twins, not {count}"),
        );
        scroll_body(ctx, false);
        verify_switch(table_press.take(), curves && exact && table_twins_are_dotted(&ui));
    }
    ctx.expect(
        table_twins_are_dotted(&ui),
        "tilt-table-dotted",
        "a table twin is not dotted",
    );

    // The Brilliance pill hides the Brilliance twin with its line.
    set_switches(&ui, TABLE);
    press(ctx, "Brilliance % (Light Returned)");
    scroll_body(ctx, true);
    let legend = listed(ctx);
    ctx.expect(
        legend == ["Windowing, table"],
        "tilt-table-pill",
        format!("without the Brilliance line the legend lists {legend:?}"),
    );
    close_dialog(&ui);
}

fn table_twins_are_dotted(ui: &MainWindow) -> bool {
    model_curves(ui)
        .into_iter()
        .filter(|curve| curve.name.ends_with(", table"))
        .all(|curve| curve.curve.dash == 5)
}

/// Hovers `degrees` on the chart, which the body shows after scrolling to its end.
fn hover(ctx: &mut Ctx<'_>, ui: &MainWindow, degrees: f32) {
    let Some(chart) = chart_rect(ctx.app) else {
        ctx.expect(false, "chart-shown", "the tilt chart is not shown");
        return;
    };
    hover_plot(ui, chart, (degrees + 90.0) / 180.0);
}

fn table_gap(ctx: &mut Ctx<'_>) {
    // No reading at +30 degrees (index 120), a measured zero at -30 degrees (index 60).
    let ui = open_dialog(ctx, Some(120));
    set_switches(&ui, TABLE);
    scroll_body(ctx, true);
    let row = |ctx: &Ctx<'_>| {
        dialog(ctx)
            .labels()
            .into_iter()
            .find(|label| label.starts_with("Brilliance, table "))
    };
    // Index 7 of the added curves on axis 0: 57 below the middle, 58 above it.
    for (degrees, want) in [
        (-30.0, Some("Brilliance, table 0%")),
        (29.0, Some("Brilliance, table 58%")),
        (29.5, None),
        (30.0, None),
        (30.5, None),
        (31.0, Some("Brilliance, table 58%")),
    ] {
        hover(ctx, &ui, degrees);
        let shown = row(ctx);
        ctx.expect(
            shown.as_deref() == want,
            "tilt-table-gap",
            format!("at {degrees} degrees the row is {shown:?}, wanted {want:?}"),
        );
        // The twin of the other channel has a reading at every tilt.
        ctx.expect(
            any_label_contains(ctx, "Windowing, table "),
            "tilt-table-other",
            format!("at {degrees} degrees the Windowing row is gone too"),
        );
    }
    close_dialog(&ui);
}

fn badge(ctx: &mut Ctx<'_>) {
    let ui = open_dialog(ctx, None);
    let tilt = ui.global::<TiltModel>();
    let badges = |ctx: &Ctx<'_>| {
        dialog(ctx)
            .labels()
            .into_iter()
            .filter(|label| label.starts_with("Tilt to Window") || label.starts_with("No window"))
            .collect::<Vec<_>>()
    };
    for (state, degrees, want) in [
        (
            TiltToWindowState::Crossed,
            0.0,
            Some("Tilt to Window 0\u{b0}"),
        ),
        (
            TiltToWindowState::Crossed,
            89.6,
            Some("Tilt to Window 89.6\u{b0}"),
        ),
        (
            TiltToWindowState::Crossed,
            90.0,
            Some("Tilt to Window 90\u{b0}"),
        ),
        (TiltToWindowState::Never, 0.0, Some("No window to 90\u{b0}")),
        (TiltToWindowState::Unavailable, 37.0, None),
    ] {
        tilt.set_tilt_to_window_state(state);
        tilt.set_tilt_to_window_deg(degrees);
        pump(200);
        let shown = badges(ctx);
        let want: Vec<String> = want.into_iter().map(str::to_owned).collect();
        ctx.expect(
            shown == want,
            "tilt-to-window",
            format!("{state:?} at {degrees}: {shown:?}, wanted {want:?}"),
        );
    }
    close_dialog(&ui);
}
