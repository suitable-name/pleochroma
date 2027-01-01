//! `metrics --precision`: how far each figure moves when the same view is sampled on the grid
//! shifted by half a cell, the data the noise bands are set from.
//!
//! One entry per figure, light and grid (24 and 48 cells a side): both values, their absolute
//! difference and the cells both were read from. The lights are the rated standard
//! (`standard`), the sky and head of the options (`sky`) and, for a `--lighting` that does not
//! read as the standard does, that light of the block "In this light", by its own name (`tent`,
//! for example; table-up only). With `--tilt` the means of the rated
//! curves over the range are compared pose by pose, and with `--pattern` the figures of the
//! pattern's two grids, the dark pocket (grid 64, and grid 40 as a search screens it) and the
//! lightness of the regions (the `pattern_report` module). A pair that cannot be formed says
//! why and has no difference.
//!
//! `calibrate-precision` writes the same comparisons for every design of a library
//! ([`calibration_pairs`]).

use super::{
    Measured,
    figure::{Figure, Reading},
    pattern_report,
    sky_report::{tilt_pose, tilts_within},
    stone::{ScoredStone, view_environment},
};
use crate::{
    args::{SkyOptions, lighting_name},
    format::{Align, fixed, fixed_or_na, json_optional, table},
    outcome::CliError,
};
use pleochroma::{
    color::metrics::{
        CellOverlap, DLineMetrics, FACE_GRID, FireAndScintillation, Head, MetricsWanted,
        ObservedOpticalMetrics, PROFILE_AZIMUTHS_DEG, PatternRequest, SCREEN_GRID,
        STANDARD_HEAD_DEG, Sky, evaluate_pose_list, metric_sky, sum_pose_figures, trace_pose_set,
        trace_pose_set_shifted,
    },
    observation::{Observation, ObservationReason, ObservationStatus},
    optics::{LightingPreset, raytracer::camera::FACE_UP_PITCH},
};
use serde_json::{Value, json};

/// The decimals of a value and of a difference.
const DECIMALS: usize = 4;

/// The CSV columns of one entry, after the columns of the figures row.
pub(in crate::commands) const PRECISION_COLUMNS: [&str; 12] = [
    "precision_figure",
    "precision_unit",
    "precision_light",
    "precision_grid",
    "precision_value",
    "precision_shifted_value",
    "precision_abs_difference",
    "precision_sample_kind",
    "precision_samples",
    "precision_shifted_samples",
    "precision_common_samples",
    "precision_status",
];

/// The status of an entry whose two values were compared.
pub(in crate::commands) const COMPARED: &str = "compared";
/// The light gives white paper none, so there is nothing to measure against.
const MISSING_REFERENCE: &str = "missing_reference";
/// No cell, or no pose, has a value in both.
const NO_COMMON_HITS: &str = "no_common_hits";
/// A view was not measured.
pub(in crate::commands) const NOT_MEASURED: &str = "not_measured";
/// The view was measured and has no such figure.
pub(super) const ABSENT: &str = "absent";

/// The grids of the table-up view and of the tilts.
const GRIDS: [u16; 2] = [SCREEN_GRID, FACE_GRID];

/// The tilt ranges `calibration_pairs` compares, in degrees from table-up: the whole curve and
/// the range a search of Design Paths rates.
const CALIBRATION_RANGES_DEG: [u8; 2] = [90, 30];

/// One figure compared between the two grids.
#[derive(Debug, Clone, PartialEq)]
pub(in crate::commands) struct Pair {
    pub(super) figure: String,
    pub(super) unit: &'static str,
    pub(super) light: &'static str,
    pub(super) grid: u16,
    pub(super) value: Option<f64>,
    pub(super) shifted: Option<f64>,
    pub(super) abs_difference: Option<f64>,
    /// What [`Self::samples`] counts; empty where nothing is counted.
    pub(super) sample_kind: &'static str,
    /// The samples of the first grid, of the shifted one and of both.
    pub(super) samples: Option<[u32; 3]>,
    pub(in crate::commands) status: &'static str,
}

