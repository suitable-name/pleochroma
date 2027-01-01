//! The RI chart: how windowing, brilliance and extinction hold up across refractive indices,
//! with the traced range shaded and the built-in materials as ticks
//! (`ui/components/ri_chart/`, state in `ui/models/ri_chart.slint`).
//!
//! The numbers are the traced range of the open design (`pleochroma_editor::ri_range`, computed
//! by the range worker of `gui::editor::ri_range`); this group only draws them:
//!
//! - [`layout`] -- the axis, the chart lines, the built-in materials, the label rows and the chip
//!   rows. Slint-free.
//! - [`text`] -- every sentence of the dialog. Slint-free.
//! - [`view`] -- builds everything the dialog shows from a range, in both forms of the high end
//!   (`HIGH_BOUND_CALIBRATED` false: a dashed "uncalibrated" end and the low bound alone judging
//!   the materials; true: a solid end and both bounds), and fits it into the room the plot has.
//!   Slint-free.
//! - [`present`] -- the pushes into `RiChartModel`.
//! - this file -- [`setup`], the callbacks and the small state the dialog keeps.
//!
//! "Queue Material Check Set" (the dialog's footer button, the material card's menu and the
//! command palette) is answered by `gui::render_jobs::check_set`; whether it is offered is a
//! binding of `RiChartModel`.

mod layout;
mod present;
#[cfg(test)]
mod tests;
mod text;
mod view;

use crate::gui::messages::MessageKind;
use self::{
    layout::built_in_materials,
    text::OwnMaterial,
    view::{Chart, Fit, Inputs},
};
use super::{
    ri_range::{Admission, Settled, WaitEnd, WaitFor, admission_for, when_settled},
    verdict::{open_design_key, open_design_material},
};
use crate::{
    EditorModel, MainWindow, RiChartModel, ViewportModel,
    gui::{
        background::{Asked, Question},
        show_toast,
    },
};
use pleochroma_editor::{
    material_lookup::StoneMaterial,
    ri_range::{HIGH_BOUND_CALIBRATED, RiRange},
};
use slint::ComponentHandle;
use std::{rc::Rc, sync::Arc};

/// What the open chart shows: the chart of the range and how it is fitted into the plot.
struct Shown {
    chart: Rc<Chart>,
    fit: Option<Rc<Fit>>,
}

crate::gui::window_local::window_local! {
    /// The chart on show, kept so a resize of the plot can fit it again.
    static SHOWN: Option<Shown>, holds: |_| false;
    /// The drawn width of each built-in name, `None` until the plot has reported it.
    static LABEL_WIDTHS: Vec<Option<f64>>, holds: |_| false;
}

/// Registers `RiChartModel`'s own callbacks (`open_chart`, `plot_resized`, `label_measured`).
pub(in crate::gui) fn setup(ui: &MainWindow) {
    let model = ui.global::<RiChartModel>();
    // Only the newest opening fills the chart.
    let opening = Question::default();
    let weak = ui.as_weak();
    model.on_open_chart(move || {
        if let Some(ui) = weak.upgrade() {
            open_chart(&ui, &opening);
        }
    });
    let weak = ui.as_weak();
    model.on_plot_resized(move || {
        if let Some(ui) = weak.upgrade() {
            refit(&ui);
        }
    });
    let weak = ui.as_weak();
    model.on_label_measured(move |index, width| {
        let complete = LABEL_WIDTHS.with_mut(|widths| {
            let names = built_in_materials().len();
            layout::note_width(widths, names, index, f64::from(width))
        });
        if complete && let Some(ui) = weak.upgrade() {
            refit(&ui);
        }
    });
}

/// "RI Chart...": opens the dialog and fills it from the range of the design, waiting for the
/// range worker when it has no result yet.
///
/// The chart is about the editor's design. While a library stone or a job view holds the
/// viewport, the viewport is first given back to that design (the same hand-back as entering
/// "Back to <name>"), so the chart and the picture behind it are of the same stone. The
/// hand-back may finish a moment later (a background solve), so the dialog opens on
/// "a design is open" alone.
fn open_chart(ui: &MainWindow, opening: &Question) {
    if !ui.global::<EditorModel>().get_has_design() {
        show_toast(ui, "Open a design to see its RI chart.", MessageKind::Info);
        return;
    }
    if !ui.global::<ViewportModel>().get_shows_editor_design() {
        ui.invoke_edit_view_entered();
    }
    SHOWN.set(None);
    let asked = opening.ask();
    present::push_computing(ui);
    ui.global::<RiChartModel>().set_open(true);
    let Some(key) = open_design_key() else {
        present::push_unavailable(ui, ended_text(WaitEnd::Unsolved));
        return;
    };
    if let Some(text) = waiting_text(&admission_for(&key)) {
        present::push_unavailable(ui, text);
    }
    when_settled(ui, key, move |ui, settled| {
        let Some(step) = answer_for(&asked, settled) else {
            return;
        };
        let range = match step {
            ChartStep::Show(range) => range,
            ChartStep::Unavailable(text) => {
                present::push_unavailable(ui, text);
                return;
            }
        };
        let stone = open_design_material();
        let own = OwnMaterial::of(stone.as_ref().map(StoneMaterial::source));
        show_range(ui, &range, &own);
    });
}

