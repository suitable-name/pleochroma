//! [`StoneSummary`]: the "Stone summary" of the HTML sheet's additional information as plain
//! data -- the stone's size in millimetres, its proportions, its material and refractive index,
//! and the carat estimate with how it scales with the width.
//!
//! The figures are the ones [`super::SheetLayout`] already has (Size Data, the measured solid
//! metrics and the millimetre scale), plus the table width of [`Design::stone_proportions`] and
//! the girdle thickness at the girdle line ([`GirdleReading`]), the same readouts as the editor's
//! proportions panel. Nothing here reads a clock or a file, so the same design always gives the
//! same summary.
//!
//! The size in millimetres is what a caliper measures: the caliper width, length and total depth
//! times the millimetre scale, whose width is the design's girdle width. The percentages are
//! over Size Data's axis width.

use super::layout::{NO_VALUE, SizeData, carat_number, material_label, mm_text};
use crate::view_model::girdle_reading::GirdleReading;
use pleochroma::geometry::{
    meet_solver::SolvedTier,
    stone_metrics::{SolidMetrics, StoneProportions},
};
use pleochroma_cut_core::{Design, GirdleLevel};
use std::fmt::Write as _;

/// The caveat every carat estimate carries, as the clause the text sheet prints after the figure
/// (`4.31 ct -- assumes ...`).
///
/// The millimetre scale is anchored to the finished solid's width, so a stone still inside its
/// preform's walls weighs more than the estimate.
pub const CARAT_CAVEAT: &str = "assumes the authored facets reach the preform's own walls";

/// [`CARAT_CAVEAT`] as the sentence the Stone summary prints under the carat figure.
pub const CARAT_NOTE: &str = "Assumes the authored facets reach the preform's own walls.";

/// The label of the size line: width, length and total depth in millimetres.
pub const SIZE_LABEL: &str = "Size (W \u{d7} L \u{d7} D)";

/// The label of the carat line.
pub const CARAT_LABEL: &str = "Carat weight (estimate)";

/// One line of the Stone summary: a label, its figure and an optional caveat under the figure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SummaryRow {
    /// What the line gives (`Size (W × L × D)`, `Table`).
    pub label: &'static str,
    /// The figure (`6.50 × 6.50 × 3.93 mm`, `53.1% of width`, `2.5% of width (not level)`).
    pub value: String,
    /// A caveat printed under the figure, in smaller type.
    pub note: Option<&'static str>,
}

/// A summary line without a caveat.
const fn row(label: &'static str, value: String) -> SummaryRow {
    SummaryRow {
        label,
        value,
        note: None,
    }
}

/// The Stone summary of a design.
///
/// Every figure is `None` when the design does not give it, and a `None` figure prints no line:
/// nothing is invented to fill a gap.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StoneSummary {
    /// The stone's width in millimetres as a caliper measures it: `width_caliper` times the
    /// millimetre scale, which is the girdle width.
    pub width_mm: Option<f64>,
    /// Width, length and total depth in millimetres as a caliper measures them: `width_caliper`,
    /// `length_caliper` and `total_height` times the millimetre scale.
    pub outline_mm: Option<[f64; 3]>,
    /// The design's girdle width in millimetres as stated (`Design::girdle_diameter_mm`),
    /// finite and positive: the fallback "Girdle width" line and the carat line's width when
    /// the stone does not measure.
    pub girdle_diameter_mm: Option<f64>,
    /// The table's width as a percentage of the stone width (`Design::stone_proportions`).
    pub table_percent: Option<f64>,
    /// Crown height as a percentage of the width: `C/W` of Size Data.
    pub crown_percent: Option<f64>,
    /// Pavilion depth as a percentage of the width: `P/W` of Size Data.
    pub pavilion_percent: Option<f64>,
    /// The girdle thickness at the girdle line, as a share of the width ([`GirdleReading`]): one
    /// figure for a level girdle, a range for an unlevel one. The band's full height is used only
    /// without a girdle line: facet scallops make it larger than the girdle a cutter measures.
    pub girdle: Option<GirdleReading>,
    /// Total depth (table to culet) as a percentage of the width: `H/W` of Size Data.
    pub depth_percent: Option<f64>,
    /// The material as Design Data names it: the design's own, else a guess marked with a
    /// question mark, else `None`.
    pub material: Option<String>,
    /// The refractive index the sheet prints: the design's effective `n_D`.
    pub refractive_index: f64,
    /// The carat estimate at [`Self::width_mm`], when the design states a girdle width, measures
    /// and has a specific gravity.
    pub carat_weight: Option<f64>,
}