/// Reads one figure of a view.
type Read = fn(&ObservedOpticalMetrics) -> Option<f32>;

const fn d_line(observed: &ObservedOpticalMetrics) -> Option<DLineMetrics> {
    observed.d_line.value
}

const fn rock(observed: &ObservedOpticalMetrics) -> Option<FireAndScintillation> {
    observed.fire_and_scintillation.value
}

/// The figures of a view: the name, the unit and how it is read.
const FIGURES: [(&str, &str, Read); 21] = [
    ("brilliance_pct", "percent", |o| {
        d_line(o).map(|v| v.brilliance_pct)
    }),
    ("glare_pct", "percent", |o| {
        d_line(o).and_then(|v| v.active_energy).map(|g| g.glare_pct)
    }),
    ("brightness_pct", "percent", |o| {
        d_line(o)
            .and_then(|v| v.active_energy)
            .map(|g| g.brightness_pct)
    }),
    ("head_shadow_pct", "percent", |o| {
        d_line(o)
            .and_then(|v| v.active_energy)
            .map(|g| g.head_shadow_pct)
    }),
    ("unresolved_pct", "percent", |o| {
        d_line(o)
            .and_then(|v| v.active_energy)
            .map(|g| g.unresolved_pct)
    }),
    ("leak_pct", "percent", |o| {
        d_line(o).and_then(|v| v.budget).map(|g| g.leak_pct)
    }),
    ("dark_sky_pct", "percent", |o| {
        d_line(o).and_then(|v| v.budget).map(|g| g.dark_sky_pct)
    }),
    ("windowing_pct", "percent", |o| {
        d_line(o).map(|v| v.windowing_pct)
    }),
    ("extinction_pct", "percent", |o| {
        d_line(o).map(|v| v.extinction_pct)
    }),
    ("lit_pct", "percent", |o| {
        d_line(o).and_then(|v| v.appearance).map(|g| g.lit_pct)
    }),
    ("extinct_by_head_pct", "percent", |o| {
        d_line(o)
            .and_then(|v| v.appearance)
            .map(|g| g.extinct_by_head_pct)
    }),
    ("contrast", "score", |o| d_line(o).map(|v| v.aset.contrast)),
    ("aset_red_pct", "percent", |o| {
        d_line(o).map(|v| v.aset.red_pct)
    }),
    ("aset_green_pct", "percent", |o| {
        d_line(o).map(|v| v.aset.green_pct)
    }),
    ("aset_blue_pct", "percent", |o| {
        d_line(o).map(|v| v.aset.blue_pct)
    }),
    ("aset_leak_pct", "percent", |o| {
        d_line(o).map(|v| v.aset.leak_pct)
    }),
    ("aset_lost_pct", "percent", |o| {
        d_line(o).map(|v| v.aset.lost_pct)
    }),
    ("doubling_arcmin", "arcmin", |o| {
        d_line(o).map(|v| v.doubling_arcmin)
    }),
    ("fire_index", "percent", |o| rock(o).map(|v| v.fire_index)),
    ("scintillation_pct", "score", |o| {
        rock(o).and_then(|v| v.scintillation_pct)
    }),
    ("rock_difference", "score", |o| {
        rock(o).and_then(|v| v.rock_difference)
    }),
];

