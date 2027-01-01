//! What the Checks tab shows of the analysis: the metrics rows, the tilt curves, and the
//! tab-separated table "Copy Data" puts on the clipboard.

use std::{fmt::Write as _, sync::Arc};

use pleochroma::color::metrics::PROFILE_AZIMUTHS_DEG;
use pleochroma_editor::{
    rating::{light_active_line, light_budget_line, scored_under_caption, scored_under_line},
    view_model::curve_path::full_axis_curve_path,
};
use pleochroma_web_core::solve::TiltAxisData;

use super::{Kind, MetricsReading, Slots, TiltReading, inputs::Key};
use crate::app_state::AppState;

/// The number of points on each tilt curve (-90 to +90 degrees in 1 degree steps).
pub const TILT_POINTS: usize = 181;

/// The tilt in degrees away from table-up that curve point `index` stands for
/// (`-90.0` for point 0, `0.0` for point 90, `90.0` for point 180).
#[must_use]
pub fn tilt_at(index: usize) -> f32 {
    index as f32 - 90.0
}

/// Where a measurement stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnalysisStatus {
    /// There is no current solve to measure.
    NeedsSolve,
    /// Nothing was measured yet.
    NotComputed,
    /// A measurement is running (or queued).
    Busy,
    /// Numbers exist but describe an earlier design or lighting.
    Stale,
    /// The numbers describe the design as it is.
    Current,
    /// The last measurement failed.
    Failed,
}

impl AnalysisStatus {
    /// The line the card on the picture shows in place of its figures: empty while the
    /// numbers are current. A card with a notice copies nothing.
    #[must_use]
    pub const fn card_notice(self) -> &'static str {
        match self {
            Self::Current => "",
            Self::Busy => "Measuring...",
            Self::NeedsSolve | Self::NotComputed | Self::Stale | Self::Failed => {
                "Numbers are out of date"
            }
        }
    }

    /// The status as the Slint int: 0 needs solve, 1 not computed, 2 busy, 3 stale,
    /// 4 current, 5 failed.
    #[must_use]
    pub const fn code(self) -> i32 {
        match self {
            Self::NeedsSolve => 0,
            Self::NotComputed => 1,
            Self::Busy => 2,
            Self::Stale => 3,
            Self::Current => 4,
            Self::Failed => 5,
        }
    }
}

/// One line of the metrics list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MetricRow {
    /// Title Case name.
    pub label: &'static str,
    /// The value with its unit; empty for a figure that was not measured, which the
    /// front end draws with the kit's sign for it.
    pub value: String,
    /// One sentence about what it means.
    pub meaning: &'static str,
}

/// The Metrics section.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MetricsView {
    /// Where the measurement stands.
    pub status: AnalysisStatus,
    /// A sentence under the rows (why they are missing or old, or what lit them).
    pub message: String,
    /// The metric rows; empty until a measurement exists. Shown dimmed while not current.
    pub rows: Vec<MetricRow>,
    /// The texts that belong to the reading of the rows. Empty unless it is current.
    pub lines: ReadingLines,
}

/// What a current reading says beside its rows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReadingLines {
    /// `Under {lighting}, head shadow {n}\u{b0}`, the line under the card's title and
    /// under the rows.
    pub caption: String,
    /// The first line of the copied text.
    pub scored: String,
    /// The last line of the copied text, `Light: ...`; empty for a reading without one.
    pub light: String,
}

impl ReadingLines {
    /// The lines of `reading`, which was scored under the map `map_name` if under one.
    fn of(reading: &MetricsReading, map_name: Option<&str>) -> Self {
        let label = reading.scored_under.label(map_name);
        let light = reading
            .budget
            .map(|budget| light_budget_line(&budget.to_budget()))
            .or_else(|| {
                reading
                    .active_energy
                    .map(|active| light_active_line(&active.to_energy()))
            });
        Self {
            caption: scored_under_caption(&label, reading.head_deg),
            scored: scored_under_line(&label, reading.head_deg),
            light: light.unwrap_or_default(),
        }
    }
}

/// The Tilt Curves page.
#[derive(Debug, Clone, PartialEq)]
pub struct TiltView {
    /// Where the sweep stands.
    pub status: AnalysisStatus,
    /// A sentence about the curves or why there are none.
    pub message: String,
    /// The running sweep's completion (`0.0..=1.0`), `None` when idle.
    pub progress: Option<f32>,
    /// The running sweep's stage line, empty when idle.
    pub stage: String,
    /// The curves, if any were swept (old ones stay while a new sweep runs).
    pub curves: Option<std::sync::Arc<TiltReading>>,
}

/// How a stored result relates to the app as it stands.
fn freshness<T>(slots: &Slots<T>, current: Option<&Key>) -> AnalysisStatus {
    if slots.busy.is_some() {
        return AnalysisStatus::Busy;
    }
    let is_current = |stored: &Key| current == Some(stored);
    if slots
        .result
        .as_ref()
        .is_some_and(|(_, key)| is_current(key))
    {
        return AnalysisStatus::Current;
    }
    if slots.error.as_ref().is_some_and(|(_, key)| is_current(key)) {
        return AnalysisStatus::Failed;
    }
    match (&slots.result, current) {
        (Some(_), _) => AnalysisStatus::Stale,
        (None, None) => AnalysisStatus::NeedsSolve,
        (None, Some(_)) => AnalysisStatus::NotComputed,
    }
}

