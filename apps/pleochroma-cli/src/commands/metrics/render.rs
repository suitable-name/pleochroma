//! The report as text, JSON and CSV.
//!
//! Every column the CSV had before the figure model keeps its place under every combination of
//! options. What follows them, in this order: [`FIGURE_MODEL_CSV_KEYS`], the columns of the
//! chosen sky, and the columns of `--precision`, with which the figures row repeats once per
//! compared figure.

use super::{
    APPENDED_CSV_KEYS, Built,
    figure::Figure,
    light_report::{self, LightReport},
    model_report::{FIGURE_MODEL_CSV_KEYS, FIGURE_MODEL_KEY},
    precision, ri_report,
    sky_report::{self, SkyReport},
};
use crate::{
    commands::{key_values, list_block},
    format::{INDEX_DECIMALS, PERCENT_DECIMALS, csv_line, fixed, json_number, json_text},
};
use pleochroma::color::metrics::{FIGURE_MODEL_VERSION, LightnessGrid};
use serde_json::{Map, json};
use std::fmt::Write as _;

/// How the caption above the grid of `--aset-grid` begins.
pub(super) const GRID_CAPTION_START: &str = "Lightness per cell, percent";

/// The caption printed above a grid of `cells` x `cells` cells.
pub(super) fn grid_caption(cells: u16) -> String {
    format!("{GRID_CAPTION_START} ({cells} x {cells}, as seen face-up; '.' = off the stone):")
}

/// The grid of `--aset-grid`: the lightness of every cell in percent, rows from the top of the
/// view down and columns left to right, `.` off the stone, then the Contrast line that the
/// values add up to.
///
/// The command reads its grids at [`pleochroma::color::metrics::FACE_GRID`] cells across, the
/// size at which Contrast is the plain mean that line states.
pub(super) fn aset_grid_text(grid: &LightnessGrid) -> String {
    let mut text = grid_caption(grid.grid());
    text.push('\n');
    for row in grid.lightness().chunks(usize::from(grid.grid()).max(1)) {
        for cell in row {
            match *cell {
                Some(lightness) => {
                    let _ = write!(text, "{:>6.1}", f64::from(lightness) * 100.0);
                }
                None => {
                    let _ = write!(text, "{:>6}", ".");
                }
            }
        }
        text.push('\n');
    }
    let _ = writeln!(
        text,
        "Contrast = 100 x mean |difference| over the {} left-right and up-down pairs = {}",
        grid.pairs(),
        fixed(f64::from(grid.contrast()), PERCENT_DECIMALS)
    );
    text
}

/// The figures as groups of right-aligned values.
fn figure_lines(figures: &[Figure]) -> String {
    let label_width = figures
        .iter()
        .map(|figure| figure.label.chars().count())
        .max()
        .unwrap_or(0);
    let value_width = figures
        .iter()
        .map(|figure| figure.text().chars().count())
        .max()
        .unwrap_or(0);
    let mut text = String::new();
    let mut group = "";
    for figure in figures {
        if figure.group != group {
            if !text.is_empty() {
                text.push('\n');
            }
            text.push_str(figure.group);
            text.push_str(":\n");
            group = figure.group;
        }
        let _ = writeln!(
            text,
            "  {:<label_width$}  {:>value_width$}",
            figure.label,
            figure.text()
        );
    }
    text
}

/// The block of the chosen sky: its figures and its curves.
fn sky_text(report: &SkyReport) -> String {
    let mut text = figure_lines(&report.figures);
    if let Some(curve) = &report.curve {
        text.push('\n');
        text.push_str(&sky_report::curve_text(curve));
    }
    text
}

/// The block of the figures under another lighting.
fn light_text(report: &LightReport) -> String {
    let mut text = figure_lines(&report.figures);
    if report.dark {
        let _ = writeln!(text, "  {}", light_report::NO_LIGHT);
    }
    text
}

/// The line that says which sky and head the grid below it was read under.
fn grid_light_line(report: &SkyReport) -> String {
    format!(
        "Grid under the chosen sky {}, head {} deg, {} edge.\n",
        report.options.sky.word(),
        report.options.head_deg,
        report.options.head_edge()
    )
}

