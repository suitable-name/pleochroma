//! The census as text: the CSV or JSON body and the percentile summary.
//!
//! The CSV is one comment line (`# census_version = 9`), the header, the rows and, after them,
//! the summary as `#` comment lines, so a reader that skips `#` lines sees a plain table.

use super::{
    percentiles::{LookTable, SPREAD_TOLERANCE, Summary, Table},
    rows::{CENSUS_VERSION, COLUMNS, Row, TIMING_COLUMNS, csv_header},
};
use crate::format::{Align, fixed, fixed_or_na, json_optional, json_text, table};
use pleochroma::color::metrics::FIGURE_MODEL_VERSION;
use serde_json::{Value, json};
use std::fmt::Write as _;

/// Decimals of a percentile in the printed tables.
const TABLE_DECIMALS: usize = 6;

/// The summary as plain lines (no `#`).
pub(super) fn summary_text(summary: &Summary) -> String {
    let mut text = format!(
        "Census Summary (census_version {CENSUS_VERSION})\nfigure model: {}\nrows: {}\ndesigns: {}\n",
        FIGURE_MODEL_VERSION, summary.rows, summary.designs
    );
    let statuses: Vec<String> = summary
        .statuses
        .iter()
        .map(|(status, count)| format!("{status}={count}"))
        .collect();
    let _ = writeln!(text, "status: {}", statuses.join(" "));
    for mode in ["shift", "optimize"] {
        let tables: Vec<&Table> = summary.tables.iter().filter(|t| t.mode == mode).collect();
        if tables.is_empty() {
            continue;
        }
        let against = if mode == "shift" {
            "RETARGET"
        } else {
            "OPTIMIZE"
        };
        let _ = writeln!(
            text,
            "\nMode {mode} against {against} (excess over the turn travel for depth, girdle and \
             junction; absolute change for aspect and table; nearest-rank percentiles of the \
             rows whose census_status is valid):"
        );
        let rows: Vec<Vec<String>> = tables
            .iter()
            .map(|t| {
                vec![
                    t.figure.to_string(),
                    t.n.to_string(),
                    fixed_or_na(t.p50, TABLE_DECIMALS),
                    fixed_or_na(t.p90, TABLE_DECIMALS),
                    fixed_or_na(t.p95, TABLE_DECIMALS),
                    fixed_or_na(t.p100, TABLE_DECIMALS),
                    fixed(t.limit, TABLE_DECIMALS),
                    t.over_limit.to_string(),
                ]
            })
            .collect();
        text.push_str(&table(
            &[
                "figure",
                "n",
                "p50",
                "p90",
                "p95",
                "p100",
                "constant",
                "over_constant",
            ],
            &[
                Align::Left,
                Align::Right,
                Align::Right,
                Align::Right,
                Align::Right,
                Align::Right,
                Align::Right,
                Align::Right,
            ],
            &rows,
        ));
    }
    look_text(summary, &mut text);
    let branch = &summary.branch;
    if branch.reaching > 0 {
        let counts: Vec<String> = branch
            .counts
            .iter()
            .map(|(name, count)| format!("{name}={count}"))
            .collect();
        let _ = writeln!(
            text,
            "\nBranch diagnosis of the shift rows that reached the projection: {} rows ({})\n\
             branch_mismatch with the ideal masts in agreement (spread at most {SPREAD_TOLERANCE:e}): {}\n\
             branch_mismatch with a wider spread (read these by hand): {}\n\
             designs reaching the projection: {}; with a branch mismatch: {}\n\
             library designs reaching the projection: {}; with a branch mismatch: {}",
            branch.reaching,
            counts.join(" "),
            branch.mismatch_clean,
            branch.mismatch_wide,
            branch.designs_reaching,
            branch.designs_mismatch,
            branch.library_reaching,
            branch.library_mismatch,
        );
    }
    text
}

