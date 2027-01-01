//! The block "In this light": the table-up figures under `--lighting`, as the app's view card
//! reads them in that light.
//!
//! They are not ratings: every rated figure of the report is under the grading tray. 100 % is
//! a sheet of white paper in the same light, and a light that gives white paper none has no
//! figures. The block is part of the text and JSON reports, never of the CSV.

use super::{
    figure::Figure,
    stone::{ScoredStone, view_environment},
};
use crate::args::lighting_name;
use pleochroma::{
    color::metrics::{evaluate_gem_optical_metrics_finished, figure_head_deg},
    optics::{LightingPreset, raytracer::camera::FACE_UP_PITCH},
};
use serde_json::{Map, Value, json};

/// The heading of the block.
const GROUP_LIGHT: &str = "In this light";

/// The line of a light that gives white paper none, the view card's own words.
pub(super) const NO_LIGHT: &str = "No light in this view to measure.";

/// The figures under the lighting of the command.
pub(super) struct LightReport {
    /// The `--lighting` name of the light.
    pub(super) lighting: &'static str,
    /// The head shadow and the six rows of the view card; every row is absent without light.
    pub(super) figures: Vec<Figure>,
    /// Whether the light gives the figures nothing to be measured against.
    pub(super) dark: bool,
}

/// Measures `stone` table-up under `lighting`.
pub(super) fn measure(stone: &ScoredStone, lighting: LightingPreset) -> LightReport {
    let environment = view_environment(lighting);
    let head_deg = figure_head_deg(&environment);
    let view = evaluate_gem_optical_metrics_finished(
        stone.finished(),
        &stone.gem,
        0.0,
        FACE_UP_PITCH,
        environment,
    );
    let read = |value: f32, measured: bool| measured.then(|| f64::from(value));
    let percent = |key, label, value| Figure::percent(GROUP_LIGHT, key, label, value);
    let plain = |key, label, value| Figure::plain(GROUP_LIGHT, key, label, value);
    let figures = vec![
        Figure::word(
            GROUP_LIGHT,
            "light_lighting",
            "Lighting",
            Some(lighting_name(lighting)),
        ),
        plain(
            "light_head_deg",
            "Head shadow, degrees",
            head_deg.map(f64::from),
        ),
        percent(
            "light_brilliance_pct",
            "Brilliance",
            read(view.brilliance_pct, view.measured),
        ),
        percent(
            "light_fire_index",
            "Fire",
            read(view.fire_index, view.measured && view.fire_measured),
        ),
        percent(
            "light_scintillation_pct",
            "Scintillation",
            read(
                view.scintillation_pct,
                view.measured && view.fire_and_scintillation_measured,
            ),
        ),
        percent(
            "light_windowing_pct",
            "Windowing",
            read(view.windowing_pct, view.measured),
        ),
        percent(
            "light_extinction_pct",
            "Extinction",
            read(view.extinction_pct, view.measured),
        ),
        plain(
            "light_contrast",
            "Contrast",
            view.aset
                .filter(|_| view.measured)
                .map(|shares| f64::from(shares.contrast)),
        ),
    ];
    LightReport {
        lighting: lighting_name(lighting),
        figures,
        dark: !view.measured,
    }
}

/// The object `in_this_light` of the JSON report.
pub(super) fn json(report: &LightReport) -> Value {
    let figures: Map<String, Value> = report
        .figures
        .iter()
        .map(|figure| (figure.key.to_owned(), figure.json()))
        .collect();
    json!({
        "lighting": report.lighting,
        "figures": figures,
    })
}
