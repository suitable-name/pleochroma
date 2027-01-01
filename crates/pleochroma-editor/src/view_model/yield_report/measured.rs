//! The measuring of a stone and the texts of values that were measured once, shared by the
//! single readouts of the parent and by `view_model::solved_readout`.

use crate::view_model::girdle_reading::GirdleReading;
use pleochroma::geometry::{meet_solver::SolvedTier, stone_metrics::StoneProportions};
use pleochroma_cut_core::Design;

#[cfg(test)]
thread_local! {
    /// How many stones this test thread has measured through [`measured_stone`].
    pub(in crate::view_model) static STONE_MEASURES: std::cell::Cell<usize> =
        const { std::cell::Cell::new(0) };
}

/// The stone of `solved`, measured; `None` when it does not close.
pub(in crate::view_model) fn measured_stone(
    design: &Design,
    solved: &[SolvedTier],
) -> Option<StoneProportions> {
    #[cfg(test)]
    STONE_MEASURES.set(STONE_MEASURES.get() + 1);
    design.stone_proportions(solved)
}

/// The five proportion texts of a measured stone, in millimetres with a scale.
pub(in crate::view_model) fn proportion_texts_of(
    stone: &StoneProportions,
    mm_per_unit: Option<f64>,
) -> (String, String, String, String, String) {
    let dash = || "-".to_string();
    let proportions = mm_per_unit.map_or(*stone, |mm| stone.to_mm(mm));
    let unit = if mm_per_unit.is_some() { " mm" } else { "" };
    let table_percent_text = proportions
        .table_percent
        .map_or_else(dash, |v| format!("{v:.1}%"));
    let crown_height_text = proportions
        .crown_height
        .map_or_else(dash, |v| format!("{v:.3}{unit}"));
    let pavilion_depth_text = proportions
        .pavilion_depth
        .map_or_else(dash, |v| format!("{v:.3}{unit}"));
    // `total_depth` is a plain `f64`, so it is gated on `girdle_thickness` as in
    // `proportions_texts`, with a "-" fallback.
    let total_depth_text = if proportions.girdle_thickness.is_some() {
        format!("{:.3}{unit}", proportions.total_depth)
    } else {
        dash()
    };
    let length_to_width_text = proportions
        .length_to_width
        .map_or_else(dash, |v| format!("{v:.3}"));
    (
        table_percent_text,
        crown_height_text,
        pavilion_depth_text,
        total_depth_text,
        length_to_width_text,
    )
}

/// The girdle thickness and the crown, pavilion and girdle ratio texts of a measured stone.
/// `girdle` is read in the design's own units; only the length is scaled to millimetres.
pub(in crate::view_model) fn girdle_and_ratio_texts_of(
    stone: &StoneProportions,
    girdle: Option<GirdleReading>,
    mm_per_unit: Option<f64>,
) -> (String, String, String, String) {
    let dash = || "-".to_string();
    let girdle_thickness_text =
        girdle.map_or_else(dash, |reading| reading.thickness_text(mm_per_unit));
    let crown_to_width_percent_text = stone
        .crown_to_width_percent
        .map_or_else(dash, |v| format!("{v:.1}%"));
    let pavilion_to_width_percent_text = stone
        .pavilion_to_width_percent
        .map_or_else(dash, |v| format!("{v:.1}%"));
    let girdle_to_width_percent_text = girdle.map_or_else(dash, GirdleReading::percent_text);
    (
        girdle_thickness_text,
        crown_to_width_percent_text,
        pavilion_to_width_percent_text,
        girdle_to_width_percent_text,
    )
}

/// The preform's half-width and depth in millimetres; both empty without a scale.
pub(in crate::view_model) fn preform_mm_texts_of(
    design: &Design,
    mm_per_unit: Option<f64>,
) -> (String, String) {
    let Some(mm_per_unit) = mm_per_unit else {
        return (String::new(), String::new());
    };
    let preform = &design.preform;
    (
        format!("\u{2248} {:.3} mm", preform.half_width * mm_per_unit),
        format!("\u{2248} {:.3} mm", preform.depth * mm_per_unit),
    )
}