/// Adds the look tables of `summary` to `text`: one line for each mode, then the proportions
/// past the keep-look bounds of Optimize.
fn look_text(summary: &Summary, text: &mut String) {
    if summary.look.is_empty() {
        return;
    }
    let _ = writeln!(
        text,
        "\nLook of the result against the design it started from, by the guard of Optimize's \
         Keep the Design's Look (each facet row's share of its zone within a fifth, rows in \
         order of steepness; ratio = the largest share change over its allowance, 1 is the \
         limit; nearest-rank percentiles of the rows whose status is valid):"
    );
    let rows: Vec<Vec<String>> = summary
        .look
        .iter()
        .map(|t| {
            vec![
                t.mode.to_string(),
                t.n.to_string(),
                t.kept.to_string(),
                t.share_over.to_string(),
                t.order_swapped.to_string(),
                fixed_or_na(t.p50, TABLE_DECIMALS),
                fixed_or_na(t.p90, TABLE_DECIMALS),
                fixed_or_na(t.p95, TABLE_DECIMALS),
                fixed_or_na(t.p100, TABLE_DECIMALS),
            ]
        })
        .collect();
    text.push_str(&table(
        &[
            "mode",
            "n",
            "kept",
            "share_over",
            "order_swapped",
            "ratio_p50",
            "ratio_p90",
            "ratio_p95",
            "ratio_p100",
        ],
        &[
            Align::Left,
            Align::Right,
            Align::Right,
            Align::Right,
            Align::Right,
            Align::Right,
            Align::Right,
            Align::Right,
            Align::Right,
        ],
        &rows,
    ));
    for t in &summary.look {
        if t.shape_over.is_empty() {
            continue;
        }
        let counts: Vec<String> = t
            .shape_over
            .iter()
            .map(|(name, count)| format!("{name}={count}"))
            .collect();
        let _ = writeln!(
            text,
            "{} rows with a proportion past the keep-look bounds of Optimize, by the one \
             furthest past: {}",
            t.mode,
            counts.join(" ")
        );
    }
}

fn look_json(t: &LookTable) -> Value {
    json!({
        "mode": t.mode,
        "n": t.n,
        "kept": t.kept,
        "share_over": t.share_over,
        "order_swapped": t.order_swapped,
        "ratio_p50": json_optional(t.p50, 6),
        "ratio_p90": json_optional(t.p90, 6),
        "ratio_p95": json_optional(t.p95, 6),
        "ratio_p100": json_optional(t.p100, 6),
        "shape_over": t.shape_over,
    })
}

/// The CSV: header comment, header, rows, summary comments.
pub(super) fn csv(rows: &[Row], timings: bool, summary: &Summary) -> String {
    let mut text = format!("# census_version = {CENSUS_VERSION}\n");
    text.push_str(&csv_header(timings));
    for row in rows {
        text.push_str(&row.csv_line(timings));
    }
    for line in summary_text(summary).lines() {
        text.push_str("# ");
        text.push_str(line);
        text.push('\n');
    }
    text
}

fn table_json(t: &Table) -> Value {
    json!({
        "mode": t.mode,
        "figure": t.figure,
        "n": t.n,
        "p50": json_optional(t.p50, 6),
        "p90": json_optional(t.p90, 6),
        "p95": json_optional(t.p95, 6),
        "p100": json_optional(t.p100, 6),
        "constant": t.limit,
        "over_constant": t.over_limit,
    })
}

/// The JSON: version, columns, rows and the summary.
pub(super) fn json(rows: &[Row], timings: bool, summary: &Summary) -> String {
    let mut columns: Vec<&str> = COLUMNS.to_vec();
    if timings {
        columns.extend_from_slice(TIMING_COLUMNS);
    }
    let branch = &summary.branch;
    let document = json!({
        "census_version": CENSUS_VERSION,
        "figure_model": FIGURE_MODEL_VERSION,
        "columns": columns,
        "rows": rows.iter().map(|row| row.json(timings)).collect::<Vec<_>>(),
        "summary": {
            "rows": summary.rows,
            "designs": summary.designs,
            "statuses": summary.statuses,
            "tables": summary.tables.iter().map(table_json).collect::<Vec<_>>(),
            "look": summary.look.iter().map(look_json).collect::<Vec<_>>(),
            "branch": {
                "reaching": branch.reaching,
                "counts": branch.counts,
                "mismatch_clean": branch.mismatch_clean,
                "mismatch_wide": branch.mismatch_wide,
                "designs_reaching": branch.designs_reaching,
                "designs_mismatch": branch.designs_mismatch,
                "library_reaching": branch.library_reaching,
                "library_mismatch": branch.library_mismatch,
            },
        },
    });
    json_text(&document)
}
