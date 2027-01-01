//! `metrics`: the optical and geometric figures of a design, as text, JSON or one CSV row.
//!
//! The optical figures are the ones the Optimize tab and the sweep score with: one table-up
//! measurement under the standard, the grading tray at the canonical light pose, whatever
//! `--lighting` says. Another `--lighting` adds the block "In this light" to the text and JSON
//! reports (the `light_report` module). With `--tilt` the tilt
//! averages are the mean over every tilt to 90 degrees on four axes (181 angles each, the
//! scoring tools' figure); `--tilt-range DEG` (15, 20, 30, 45, 60 or 90) narrows the mean to the
//! tilts up to that range (`average_axis_profiles_within`), as the app's Tilt Average Range
//! does for Compare and Baseline, and the report then names the range. The command line never
//! reads the app's settings file. With `--ri-range` the stone is traced across refractive
//! indices and the report adds the range it works in (the `ri_report` module). The proportions
//! and the yield come from the solid.
//!
//! A design with concave tiers is measured as the stone with its tools, the stone the Compare
//! window draws and Optimize scores (`Design::tools_for_scoring`, `StoneGeometry`): the optics
//! see the grooves and dimples, and the volume (so Volume over width cubed and the yield) is
//! the carved volume. The widths, heights and the table stay the flat stone's, as in the cut
//! sheet. A design without concave tiers has no tools and its figures are exactly the flat
//! stone's.
//!
//! Frosted facets and a frosted girdle are measured too (`Design::facet_finishes_from_solved`):
//! they scatter the traced light as they do in the render. A frosted stone's figures are a
//! sampled estimate, repeatable for the same design but not smooth in the angles. A design
//! without frosting is exactly the polished stone's.
//!
//! The table-up group also carries Contrast and the zone shares of the face-up view
//! (`GemOpticalMetrics::aset`): the percentages of the stone's face whose light leaves in the red
//! (45-75 deg), green (0-45 deg) or blue (75-90 deg) zone, by the elevation above the plane
//! across the line of sight (the center of the view is 90 deg), of the Contrast View (ASET-Style)
//! lighting, and the dark share, split into leak (the main light of a cell leaves through the
//! pavilion or below the horizon) and lost (too much of a cell's light could not be followed). Contrast is Pleochroma's own
//! measure, 0 to 100: the mean step in lightness between neighboring cells of the 48 x 48 grid.
//! `--aset-grid` prints those values under the figures, so Contrast can be recomputed by hand.
//! ASET is a registered trademark of the Gemological Institute of America, Inc. (GIA).
//! Pleochroma is not affiliated with or endorsed by GIA or the American Gem Society.
//!
//! The girdle is given twice. `girdle_pct_of_width` is the band, the full height of the girdle
//! faces (`StoneProportions`), the figure the total depth adds up with. `girdle_line_pct_of_width`
//! is the girdle read at its line, as the editor's proportion verdict and the cutting sheet read
//! it (`pleochroma_editor::view_model::girdle_reading::GirdleReading`, its thinnest end), and is
//! empty without a girdle line. It is the first of the appended CSV columns
//! ([`APPENDED_CSV_KEYS`]), which follow every older column, so the older columns keep their place.
//!
//! With `--pattern` the report adds the pattern figures by region, the dark pocket and the
//! windowing at small tilts (the `pattern_report` module). They
//! are separate from the figures above: the text prints them in their own block, the JSON adds
//! them to `figures` (keys sorted), and the CSV appends them after the appended columns and before
//! `tilt_range_deg`.
//!
//! Every report names the figure model (`figure_model`) and adds, after every column above, the
//! light budget, the face classes and the head ladder of the table-up view, and with `--tilt`
//! the tilt to window and the tilt motion (the `model_report` module). `--sky`, `--head` and
//! `--hard-head` add the figures under that sky and head, told apart from the rated ones (the
//! `sky_report` module); `--precision` adds how far each figure moves on the grid shifted by
//! half a cell (the `precision` module).