/// The figures compared over the tilts, each a mean and a largest difference of one pose.
const TILT_FIGURES: [(&str, &str, &str, Read); 4] = [
    (
        "tilt_mean_brilliance_pct",
        "tilt_max_pose_brilliance_pct",
        "percent",
        |o| d_line(o).map(|v| v.brilliance_pct),
    ),
    (
        "tilt_mean_windowing_pct",
        "tilt_max_pose_windowing_pct",
        "percent",
        |o| d_line(o).map(|v| v.windowing_pct),
    ),
    (
        "tilt_mean_extinction_pct",
        "tilt_max_pose_extinction_pct",
        "percent",
        |o| d_line(o).map(|v| v.extinction_pct),
    ),
    (
        "tilt_mean_brightness_pct",
        "tilt_max_pose_brightness_pct",
        "percent",
        |o| {
            d_line(o)
                .and_then(|v| v.active_energy)
                .map(|g| g.brightness_pct)
        },
    ),
];

/// Why a view without figures has none.
fn refusal_word(observed: &ObservedOpticalMetrics) -> &'static str {
    let unlit = ObservationStatus::Unavailable(ObservationReason::MissingReference);
    if observed.d_line.coverage.status == unlit {
        MISSING_REFERENCE
    } else {
        NOT_MEASURED
    }
}

/// The observation of a view under a light that gives white paper none.
pub(super) const fn unlit() -> ObservedOpticalMetrics {
    ObservedOpticalMetrics {
        d_line: Observation::unavailable(ObservationReason::MissingReference, 0),
        fire_and_scintillation: Observation::unavailable(ObservationReason::MissingReference, 0),
    }
}

/// Every figure of one view under one light on one grid, and on the shifted grid.
pub(super) fn pose_pairs(
    light: &'static str,
    grid: u16,
    [plain, shifted]: [ObservedOpticalMetrics; 2],
    overlap: Option<CellOverlap>,
) -> Vec<Pair> {
    let refused = [&plain, &shifted]
        .into_iter()
        .find(|observed| observed.d_line.value.is_none())
        .map(refusal_word);
    let common = overlap.map_or(0, |cells| cells.common);
    FIGURES
        .iter()
        .map(|&(figure, unit, read)| {
            let (value, other) = (read(&plain), read(&shifted));
            let status = refused.unwrap_or(match (value, other) {
                _ if common == 0 => NO_COMMON_HITS,
                (Some(_), Some(_)) => COMPARED,
                _ => ABSENT,
            });
            let (value, other) = (value.map(f64::from), other.map(f64::from));
            Pair {
                figure: figure.to_owned(),
                unit,
                light,
                grid,
                value,
                shifted: other,
                abs_difference: value
                    .zip(other)
                    .filter(|_| status == COMPARED)
                    .map(|(a, b)| (a - b).abs()),
                sample_kind: "cells",
                samples: overlap.map(|cells| [cells.first, cells.second, cells.common]),
                status,
            }
        })
        .collect()
}

/// The tilt figures of the poses of one light on one grid, `plain[i]` and `shifted[i]` being
/// the same pose. Only poses with a value in both take part.
pub(super) fn tilt_pairs(
    light: &'static str,
    grid: u16,
    plain: &[ObservedOpticalMetrics],
    shifted: &[ObservedOpticalMetrics],
) -> Vec<Pair> {
    let count = |values: usize| u32::try_from(values).unwrap_or(u32::MAX);
    TILT_FIGURES
        .iter()
        .flat_map(|&(mean_name, max_name, unit, read)| {
            let both: Vec<(f64, f64)> = plain
                .iter()
                .zip(shifted)
                .filter_map(|(a, b)| Some((f64::from(read(a)?), f64::from(read(b)?))))
                .collect();
            let samples = [
                count(plain.iter().filter_map(read).count()),
                count(shifted.iter().filter_map(read).count()),
                count(both.len()),
            ];
            let poses = f64::from(samples[2]);
            let means = (!both.is_empty()).then(|| {
                let (a, b) = both
                    .iter()
                    .fold((0.0, 0.0), |(a, b), &(x, y)| (a + x, b + y));
                (a / poses, b / poses)
            });
            let largest = both.iter().map(|(a, b)| (a - b).abs()).reduce(f64::max);
            let status = match (means, plain.first()) {
                (Some(_), _) => COMPARED,
                (None, Some(first)) if first.d_line.value.is_none() => refusal_word(first),
                (None, _) => NO_COMMON_HITS,
            };
            let entry = |figure: &str, values: Option<(f64, f64)>, difference| Pair {
                figure: figure.to_owned(),
                unit,
                light,
                grid,
                value: values.map(|(a, _)| a),
                shifted: values.map(|(_, b)| b),
                abs_difference: difference,
                sample_kind: "poses",
                samples: Some(samples),
                status,
            };
            [
                entry(mean_name, means, means.map(|(a, b)| (a - b).abs())),
                entry(max_name, None, largest),
            ]
        })
        .collect()
}

