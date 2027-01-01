//! Copies a built [`Chart`] and its [`Fit`] into `RiChartModel`.

use super::view::{Chart, Chip, Fit, Mark, Room, Tick};
use crate::{
    MainWindow, RiChartChip, RiChartChipRow, RiChartLine, RiChartModel, RiChartTick,
    gui::model_sync::push_rows,
};
use slint::{ComponentHandle, ModelRc, VecModel};

/// A position that is not on the chart (the model's "not shown").
const NOT_SHOWN: f32 = -1.0;

/// The plot's size in pixels before the view has reported it; only the dash length depends on it.
const DEFAULT_PLOT_PX: (f64, f64) = (900.0, 170.0);

fn model_of<T: Clone + 'static>(items: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(items))
}

/// A mark's position, or [`NOT_SHOWN`].
fn at_of(mark: Option<&Mark>) -> f32 {
    mark.map_or(NOT_SHOWN, |mark| mark.at)
}

/// A mark's words, or nothing.
fn text_of(mark: Option<&Mark>) -> slint::SharedString {
    mark.map_or_default(|mark| mark.text.as_str()).into()
}

/// The slint tick of a built one in label row `row`; a folded name has row -1.
fn tick_item(tick: &Tick, row: Option<usize>) -> RiChartTick {
    RiChartTick {
        x: tick.x,
        label: tick.label.as_str().into(),
        row: row
            .and_then(|row| i32::try_from(row).ok())
            .unwrap_or(-1),
        state: tick.state.number(),
    }
}

/// The slint row of the chips at the positions `row` of `chips`.
fn chip_row(chips: &[Chip], row: &[usize]) -> RiChartChipRow {
    RiChartChipRow {
        chips: model_of(
            row.iter()
                .filter_map(|&index| chips.get(index))
                .map(|chip| RiChartChip {
                    text: chip.text.as_str().into(),
                    current: chip.current,
                })
                .collect(),
        ),
    }
}

/// The plot's size in pixels as the chart last reported it, or the default before it has.
pub(super) fn plot_px(ui: &MainWindow) -> (f64, f64) {
    let model = ui.global::<RiChartModel>();
    let (width, height) = (model.get_plot_width(), model.get_plot_height());
    if width > 0.0 && height > 0.0 {
        (f64::from(width), f64::from(height))
    } else {
        DEFAULT_PLOT_PX
    }
}

/// The label rows the plot reserves for the material names (`RiChartModel.label_rows`).
pub(super) fn label_rows(ui: &MainWindow) -> usize {
    usize::try_from(ui.global::<RiChartModel>().get_label_rows()).unwrap_or(0)
}

/// What `fit` is given of the window: the plot's size, its label rows and the names' widths.
pub(super) fn room(ui: &MainWindow, label_widths: Vec<Option<f64>>) -> Room {
    Room {
        plot_px: plot_px(ui),
        label_rows: label_rows(ui),
        label_widths,
    }
}

/// Shows the range being computed (the dialog says so and draws nothing else).
pub(super) fn push_computing(ui: &MainWindow) {
    let model = ui.global::<RiChartModel>();
    model.set_ready(false);
    model.set_computing(true);
    model.set_message("".into());
    model.set_status_text("".into());
}

/// Shows that there is no range to draw, and why.
pub(super) fn push_unavailable(ui: &MainWindow, message: &str) {
    let model = ui.global::<RiChartModel>();
    model.set_ready(false);
    model.set_computing(false);
    model.set_message(message.into());
    model.set_status_text("".into());
}

/// Copies what does not depend on the size: the range marks and the sentences.
pub(super) fn push_chart(ui: &MainWindow, view: &Chart) {
    let model = ui.global::<RiChartModel>();
    model.set_intro_text(view.intro.as_str().into());
    model.set_band_low_x(view.band.0);
    model.set_band_high_x(view.band.1);
    model.set_low_text(view.low.text.as_str().into());
    model.set_high_x(at_of(view.high.as_ref()));
    model.set_high_text(text_of(view.high.as_ref()));
    model.set_current_x(at_of(view.current.as_ref()));
    model.set_current_text(text_of(view.current.as_ref()));
    model.set_limit_y(view.limit.at);
    model.set_limit_text(view.limit.text.as_str().into());
    model.set_axis_low(view.axis_low.as_str().into());
    model.set_axis_high(view.axis_high.as_str().into());
    model.set_summary_text(view.summary.as_str().into());
    model.set_works_heading(view.works_heading.as_str().into());
    model.set_more_text(view.more_text.as_str().into());
    model.set_more_hint(view.more_hint.as_str().into());
    model.set_outside_text(view.outside.as_str().into());
    model.set_status_text(view.status.as_str().into());
}

/// Copies what depends on the room, keeping the lists on screen: the lines, the ticks with their
/// label rows, and the chip rows only when `before` (the fit on screen for this chart) has other
/// ones.
pub(super) fn push_fit(ui: &MainWindow, chart: &Chart, fit: &Fit, before: Option<&Fit>) {
    let model = ui.global::<RiChartModel>();
    let lines = fit
        .lines
        .iter()
        .map(|(series, commands)| RiChartLine {
            commands: commands.as_str().into(),
            series: *series,
        })
        .collect();
    push_rows(&model.get_lines(), lines, |new| model.set_lines(new));
    let ticks = chart
        .ticks
        .iter()
        .zip(&fit.tick_rows)
        .map(|(tick, &row)| tick_item(tick, row))
        .collect();
    push_rows(&model.get_ticks(), ticks, |new| model.set_ticks(new));
    if before.is_none_or(|before| before.chip_rows != fit.chip_rows) {
        model.set_chip_rows(model_of(
            fit.chip_rows
                .iter()
                .map(|row| chip_row(&chart.chips, row))
                .collect(),
        ));
    }
}

/// The chart is complete on screen.
pub(super) fn set_ready(ui: &MainWindow) {
    let model = ui.global::<RiChartModel>();
    model.set_message("".into());
    model.set_computing(false);
    model.set_ready(true);
}