use super::{deliver, open};
use crate::{
    args::{MetricsArgs, ReportFormat, lighting_name},
    load::Loaded,
    materials::{Catalogue, Scoring, resolve_scoring},
    outcome::{CliError, CommandResult},
    stone::{Analysis, analyze},
};
use figure::Figure;
use pleochroma::{
    color::metrics::{
        AsetAreaShares, AxisProfile, GemOpticalMetrics, LightnessGrid, TiltToWindow,
        canonical_environment, evaluate_all_axes_profiles_finished_threaded,
        evaluate_aset_spot_grid_finished, evaluate_gem_optical_metrics_finished, tilt_to_window,
    },
    geometry::{
        meet_solver::SolvedTier,
        stone_metrics::{StoneProportions, measure_solid},
    },
    optics::raytracer::camera::FACE_UP_PITCH,
};
use pleochroma_cut_core::{CANONICAL_LIGHTING_PRESET, Design, volumetric_yield};
use pleochroma_editor::{
    metric_deltas::{DEFAULT_DISPLAY_TILT_WINDOW_DEG, average_axis_profiles_within},
    optimize_view::facet_count_from_solved,
    ri_range::RiRange,
    sweep::TiltAverages,
    view_model::girdle_reading::GirdleReading,
};
// What the test files of the report read beside the code under test.
#[cfg(test)]
use pleochroma::{color::metrics::FinishedStone, geometry::StoneGeometry};
#[cfg(test)]
use pleochroma_cut_core::optimize::{CANONICAL_LIGHT_PITCH, CANONICAL_LIGHT_YAW};
#[cfg(test)]
use pleochroma_editor::solve_policy::design_to_gpu_planes_from_solved;
#[cfg(test)]
use render::{GRID_CAPTION_START, aset_grid_text, grid_caption};
use render::{csv_report, json_report, text_report};
#[cfg(test)]
use serde_json::Value;
use stone::ScoredStone;

/// The heading of the table-up figures.
const GROUP_TABLE_UP: &str = "Optics, table up";

/// The heading of the tilt averages over every tilt, the default range.
const GROUP_TILT: &str = "Optics, tilt average over 4 axes and 181 angles";

/// The heading of the tilt averages for a range of `range_deg` each way: the heading of every
/// tilt at 90, else one that names the range and its angle count (2 x range + 1). A table of
/// `&'static str`, because a figure's group is static.
const fn tilt_group(range_deg: u8) -> &'static str {
    match range_deg {
        15 => "Optics, tilt average to ±15° over 4 axes and 31 angles",
        20 => "Optics, tilt average to ±20° over 4 axes and 41 angles",
        30 => "Optics, tilt average to ±30° over 4 axes and 61 angles",
        45 => "Optics, tilt average to ±45° over 4 axes and 91 angles",
        60 => "Optics, tilt average to ±60° over 4 axes and 121 angles",
        _ => GROUP_TILT,
    }
}

/// The heading of the proportions.
const GROUP_PROPORTIONS: &str = "Proportions";

/// The heading of the counts and the yield.
const GROUP_STONE: &str = "Stone";

/// The key of the girdle read at its line (see [`girdle_line_percent`]).
const GIRDLE_LINE_KEY: &str = "girdle_line_pct_of_width";

/// The key of Contrast, the mean step in lightness between neighboring cells.
const CONTRAST_KEY: &str = "table_up_contrast";

/// Figures placed last in the CSV row, in this order and after every older column, so a script
/// that reads the columns by position keeps working. Text and JSON keep them beside their kin.
const APPENDED_CSV_KEYS: [&str; 8] = [
    GIRDLE_LINE_KEY,
    CONTRAST_KEY,
    "table_up_aset_red_pct",
    "table_up_aset_green_pct",
    "table_up_aset_blue_pct",
    "table_up_aset_dark_pct",
    "table_up_aset_leak_pct",
    "table_up_aset_lost_pct",
];

