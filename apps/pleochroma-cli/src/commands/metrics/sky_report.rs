//! The figures under the sky and head of `--sky`, `--head` and `--hard-head`, with `--tilt`
//! the curve of Brightness under them beside the rated curves.
//!
//! They are diagnostics: every key starts with `sky`, the text block says that it is not the
//! rated standard, and no rated figure reads the options.

use super::{Measured, figure::Figure, stone::ScoredStone};
use crate::{
    args::SkyOptions,
    format::{Align, PERCENT_DECIMALS, fixed, fixed_or_na, json_optional, table},
};
use pleochroma::{
    color::metrics::{
        AxisProfile, FACE_GRID, LightnessGrid, MetricsWanted, ObservedOpticalMetrics,
        PROFILE_AZIMUTHS_DEG, TILT_ANGLES_DEG, evaluate_pose_list, pose_lightness_grid,
        small_tilt::small_tilt_camera, sum_pose_figures, trace_pose_set,
    },
    optics::raytracer::camera::FACE_UP_PITCH,
};
use serde_json::{Map, Value, json};

/// The heading of the figures under the chosen sky.
const GROUP_SKY: &str = "Chosen sky and head (a diagnostic, not the rated standard)";

/// The names of the four curves of one axis, rated ones first.
const CURVES: [&str; 4] = [
    "rated_brilliance_pct",
    "rated_windowing_pct",
    "rated_extinction_pct",
    "sky_brightness_pct",
];

/// What the report holds for the chosen sky and head.
pub(super) struct SkyReport {
    /// The options it was measured with.
    pub(super) options: SkyOptions,
    /// The table-up figures, and the mean Brightness over the tilts with `--tilt`.
    pub(super) figures: Vec<Figure>,
    /// The curves, with `--tilt`.
    pub(super) curve: Option<TiltCurve>,
    /// The lightness grid of `--aset-grid` under this sky.
    pub(super) grid: Option<LightnessGrid>,
}

/// The curves of the four axes at the tilts within the range of the report.
pub(super) struct TiltCurve {
    /// The tilts in degrees from table-up, ascending.
    pub(super) tilts: Vec<f32>,
    /// One entry per azimuth of [`PROFILE_AZIMUTHS_DEG`].
    pub(super) axes: Vec<CurveAxis>,
}

/// The curves of one axis, each in the order of [`TiltCurve::tilts`].
pub(super) struct CurveAxis {
    /// The azimuth of the axis in degrees.
    pub(super) azimuth_deg: f32,
    /// Brilliance, Windowing and Extinction of the rated standard; `None` for an axis that
    /// was not measured.
    pub(super) rated: Option<[Vec<f64>; 3]>,
    /// Brightness under the chosen sky and head; `None` where a pose has none.
    pub(super) brightness: Vec<Option<f64>>,
}

/// The pose of `tilt` degrees on the axis at `azimuth_deg`, as the tilt sweep traces it: the
/// pole is the table-up pose itself on every axis.
pub(super) fn tilt_pose(azimuth_deg: f32, tilt: f32) -> (f32, f32) {
    if tilt == 0.0 {
        (0.0, FACE_UP_PITCH)
    } else {
        small_tilt_camera(azimuth_deg, tilt)
    }
}

/// The tilts of the sweep within `range_deg` of table-up.
pub(super) fn tilts_within(range_deg: u8) -> Vec<f32> {
    TILT_ANGLES_DEG
        .iter()
        .copied()
        .filter(|tilt| tilt.abs() <= f32::from(range_deg))
        .collect()
}

/// Measures the chosen sky and head on the stone of `measured`.
pub(super) fn measure(measured: &Measured, options: SkyOptions, aset_grid: bool) -> SkyReport {
    let stone = &measured.stone;
    let (sky, head) = (options.sky.sky(), options.head());
    let trace = trace_pose_set(
        stone.finished(),
        &stone.gem,
        (0.0, FACE_UP_PITCH),
        FACE_GRID,
        MetricsWanted::ALL,
    );
    let observed = sum_pose_figures(&trace, &sky, head);
    let grid = aset_grid
        .then(|| pose_lightness_grid(&trace, &sky, head))
        .flatten();
    let curve = measured
        .axes
        .as_deref()
        .map(|axes| curve(stone, options, axes, measured.tilt_range_deg));
    let mut figures = table_up_figures(options, &observed);
    if let Some(curve) = &curve {
        figures.push(Figure::percent(
            GROUP_SKY,
            "sky_tilt_brightness_pct",
            "Brightness, tilt average",
            mean_brightness(curve),
        ));
    }
    SkyReport {
        options,
        figures,
        curve,
        grid,
    }
}

