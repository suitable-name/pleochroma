//! What the report says about its figure model.
//!
//! It is the model's number, the light budget, the face and the head ladder of the table-up
//! view, the tilt to window and what the table-up figures are rated under: always the
//! standard. It ends with the three figures that are shown for comparison and feed no score.
//!
//! These are the columns [`FIGURE_MODEL_CSV_KEYS`], after every other column of the figures
//! row. A figure the stone or its light has no value for is absent: `null` in JSON, empty in
//! CSV, `n/a` in text.

use super::{Measured, figure::Figure};
use pleochroma::color::metrics::{GemOpticalMetrics, TiltToWindow};

/// The key of the model's number, the first column of the group.
pub(super) const FIGURE_MODEL_KEY: &str = "figure_model";

/// The columns of this group in order. A report without a column leaves it out: the tilt
/// columns without `--tilt`.
pub(super) const FIGURE_MODEL_CSV_KEYS: [&str; 19] = [
    FIGURE_MODEL_KEY,
    "table_up_glare_pct",
    "table_up_head_shadow_pct",
    "table_up_leak_pct",
    "table_up_dark_sky_pct",
    "table_up_unresolved_pct",
    "table_up_lit_pct",
    "table_up_extinct_by_head_pct",
    "table_up_brilliance_no_head_pct",
    "table_up_brilliance_head_10_pct",
    "table_up_brilliance_head_23_pct",
    "table_up_brilliance_head_30_pct",
    "tilt_to_window_state",
    "tilt_to_window_deg",
    "tilt_motion",
    "table_up_rating",
    "table_up_fire_unpaired_pct",
    "table_up_fire_spread_deg",
    "table_up_rock_difference",
];

/// The heading of the light budget and the face of the table-up view.
const GROUP_BUDGET: &str = "Light and face, table up";

/// The heading of the head ladder.
const GROUP_LADDER: &str = "Brilliance by head angle, table up";

/// The heading of the tilt to window and the tilt motion.
const GROUP_ONSET: &str = "Tilt to window";

/// The heading of what the table-up figures are rated under.
const GROUP_RATING: &str = "Rating";

/// The heading of the figures that feed no score.
const GROUP_COMPARISON: &str = "For comparison, table up";

/// The figures of this group, without the model's number, in the order of
/// [`FIGURE_MODEL_CSV_KEYS`].
pub(super) fn figures(measured: &Measured) -> Vec<Figure> {
    let mut all = Vec::new();
    all.extend(budget_figures(&measured.table_up));
    all.extend(ladder_figures(&measured.table_up));
    if let Some(onset) = measured.tilt_onset {
        all.extend(onset_figures(onset));
        all.push(Figure::word(
            GROUP_ONSET,
            "tilt_motion",
            "Tilt motion",
            Some("rocked"),
        ));
    }
    all.push(Figure::word(
        GROUP_RATING,
        "table_up_rating",
        "Table-up figures rated under",
        Some("standard"),
    ));
    all.extend(comparison_figures(&measured.table_up));
    all
}

/// The share of light Fire could not judge, the mean color spread and the rock difference of
/// the table-up view. None of them feeds a score.
pub(super) fn comparison_figures(table: &GemOpticalMetrics) -> [Figure; 3] {
    [
        Figure::percent(
            GROUP_COMPARISON,
            "table_up_fire_unpaired_pct",
            "Fire not judged",
            table.fire_unpaired_pct.map(f64::from),
        ),
        Figure::plain(
            GROUP_COMPARISON,
            "table_up_fire_spread_deg",
            "Mean color spread",
            table.fire_spread_deg.map(f64::from),
        ),
        Figure::plain(
            GROUP_COMPARISON,
            "table_up_rock_difference",
            "Rock difference",
            table.rock_difference.map(f64::from),
        ),
    ]
}

/// The light budget and the face classes of the table-up view.
fn budget_figures(table: &GemOpticalMetrics) -> [Figure; 7] {
    let energy = table.active_energy;
    let budget = table.budget;
    let face = table.appearance;
    let row = |key, label, value: Option<f32>| {
        Figure::percent(GROUP_BUDGET, key, label, value.map(f64::from))
    };
    [
        row(
            "table_up_glare_pct",
            "Glare",
            energy.map(|group| group.glare_pct),
        ),
        row(
            "table_up_head_shadow_pct",
            "Head shadow",
            energy.map(|group| group.head_shadow_pct),
        ),
        row(
            "table_up_leak_pct",
            "Leak",
            budget.map(|group| group.leak_pct),
        ),
        row(
            "table_up_dark_sky_pct",
            "Dark sky",
            budget.map(|group| group.dark_sky_pct),
        ),
        row(
            "table_up_unresolved_pct",
            "Unresolved",
            energy.map(|group| group.unresolved_pct),
        ),
        row(
            "table_up_lit_pct",
            "Lit face",
            face.map(|group| group.lit_pct),
        ),
        row(
            "table_up_extinct_by_head_pct",
            "Extinct by the head",
            face.map(|group| group.extinct_by_head_pct),
        ),
    ]
}

/// Brilliance at the head angles of the ladder; the 16 degrees of the standard is the
/// table-up Brilliance above.
fn ladder_figures(table: &GemOpticalMetrics) -> [Figure; 4] {
    let ladder = table.ladder;
    let row = |key, label, rung: usize| {
        let value = ladder.map(|ladder| f64::from(ladder.brilliance[rung]));
        Figure::percent(GROUP_LADDER, key, label, value)
    };
    [
        row("table_up_brilliance_no_head_pct", "No head", 0),
        row("table_up_brilliance_head_10_pct", "Head 10 deg", 1),
        row("table_up_brilliance_head_23_pct", "Head 23 deg", 3),
        row("table_up_brilliance_head_30_pct", "Head 30 deg", 4),
    ]
}

/// The state of the tilt to window and its angle, which only a crossing has.
pub(super) fn onset_figures(onset: TiltToWindow) -> [Figure; 2] {
    let state = match onset {
        TiltToWindow::Unavailable => "unavailable",
        TiltToWindow::Never => "never",
        TiltToWindow::Crossed(_) => "crossed",
    };
    [
        Figure::word(
            GROUP_ONSET,
            "tilt_to_window_state",
            "Windowing from 10 %",
            Some(state),
        ),
        Figure::plain(
            GROUP_ONSET,
            "tilt_to_window_deg",
            "Tilt to window, degrees",
            onset.degrees().map(f64::from),
        ),
    ]
}