/// Everything measured off one stone.
struct Measured {
    /// The stone the figures were read off, for the further traces of the report.
    stone: ScoredStone,
    table_up: GemOpticalMetrics,
    /// The lightness of every cell of the face-up grid, when it was asked for (`--aset-grid`).
    aset_grid: Option<LightnessGrid>,
    tilt: Option<TiltAverages>,
    /// The curves of the four axes, when the tilts were asked for.
    axes: Option<Vec<AxisProfile>>,
    /// The tilt to window of those curves.
    tilt_onset: Option<TiltToWindow>,
    /// The range the tilt averages cover, in degrees each way (90: every tilt).
    tilt_range_deg: u8,
    proportions: StoneProportions,
    /// The thinnest girdle thickness at its line, percent of the width ([`girdle_line_percent`]).
    girdle_line_pct: Option<f64>,
    vol_w3: Option<f64>,
    depth_pct: Option<f64>,
    yield_pct: Option<f64>,
    facets: usize,
    tiers: usize,
    warnings: usize,
}

/// [`measure_within`] with the tilt averages over every tilt when `tilt` is set.
#[cfg(test)]
fn measure(
    design: &Design,
    analysis: &Analysis,
    solved: &[SolvedTier],
    scoring: &Scoring,
    tilt: bool,
    aset_grid: bool,
) -> Result<Measured, CliError> {
    let range = tilt.then_some(DEFAULT_DISPLAY_TILT_WINDOW_DEG);
    measure_within(design, analysis, solved, scoring, range, aset_grid)
}

/// Measures the stone of `design`, whose solve is `solved` and whose analysis is `analysis`,
/// under the standard. `tilt_range` also averages the tilts up to that many degrees each way; `aset_grid` also reads
/// the grid of lightness values Contrast is computed from.
fn measure_within(
    design: &Design,
    analysis: &Analysis,
    solved: &[SolvedTier],
    scoring: &Scoring,
    tilt_range: Option<u8>,
    aset_grid: bool,
) -> Result<Measured, CliError> {
    // The table-up figures, the lightness grid and the tilt average score this one stone.
    let scored = ScoredStone::of(design, solved, scoring)?;
    let stone = scored.finished();
    let gem = &scored.gem;
    let environment = canonical_environment();
    let table_up =
        evaluate_gem_optical_metrics_finished(stone, gem, 0.0, FACE_UP_PITCH, environment);
    if !table_up.measured {
        return Err(CliError::design(
            "the stone cannot be measured: it has no facet planes",
        ));
    }
    let aset_grid = if aset_grid {
        evaluate_aset_spot_grid_finished(stone, gem, 0.0, FACE_UP_PITCH, environment)
    } else {
        None
    };
    // The same 721 poses the scoring tools trace. At 90 the average is that of every tilt.
    let axes = tilt_range.map(|_| evaluate_all_axes_profiles_finished_threaded(stone, gem, None));
    let tilt = tilt_range
        .zip(axes.as_deref())
        .and_then(|(range, axes)| average_axis_profiles_within(axes, f32::from(range)));
    let tilt_onset = axes.as_deref().map(tilt_to_window);
    let solid = measure_solid(&scored.planes)
        .ok_or_else(|| CliError::design("the stone cannot be measured: it has no usable volume"))?;
    let mesh = analysis
        .mesh
        .as_ref()
        .ok_or_else(|| CliError::design("the stone has no solid to measure"))?;
    let width = solid.width_axis;
    // The carved volume (the flat one without tools, or when the tools leave no closed stone),
    // the measure the cut sheet and the yield report read.
    let volume = Design::carved_metrics(Some(solid), &scored.planes, &scored.tools)
        .map_or(solid.volume, |m| m.volume);
    let (vol_w3, depth_pct) = if width > 1e-9 {
        (
            Some(volume / (width * width * width)),
            Some(100.0 * solid.total_height / width),
        )
    } else {
        (None, None)
    };
    let yield_pct = measure_solid(&design.preform.planes())
        .and_then(|rough| volumetric_yield(volume, rough.volume))
        .map(|fraction| fraction * 100.0);
    let proportions = StoneProportions::from_solid(&solid, mesh, &scored.planes);
    let girdle_line_pct = girdle_line_percent(GirdleReading::of(design, solved, &proportions));
    Ok(Measured {
        stone: scored,
        table_up,
        aset_grid,
        tilt,
        axes,
        tilt_onset,
        tilt_range_deg: tilt_range.unwrap_or(DEFAULT_DISPLAY_TILT_WINDOW_DEG),
        proportions,
        girdle_line_pct,
        vol_w3,
        depth_pct,
        yield_pct,
        facets: facet_count_from_solved(design, solved),
        tiers: design.tiers.len(),
        warnings: analysis.warnings.len(),
    })
}

