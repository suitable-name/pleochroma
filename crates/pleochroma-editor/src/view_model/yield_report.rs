//! View-model text for the Preform and Yield tabs, read once a design solves.
//!
//! Covers yield and weight, proportions (table %, crown/pavilion depth, girdle thickness,
//! length-to-width), the proportion-guidance verdict chips, and the Edit tab's cut-order
//! schedule rows. A design without tiers or without a usable solve reads empty yield texts
//! and dashes for its proportion and girdle readouts: the rough's own figures are no stone.

mod measured;
mod preform_offset;

#[cfg(test)]
pub(in crate::view_model) use measured::STONE_MEASURES;
pub(in crate::view_model) use measured::{
    girdle_and_ratio_texts_of, measured_stone, preform_mm_texts_of, proportion_texts_of,
};
pub use preform_offset::{preform_y_offset_edit, preform_y_offset_mm_text, y_offset_mm};

use super::{
    CuttingRow,
    girdle_reading::GirdleReading,
    row_format::{format_angle_cell, representative_crown_and_pavilion_angles_deg},
};
use crate::{material_lookup::SheetMaterials, solve_policy::usable_geometry};
use pleochroma::geometry::meet_solver::{Block, SolvedTier, classify_blocks};
use pleochroma_cut_core::{
    Design, DesignSolveError, design::TierRef, format_sheet_index_on_gear,
    format_sheet_indices_on_gear, material::SpecificGravitySource, with_typed_note,
};

/// `design`'s current yield and weight figures, formatted for the desktop's read-only
/// display fields.
///
/// Called after every completed solve (explicit, background, preview replan); an edit without
/// a solve clears the fields to `""` instead, because that path has no solved mast list for
/// `Design::yield_report`.
///
/// Returns `(volumetric_yield_text, carat_weight_text, specific_gravity_used_text,
/// preform_fit_warning_text)`. All four are empty when the design does not solve
/// ([`pleochroma_cut_core::MissingAnchor`], already shown by the banner) or has no tiers:
/// a bare preform has no yield, weight, specific gravity or fit to show.
///
/// `materials` resolves the refractive index, the orientation and the carat estimate; see
/// [`yield_report_texts_from_solved`].
#[must_use]
pub fn yield_report_texts(
    design: &Design,
    materials: SheetMaterials<'_>,
) -> (String, String, String, String) {
    yield_report_texts_from_result(design, &design.solve(), materials)
}

/// [`yield_report_texts`]'s counterpart for a caller that already ran
/// [`Design::solve`] and holds its `Result` -- a failed solve included.
///
/// `Err` is the four empty strings (the design does not currently solve, already
/// surfaced by the banner); `Ok` is [`yield_report_texts_from_solved`]. Never solves.
/// `materials` is passed through to [`yield_report_texts_from_solved`].
#[must_use]
pub fn yield_report_texts_from_result(
    design: &Design,
    solved: &Result<Vec<SolvedTier>, DesignSolveError>,
    materials: SheetMaterials<'_>,
) -> (String, String, String, String) {
    solved.as_ref().map_or_else(
        |_| (String::new(), String::new(), String::new(), String::new()),
        |solved| yield_report_texts_from_solved(design, solved, materials),
    )
}