/// The words that name the sky and head, then every table-up figure under them.
fn table_up_figures(options: SkyOptions, observed: &ObservedOpticalMetrics) -> Vec<Figure> {
    let d_line = observed.d_line.value;
    let energy = d_line.and_then(|value| value.active_energy);
    let budget = d_line.and_then(|value| value.budget);
    let face = d_line.and_then(|value| value.appearance);
    let percent = |key, label, value: Option<f32>| {
        Figure::percent(GROUP_SKY, key, label, value.map(f64::from))
    };
    let mut figures = vec![
        Figure::word(GROUP_SKY, "sky", "Sky", Some(options.sky.word())),
        Figure::plain(
            GROUP_SKY,
            "sky_head_deg",
            "Head, degrees",
            Some(f64::from(options.head_deg)),
        ),
        Figure::word(
            GROUP_SKY,
            "sky_head_edge",
            "Head edge",
            Some(options.head_edge()),
        ),
        percent(
            "sky_brilliance_pct",
            "Brilliance",
            d_line.map(|value| value.brilliance_pct),
        ),
        percent(
            "sky_glare_pct",
            "Glare",
            energy.map(|group| group.glare_pct),
        ),
        percent(
            "sky_brightness_pct",
            "Brightness",
            energy.map(|group| group.brightness_pct),
        ),
        percent(
            "sky_head_shadow_pct",
            "Head shadow",
            energy.map(|group| group.head_shadow_pct),
        ),
        percent("sky_leak_pct", "Leak", budget.map(|group| group.leak_pct)),
        percent(
            "sky_dark_sky_pct",
            "Dark sky",
            budget.map(|group| group.dark_sky_pct),
        ),
        percent(
            "sky_unresolved_pct",
            "Unresolved",
            energy.map(|group| group.unresolved_pct),
        ),
        percent(
            "sky_windowing_pct",
            "Windowing",
            d_line.map(|value| value.windowing_pct),
        ),
        percent(
            "sky_extinction_pct",
            "Extinction",
            d_line.map(|value| value.extinction_pct),
        ),
        percent("sky_lit_pct", "Lit face", face.map(|group| group.lit_pct)),
        percent(
            "sky_extinct_by_head_pct",
            "Extinct by the head",
            face.map(|group| group.extinct_by_head_pct),
        ),
    ];
    figures.extend(score_figures(observed));
    figures
}

/// Contrast and the figures of the turned views.
fn score_figures(observed: &ObservedOpticalMetrics) -> [Figure; 4] {
    let d_line = observed.d_line.value;
    let fire = observed.fire_and_scintillation.value;
    let plain =
        |key, label, value: Option<f32>| Figure::plain(GROUP_SKY, key, label, value.map(f64::from));
    [
        plain(
            "sky_contrast",
            "Contrast",
            d_line.map(|value| value.aset.contrast),
        ),
        Figure::percent(
            GROUP_SKY,
            "sky_fire_index",
            "Fire",
            fire.map(|value| value.fire_index).map(f64::from),
        ),
        Figure::percent(
            GROUP_SKY,
            "sky_scintillation_pct",
            "Scintillation",
            fire.and_then(|value| value.scintillation_pct)
                .map(f64::from),
        ),
        plain(
            "sky_rock_difference",
            "Rock difference",
            fire.and_then(|value| value.rock_difference),
        ),
    ]
}

/// The curves of the four axes: the rated ones of `axes` and Brightness under `options`.
fn curve(
    stone: &ScoredStone,
    options: SkyOptions,
    axes: &[AxisProfile],
    range_deg: u8,
) -> TiltCurve {
    let tilts = tilts_within(range_deg);
    let poses: Vec<(f32, f32)> = PROFILE_AZIMUTHS_DEG
        .iter()
        .flat_map(|&azimuth| tilts.iter().map(move |&tilt| tilt_pose(azimuth, tilt)))
        .collect();
    let observed = evaluate_pose_list(
        stone.finished(),
        &stone.gem,
        &poses,
        FACE_GRID,
        false,
        (&options.sky.sky(), options.head()),
    );
    let curves = PROFILE_AZIMUTHS_DEG
        .iter()
        .zip(axes)
        .zip(observed.chunks(tilts.len().max(1)))
        .map(|((&azimuth_deg, axis), poses)| CurveAxis {
            azimuth_deg,
            rated: axis.measured.then(|| {
                [&axis.brilliance, &axis.windowing, &axis.extinction]
                    .map(|values| within(values, range_deg))
            }),
            brightness: poses
                .iter()
                .map(|pose| {
                    let energy = pose.d_line.value.and_then(|value| value.active_energy);
                    energy.map(|group| f64::from(group.brightness_pct))
                })
                .collect(),
        })
        .collect();
    TiltCurve {
        tilts,
        axes: curves,
    }
}

/// The entries of a whole curve at the tilts within `range_deg`.
fn within(values: &[f32; 181], range_deg: u8) -> Vec<f64> {
    TILT_ANGLES_DEG
        .iter()
        .zip(values)
        .filter(|(tilt, _)| tilt.abs() <= f32::from(range_deg))
        .map(|(_, &value)| f64::from(value))
        .collect()
}