impl StoneSummary {
    /// Standalone summary for callers with measured sizes, scale and carat estimate.
    /// This also reads the table and girdle from the flat tiers. A complete sheet
    /// already has those readings from [`Design::prepare_cutting_sheet`].
    ///
    /// A mismatched or failed solve keeps only the authored girdle width and material data. No
    /// measured values from `metrics`, `sizes` or `carat_weight` are used in that case.
    #[must_use]
    pub fn build(
        design: &Design,
        solved: &[SolvedTier],
        sizes: &SizeData,
        metrics: Option<&SolidMetrics>,
        mm_per_unit: Option<f64>,
        n_d: f64,
        carat_weight: Option<f64>,
    ) -> Self {
        if !crate::solve_policy::usable_geometry(design, solved) {
            return Self::from_metrics(design, &SizeData::default(), None, None, n_d, None);
        }
        let summary = Self::from_metrics(design, sizes, metrics, mm_per_unit, n_d, carat_weight);
        if !design.tiers.is_empty()
            && let Some(proportions) = design.stone_proportions(solved)
        {
            return summary.with_proportions(&proportions, design.girdle_level(solved).as_ref());
        }
        summary
    }

    /// The table and girdle refer to the flat geometry, including for carved stones.
    #[must_use]
    pub(super) fn with_proportions(
        mut self,
        proportions: &StoneProportions,
        level: Option<&GirdleLevel>,
    ) -> Self {
        self.table_percent = proportions.table_percent;
        self.girdle = GirdleReading::from_level(level, proportions);
        self
    }

    /// The other measured figures describe the finished stone.
    pub(super) fn from_metrics(
        design: &Design,
        sizes: &SizeData,
        metrics: Option<&SolidMetrics>,
        mm_per_unit: Option<f64>,
        n_d: f64,
        carat_weight: Option<f64>,
    ) -> Self {
        let girdle_diameter_mm = design
            .girdle_diameter_mm
            .filter(|mm| mm.is_finite() && *mm > 0.0);
        let scale = mm_per_unit.filter(|scale| scale.is_finite() && *scale > 0.0);
        let width_mm = metrics
            .zip(scale)
            .map(|(metrics, scale)| metrics.width_caliper * scale)
            .filter(|mm| mm.is_finite() && *mm > 0.0);
        let outline_mm = metrics.zip(scale).and_then(|(metrics, scale)| {
            let outline = [
                metrics.width_caliper,
                metrics.length_caliper,
                metrics.total_height,
            ]
            .map(|length| length * scale);
            outline
                .iter()
                .all(|mm| mm.is_finite() && *mm > 0.0)
                .then_some(outline)
        });
        let percent = |ratio: Option<f64>| ratio.map(|ratio| 100.0 * ratio);
        Self {
            width_mm,
            outline_mm,
            girdle_diameter_mm,
            table_percent: None,
            crown_percent: percent(sizes.crown_to_width),
            pavilion_percent: percent(sizes.pavilion_to_width),
            girdle: None,
            depth_percent: percent(sizes.height_to_width),
            material: material_label(design, n_d),
            refractive_index: n_d,
            carat_weight,
        }
    }