/// [`yield_report_texts`] for a caller that already holds an up-to-date `solved` mast list.
///
/// Never re-solves. Four empty fields when the design has no tiers (the rough's own figures
/// are no stone) or when `solved` is not a usable mast list for this design (another length,
/// a tier that failed to place, or over the plane cap).
///
/// Rates the carat estimate through [`SheetMaterials::lookup`], the crate's one carat entry
/// (the same value the cutting sheet takes), so a custom catalogue material's recorded
/// specific gravity reaches the carat-weight estimate. A finite, positive design override
/// takes precedence and is marked `(override)`, even if it matches the catalogue value.
pub fn yield_report_texts_from_solved(
    design: &Design,
    solved: &[SolvedTier],
    materials: SheetMaterials<'_>,
) -> (String, String, String, String) {
    if design.tiers.is_empty() || !usable_geometry(design, solved) {
        return (String::new(), String::new(), String::new(), String::new());
    }
    let (report, source) = design.yield_report_with_source(solved, &materials.lookup());

    let volumetric_yield_text = report
        .volumetric_yield
        .map_or_default(|y| format!("{:.2}%", y * 100.0));
    let carat_weight_text = report
        .carat_weight
        .map_or_default(|c| format!("{c:.4} ct (est.)"));
    let specific_gravity_used_text = report.specific_gravity_used.map_or_else(String::new, |sg| {
        if source == Some(SpecificGravitySource::Override) {
            format!("{sg:.3} (override)")
        } else {
            format!("{sg:.3}")
        }
    });
    // The rough's fit is shown in millimetres when a girdle width anchors the scale, and
    // in model units otherwise, so the unit always matches the figures.
    let preform_fit_warning_text = report.preform_fit.map_or_default(|fit| {
        report.mm_per_unit.map_or_else(
            || fit.describe("model units"),
            |scale| fit.to_mm(scale).describe("mm"),
        )
    });

    (
        volumetric_yield_text,
        carat_weight_text,
        specific_gravity_used_text,
        preform_fit_warning_text,
    )
}

/// `design`'s proportion readouts for the Preform tab's "Proportions" section: table %,
/// crown height, pavilion depth, total depth and length-to-width.
///
/// Lengths are converted to millimetres with [`Design::mm_per_unit_from_solved`]'s scale when one
/// exists (a girdle width is set and the design measures). Otherwise they stay in mast units
/// with no suffix, rather than guessing a scale.
///
/// Returns `(table_percent_text, crown_height_text, pavilion_depth_text, total_depth_text,
/// length_to_width_text)`. Each is `"-"` when the design has no tiers, does not solve, is not a
/// closed solid, or (for the two depths and `total_depth`) has no vertical girdle plane with a
/// live facet to measure from. See [`pleochroma::geometry::stone_metrics::StoneProportions`] for
/// why the depths are `Option`. Pushed by the Solve action, a debounced background solve and a
/// completed preview replan, not on every edit (see [`yield_report_texts`]).
///
/// The tierless guard runs before the solve. A tierless design still solves (an empty mast list
/// is a valid, closed, zero-plane solve), and `stone_proportions` would then measure the bare
/// preform block as if it were the stone. `total_depth` is a plain `f64`, so this guard is what
/// keeps it from showing a preform value. [`girdle_and_ratio_texts`] has the same guard.
#[must_use]
pub fn proportions_texts(design: &Design) -> (String, String, String, String, String) {
    let dash = || "-".to_string();
    if design.tiers.is_empty() {
        return (dash(), dash(), dash(), dash(), dash());
    }
    let Ok(solved) = design.solve() else {
        return (dash(), dash(), dash(), dash(), dash());
    };
    proportions_texts_from_solved(design, &solved)
}

/// The readouts [`proportions_texts`] does not return: girdle thickness (no other text home)
/// and the printed `C/W%`, `P/W%` and `G/W%` ratios, as opposed to the absolute depths.
///
/// The girdle figures are read at the girdle LINE ([`GirdleReading`]: the corners where girdle
/// faces meet and the ends of level edges), not across the band, which includes a brilliant's
/// V-scallops. A level line gives one figure; an unlevel one gives its range, or the one
/// figure when both ends print the same, marked as in `0.254 mm (not level)`. A design
/// without a girdle line reads the band.
///
/// Mirrors [`proportions_texts`]: solve, measure, `"-"` fallback, and millimetre or model-unit
/// handling. Only the girdle thickness takes the unit suffix, since the `_to_width_percent`
/// values are scale-invariant. Both families use the same conversion, so they agree on units.
///
/// Returns `(girdle_thickness_text, crown_to_width_percent_text, pavilion_to_width_percent_text,
/// girdle_to_width_percent_text)`, each `"-"` under the conditions [`proportions_texts`] lists,
/// and also when there is no vertical girdle plane with a live facet to measure the girdle from.
#[must_use]
pub fn girdle_and_ratio_texts(design: &Design) -> (String, String, String, String) {
    let dash = || "-".to_string();
    // A tierless design still solves, and `stone_proportions` would then measure the bare
    // preform block (girdle 50% of a cube, crown and pavilion 0%). Those numbers must never
    // reach a readout. The same guard is in `proportions_texts` and the `_from_solved` mirrors.
    if design.tiers.is_empty() {
        return (dash(), dash(), dash(), dash());
    }
    let Ok(solved) = design.solve() else {
        return (dash(), dash(), dash(), dash());
    };
    girdle_and_ratio_texts_from_solved(design, &solved)
}