/// The Metrics section for `state`.
pub(super) fn metrics_view(state: &AppState) -> MetricsView {
    let current = Key::new(state, Kind::Metrics);
    let inner = state.analysis.shared.lock();
    let slots = &inner.metrics;
    let status = freshness(slots, current.as_ref());
    let rows = slots
        .result
        .as_ref()
        .map_or_default(|(reading, _)| metric_rows(reading));
    // The name is that of the stored key, the map the reading was scored with.
    let lines = slots
        .result
        .as_ref()
        .filter(|_| status == AnalysisStatus::Current)
        .map_or_default(|(reading, key)| ReadingLines::of(reading, key.map_name()));
    let message = match status {
        AnalysisStatus::NeedsSolve => "Solve the design to measure it.".to_owned(),
        AnalysisStatus::NotComputed => "Tap Compute to measure this stone.".to_owned(),
        AnalysisStatus::Busy => "Measuring...".to_owned(),
        AnalysisStatus::Stale => {
            "These numbers are from before the last change. Compute them again.".to_owned()
        }
        AnalysisStatus::Current => lines.caption.clone(),
        AnalysisStatus::Failed => format!(
            "The measurement failed: {}",
            slots
                .error
                .as_ref()
                .map_or("unknown error", |(message, _)| message.as_str())
        ),
    };
    drop(inner);
    MetricsView {
        status,
        message,
        rows,
        lines,
    }
}

/// The Tilt Curves page for `state`.
pub(super) fn tilt_view(state: &AppState) -> TiltView {
    let current = Key::new(state, Kind::Tilt);
    let inner = state.analysis.shared.lock();
    let slots = &inner.tilt;
    let status = freshness(slots, current.as_ref());
    let progress = slots.busy.as_ref().and_then(|busy| busy.progress.clone());
    let message = match status {
        AnalysisStatus::NeedsSolve => "Solve the design to sweep its tilt curves.".to_owned(),
        AnalysisStatus::NotComputed => "Tap Run to sweep the stone through every tilt.".to_owned(),
        AnalysisStatus::Busy => "Sweeping...".to_owned(),
        AnalysisStatus::Stale => {
            "These curves are from before the last change. Run the sweep again.".to_owned()
        }
        AnalysisStatus::Current => pleochroma_web_core::solve::tilt_lighting_note().to_owned(),
        AnalysisStatus::Failed => format!(
            "The sweep failed: {}",
            slots
                .error
                .as_ref()
                .map_or("unknown error", |(message, _)| message.as_str())
        ),
    };
    let curves = slots
        .result
        .as_ref()
        .map(|(reading, _)| Arc::clone(reading));
    drop(inner);
    TiltView {
        status,
        message,
        progress: progress.as_ref().map(|(fraction, _)| *fraction),
        stage: progress.map_or_default(|(_, stage)| stage),
        curves,
    }
}

/// The metric rows of `reading`, in the order the desktop lists them.
///
/// The five light-return figures come first (an empty value for one not measured), then
/// Head shadow where the lighting splits light into shares, Contrast when it was measured
/// and Doubling for a birefringent stone (one whose two light modes part at all).
#[must_use]
pub fn metric_rows(reading: &MetricsReading) -> Vec<MetricRow> {
    let mut rows = vec![
        MetricRow {
            label: "Brilliance",
            value: format!("{:.1} %", reading.brilliance_pct),
            meaning: "The light that comes back through the stone to your eye.",
        },
        MetricRow {
            label: "Fire",
            value: measured_percent(reading.fire_index),
            meaning: "Light that comes back able to show a spectral color under a small lamp.",
        },
        MetricRow {
            label: "Scintillation",
            value: measured_percent(reading.scintillation_pct),
            meaning: "How much a spot of the face changes between bright and dark when the stone rocks by 3\u{b0}.",
        },
        MetricRow {
            label: "Windowing",
            value: format!("{:.1} %", reading.windowing_pct),
            meaning: "The part of the face that is see-through.",
        },
        MetricRow {
            label: "Extinction",
            value: format!("{:.1} %", reading.extinction_pct),
            meaning: "The part of the face that reads dark.",
        },
    ];
    if let Some(budget) = reading.budget {
        rows.push(MetricRow {
            label: "Head shadow",
            value: format!("{:.1} %", budget.head_shadow_pct),
            meaning: "Light your own head keeps from the stone.",
        });
    }
    if let Some(contrast) = reading.contrast {
        rows.push(MetricRow {
            label: "Contrast",
            value: format!("{contrast:.0}"),
            meaning: "How strongly neighboring spots differ in lightness, 0 to 100.",
        });
    }
    if reading.doubling_arcmin > 0.0 {
        rows.push(MetricRow {
            label: "Doubling",
            value: format!("{:.1} arcmin", reading.doubling_arcmin),
            meaning: "How far apart the two images of a facet edge show; it depends on the crystal axis.",
        });
    }
    rows
}