/// The girdle's thinnest thickness at its LINE as a percentage of the width: the corners where
/// the girdle faces meet and the ends of level edges, where the editor's proportion verdict and
/// the cutting sheet read it (`GirdleReading::Line`, its thinnest end). `None` when `reading`
/// has no girdle line (no girdle tier, or no crown or pavilion facet reaching the girdle faces):
/// the reading's band fallback is what `girdle_pct_of_width` already gives.
fn girdle_line_percent(reading: Option<GirdleReading>) -> Option<f64> {
    match reading? {
        line @ GirdleReading::Line { .. } => Some(line.judged_percent()),
        GirdleReading::Band { .. } => None,
    }
}

/// The figures of `measured`, in report order.
fn figures(measured: &Measured) -> Vec<Figure> {
    let mut all = optics_figures(measured);
    all.extend(shape_figures(measured));
    all
}

/// The table-up figures, and the tilt averages when they were measured.
fn optics_figures(measured: &Measured) -> Vec<Figure> {
    let table = &measured.table_up;
    let mut figures = vec![
        Figure::percent(
            GROUP_TABLE_UP,
            "table_up_brilliance_pct",
            "Brilliance",
            Some(f64::from(table.brilliance_pct)),
        ),
        Figure::percent(
            GROUP_TABLE_UP,
            "table_up_windowing_pct",
            "Windowing",
            Some(f64::from(table.windowing_pct)),
        ),
        Figure::percent(
            GROUP_TABLE_UP,
            "table_up_extinction_pct",
            "Extinction",
            Some(f64::from(table.extinction_pct)),
        ),
        Figure::percent(
            GROUP_TABLE_UP,
            "table_up_fire_index",
            "Fire",
            Some(f64::from(table.fire_index)),
        ),
        Figure::percent(
            GROUP_TABLE_UP,
            "table_up_scintillation_pct",
            "Scintillation",
            Some(f64::from(table.scintillation_pct)),
        ),
        Figure::plain(
            GROUP_TABLE_UP,
            CONTRAST_KEY,
            "Contrast",
            table.aset.map(|shares| f64::from(shares.contrast)),
        ),
    ];
    figures.extend(zone_figures(table.aset));
    if let Some(tilt) = &measured.tilt {
        let group = tilt_group(measured.tilt_range_deg);
        figures.extend([
            Figure::percent(
                group,
                "tilt_brilliance_pct",
                "Brilliance",
                Some(f64::from(tilt.brilliance_pct)),
            ),
            Figure::percent(
                group,
                "tilt_windowing_pct",
                "Windowing",
                Some(f64::from(tilt.windowing_pct)),
            ),
            Figure::percent(
                group,
                "tilt_extinction_pct",
                "Extinction",
                Some(f64::from(tilt.extinction_pct)),
            ),
        ]);
    }
    figures
}