/// One proportion metric's verdict against [`pleochroma_cut_core::proportions_windows`]'s
/// reference table.
///
/// `level` is `0` (`Verdict::Within`), `1` (`Verdict::Near`), `2` (`Verdict::Outside`), or
/// `-1` when there is nothing to judge: the design does not solve or close, or this metric has
/// no value (e.g. no crown tier). `reason` is the matched window's one-line explanation, empty
/// at level `-1`.
#[derive(Debug, Clone)]
pub struct ProportionVerdict {
    /// Verdict level; `-1` means nothing to judge yet.
    pub level: i32,
    /// One-line explanation of the matched window.
    pub reason: String,
}

/// The five [`ProportionVerdict`]s of the Preform tab's proportion guidance, one per metric in
/// [`pleochroma_cut_core::proportions_windows::Metric`].
#[derive(Debug, Clone)]
pub struct ProportionVerdicts {
    /// Verdict for the table width percentage.
    pub table_pct: ProportionVerdict,
    /// Verdict for the crown angle.
    pub crown_angle: ProportionVerdict,
    /// Verdict for the pavilion angle.
    pub pavilion_angle: ProportionVerdict,
    /// Verdict for the total depth percentage.
    pub total_depth_pct: ProportionVerdict,
    /// Verdict for the girdle percentage.
    pub girdle_pct: ProportionVerdict,
}

/// The "nothing to judge yet" verdict, level `-1` (see [`ProportionVerdict`]).
const fn verdict_none() -> ProportionVerdict {
    ProportionVerdict {
        level: -1,
        reason: String::new(),
    }
}

/// Looks `value` up in the reference window for `shape`, the material class of `n_d` and
/// `metric` (via [`pleochroma_cut_core::proportions_windows::verdict_for_index`], which raises
/// a pavilion window above the stone's own critical angle). Gives [`verdict_none`] when `value`
/// is `None` or no window matches, which does not happen for a real metric.
fn verdict_from(
    value: Option<f64>,
    shape: pleochroma_cut_core::ShapeClass,
    n_d: f64,
    metric: pleochroma_cut_core::ProportionMetric,
) -> ProportionVerdict {
    let Some(v) = value else {
        return verdict_none();
    };
    let Some((verdict, window)) =
        pleochroma_cut_core::proportions_windows::verdict_for_index(shape, n_d, metric, v)
    else {
        return verdict_none();
    };
    let level = match verdict {
        pleochroma_cut_core::Verdict::Within => 0,
        pleochroma_cut_core::Verdict::Near => 1,
        pleochroma_cut_core::Verdict::Outside => 2,
    };
    ProportionVerdict {
        level,
        reason: window.reason.to_string(),
    }
}

/// The [`pleochroma_cut_core::ShapeClass`] of `meta`'s schedule, for the proportion verdicts.
/// [`pleochroma_cut_core::ShapeClass::Round`] needs a symmetry order of 6 or more with mirroring
/// (the round brilliant family, the only shape with verified templates, see
/// [`pleochroma_cut_core::templates`]). Every other schedule is
/// [`pleochroma_cut_core::ShapeClass::Other`], which has no cushion, oval, step or trillion
/// classifier and uses the generic lapidary window.
const fn shape_class_for(
    meta: &pleochroma_cut_core::ScheduleMeta,
) -> pleochroma_cut_core::ShapeClass {
    if meta.symmetry_order >= 6 && meta.mirror {
        pleochroma_cut_core::ShapeClass::Round
    } else {
        pleochroma_cut_core::ShapeClass::Other
    }
}