/// `value` as a percentage with one decimal; empty for a figure that was not measured.
fn measured_percent(value: Option<f32>) -> String {
    value.map_or_else(String::new, |value| format!("{value:.1} %"))
}

/// The rows of the card on the picture, by label, with their short names.
const CARD_ROWS: [(&str, &str); 6] = [
    ("Brilliance", "Bril"),
    ("Fire", "Fire"),
    ("Scintillation", "Scint"),
    ("Windowing", "Wind"),
    ("Extinction", "Ext"),
    ("Contrast", "Contr"),
];

/// One row of the card on the picture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PictureCardRow {
    /// The row's full name, its [`MetricRow::label`].
    pub label: &'static str,
    /// The name the folded card shows.
    pub short: &'static str,
    /// The value with its unit.
    pub value: String,
}

/// The rows of `rows` that the card on the picture shows, picked by their labels.
///
/// The five light-return figures and Contrast when it was measured; not Head shadow and not
/// Doubling.
#[must_use]
pub fn picture_card_rows(rows: &[MetricRow]) -> Vec<PictureCardRow> {
    CARD_ROWS
        .iter()
        .filter_map(|&(label, short)| {
            rows.iter()
                .find(|row| row.label == label)
                .map(|row| PictureCardRow {
                    label,
                    short,
                    value: row.value.clone(),
                })
        })
        .collect()
}

/// The text a tap on the card copies.
///
/// The line `Scored under ...`, then every measured row but Doubling as name, a tab and
/// value, then the line `Light: ...` when the reading has one. As on the desktop, a figure
/// that was not measured is left out.
///
/// # Errors
///
/// The sentence to show instead: there are no numbers, or those on screen are not of the
/// design and lighting as they are now.
pub fn copy_figures_text(view: &MetricsView) -> Result<String, &'static str> {
    if view.rows.is_empty() {
        return Err("Compute the metrics first.");
    }
    match view.status {
        AnalysisStatus::Current => {
            let rows = view
                .rows
                .iter()
                .filter(|row| row.label != "Doubling" && !row.value.is_empty())
                .map(|row| format!("{}\t{}", row.label, row.value));
            let light = Some(view.lines.light.clone()).filter(|line| !line.is_empty());
            Ok(std::iter::once(view.lines.scored.clone())
                .chain(rows)
                .chain(light)
                .collect::<Vec<_>>()
                .join("\n"))
        }
        AnalysisStatus::Busy => Err("Measuring..."),
        _ => Err("These numbers are from before the last change. Compute them again."),
    }
}

impl TiltReading {
    /// The Slint-facing names of the swept axes: "0°", "45°", "90°", "135°".
    #[must_use]
    pub fn axis_names() -> Vec<String> {
        PROFILE_AZIMUTHS_DEG
            .iter()
            .map(|azimuth| format!("{azimuth:.0}\u{b0}"))
            .collect()
    }

    /// The axis at `index`, `None` when out of range.
    #[must_use]
    pub fn axis(&self, index: usize) -> Option<&TiltAxisData> {
        self.axes.get(index)
    }

    /// The SVG path strings (brilliance, extinction, windowing) of axis `index`.
    ///
    /// They fit the 100 x 100 box the chart's `Path` uses (x spans the whole tilt range, y is
    /// `100 - value`). `None` for an unknown axis or curves of the wrong length.
    #[must_use]
    pub fn paths(&self, index: usize) -> Option<[String; 3]> {
        let axis = self.axes.get(index)?;
        let curve = |values: &[f32]| -> Option<String> {
            let array: &[f32; TILT_POINTS] = values.try_into().ok()?;
            Some(full_axis_curve_path(array))
        };
        Some([
            curve(&axis.brilliance)?,
            curve(&axis.extinction)?,
            curve(&axis.windowing)?,
        ])
    }

    /// The whole sweep as a tab-separated table for the clipboard: a header row, then one
    /// row per degree of tilt with brilliance, extinction and windowing (in percent) for
    /// every axis.
    #[must_use]
    pub fn to_tsv(&self) -> String {
        let mut out = String::from("Tilt (deg)");
        for axis in &self.axes {
            let azimuth = axis.azimuth_deg;
            let _ = write!(
                out,
                "\tBrilliance {azimuth:.0}\tExtinction {azimuth:.0}\tWindowing {azimuth:.0}"
            );
        }
        out.push('\n');
        for index in 0..TILT_POINTS {
            let _ = write!(out, "{:.0}", tilt_at(index));
            for axis in &self.axes {
                let at = |values: &[f32]| values.get(index).copied().unwrap_or(f32::NAN);
                let _ = write!(
                    out,
                    "\t{:.2}\t{:.2}\t{:.2}",
                    at(&axis.brilliance),
                    at(&axis.extinction),
                    at(&axis.windowing)
                );
            }
            out.push('\n');
        }
        out
    }
}