/// What the chart says while the design is not solved.
const NOT_SOLVED: &str =
    "The design is not solved yet. Its RI range is shown here once it is.";

/// What the chart says while it waits for something that is not a trace; `None`: the plain
/// "computing" state.
const fn waiting_text(admission: &Admission) -> Option<&'static str> {
    match admission {
        Admission::Wait(WaitFor::Solve) => Some(NOT_SOLVED),
        _ => None,
    }
}

/// Whether a chart that shows `message` goes over to "computing": it said "not solved", and the
/// trace is due now.
fn starts_computing(message: &str, admission: &Admission) -> bool {
    message == NOT_SOLVED && matches!(admission, Admission::Wait(WaitFor::Trace))
}

/// The open chart follows `admission`, the worker's answer for the open design (`None`: no
/// window's editor).
fn follow(ui: &MainWindow, admission: Option<&Admission>) {
    let model = ui.global::<RiChartModel>();
    if !model.get_open() || model.get_ready() {
        return;
    }
    if admission.is_some_and(|admission| starts_computing(model.get_message().as_str(), admission))
    {
        present::push_computing(ui);
    }
}

/// The worker took another design: the open chart follows it.
pub(in crate::gui::editor) fn standing_changed(ui: &MainWindow) {
    let admission = open_design_key().map(|key| admission_for(&key));
    follow(ui, admission.as_ref());
}

/// What the open chart does with the answer of the range worker.
enum ChartStep {
    /// Draw this range.
    Show(Arc<RiRange>),
    /// Say why there is no chart.
    Unavailable(&'static str),
}

/// The step for the opening that asked `asked`, or `None` when a newer one has replaced it: its
/// answer would be written over the chart that waits now.
fn answer_for(asked: &Asked, settled: Settled) -> Option<ChartStep> {
    asked.still_wanted().then(|| chart_step(settled))
}

/// The chart's step for `settled`: a traced range is drawn, an ended wait says why not.
fn chart_step(settled: Settled) -> ChartStep {
    match settled {
        Settled::Ready(range) => ChartStep::Show(range),
        Settled::Ended(end) => ChartStep::Unavailable(ended_text(end)),
    }
}

/// What the chart says when no range will come for the design it waited on.
const fn ended_text(end: WaitEnd) -> &'static str {
    match end {
        WaitEnd::Superseded => {
            "The design changed before its RI range was traced. Open the chart again."
        }
        WaitEnd::Failed => "No RI range could be traced for this design.",
        WaitEnd::Unsolved => {
            "This design has no solved facets to trace. Open the chart again once it is solved."
        }
    }
}

/// Shows the traced `range` of a design whose material is `own`. A range without a low bound has
/// no chart and is explained instead.
fn show_range(ui: &MainWindow, range: &RiRange, own: &OwnMaterial) {
    let built = view::build(&Inputs {
        range,
        own,
        calibrated: HIGH_BOUND_CALIBRATED,
    });
    let Some(chart) = built else {
        SHOWN.set(None);
        present::push_unavailable(
            ui,
            "No RI range can be traced for this design: it has no facets to trace.",
        );
        return;
    };
    present::push_chart(ui, &chart);
    SHOWN.set(Some(Shown {
        chart: Rc::new(chart),
        fit: None,
    }));
    refit(ui);
    present::set_ready(ui);
}

/// Fits the chart on show into the plot as it is now (the dashes, the rows of the names and of
/// the chips depend on it). Does nothing when no chart is on show or its fit does not change.
fn refit(ui: &MainWindow) {
    let shown = SHOWN.with(|shown| {
        shown
            .as_ref()
            .map(|shown| (Rc::clone(&shown.chart), shown.fit.clone()))
    });
    let Some((chart, before)) = shown else {
        return;
    };
    let widths = LABEL_WIDTHS.with(Clone::clone);
    let fitted = view::fit(&chart, &present::room(ui, widths));
    if before.as_deref() == Some(&fitted) {
        return;
    }
    let fitted = Rc::new(fitted);
    SHOWN.with_mut(|shown| {
        if let Some(shown) = shown {
            shown.fit = Some(Rc::clone(&fitted));
        }
    });
    present::push_fit(ui, &chart, &fitted, before.as_deref());
}