/// The Preform tab's five proportion-verdict chips, judged from `proportions`.
///
/// `proportions` is the same [`pleochroma::geometry::stone_metrics::StoneProportions`] the
/// number readouts show, so a chip and its number cannot disagree. `n_d` is the design's
/// effective refractive index.
///
/// Total depth is judged as the sum of the crown, pavilion and girdle percentages. That is the
/// honest percentage-of-width equivalent: `StoneProportions` has only the absolute
/// `total_depth`, and total depth is crown plus pavilion plus girdle by construction. The sum
/// uses the whole girdle band.
///
/// The girdle chip judges the girdle at its LINE ([`GirdleReading::judged_percent`], the
/// thinnest line thickness) where `solved` gives one, and the band otherwise. A correctly cut
/// brilliant's band includes the V-scallops between the girdle corners and never fits a
/// girdle window.
#[must_use]
pub fn proportion_verdicts(
    design: &Design,
    solved: &[SolvedTier],
    proportions: &pleochroma::geometry::stone_metrics::StoneProportions,
    n_d: f64,
) -> ProportionVerdicts {
    if !usable_geometry(design, solved) {
        return ProportionVerdicts {
            table_pct: verdict_none(),
            crown_angle: verdict_none(),
            pavilion_angle: verdict_none(),
            total_depth_pct: verdict_none(),
            girdle_pct: verdict_none(),
        };
    }
    let girdle = GirdleReading::of(design, solved, proportions);
    proportion_verdicts_with_girdle(design, proportions, girdle, n_d)
}

/// [`proportion_verdicts`] with the girdle reading already worked out (`None`: no girdle to
/// judge), for a caller that has it, so the girdle is not measured twice.
#[must_use]
pub fn proportion_verdicts_with_girdle(
    design: &Design,
    proportions: &pleochroma::geometry::stone_metrics::StoneProportions,
    girdle: Option<GirdleReading>,
    n_d: f64,
) -> ProportionVerdicts {
    let shape = shape_class_for(&design.meta);
    let (crown_angle_deg, pavilion_angle_deg) =
        representative_crown_and_pavilion_angles_deg(design);
    let total_depth_pct = match (
        proportions.crown_to_width_percent,
        proportions.pavilion_to_width_percent,
        proportions.girdle_to_width_percent,
    ) {
        (Some(c), Some(p), Some(g)) => Some(c + p + g),
        _ => None,
    };
    ProportionVerdicts {
        table_pct: verdict_from(
            proportions.table_percent,
            shape,
            n_d,
            pleochroma_cut_core::ProportionMetric::TablePercent,
        ),
        crown_angle: verdict_from(
            crown_angle_deg,
            shape,
            n_d,
            pleochroma_cut_core::ProportionMetric::CrownAngle,
        ),
        pavilion_angle: verdict_from(
            pavilion_angle_deg,
            shape,
            n_d,
            pleochroma_cut_core::ProportionMetric::PavilionAngle,
        ),
        total_depth_pct: verdict_from(
            total_depth_pct,
            shape,
            n_d,
            pleochroma_cut_core::ProportionMetric::TotalDepthPercent,
        ),
        girdle_pct: verdict_from(
            girdle.map(GirdleReading::judged_percent),
            shape,
            n_d,
            pleochroma_cut_core::ProportionMetric::GirdleThicknessPercent,
        ),
    }
}

/// Millimetre text for the Preform tab's Half-Width and Depth fields, using the same
/// [`Design::mm_per_unit_from_solved`] scale as [`proportions_texts`].
///
/// Those fields are stored in mast units (girdle half-width = 1), and `PreformSpec` has no mm
/// concept. The mm text is shown ALONGSIDE the editable model-unit value, never in place of it.
/// Each is `""` when the design does not solve or no girdle width anchors `mm_per_unit`.
#[must_use]
pub fn preform_mm_texts(design: &Design) -> (String, String) {
    let Ok(solved) = design.solve() else {
        return (String::new(), String::new());
    };
    preform_mm_texts_from_solved(design, &solved)
}

