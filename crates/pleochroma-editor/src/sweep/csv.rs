//! A sweep as CSV text, for a spreadsheet: one writer shared by the one-tier and the
//! two-tier sweep, so both files have the same columns and escaping.
//!
//! One header row and one row per finished angle. The angle column is the magnitude, like
//! the table the person saw: the tier's side of the girdle is not in the number. The
//! decimal separator is always a point, numbers carry four decimals, a missing figure is an
//! empty field, and a field holding a comma, a quote or a line break is quoted with its
//! quotes doubled. A text field that starts with `=`, `+`, `-`, `@`, a tab or a carriage
//! return gets an apostrophe in front inside its quotes, so a spreadsheet reads it as text
//! and not as a formula; numbers never pass through the quoting.
//!
//! Contrast and the six Zones (ASET-style) shares are written after `notes`, so every
//! other column keeps its position. The last column, `figure_model`, is the number of the
//! figure model the figures were computed with, the same on every line, so two files of
//! different models can be told apart.
//! Lines end with CRLF as RFC 4180 has it; spreadsheets read that and LF alike.

use super::{RowMetrics, SweepMetric, SweepOutcome};

use pleochroma::color::metrics::{AsetAreaShares, FIGURE_MODEL_VERSION};

/// The line ending of the file.
const LINE_END: &str = "\r\n";

/// `field` as one CSV field: quoted only when it has to be, and always quoted with a
/// leading apostrophe when a spreadsheet could read it as a formula.
pub(super) fn escape(field: &str) -> String {
    let guarded = field.starts_with(['=', '+', '-', '@', '\t', '\r']);
    if guarded || field.contains([',', '"', '\r', '\n']) {
        let body = if guarded {
            format!("'{field}")
        } else {
            field.to_owned()
        };
        format!("\"{}\"", body.replace('"', "\"\""))
    } else {
        field.to_owned()
    }
}

/// A figure with four decimals, or an empty field.
fn number(value: Option<f64>) -> String {
    value.map_or_else(String::new, |value| format!("{value:.4}"))
}

/// `yes` or `no`.
pub(super) fn yes_no(flag: bool) -> String {
    (if flag { "yes" } else { "no" }).to_owned()
}

/// The columns written after `notes`: Contrast, the six Zones (ASET-style) shares and the
/// figure model.
const APPENDED_COLUMNS: [&str; 8] = [
    "contrast",
    "aset_red_pct",
    "aset_green_pct",
    "aset_blue_pct",
    "aset_dark_pct",
    "aset_leak_pct",
    "aset_lost_pct",
    "figure_model",
];

/// The figures that take their own column in the metric loop: every figure that is not one of the
/// appended columns, without the tilt averages unless `tilt_average`.
fn loop_metrics(tilt_average: bool) -> Vec<SweepMetric> {
    SweepMetric::ALL
        .into_iter()
        .filter(|metric| *metric != SweepMetric::Contrast && (tilt_average || !metric.is_tilt()))
        .collect()
}

/// The fields of the appended columns of one row, empty where the figures are missing; the
/// figure model is on every row.
fn appended_fields(metrics: Option<&RowMetrics>) -> Vec<String> {
    let aset = metrics.and_then(|figures| figures.aset);
    let share = |pick: fn(&AsetAreaShares) -> f32| {
        number(aset.as_ref().map(|shares| f64::from(pick(shares))))
    };
    vec![
        number(SweepMetric::Contrast.value_of(metrics)),
        share(|shares| shares.red_pct),
        share(|shares| shares.green_pct),
        share(|shares| shares.blue_pct),
        share(AsetAreaShares::dark_pct),
        share(|shares| shares.leak_pct),
        share(|shares| shares.lost_pct),
        FIGURE_MODEL_VERSION.to_string(),
    ]
}

/// The header line of a sweep's CSV text: the sweep's own leading columns, then the
/// figure columns, `problem_facets`, `notes` and the appended columns.
pub(super) fn header_line(leading: &[&str], tilt_average: bool) -> String {
    let metrics = loop_metrics(tilt_average);
    let mut header: Vec<&str> = leading.to_vec();
    header.extend(metrics.iter().map(|metric| metric.csv_name()));
    header.push("problem_facets");
    header.push("notes");
    header.extend(APPENDED_COLUMNS);
    let mut text = header.join(",");
    text.push_str(LINE_END);
    text
}

/// One row of a sweep's CSV text: the already formatted `leading` fields, then the figure
/// fields, the warning count, the quoted `notes` and the appended columns, ending with a
/// line break.
pub(super) fn data_line(
    leading: Vec<String>,
    metrics: Option<&RowMetrics>,
    notes: &str,
    tilt_average: bool,
) -> String {
    let mut fields = leading;
    fields.extend(
        loop_metrics(tilt_average)
            .iter()
            .map(|metric| number(metric.value_of(metrics))),
    );
    fields.push(metrics.map_or_else(String::new, |figures| figures.warning_count.to_string()));
    fields.push(escape(notes));
    fields.extend(appended_fields(metrics));
    let mut line = fields.join(",");
    line.push_str(LINE_END);
    line
}

/// The rows of `outcome` as CSV text: a header, then one line per finished angle in
/// ascending angle order. The tilt-average columns are there only when the sweep asked
/// for them.
#[must_use]
pub fn sweep_csv(outcome: &SweepOutcome) -> String {
    let mut text = header_line(
        &["tier", "angle_deg", "current", "valid"],
        outcome.tilt_average,
    );
    for row in &outcome.rows {
        let leading = vec![
            escape(&outcome.tier_name),
            format!("{:.4}", row.angle_deg.abs()),
            yes_no(row.is_current),
            yes_no(row.is_valid()),
        ];
        text.push_str(&data_line(
            leading,
            row.metrics.as_ref(),
            &row.notes_text(),
            outcome.tilt_average,
        ));
    }
    text
}
