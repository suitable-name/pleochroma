//! The further curves of the tilt dialog (sixteen columns of the copied table, twelve of them
//! curves of the chart) and its tilt to window.
//!
//! [`EXTRA_COLUMNS`] is the one list of them: the header of the copied table, the curve of
//! [`AxisExtras`] and the field of the window's model stand in one row, so they cannot drift
//! apart.

use pleochroma::color::metrics::{
    AxisExtras, AxisProfile, NO_EXTRA_READING, PROFILE_AZIMUTHS_DEG, TiltToWindow, tilt_to_window,
};
use pleochroma_editor::{
    sweep::{DASH_PX, GAP_PX, dash_path},
    tilt_to_window::tilt_to_window_text,
};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use crate::{
    MainWindow, TiltExtraCurve, TiltExtraCurves, TiltModel, TiltToWindowState,
    gui::optics::curve_path::full_axis_curve_path,
};

/// The plot size the dashes are measured in: the dialog's chart with an added curve on it, at
/// its widest. A narrower chart shortens the dashes by the same ratio.
const NOMINAL_PLOT_PX: (f64, f64) = (860.0, 220.0);

/// How a further curve is drawn, so that curves differ by more than their color. The number is
/// the model's `dash`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LineStyle {
    Solid = 0,
    /// The walk-around motion.
    Dashed = 1,
    /// The sky without a head.
    Long = 2,
    /// The even dome.
    Wide = 3,
    /// The fading dome.
    Short = 4,
    /// The table facet alone.
    Dotted = 5,
}

impl LineStyle {
    /// Dash and gap in screen pixels; `None` draws the line whole.
    const fn pattern(self) -> Option<(f64, f64)> {
        match self {
            Self::Solid => None,
            Self::Dashed => Some((DASH_PX, GAP_PX)),
            Self::Long => Some((14.0, 5.0)),
            Self::Wide => Some((10.0, 10.0)),
            Self::Short => Some((3.0, 3.0)),
            Self::Dotted => Some((1.0, 5.0)),
        }
    }

    /// `path` cut into this style.
    fn stroke(self, path: &str) -> String {
        #[cfg(test)]
        STROKES.set(STROKES.get() + 1);
        self.pattern().map_or_else(
            || path.to_owned(),
            |(dash, gap)| dash_path(path, NOMINAL_PLOT_PX, dash, gap),
        )
    }
}