/// The number a figure of the report reads as, when it has one.
fn number(figure: &Figure) -> Option<f64> {
    match &figure.reading {
        Reading::Number { value, .. } => *value,
        Reading::Count(count) => u32::try_from(*count).ok().map(f64::from),
        Reading::Word(_) => None,
    }
}

/// A comparison of the pattern, under the standard and without counted samples; `missing` is
/// the status when either grid has no value.
pub(super) fn pattern_pair(
    figure: &str,
    unit: &'static str,
    grid: u16,
    [value, shifted]: [Option<f64>; 2],
    missing: &'static str,
) -> Pair {
    let difference = value.zip(shifted).map(|(a, b)| (a - b).abs());
    Pair {
        figure: figure.to_owned(),
        unit,
        light: "standard",
        grid,
        value,
        shifted,
        abs_difference: difference,
        sample_kind: "",
        samples: None,
        status: if difference.is_some() {
            COMPARED
        } else {
            missing
        },
    }
}

/// The figures `--pattern` prints for its two grids, paired by their keys.
pub(super) fn pattern_pairs(pattern: &[Figure]) -> Vec<Pair> {
    let grid = PatternRequest::rock().grid;
    pattern
        .iter()
        .filter_map(|figure| {
            let name = figure.key.strip_prefix("pattern_")?;
            let other = pattern
                .iter()
                .find(|other| other.key.strip_prefix("pattern_grid2_") == Some(name))?;
            let unit = if figure.unit == "%" {
                "percent"
            } else {
                "value"
            };
            let values = [number(figure), number(other)];
            Some(pattern_pair(figure.key, unit, grid, values, ABSENT))
        })
        .collect()
}