/// The text report.
pub(super) fn text_report(built: &Built) -> String {
    let mut text = key_values(&[
        ("Design", format!("{} ({})", built.name, built.file)),
        ("Material", built.material.clone()),
        ("Index", fixed(built.n_d, INDEX_DECIMALS)),
        ("Lighting", built.lighting.to_string()),
    ]);
    let _ = writeln!(text, "Figure model {FIGURE_MODEL_VERSION}");
    text.push('\n');
    text.push_str(&figure_lines(&built.figures));
    for block in [&built.model_figures, &built.pattern] {
        if !block.is_empty() {
            text.push('\n');
            text.push_str(&figure_lines(block));
        }
    }
    if let Some(light) = &built.in_this_light {
        text.push('\n');
        text.push_str(&light_text(light));
    }
    if let Some(sky) = &built.sky {
        text.push('\n');
        text.push_str(&sky_text(sky));
    }
    if let Some(pairs) = &built.precision {
        text.push('\n');
        text.push_str(&precision::text(pairs));
    }
    if let Some(range) = &built.ri_range {
        text.push('\n');
        text.push_str(&ri_report::text(range));
    }
    if let Some(grid) = &built.aset_grid {
        text.push('\n');
        if let Some(sky) = &built.sky {
            text.push_str(&grid_light_line(sky));
        }
        text.push_str(&aset_grid_text(grid));
    }
    if !built.notes.is_empty() {
        text.push('\n');
        text.push_str(&list_block("Notes", &built.notes));
    }
    text
}

/// The JSON report.
pub(super) fn json_report(built: &Built) -> String {
    let mut figures = Map::new();
    let all = built
        .figures
        .iter()
        .chain(&built.model_figures)
        .chain(&built.pattern);
    for figure in all {
        figures.insert(figure.key.to_string(), figure.json());
    }
    let mut report = json!({
        "design": built.name,
        "file": built.file,
        "material": built.material,
        "refractive_index": json_number(built.n_d, i32::try_from(INDEX_DECIMALS).unwrap_or(4)),
        "lighting": built.lighting,
        "figure_model": FIGURE_MODEL_VERSION,
        "figures": figures,
        "notes": built.notes,
    });
    if let Some(degrees) = built.tilt_range_deg {
        report["tilt_range_deg"] = json!(degrees);
    }
    if let Some(light) = &built.in_this_light {
        report["in_this_light"] = light_report::json(light);
    }
    if let Some(sky) = &built.sky {
        report["sky_diagnostic"] = sky_report::json(sky);
    }
    if let Some(pairs) = &built.precision {
        report["precision"] = precision::json(pairs);
    }
    if let Some(range) = &built.ri_range {
        report["ri_range"] = ri_report::json(range);
    }
    json_text(&report)
}

/// The columns of the figures row as `(header, cell)`, without those of `--precision`.
fn csv_columns(built: &Built) -> Vec<(String, String)> {
    let mut columns: Vec<(String, String)> = [
        ("design", built.name.clone()),
        ("material", built.material.clone()),
        ("refractive_index", fixed(built.n_d, INDEX_DECIMALS)),
        ("lighting", built.lighting.to_string()),
    ]
    .into_iter()
    .map(|(header, cell)| (header.to_owned(), cell))
    .collect();
    let older = built
        .figures
        .iter()
        .filter(|figure| !APPENDED_CSV_KEYS.contains(&figure.key));
    let appended = APPENDED_CSV_KEYS
        .iter()
        .filter_map(|key| built.figures.iter().find(|figure| figure.key == *key));
    for figure in older.chain(appended).chain(&built.pattern) {
        columns.push((figure.key.to_string(), figure.csv()));
    }
    // The range was the last column before the figure model, and only with `--tilt-range`.
    if let Some(degrees) = built.tilt_range_deg {
        columns.push(("tilt_range_deg".to_owned(), degrees.to_string()));
    }
    for key in FIGURE_MODEL_CSV_KEYS {
        if key == FIGURE_MODEL_KEY {
            columns.push((key.to_owned(), FIGURE_MODEL_VERSION.to_string()));
        } else if let Some(figure) = built.model_figures.iter().find(|figure| figure.key == key) {
            columns.push((key.to_owned(), figure.csv()));
        }
    }
    if let Some(sky) = &built.sky {
        columns.extend(sky_report::csv_columns(sky));
    }
    columns
}

/// The CSV report: a header line and one row, with `--precision` one row per compared figure,
/// each with the whole figures row before it. A figure the stone has no value for is left
/// empty. Notes are not part of it (they go to standard error). With `--ri-range` the CSV is
/// the table of the traced range instead ([`ri_report::csv`]).
pub(super) fn csv_report(built: &Built) -> String {
    if let Some(range) = &built.ri_range {
        return ri_report::csv(&built.name, &built.material, built.lighting, range);
    }
    let (mut header, row): (Vec<String>, Vec<String>) = csv_columns(built).into_iter().unzip();
    let Some(pairs) = &built.precision else {
        let mut text = csv_line(&header);
        text.push_str(&csv_line(&row));
        return text;
    };
    header.extend(precision::PRECISION_COLUMNS.map(str::to_owned));
    let mut text = csv_line(&header);
    for pair in pairs {
        let mut line = row.clone();
        line.extend(precision::cells(pair));
        text.push_str(&csv_line(&line));
    }
    text
}