/// The mean of every Brightness of the curve; `None` when any pose has none.
fn mean_brightness(curve: &TiltCurve) -> Option<f64> {
    let mut sum = 0.0;
    let mut count = 0_u32;
    for value in curve.axes.iter().flat_map(|axis| &axis.brightness) {
        sum += (*value)?;
        count += 1;
    }
    (count > 0).then(|| sum / f64::from(count))
}

/// The curve of one column of [`CURVES`], `None` for a value the axis does not have.
fn column(axis: &CurveAxis, curve: usize, tilts: usize) -> Vec<Option<f64>> {
    if curve == 3 {
        return axis.brightness.clone();
    }
    axis.rated.as_ref().map_or_else(
        || vec![None; tilts],
        |rated| rated[curve].iter().copied().map(Some).collect(),
    )
}

/// The curves as one table per axis.
pub(super) fn curve_text(curve: &TiltCurve) -> String {
    let headers = [
        "Tilt",
        "Rated brilliance %",
        "Rated windowing %",
        "Rated extinction %",
        "Sky brightness %",
    ];
    let blocks: Vec<String> = curve
        .axes
        .iter()
        .map(|axis| {
            let columns: [Vec<Option<f64>>; 4] =
                std::array::from_fn(|at| column(axis, at, curve.tilts.len()));
            let rows: Vec<Vec<String>> = curve
                .tilts
                .iter()
                .enumerate()
                .map(|(row, &tilt)| {
                    let mut cells = vec![fixed(f64::from(tilt), 0)];
                    cells.extend(columns.iter().map(|values| {
                        fixed_or_na(values.get(row).copied().flatten(), PERCENT_DECIMALS)
                    }));
                    cells
                })
                .collect();
            format!(
                "Tilt curve, axis at {} deg:\n{}",
                fixed(f64::from(axis.azimuth_deg), 0),
                table(&headers, &[Align::Right; 5], &rows)
            )
        })
        .collect();
    blocks.join("\n")
}

/// The object `sky_diagnostic` of the JSON report.
pub(super) fn json(report: &SkyReport) -> Value {
    let figures: Map<String, Value> = report
        .figures
        .iter()
        .map(|figure| (figure.key.to_owned(), figure.json()))
        .collect();
    let mut object = json!({
        "sky": report.options.sky.word(),
        "head_deg": report.options.head_deg,
        "head_edge": report.options.head_edge(),
        "figures": figures,
    });
    if let Some(curve) = &report.curve {
        let axes: Vec<Value> = curve.axes.iter().map(axis_json).collect();
        object["tilt_curve"] = json!({ "tilt_deg": curve.tilts, "axes": axes });
    }
    object
}

/// One axis of the curve as JSON; a rated curve that was not measured is `null`.
fn axis_json(axis: &CurveAxis) -> Value {
    let decimals = i32::try_from(PERCENT_DECIMALS).unwrap_or(2);
    let numbers = |values: &[Option<f64>]| {
        let values = values.iter().map(|&value| json_optional(value, decimals));
        Value::Array(values.collect())
    };
    let mut object = Map::new();
    object.insert("azimuth_deg".to_owned(), json!(axis.azimuth_deg));
    for (at, name) in CURVES.iter().enumerate() {
        let value = if at < 3 && axis.rated.is_none() {
            Value::Null
        } else {
            numbers(&column(axis, at, axis.brightness.len()))
        };
        object.insert((*name).to_owned(), value);
    }
    Value::Object(object)
}

/// The CSV columns of the chosen sky, as `(header, cell)`: the figures, then with `--tilt` the
/// tilts and the four curves of each axis, a curve in one cell with `;` between its values.
pub(super) fn csv_columns(report: &SkyReport) -> Vec<(String, String)> {
    let mut columns: Vec<(String, String)> = report
        .figures
        .iter()
        .map(|figure| (figure.key.to_owned(), figure.csv()))
        .collect();
    let Some(curve) = &report.curve else {
        return columns;
    };
    let tilts: Vec<String> = curve
        .tilts
        .iter()
        .map(|&tilt| fixed(f64::from(tilt), 0))
        .collect();
    columns.push(("sky_tilt_curve_tilt_deg".to_owned(), tilts.join(";")));
    for axis in &curve.axes {
        for (at, name) in CURVES.iter().enumerate() {
            let cells: Vec<String> = column(axis, at, curve.tilts.len())
                .into_iter()
                .map(|value| {
                    value.map_or_else(String::new, |number| fixed(number, PERCENT_DECIMALS))
                })
                .collect();
            let azimuth = fixed(f64::from(axis.azimuth_deg), 0);
            columns.push((format!("sky_tilt_curve_{azimuth}_{name}"), cells.join(";")));
        }
    }
    columns
}