/// The zone shares of the face-up view, each `None` when the stone has no readings. Red, green
/// and blue are the zones of the Contrast View (ASET-Style) lighting; dark is leak plus lost.
fn zone_figures(aset: Option<AsetAreaShares>) -> [Figure; 6] {
    let share =
        |pick: fn(&AsetAreaShares) -> f32| aset.as_ref().map(|shares| f64::from(pick(shares)));
    [
        Figure::percent(
            GROUP_TABLE_UP,
            "table_up_aset_red_pct",
            "Zone red, 45-75 deg",
            share(|shares| shares.red_pct),
        ),
        Figure::percent(
            GROUP_TABLE_UP,
            "table_up_aset_green_pct",
            "Zone green, 0-45 deg",
            share(|shares| shares.green_pct),
        ),
        Figure::percent(
            GROUP_TABLE_UP,
            "table_up_aset_blue_pct",
            "Zone blue, 75-90 deg",
            share(|shares| shares.blue_pct),
        ),
        Figure::percent(
            GROUP_TABLE_UP,
            "table_up_aset_dark_pct",
            "Zone dark",
            share(AsetAreaShares::dark_pct),
        ),
        Figure::percent(
            GROUP_TABLE_UP,
            "table_up_aset_leak_pct",
            "Zone dark: leak",
            share(|shares| shares.leak_pct),
        ),
        Figure::percent(
            GROUP_TABLE_UP,
            "table_up_aset_lost_pct",
            "Zone dark: lost",
            share(|shares| shares.lost_pct),
        ),
    ]
}

/// The proportions, the yield and the counts.
fn shape_figures(measured: &Measured) -> Vec<Figure> {
    let proportions = &measured.proportions;
    vec![
        Figure::percent(
            GROUP_PROPORTIONS,
            "table_pct_of_width",
            "Table, of width",
            proportions.table_percent,
        ),
        Figure::percent(
            GROUP_PROPORTIONS,
            "crown_pct_of_width",
            "Crown height, of width",
            proportions.crown_to_width_percent,
        ),
        Figure::percent(
            GROUP_PROPORTIONS,
            "pavilion_pct_of_width",
            "Pavilion depth, of width",
            proportions.pavilion_to_width_percent,
        ),
        Figure::percent(
            GROUP_PROPORTIONS,
            "girdle_pct_of_width",
            "Girdle thickness, of width",
            proportions.girdle_to_width_percent,
        ),
        Figure::percent(
            GROUP_PROPORTIONS,
            GIRDLE_LINE_KEY,
            "Girdle line, of width",
            measured.girdle_line_pct,
        ),
        Figure::percent(
            GROUP_PROPORTIONS,
            "total_depth_pct_of_width",
            "Total depth, of width",
            measured.depth_pct,
        ),
        Figure::plain(
            GROUP_PROPORTIONS,
            "length_to_width",
            "Length to width",
            proportions.length_to_width,
        ),
        Figure::plain(
            GROUP_PROPORTIONS,
            "volume_over_width_cubed",
            "Volume over width cubed",
            measured.vol_w3,
        ),
        Figure::percent(
            GROUP_STONE,
            "yield_pct",
            "Yield, of the rough",
            measured.yield_pct,
        ),
        Figure::count(GROUP_STONE, "facets", "Facets", measured.facets),
        Figure::count(GROUP_STONE, "tiers", "Tiers", measured.tiers),
        Figure::count(GROUP_STONE, "warnings", "Warnings", measured.warnings),
    ]
}

/// A measured design, ready to print.
struct Built {
    name: String,
    file: String,
    material: String,
    n_d: f64,
    /// The lighting of the rated figures: the grading tray under every `--lighting`.
    lighting: &'static str,
    figures: Vec<Figure>,
    /// The figures of the `model_report` module, after every other column of the CSV.
    model_figures: Vec<Figure>,
    /// The tilt range as `--tilt-range` gave it; `None` without the flag, when neither the JSON
    /// nor the CSV names a range.
    tilt_range_deg: Option<u8>,
    /// The lightness of the face-up grid, printed under the figures of the text report.
    aset_grid: Option<LightnessGrid>,
    /// The traced range of refractive indices, when it was asked for (`--ri-range`).
    ri_range: Option<RiRange>,
    /// The figures of `--pattern`, empty without the flag.
    pattern: Vec<Figure>,
    /// The figures under the sky and head of the options.
    sky: Option<sky_report::SkyReport>,
    /// The comparisons of `--precision`.
    precision: Option<Vec<precision::Pair>>,
    /// The figures under another `--lighting`.
    in_this_light: Option<light_report::LightReport>,
    notes: Vec<String>,
}