/// A number of the Preform tab's drawing: at most two decimals. A readout, never sent back.
#[must_use]
pub fn preform_size_label(value: f64) -> String {
    let text = format!("{value:.2}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    // Rounding a small negative value leaves a negative zero.
    if text == "-0" { "0" } else { text }.to_owned()
}

/// The girdle offset in the drawing: "0.3 mm", or "not known" without a millimeter scale.
#[must_use]
pub fn preform_girdle_label(y_offset: f64, mm_per_unit: Option<f64>) -> String {
    mm_per_unit.map_or_else(
        || "not known".to_owned(),
        |scale| format!("{} mm", preform_size_label(y_offset * scale)),
    )
}

/// The label for the design under edit: the paired `.asc`'s bare file name when it was loaded
/// from or saved to one, else `"Untitled design"`.
///
/// Shown in the editor status strip.
pub fn design_label_text(asc_filename: Option<&str>) -> String {
    asc_filename.map_or_else(|| "Untitled design".to_string(), str::to_string)
}

/// `design`'s cut order as the Edit tab's schedule rows: angle, facet name, index positions and
/// notes, in cut order ([`Design::cutting_order`], planar and concave alike).
///
/// Built with [`Design::try_to_asc_schedule_from_solved`], the conversion behind "Export Edited
/// .asc", so the rows match the export, except that the notes also carry the tier's typed note
/// ([`with_typed_note`]), which an `.asc` file cannot hold. An incomplete solve gives an empty
/// schedule.
pub fn cutting_instructions_rows(design: &Design, solved: &[SolvedTier]) -> Vec<CuttingRow> {
    if !usable_geometry(design, solved) {
        return Vec::new();
    }
    // `CuttingRow::side` comes from the solver's block classification, not the sign of the
    // angle, because only the classification tells a girdle facet (neither side) from a crown one.
    let tier_blocks = classify_blocks(&design.meet_tier_inputs());
    // The label is the tier code (`P1`, `G1`, `C1`, `T`), numbered in cutting order as the
    // printed sheet writes it. The index list uses the sheet's dashed, zero-padded form.
    let tier_codes = design.tier_codes();
    let gear_teeth = design.meta.gear_teeth_abs();
    let schedule = match design.try_to_asc_schedule_from_solved(solved) {
        Ok(schedule) => schedule,
        Err(mismatch) => {
            tracing::warn!(%mismatch, "cutting_instructions_rows: solved masts do not match this design's tier count");
            return Vec::new();
        }
    };
    // `tier_index` is the stored position (it indexes `tier_blocks`); `order_idx` is the
    // position in cutting order, shown in the row. They differ whenever the stored order is
    // not the cutting order.
    let flat_row =
        |tier_index: usize, order_idx: usize, tier: pleochroma_formats::asc::AscTier| CuttingRow {
            order_idx: i32::try_from(order_idx).unwrap_or(i32::MAX),
            side: match tier_blocks.get(tier_index) {
                Some(Block::Crown) => 1,
                Some(Block::Pavilion) => -1,
                _ => 0,
            },
            facet: tier_codes
                .flat
                .get(tier_index)
                .map_or_default(|label| label.code.clone()),
            angle: format_angle_cell(tier.angle_deg.abs()),
            index_val: format_sheet_indices_on_gear(&tier.indices, gear_teeth),
            index_texts: tier
                .indices
                .iter()
                .map(|&index| format_sheet_index_on_gear(index, gear_teeth))
                .collect(),
            notes: with_typed_note(&tier.notes, design.typed_note(tier_index)),
            table_row: tier_index,
            second_line: None,
        };
    // Rows follow `cutting_order()`, the order the printed sheet and cutting mode use: pavilion
    // and girdle tiers, each concave tool at the end of its section, then the crown tiers, then
    // the table. A flat row's `side` uses its stored index (its position in `design.tiers`),
    // which is kept apart from `order_idx`.
    let mut flat_tiers: Vec<Option<pleochroma_formats::asc::AscTier>> =
        schedule.tiers.into_iter().map(Some).collect();
    design
        .cutting_order()
        .into_iter()
        .enumerate()
        .filter_map(|(order_idx, tier_ref)| match tier_ref {
            TierRef::Flat(i) => {
                let tier = flat_tiers.get_mut(i)?.take()?;
                Some(flat_row(i, order_idx, tier))
            }
            TierRef::Concave(i) => {
                let tier = design.concave_tiers.get(i)?;
                Some(CuttingRow {
                    order_idx: i32::try_from(order_idx).unwrap_or(i32::MAX),
                    side: if tier.is_crown_side() { 1 } else { -1 },
                    facet: tier_codes
                        .concave
                        .get(i)
                        .map_or_default(|label| label.code.clone()),
                    angle: format_angle_cell(tier.angle_deg.abs()),
                    index_val: format_sheet_indices_on_gear(&tier.indices, gear_teeth),
                    index_texts: tier
                        .indices
                        .iter()
                        .map(|&index| format_sheet_index_on_gear(index, gear_teeth))
                        .collect(),
                    notes: tier.instructions.clone(),
                    table_row: design.tiers.len() + i,
                    second_line: Some(tier.second_line_fields()),
                })
            }
        })
        .collect()
}

/// [`proportions_texts`] for a caller that already holds an up-to-date `solved` mast list,
/// so the design is not solved again.
///
/// Keeps the `tiers.is_empty()` guard: a tierless design solves to an empty mast list, and
/// without the guard `stone_proportions` would measure the bare preform block as the stone.
/// Each field is `"-"` when `solved` is not a usable mast list for this design (another
/// length, a failed tier, or over the plane cap) or the stone does not close.
#[must_use]
pub fn proportions_texts_from_solved(
    design: &Design,
    solved: &[SolvedTier],
) -> (String, String, String, String, String) {
    let dash = || "-".to_string();
    if design.tiers.is_empty() || !usable_geometry(design, solved) {
        return (dash(), dash(), dash(), dash(), dash());
    }
    let Some(stone) = measured_stone(design, solved) else {
        return (dash(), dash(), dash(), dash(), dash());
    };
    proportion_texts_of(&stone, design.mm_per_unit_from_solved(solved))
}

/// [`proportions_texts`] for a caller that holds the `Result` of [`Design::solve`], including a
/// failed one.
///
/// The tierless guard runs first, then `Err` gives five dashes and `Ok` goes to
/// [`proportions_texts_from_solved`]. Never solves.
#[must_use]
pub fn proportions_texts_from_result(
    design: &Design,
    solved: &Result<Vec<SolvedTier>, DesignSolveError>,
) -> (String, String, String, String, String) {
    let dash = || "-".to_string();
    if design.tiers.is_empty() {
        return (dash(), dash(), dash(), dash(), dash());
    }
    solved.as_ref().map_or_else(
        |_| (dash(), dash(), dash(), dash(), dash()),
        |solved| proportions_texts_from_solved(design, solved),
    )
}

/// [`girdle_and_ratio_texts`] for a caller that already holds an up-to-date `solved` mast list.
///
/// Same body and `tiers.is_empty()` guard, minus the internal solve. The guard is needed here
/// too, since an empty mast list is a valid solve and would otherwise measure the bare preform.
/// Each field is `"-"` when `solved` is not a usable mast list for this design (another
/// length, a failed tier, or over the plane cap) or the stone does not close.
/// Preferred on the UI's hot path once a design has solved.
#[must_use]
pub fn girdle_and_ratio_texts_from_solved(
    design: &Design,
    solved: &[SolvedTier],
) -> (String, String, String, String) {
    let dash = || "-".to_string();
    if design.tiers.is_empty() || !usable_geometry(design, solved) {
        return (dash(), dash(), dash(), dash());
    }
    let Some(stone) = measured_stone(design, solved) else {
        return (dash(), dash(), dash(), dash());
    };
    let girdle = GirdleReading::of(design, solved, &stone);
    girdle_and_ratio_texts_of(&stone, girdle, design.mm_per_unit_from_solved(solved))
}

/// [`preform_mm_texts`] for a caller that already holds an up-to-date `solved` mast list.
///
/// Two empty strings when `solved` is not a usable mast list for this design (another length,
/// a failed tier, or over the plane cap) or no girdle width anchors the scale.
#[must_use]
pub fn preform_mm_texts_from_solved(design: &Design, solved: &[SolvedTier]) -> (String, String) {
    if !usable_geometry(design, solved) {
        return (String::new(), String::new());
    }
    preform_mm_texts_of(design, design.mm_per_unit_from_solved(solved))
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma::geometry::meet_solver::MeetConstraint;

    #[test]
    fn from_result_helpers_blank_a_failed_solve_and_defer_to_from_solved_otherwise() {
        let failing = crate::view_model::tests::one_tier_design(MeetConstraint::MeetExisting);
        let failed = failing.solve();
        assert!(failed.is_err(), "an unanchored design must fail to solve");
        assert_eq!(
            yield_report_texts_from_result(&failing, &failed, SheetMaterials::default()),
            (String::new(), String::new(), String::new(), String::new())
        );
        let dash = || "-".to_string();
        assert_eq!(
            proportions_texts_from_result(&failing, &failed),
            (dash(), dash(), dash(), dash(), dash())
        );

        let solving =
            crate::view_model::tests::one_tier_design(MeetConstraint::ScaleReference(0.65));
        let solved = solving.solve();
        let ok = solved.as_ref().unwrap();
        assert_eq!(
            yield_report_texts_from_result(&solving, &solved, SheetMaterials::default()),
            yield_report_texts_from_solved(&solving, ok, SheetMaterials::default())
        );
        assert_eq!(
            proportions_texts_from_result(&solving, &solved),
            proportions_texts_from_solved(&solving, ok)
        );
        assert_eq!(
            proportions_texts_from_result(&solving, &solved),
            proportions_texts(&solving)
        );
    }

    #[test]
    fn an_unusable_override_reads_the_materials_figure_without_override() {
        use crate::EditorSession;
        use pleochroma_cut_core::{Edit, History, MaterialSelection};

        let design =
            crate::view_model::tests::one_tier_design(MeetConstraint::ScaleReference(0.65));
        let entries = [("My Garnet".to_string(), 3.9)];
        let materials = SheetMaterials {
            custom: &[],
            specific_gravity: &entries,
        };
        for (name, input, expected) in [
            (Some("Diamond"), Some(0.0), "3.520"),
            (Some("Diamond"), Some(-1.0), "3.520"),
            (Some("Diamond"), Some(f64::NAN), "3.520"),
            (Some("Diamond"), Some(f64::INFINITY), "3.520"),
            (Some("Diamond"), Some(4.1), "4.100 (override)"),
            (Some("Diamond"), Some(3.52), "3.520 (override)"),
            (Some("Diamond"), None, "3.520"),
            (Some("My Garnet"), Some(-1.0), "3.900"),
            (None, Some(0.0), ""),
            (None, Some(4.1), "4.100 (override)"),
        ] {
            let mut session = EditorSession::with_history(design.clone(), History::default());
            session
                .apply(Edit::SetMaterial {
                    material: Box::new(MaterialSelection {
                        name: name.map(str::to_owned),
                        specific_gravity_override: input,
                        ..MaterialSelection::none()
                    }),
                })
                .expect("set the design material");
            let stored = session.design.material.specific_gravity_override;
            assert_eq!(stored.map(f64::to_bits), input.map(f64::to_bits));
            let solved = session.design.solve().expect("the anchored tier solves");
            let texts = yield_report_texts_from_solved(&session.design, &solved, materials);
            assert_eq!(texts.2, expected, "{name:?}, override {input:?}");
        }
    }

    /// The yield readout rates a custom material through the same specific-gravity list the
    /// crate's carat entry takes: "My Garnet" with SG 3.9 on a 6.5 mm round brilliant shows
    /// "3.900" and the carat weight `Design::scale_and_carat_from_solved` gives for that
    /// list. Without the list neither figure shows, as a caller that does not pass the
    /// design's custom materials gets.
    #[test]
    fn the_yield_readout_rates_a_custom_material_through_the_carat_entry() {
        use pleochroma_cut_core::{ConstraintTier, PreformSpec, ScheduleMeta};
        let mut design = Design::new(
            PreformSpec::block(2.0, 1.0, 2.0),
            ScheduleMeta::standard_round_brilliant(),
            ConstraintTier::standard_round_brilliant(),
        );
        design.girdle_diameter_mm = Some(6.5);
        design.material.name = Some("My Garnet".to_string());
        let solved = design.solve().expect("every tier is pinned");
        let entries = [("My Garnet".to_string(), 3.9)];
        let materials = SheetMaterials {
            custom: &[],
            specific_gravity: &entries,
        };
        let (_, carat_weight) = design.scale_and_carat_from_solved(&solved, &materials.lookup());
        let carat = carat_weight.expect("a custom material with a recorded SG weighs");

        let (_, carat_text, specific_gravity_used, _) =
            yield_report_texts_from_solved(&design, &solved, materials);
        assert_eq!(specific_gravity_used, "3.900");
        assert_eq!(carat_text, format!("{carat:.4} ct (est.)"));

        let (_, no_carat, no_specific_gravity, _) =
            yield_report_texts_from_solved(&design, &solved, SheetMaterials::default());
        assert_eq!(no_specific_gravity, "");
        assert_eq!(no_carat, "");
    }

    /// A custom gem material named "My Garnet" whose ordinary ray sits at `n_d`.
    fn garnet(n_d: f32) -> pleochroma::optics::materials::GemMaterial {
        let mut gem = pleochroma::optics::materials::GemMaterial::diamond();
        gem.name = "My Garnet".to_string();
        gem.dispersion = pleochroma::optics::dispersion::DispersionModel::Cauchy {
            a: n_d,
            b: 0.0,
            c: 0.0,
        };
        gem
    }

    /// The yield readout and the cutting sheet rate the same stone through the one carat
    /// entry: "My Garnet" with SG 3.9 on a 6.5 mm round brilliant gives the same carat text
    /// in both. Fails when either drops the custom catalogue or its recorded specific
    /// gravity.
    #[test]
    fn the_readout_and_the_sheet_rate_the_same_carat() {
        use crate::cut_sheet::{SheetDetails, SheetLayout};
        use pleochroma_cut_core::{ConstraintTier, PreformSpec, ScheduleMeta};
        let mut design = Design::new(
            PreformSpec::block(2.0, 1.0, 2.0),
            ScheduleMeta::standard_round_brilliant(),
            ConstraintTier::standard_round_brilliant(),
        );
        design.girdle_diameter_mm = Some(6.5);
        design.material.name = Some("My Garnet".to_string());
        let solved = design.solve().expect("every tier is pinned");
        let custom = [garnet(1.9)];
        let specific_gravity = [("My Garnet".to_string(), 3.9)];
        let materials = SheetMaterials {
            custom: &custom,
            specific_gravity: &specific_gravity,
        };

        let (_, carat_text, specific_gravity_used, _) =
            yield_report_texts_from_solved(&design, &solved, materials);
        let layout = SheetLayout::build(&design, &solved, materials, &SheetDetails::default())
            .expect("the solve has one entry per tier");
        let sheet_carat = layout
            .summary
            .carat_weight
            .expect("a custom material with a recorded SG weighs");
        assert_eq!(specific_gravity_used, "3.900");
        assert_eq!(carat_text, format!("{sheet_carat:.4} ct (est.)"));
        let summary_carat = layout
            .summary
            .carat_text()
            .expect("a carat line on the Stone summary");
        let printed = summary_carat
            .split_whitespace()
            .next()
            .expect("a carat figure");
        assert!(
            layout.extras.iter().any(|(label, value)| {
                label == "Carat weight (estimate)" && value.starts_with(&format!("{printed} ct"))
            }),
            "{:?}",
            layout.extras
        );
    }
}