    /// The printed lines, in order.
    ///
    /// They are the size in millimetres (or the girdle width alone when the design does not
    /// measure), the proportions as percentages of the width, the material, the refractive index
    /// and the carat line with its caveat.
    #[must_use]
    pub fn rows(&self) -> Vec<SummaryRow> {
        let mut rows = Vec::new();
        match (self.outline_mm, self.girdle_diameter_mm) {
            (Some([width, length, depth]), _) => rows.push(row(
                SIZE_LABEL,
                format!("{width:.2} \u{d7} {length:.2} \u{d7} {depth:.2} mm"),
            )),
            (None, Some(width)) => rows.push(row("Girdle width", mm_text(width))),
            (None, None) => {}
        }
        let of_width =
            |percent: Option<f64>| percent.map(|percent| format!("{percent:.1}% of width"));
        for (label, value) in [
            ("Table", of_width(self.table_percent)),
            ("Crown height", of_width(self.crown_percent)),
            ("Pavilion depth", of_width(self.pavilion_percent)),
            // `2.8% of width`, or `2.5% of width (not level)`.
            (
                "Girdle thickness",
                self.girdle.map(GirdleReading::width_text),
            ),
            ("Total depth", of_width(self.depth_percent)),
        ] {
            if let Some(value) = value {
                rows.push(row(label, value));
            }
        }
        rows.push(row(
            "Material",
            self.material.as_deref().unwrap_or(NO_VALUE).to_string(),
        ));
        rows.push(row(
            "Refractive index",
            format!("{:.3}", self.refractive_index),
        ));
        if let Some(text) = self.carat_text() {
            rows.push(SummaryRow {
                label: CARAT_LABEL,
                value: text,
                note: Some(CARAT_NOTE),
            });
        }
        rows
    }

    /// The carat line, `None` without an estimate.
    ///
    /// It gives the estimate at the stone's width (the measured width, or the stated girdle
    /// width when the stone does not measure), then the same design at two smaller round widths
    /// (`smaller_round_sizes`), since a weight scales with the cube of the width:
    /// `4.31 ct at 10.00 mm wide; scales with the cube of the width: 2.21 ct at 8 mm, 0.93 ct at
    /// 6 mm`.
    #[must_use]
    pub fn carat_text(&self) -> Option<String> {
        let (carat, width) = (
            self.carat_weight?,
            self.width_mm.or(self.girdle_diameter_mm)?,
        );
        let mut text = format!("{} ct at {width:.2} mm wide", carat_number(carat));
        let scaled: Vec<String> = smaller_round_sizes(width)
            .into_iter()
            .map(|size| {
                format!(
                    "{} ct at {} mm",
                    carat_number(carat * (size / width).powi(3)),
                    trimmed(size)
                )
            })
            .collect();
        if !scaled.is_empty() {
            let _ = write!(
                text,
                "; scales with the cube of the width: {}",
                scaled.join(", ")
            );
        }
        Some(text)
    }
}

/// A number with at most two decimals and no trailing zeros (`6.5`, `12`): the round sizes
/// of the carat scaling print this way.
fn trimmed(value: f64) -> String {
    let text = format!("{value:.2}");
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// Up to two round widths smaller than `width_mm` to scale a carat estimate to.
///
/// They are about four fifths and three fifths of the width, rounded to whole millimetres (half
/// millimetres under 4 mm), each strictly smaller than the one before. 10 mm gives 8 and 6 mm,
/// 6.5 mm gives 5 and 4 mm; a stone too small to have a smaller round size gives fewer.
#[must_use]
pub(super) fn smaller_round_sizes(width_mm: f64) -> Vec<f64> {
    let step = if width_mm < 4.0 { 0.5 } else { 1.0 };
    let mut sizes: Vec<f64> = Vec::with_capacity(2);
    for fraction in [0.8, 0.6] {
        let size = (width_mm * fraction / step).round() * step;
        let below = sizes.last().copied().unwrap_or(width_mm);
        if size >= step && size < below {
            sizes.push(size);
        }
    }
    sizes
}