/// Measures `loaded` for `args`.
///
/// # Errors
///
/// [`CliError`] when the material is unknown or the design is not a usable stone.
fn build(loaded: &Loaded, catalogue: &Catalogue, args: &MetricsArgs) -> Result<Built, CliError> {
    let scoring = resolve_scoring(&loaded.design, catalogue, args.material.as_ref())?;
    let analysis = analyze(&loaded.design);
    let solved = analysis.require_stone(&loaded.design)?;
    let tilt_range = args.tilt.then(|| {
        args.tilt_range_deg
            .unwrap_or(DEFAULT_DISPLAY_TILT_WINDOW_DEG)
    });
    let grid = args.aset_grid && matches!(args.format, ReportFormat::Text);
    let measured = measure_within(
        &loaded.design,
        &analysis,
        solved,
        &scoring,
        tilt_range,
        grid && args.sky.is_none(),
    )?;
    let ri_range = if args.ri_range {
        Some(ri_report::trace(&loaded.design, solved, &scoring)?)
    } else {
        None
    };
    let (pattern, others) = if args.pattern {
        let report = pattern_report::of_stone(&measured.stone, args.precision)?;
        (report.figures, report.others)
    } else {
        (Vec::new(), Vec::new())
    };
    let mut sky = args
        .sky
        .map(|options| sky_report::measure(&measured, options, grid));
    let precision = args
        .precision
        .then(|| precision::measure(&measured, args.sky, args.lighting, &pattern, others));
    let model_figures = model_report::figures(&measured);
    let in_this_light = (args.lighting != CANONICAL_LIGHTING_PRESET)
        .then(|| light_report::measure(&measured.stone, args.lighting));
    let figures = figures(&measured);
    // With a chosen sky the grid is that sky's, and the lighting's own was not read.
    let aset_grid = sky
        .as_mut()
        .and_then(|report| report.grid.take())
        .or(measured.aset_grid);
    let mut notes = loaded.notes.clone();
    notes.extend(scoring.note.clone());
    Ok(Built {
        name: loaded.name.clone(),
        file: loaded.file_name.clone(),
        material: scoring.label.clone(),
        n_d: scoring.n_d(),
        lighting: lighting_name(CANONICAL_LIGHTING_PRESET),
        figures,
        model_figures,
        tilt_range_deg: args.tilt_range_deg.filter(|_| args.tilt),
        aset_grid,
        ri_range,
        pattern,
        sky,
        precision,
        in_this_light,
        notes,
    })
}

mod figure;
mod light_report;
mod model_report;
mod pattern_report;
pub(super) mod precision;
mod render;
mod ri_report;
mod sky_report;
pub(super) mod stone;

#[cfg(test)]
mod tests;

#[cfg(test)]
mod tests_basics;

#[cfg(test)]
mod tests_concave;

#[cfg(test)]
mod tests_ri_range;

#[cfg(test)]
mod tests_short_masts;

#[cfg(test)]
mod tests_frosted;

#[cfg(test)]
mod tests_pattern_columns;

#[cfg(test)]
mod tests_tilt_pattern;

/// Runs `metrics`.
///
/// # Errors
///
/// [`CliError`] when the design cannot be opened, the material is unknown or the design is not
/// a usable stone (exit 2).
pub fn run(args: &MetricsArgs) -> CommandResult {
    let (loaded, catalogue) = open(&args.design, args.db.as_deref())?;
    loaded.with_load_notes(report_of(&loaded, &catalogue, args))
}

/// The report of `metrics` on the opened file.
fn report_of(loaded: &Loaded, catalogue: &Catalogue, args: &MetricsArgs) -> CommandResult {
    let built = build(loaded, catalogue, args)?;
    let report = match args.format {
        ReportFormat::Text => text_report(&built),
        ReportFormat::Json => json_report(&built),
        ReportFormat::Csv => csv_report(&built),
    };
    let mut outcome = deliver(report, args.out.as_deref());
    if matches!(args.format, ReportFormat::Csv) {
        for note in &built.notes {
            outcome = outcome.with_note(&format!("note: {note}"));
        }
    }
    Ok(outcome)
}