#[cfg(test)]
thread_local! {
    /// How many strokes this thread has cut.
    static STROKES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// One further curve: its column of the copied table and its field of the model.
pub(super) struct ExtraColumn {
    /// The header of the column; no comma.
    pub(super) header: &'static str,
    /// Whether a tilt may hold [`NO_EXTRA_READING`]: the table curves alone.
    may_lack: bool,
    /// How the dialog draws it.
    pub(super) line: LineStyle,
    /// The curve of one axis.
    pub(super) values: fn(&AxisExtras) -> &[f32; 181],
    /// The curve's field of the window's model; `None` for a column of the copied table alone.
    pub(super) slot: Option<fn(&mut TiltExtraCurves) -> &mut TiltExtraCurve>,
}

impl ExtraColumn {
    /// Whether `value` stands for "no reading" in this column.
    pub(super) const fn is_gap(&self, value: f32) -> bool {
        self.may_lack && value.to_bits() == NO_EXTRA_READING.to_bits()
    }

    /// Whether `value` may be published: a gap, or a finite share that is not negative.
    pub(super) const fn accepts(&self, value: f32) -> bool {
        self.is_gap(value) || (value.is_finite() && value >= 0.0)
    }
}

const fn column(
    header: &'static str,
    may_lack: bool,
    line: LineStyle,
    values: fn(&AxisExtras) -> &[f32; 181],
    slot: Option<fn(&mut TiltExtraCurves) -> &mut TiltExtraCurve>,
) -> ExtraColumn {
    ExtraColumn {
        header,
        may_lack,
        line,
        values,
        slot,
    }
}

/// The sixteen columns of the copied table, twelve of them curves of the chart, in the order of
/// [`AxisExtras`].
pub(super) const EXTRA_COLUMNS: [ExtraColumn; 16] = [
    column(
        "Glare (%)",
        false,
        LineStyle::Solid,
        |x| &x.glare_pct,
        None,
    ),
    column(
        "Head Shadow (%)",
        false,
        LineStyle::Solid,
        |x| &x.head_shadow_pct,
        Some(|m| &mut m.head_shadow),
    ),
    column(
        "Leak (%)",
        false,
        LineStyle::Solid,
        |x| &x.leak_pct,
        None,
    ),
    column(
        "Dark Sky (%)",
        false,
        LineStyle::Solid,
        |x| &x.dark_sky_pct,
        None,
    ),
    column(
        "Unresolved (%)",
        false,
        LineStyle::Solid,
        |x| &x.unresolved_pct,
        None,
    ),
    column(
        "Brilliance No Head (%)",
        false,
        LineStyle::Long,
        |x| &x.open_brilliance_pct,
        Some(|m| &mut m.open_brilliance),
    ),
    column(
        "Brilliance Walk-Around (%)",
        false,
        LineStyle::Dashed,
        |x| &x.other_brilliance_pct,
        Some(|m| &mut m.other_brilliance),
    ),
    column(
        "Windowing Walk-Around (%)",
        false,
        LineStyle::Dashed,
        |x| &x.other_windowing_pct,
        Some(|m| &mut m.other_windowing),
    ),
    column(
        "Extinction Walk-Around (%)",
        false,
        LineStyle::Dashed,
        |x| &x.other_extinction_pct,
        Some(|m| &mut m.other_extinction),
    ),
    column(
        "Brightness Even Dome 10\u{b0} (%)",
        false,
        LineStyle::Wide,
        |x| &x.even_brightness_pct,
        Some(|m| &mut m.even_brightness),
    ),
    column(
        "Brightness Fading Dome 10\u{b0} (%)",
        false,
        LineStyle::Short,
        |x| &x.fading_brightness_pct,
        Some(|m| &mut m.fading_brightness),
    ),
    column(
        "Brilliance Table (%)",
        true,
        LineStyle::Dotted,
        |x| &x.table_brilliance_pct,
        Some(|m| &mut m.table_brilliance),
    ),
    column(
        "Windowing Table (%)",
        true,
        LineStyle::Dotted,
        |x| &x.table_windowing_pct,
        Some(|m| &mut m.table_windowing),
    ),
    column(
        "Head Shadow Table (%)",
        true,
        LineStyle::Dotted,
        |x| &x.table_head_shadow_pct,
        Some(|m| &mut m.table_head_shadow),
    ),
    column(
        "Brightness Table Even Dome 10\u{b0} (%)",
        true,
        LineStyle::Dotted,
        |x| &x.even_table_brightness_pct,
        Some(|m| &mut m.even_table_brightness),
    ),
    column(
        "Brightness Table Fading Dome 10\u{b0} (%)",
        true,
        LineStyle::Dotted,
        |x| &x.fading_table_brightness_pct,
        Some(|m| &mut m.fading_table_brightness),
    ),
];

/// What one finished sweep of the four axes yields besides its three curves.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct SweepExtras {
    axes: Vec<AxisExtras>,
    onset: TiltToWindow,
    /// The strokes of the four axes for each of the [`EXTRA_COLUMNS`]; none for a column
    /// without a slot.
    drawn: Vec<Vec<SharedString>>,
}

impl SweepExtras {
    /// The extras of a sweep. `None` unless it holds the four axes, each measured and with its
    /// extras; without them there is no tilt to window either.
    pub(super) fn of(axes: &[AxisProfile]) -> Option<Self> {
        if axes.len() != PROFILE_AZIMUTHS_DEG.len() || !axes.iter().all(|axis| axis.measured) {
            return None;
        }
        let extras = axes
            .iter()
            .map(|axis| axis.extras.as_deref().cloned())
            .collect::<Option<Vec<_>>>()?;
        Some(Self::new(extras, tilt_to_window(axes)))
    }