/// A light by its name; `None` for one that gives white paper none.
type Light = (&'static str, Option<(Sky, Head)>);

/// The lights the comparison is made under.
fn lights(sky: Option<SkyOptions>, lightings: &[LightingPreset]) -> Vec<Light> {
    let standard = (Sky::standard(), Head::soft(STANDARD_HEAD_DEG));
    let mut lights: Vec<Light> = vec![("standard", Some(standard))];
    if let Some(options) = sky {
        lights.push(("sky", Some((options.sky.sky(), options.head()))));
    }
    for &lighting in lightings {
        if !lighting.stays_with_viewer() {
            let light = metric_sky(&view_environment(lighting));
            lights.push((lighting_name(lighting), light));
        }
    }
    lights
}

/// The table-up view of `stone` on `grid` and on the shifted grid, traced once and read under
/// every light.
fn table_up_pairs(stone: &ScoredStone, lights: &[Light], grid: u16) -> Vec<Pair> {
    let pose = (0.0, FACE_UP_PITCH);
    let wanted = MetricsWanted::ALL;
    let plain = trace_pose_set(stone.finished(), &stone.gem, pose, grid, wanted);
    let shifted = trace_pose_set_shifted(stone.finished(), &stone.gem, pose, grid, wanted);
    let overlap = plain.cell_overlap(&shifted);
    lights
        .iter()
        .flat_map(|&(name, ref light)| {
            let observed = light.as_ref().map_or_else(
                || [unlit(), unlit()],
                |(sky, head)| [&plain, &shifted].map(|trace| sum_pose_figures(trace, sky, *head)),
            );
            pose_pairs(name, grid, observed, overlap)
        })
        .collect()
}

/// Every comparison of the stone of `measured`: the table-up view on both grids, the tilts
/// with `--tilt`, and the pattern figures with `--pattern`, `others` being those of them the
/// report does not print for the second grid.
pub(super) fn measure(
    measured: &Measured,
    sky: Option<SkyOptions>,
    lighting: LightingPreset,
    pattern: &[Figure],
    others: Vec<Pair>,
) -> Vec<Pair> {
    let lights = lights(sky, &[lighting]);
    let mut pairs = Vec::new();
    for grid in GRIDS {
        pairs.extend(table_up_pairs(&measured.stone, &lights, grid));
        if measured.axes.is_some() {
            pairs.extend(tilt_comparisons(measured, &lights, grid));
        }
    }
    pairs.extend(pattern_pairs(pattern));
    pairs.extend(others);
    pairs
}

/// The comparisons `calibrate-precision` writes for one stone.
///
/// They are the table-up view on both grids under the standard, Light Tent and the sun light,
/// the tilts under the standard to 90 and to 30 degrees, and the pattern figures. A figure of
/// the tilts comes with its range.
///
/// # Errors
///
/// [`CliError`] when the pattern of the stone cannot be traced.
pub(in crate::commands) fn calibration_pairs(
    stone: &ScoredStone,
) -> Result<Vec<(Option<u8>, Pair)>, CliError> {
    let lights = lights(
        None,
        &[LightingPreset::LightTent, LightingPreset::DaylightSun],
    );
    let mut pairs: Vec<(Option<u8>, Pair)> = Vec::new();
    let untilted = |pair| (None, pair);
    for grid in GRIDS {
        pairs.extend(
            table_up_pairs(stone, &lights, grid)
                .into_iter()
                .map(untilted),
        );
        pairs.extend(range_pairs(stone, &lights, grid));
    }
    let pattern = pattern_report::of_stone(stone, true)?;
    pairs.extend(pattern_pairs(&pattern.figures).into_iter().map(untilted));
    pairs.extend(pattern.others.into_iter().map(untilted));
    Ok(pairs)
}

/// The tilts of the standard on `grid` for each of [`CALIBRATION_RANGES_DEG`]: the poses of the
/// widest range are traced once and the narrower ones are a part of them.
fn range_pairs(stone: &ScoredStone, lights: &[Light], grid: u16) -> Vec<(Option<u8>, Pair)> {
    let Some(&(name, Some((ref sky, head)))) = lights.first() else {
        return Vec::new();
    };
    let tilts = tilts_within(CALIBRATION_RANGES_DEG[0]);
    let views = tilt_views(stone, &tilts, grid, (sky, head));
    CALIBRATION_RANGES_DEG
        .iter()
        .flat_map(|&range| {
            let [plain, shifted] = views.each_ref().map(|poses| {
                // The poses run axis by axis, each over `tilts` in order.
                poses
                    .iter()
                    .zip(tilts.iter().cycle())
                    .filter(|(_, tilt)| tilt.abs() <= f32::from(range))
                    .map(|(observed, _)| *observed)
                    .collect::<Vec<_>>()
            });
            tilt_pairs(name, grid, &plain, &shifted)
                .into_iter()
                .map(move |pair| (Some(range), pair))
        })
        .collect()
}

/// The figures of the poses of `tilts` on the four axes, on `grid` and on the shifted grid.
fn tilt_views(
    stone: &ScoredStone,
    tilts: &[f32],
    grid: u16,
    light: (&Sky, Head),
) -> [Vec<ObservedOpticalMetrics>; 2] {
    let poses: Vec<(f32, f32)> = PROFILE_AZIMUTHS_DEG
        .iter()
        .flat_map(|&azimuth| tilts.iter().map(move |&tilt| tilt_pose(azimuth, tilt)))
        .collect();
    [false, true].map(|shifted| {
        evaluate_pose_list(stone.finished(), &stone.gem, &poses, grid, shifted, light)
    })
}

/// The tilts within the range of the report on `grid`, under the standard and the chosen sky.
fn tilt_comparisons(measured: &Measured, lights: &[Light], grid: u16) -> Vec<Pair> {
    let tilts = tilts_within(measured.tilt_range_deg);
    let mut pairs = Vec::new();
    for &(name, ref light) in lights {
        let rated = name == "standard" || name == "sky";
        let Some((sky, head)) = light.as_ref().filter(|_| rated) else {
            continue;
        };
        let [plain, shifted] = tilt_views(&measured.stone, &tilts, grid, (sky, *head));
        pairs.extend(tilt_pairs(name, grid, &plain, &shifted));
    }
    pairs
}

/// The CSV cells of one entry, in the order of [`PRECISION_COLUMNS`].
pub(in crate::commands) fn cells(pair: &Pair) -> [String; 12] {
    let value = |value: Option<f64>| value.map_or_else(String::new, |v| fixed(v, DECIMALS));
    let count = |at: usize| {
        pair.samples
            .map_or_else(String::new, |samples| samples[at].to_string())
    };
    [
        pair.figure.clone(),
        pair.unit.to_owned(),
        pair.light.to_owned(),
        pair.grid.to_string(),
        value(pair.value),
        value(pair.shifted),
        value(pair.abs_difference),
        pair.sample_kind.to_owned(),
        count(0),
        count(1),
        count(2),
        pair.status.to_owned(),
    ]
}

/// The entries as the text report prints them.
pub(super) fn text(pairs: &[Pair]) -> String {
    let headers = [
        "Figure",
        "Unit",
        "Light",
        "Grid",
        "Value",
        "Shifted",
        "Difference",
        "Samples (grid, shifted, both)",
        "Status",
    ];
    let rows: Vec<Vec<String>> = pairs
        .iter()
        .map(|pair| {
            let samples = pair.samples.map_or_else(
                || "n/a".to_owned(),
                |[a, b, both]| format!("{a}, {b}, {both} {}", pair.sample_kind),
            );
            vec![
                pair.figure.clone(),
                pair.unit.to_owned(),
                pair.light.to_owned(),
                pair.grid.to_string(),
                fixed_or_na(pair.value, DECIMALS),
                fixed_or_na(pair.shifted, DECIMALS),
                fixed_or_na(pair.abs_difference, DECIMALS),
                samples,
                pair.status.to_owned(),
            ]
        })
        .collect();
    let mut aligns = [Align::Right; 9];
    for left in [0, 1, 2, 8] {
        aligns[left] = Align::Left;
    }
    format!(
        "Precision (each grid against the same grid shifted by half a cell):\n{}",
        table(&headers, &aligns, &rows)
    )
}

/// The entries as the `precision` array of the JSON report.
pub(super) fn json(pairs: &[Pair]) -> Value {
    let decimals = i32::try_from(DECIMALS).unwrap_or(4);
    let entries = pairs.iter().map(|pair| {
        json!({
            "figure": pair.figure,
            "unit": pair.unit,
            "light": pair.light,
            "grid": pair.grid,
            "value": json_optional(pair.value, decimals),
            "shifted_value": json_optional(pair.shifted, decimals),
            "abs_difference": json_optional(pair.abs_difference, decimals),
            "sample_kind": (!pair.sample_kind.is_empty()).then_some(pair.sample_kind),
            "samples": pair.samples.map(|samples| samples[0]),
            "shifted_samples": pair.samples.map(|samples| samples[1]),
            "common_samples": pair.samples.map(|samples| samples[2]),
            "status": pair.status,
        })
    });
    Value::Array(entries.collect())
}