    /// Draws the chart strings of `axes`. Costly: not for the window thread.
    fn new(axes: Vec<AxisExtras>, onset: TiltToWindow) -> Self {
        let drawn = EXTRA_COLUMNS
            .iter()
            .map(|column| strokes_of(column, &axes))
            .collect();
        Self { axes, onset, drawn }
    }

    /// The extras of the four axes, in axis order.
    pub(super) const fn axes(&self) -> &[AxisExtras] {
        self.axes.as_slice()
    }
}

/// The values the window's model holds for one set of extras.
struct Shown {
    curves: TiltExtraCurves,
    state: TiltToWindowState,
    degrees: f32,
}

/// The whole path of `column` for one axis.
fn path_of(column: &ExtraColumn, axis: &AxisExtras) -> String {
    // The path breaks at a value that is not finite.
    let drawn = (column.values)(axis).map(|value| {
        if column.is_gap(value) {
            f32::NAN
        } else {
            value
        }
    });
    full_axis_curve_path(&drawn)
}

/// The cut line of `column` for each axis; none for a column that is no curve of the chart.
fn strokes_of(column: &ExtraColumn, axes: &[AxisExtras]) -> Vec<SharedString> {
    if column.slot.is_none() {
        return Vec::new();
    }
    axes.iter()
        .map(|axis| SharedString::from(column.line.stroke(&path_of(column, axis))))
        .collect()
}

/// The model of one curve: its values and the strings drawn for it.
fn curve(column: &ExtraColumn, axes: &[AxisExtras], strokes: &[SharedString]) -> TiltExtraCurve {
    let values = axes
        .iter()
        .map(|axis| ModelRc::new(VecModel::from((column.values)(axis).to_vec())))
        .collect::<Vec<_>>();
    TiltExtraCurve {
        values: ModelRc::new(VecModel::from(values)),
        strokes: ModelRc::new(VecModel::from(strokes.to_vec())),
        dash: column.line as i32,
    }
}

/// The model values of `extras`; without any, empty curves and an unavailable tilt to window.
fn shown(extras: Option<&SweepExtras>) -> Shown {
    let mut curves = TiltExtraCurves::default();
    if let Some(extras) = extras {
        for (column, strokes) in EXTRA_COLUMNS.iter().zip(&extras.drawn) {
            if let Some(slot) = column.slot {
                *slot(&mut curves) = curve(column, extras.axes(), strokes);
            }
        }
    }
    let onset = extras.map_or(TiltToWindow::Unavailable, |extras| extras.onset);
    let state = match onset {
        TiltToWindow::Unavailable => TiltToWindowState::Unavailable,
        TiltToWindow::Never => TiltToWindowState::Never,
        TiltToWindow::Crossed(_) => TiltToWindowState::Crossed,
    };
    Shown {
        curves,
        state,
        degrees: onset.degrees().unwrap_or(0.0),
    }
}

/// The words of the dialog's badge for the tilt to window the model holds; empty while it is
/// not known. `degrees` counts in the state `crossed` only.
pub(super) fn badge_text(state: TiltToWindowState, degrees: f32) -> SharedString {
    let window = match state {
        TiltToWindowState::Unavailable => TiltToWindow::Unavailable,
        TiltToWindowState::Never => TiltToWindow::Never,
        TiltToWindowState::Crossed => TiltToWindow::Crossed(degrees),
    };
    tilt_to_window_text(window).map_or_else(SharedString::default, SharedString::from)
}

/// Replaces everything the window's model holds of a sweep's extras.
pub(super) fn publish(ui: &MainWindow, extras: Option<&SweepExtras>) {
    let Shown {
        curves,
        state,
        degrees,
    } = shown(extras);
    let model = ui.global::<TiltModel>();
    model.set_extra_curves(curves);
    model.set_tilt_to_window_state(state);
    model.set_tilt_to_window_deg(degrees);
}

#[cfg(test)]
pub(super) mod tests;
