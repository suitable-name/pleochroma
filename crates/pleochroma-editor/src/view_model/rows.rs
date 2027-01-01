//! The tier-list row builders.
//!
//! [`tier_items`]/[`tier_items_stale`]/
//! [`tier_items_stale_with_last_solved`]/[`tier_items_from_solved`] -- and the smaller
//! per-tier helpers ([`build_tier_row`], the manufacturability-warning grouping, the
//! `MissingAnchor` block-to-tier mapping) they share. An unresolved target
//! keeps its rule and failure reason but has no display or editable mast.

use super::row_format::{
    format_angle_cell, format_index_value, full_angle_text, imported_meet_text, orbit_status_text,
    representative_crown_and_pavilion_angles_with, tier_form_fields_with, tier_margin_and_risk,
};

/// Unrounded `{}` text, for a form or inline cell to re-save; the display strings of
/// [`format_angle_cell`] and [`format_index_value`] would lose digits.
///
/// A value that is exactly a widened `f32` (a key nudge or a drag handle works in single
/// precision: 34.7 reads back as 34.700000002980232) is written as that `f32`'s shortest text,
/// so the field shows 34.7; the difference is below 1e-6 and saving it back is harmless.
pub(super) fn full_precision(value: f64) -> String {
    let narrow = pleochroma::cast::f64_to_f32(value);
    if value.is_finite() && f64::from(narrow) == value {
        format!("{narrow}")
    } else {
        tidy_text(value)
    }
}

/// `value` as text, with arithmetic noise below 1e-8 removed: `34.70000000298023` reads
/// `34.7`. A value that really carries more digits keeps them all.
pub(super) fn tidy_text(value: f64) -> String {
    let rounded = (value * 1e6).round() / 1e6;
    if value.is_finite() && (value - rounded).abs() <= 1e-8 {
        format!("{rounded}")
    } else {
        format!("{value}")
    }
}
use super::{OrbitState, TierRow, TierRowKind};
use crate::{
    depth_rule::{DepthSource, depth_source},
    solve_policy::{mast_failure, usable_geometry},
};
use pleochroma::geometry::meet_solver::{Block, SolveStrategy, SolvedTier, classify_blocks};
use pleochroma_cut_core::{
    ConstraintTier, Design, DesignSolveError, ManufacturabilityWarning, MissingAnchor,
    design::ConcaveTier,
};
use std::collections::BTreeMap;

mod last_solve;
mod solve_state;
mod warnings;

pub use last_solve::LastSolve;
pub use solve_state::TierSolveState;
pub use warnings::{
    NO_ROW, WarningCounts, log_row_index, manufacturability_warnings_counted,
    manufacturability_warnings_counted_with, manufacturability_warnings_tagged,
    manufacturability_warnings_tagged_with, solved_manufacturability_warnings,
    solved_manufacturability_warnings_until,
};
use warnings::{PassBasis, TierWarnings};

/// The per-tier solve results of one row, passed to [`build_tier_row`] as one value to keep its
/// argument count within clippy's limit.
struct TierSolveInfo {
    mast: String,
    /// The mast in millimetres, empty when nothing anchors a real scale -- see
    /// [`TierRow::mast_mm`].
    mast_mm: String,
    /// The same mast unrounded -- see [`TierRow::mast_full`].
    mast_full: String,
    strategy: String,
    strategy_is_uncertain: bool,
    strategy_detail: String,
    needs_anchor: bool,
    state: TierSolveState,
}

impl TierSolveInfo {
    fn unsolved() -> Self {
        Self {
            mast: "-".to_string(),
            mast_mm: String::new(),
            mast_full: String::new(),
            strategy: "not solved".to_string(),
            strategy_is_uncertain: true,
            strategy_detail: String::new(),
            needs_anchor: false,
            state: TierSolveState::NotSolved,
        }
    }

    /// The same mast eligibility applies to a completed solve and a clean cached row.
    fn from_reading(
        design: &Design,
        index: usize,
        tier: &SolvedTier,
        over_cap: bool,
        scale: Option<f64>,
    ) -> Self {
        let failure = mast_failure(design, index, tier, over_cap);
        let (strategy, mast) = if failure.is_some() {
            // An explicit pin is still readable even if the solver failed.
            let anchor = match depth_source(design, index) {
                Some(DepthSource::Depth(mast)) if mast.is_finite() => Some(mast),
                _ => None,
            };
            (SolveStrategy::Failed, anchor)
        } else {
            (tier.strategy, Some(tier.mast))
        };
        let (label, uncertain) = strategy_label(strategy);
        let state = if failure.is_some() {
            TierSolveState::Failed
        } else if strategy == SolveStrategy::LeastSquaresFallback {
            TierSolveState::Estimated
        } else {
            TierSolveState::Solved
        };
        Self {
            mast: mast.map_or_else(|| "-".to_string(), |m| format!("{m:.4}")),
            mast_mm: mast
                .zip(scale)
                .map_or_default(|(m, mm)| format!("{:.3} mm", m * mm)),
            mast_full: mast.map_or_default(|m| m.to_string()),
            strategy: label.to_string(),
            strategy_is_uncertain: uncertain,
            strategy_detail: failure.unwrap_or(&tier.detail).to_string(),
            needs_anchor: false,
            state,
        }
    }
}

/// The per-design inputs [`build_tier_row`] reads, computed once per row list.
///
/// Everything a row reads about the whole design lives here, so a row builder never
/// recomputes blocks, labels, shown names or resolved meet partners: one meet-input
/// classification, one code list, one shown-name list and one resolver for the whole table.
struct RowContext {
    tier_blocks: Vec<Block>,
    /// The table's manufacturability findings: the flat part is read per row, the concave
    /// part by [`concave_tier_rows`].
    warnings: TierWarnings,
    /// See [`tier_margin_and_risk`]'s own doc comment.
    pavilion_partner_deg: Option<f64>,
    /// The flat tiers' standard codes, computed once per row list. The Name column, the
    /// Meets text and the partner descriptions all read this one list.
    tier_labels: Vec<pleochroma_cut_core::TierLabelInfo>,
    /// The Name column text of every flat tier, in stored order, from [`Self::tier_labels`].
    shown_names: Vec<String>,
    /// Each flat tier's resolved meet partners, from one [`Design::all_facet_meets`] call:
    /// entry `index` is what [`Design::facet_meets`] gives for that tier.
    facet_meets: Vec<Vec<usize>>,
}

impl RowContext {
    /// Reads every per-design input of `design`'s row list once.
    fn new(design: &Design, warnings: TierWarnings) -> Self {
        let tier_blocks = classify_blocks(&design.meet_tier_inputs());
        let (_, pavilion_partner_deg) =
            representative_crown_and_pavilion_angles_with(design, &tier_blocks);
        let tier_labels = crate::tier_label::flat_labels(&design.tiers);
        let shown_names = crate::tier_label::shown_names_in(design, &tier_labels);
        let facet_meets = design.all_facet_meets();
        Self {
            tier_blocks,
            warnings,
            pavilion_partner_deg,
            tier_labels,
            shown_names,
            facet_meets,
        }
    }
}

/// Builds one [`TierRow`] from `tier` and its resolved [`TierSolveInfo`].
///
/// `multi_selected` is always `false` here: the callers have no access to the editor's
/// selection. [`super::row_format::apply_multi_selection`] sets it afterwards.
fn build_tier_row(
    design: &Design,
    index: usize,
    tier: &ConstraintTier,
    n_d: f64,
    info: TierSolveInfo,
    row_context: &RowContext,
) -> TierRow {
    let tier_blocks = &row_context.tier_blocks;
    let warnings = &row_context.warnings.flat;
    let pavilion_partner_deg = row_context.pavilion_partner_deg;
    // The Meets field lists the tiers under the names this table shows them by, and the Name
    // column reads the shown name; the row and the Tier form share one source for both.
    let shown_meets =
        crate::tier_save::meets_as_shown_with(design, &row_context.tier_labels, &tier.constraint);
    let indices_full = tier
        .indices
        .iter()
        .copied()
        .map(full_precision)
        .collect::<Vec<_>>()
        .join(", ");
    let form = tier_form_fields_with(
        design,
        index,
        tier,
        row_context.shown_names.get(index).map(String::as_str),
        shown_meets.as_ref(),
        indices_full.clone(),
    );
    let units = pleochroma_cut_core::orbit_units(&tier.indices, &design.meta);
    let (orbit_status, orbit_incomplete) = orbit_status_text(&units);
    let (margin_text, risk_level) = tier_margin_and_risk(
        tier.angle_deg,
        tier_blocks[index],
        n_d,
        pavilion_partner_deg,
    );
    let code = row_context
        .tier_labels
        .get(index)
        .map(|label| label.code.clone());
    let angle_deg = format_angle_cell(tier.angle_deg.abs());
    let relation_text = design.relation_text(index).unwrap_or_default();
    let relation_note = if relation_text.is_empty() {
        String::new()
    } else {
        format!("Follows a relation. The angle is now {angle_deg}\u{b0}.")
    };
    TierRow {
        index: form.index,
        angle_deg,
        angle_full: full_angle_text(tier.angle_deg),
        // The Tier form's Angle field seed (`row_format::tier_form_fields(design, index).angle`):
        // "=" plus the relation for a driven tier, else `angle_full`.
        angle_seed: form.angle,
        name: form.name,
        code: code.unwrap_or_default(),
        indices: tier
            .indices
            .iter()
            .copied()
            .map(format_index_value)
            .collect::<Vec<_>>()
            .join(", "),
        indices_full,
        constraint_kind: form.constraint_kind,
        constraint_text: form.constraint_text,
        mast: info.mast,
        mast_mm: info.mast_mm,
        mast_full: info.mast_full,
        strategy: info.strategy,
        strategy_is_uncertain: info.strategy_is_uncertain,
        strategy_detail: info.strategy_detail,
        needs_anchor: info.needs_anchor,
        solve_state: info.state,
        // Shown, with the Adopt it points to, only where Adopt can switch the tier now: not on a
        // tier that follows its imported meet already, and not on the last tier of a block that
        // is pinned to a depth (`crate::adoption`).
        imported_meet_text: if crate::adoption::can_adopt_in(design, tier_blocks, index) {
            imported_meet_text(tier.imported_meet.as_ref())
        } else {
            String::new()
        },
        orbit_status,
        orbit: OrbitState {
            incomplete: orbit_incomplete,
            detached: !tier.detached.is_empty(),
        },
        block: block_label(tier_blocks[index]).to_string(),
        margin_text,
        risk_level,
        meet_partners_text: meet_partners_text(design, row_context, index),
        warning_text: warnings.get(&index).cloned().unwrap_or_default(),
        multi_selected: false,
        // Set by `apply_proposed_angles` once the whole row list exists.
        proposed_angle: String::new(),
        kind: TierRowKind::Flat,
        tool_line: String::new(),
        relation_text,
        relation_note,
        frosting_text: design.tier_frosting_text(index),
    }
}

/// The tool line a concave row carries: the four
/// [`ConcaveTier::second_line_fields`] columns, joined with two spaces.
#[must_use]
pub fn concave_tool_line(tier: &ConcaveTier) -> String {
    tier.second_line_fields().join("  ")
}

/// One [`TierRow`] per concave tier, in storage order, after the flat rows.
///
/// Listed as authored, like the flat rows, not in cutting order. Each `code` comes from
/// [`Design::tier_codes`]. A concave tier has no mast, strategy, meet constraint or margin,
/// so those cells read as "not applicable" (`"-"`, an empty string, risk `-1`).
fn concave_tier_rows(design: &Design, warnings: &BTreeMap<usize, String>) -> Vec<TierRow> {
    let codes = design.tier_codes().concave;
    design
        .concave_tiers
        .iter()
        .enumerate()
        .map(|(index, tier)| {
            let units = pleochroma_cut_core::orbit_units(&tier.indices, &design.meta);
            let (orbit_status, orbit_incomplete) = orbit_status_text(&units);
            TierRow {
                index: i32::try_from(index).unwrap_or(i32::MAX),
                angle_deg: format_angle_cell(tier.angle_deg.abs()),
                angle_full: full_angle_text(tier.angle_deg),
                name: tier.name.clone(),
                code: codes.get(index).map_or_default(|label| label.code.clone()),
                indices: tier
                    .indices
                    .iter()
                    .copied()
                    .map(format_index_value)
                    .collect::<Vec<_>>()
                    .join(", "),
                indices_full: tier
                    .indices
                    .iter()
                    .copied()
                    .map(full_precision)
                    .collect::<Vec<_>>()
                    .join(", "),
                mast: "-".to_string(),
                strategy: "Tool cut".to_string(),
                solve_state: TierSolveState::ToolCut,
                strategy_detail: tier.instructions.clone(),
                orbit_status,
                orbit: OrbitState {
                    incomplete: orbit_incomplete,
                    detached: false,
                },
                block: if tier.is_crown_side() {
                    "Crown"
                } else {
                    "Pavilion"
                }
                .to_string(),
                risk_level: -1,
                warning_text: warnings.get(&index).cloned().unwrap_or_default(),
                kind: TierRowKind::Concave,
                tool_line: concave_tool_line(tier),
                ..TierRow::default()
            }
        })
        .collect()
}

/// Builds the tier list's rows without calling [`Design::solve`]: every mast and strategy
/// cell reads `"-"`/`"not solved"` (flagged uncertain).
///
/// Used after every edit except the explicit "Solve". A previous solve's masts would be wrong
/// once an edit changes the tier count or order, and a solve can take seconds. `n_d` is the
/// design's effective refractive index (`Design::effective_refractive_index_with`).
#[must_use]
pub fn tier_items_stale(design: &Design, n_d: f64) -> Vec<TierRow> {
    // No solve here, so only the mast-free manufacturability checks run, tagged "(pre-solve)".
    let row_context = RowContext::new(design, TierWarnings::of(design, None));
    let mut rows: Vec<TierRow> = design
        .tiers
        .iter()
        .enumerate()
        .map(|(index, tier)| {
            let info = TierSolveInfo::unsolved();
            build_tier_row(design, index, tier, n_d, info, &row_context)
        })
        .collect();
    rows.extend(concave_tier_rows(design, &row_context.warnings.concave));
    rows
}

/// [`tier_items_stale`] for a caller that still holds the last completed solve.
///
/// Keeps the previous readings, so an edit such as a rename does not wipe the figures a cutter
/// compares against a gauge on a slow design. Each row follows its own [`TierId`]: a row
/// whose tier is in `dirty` (the tiers the edit touched) or that has no entry in `last_solve`
/// gets [`tier_items_stale`]'s `"-"`/`"not solved"` treatment. Other rows keep available
/// readings or the reason for a missing reading, with strategy prefixed `"stale"`.
///
/// A tier added since the solve reads `"-"`/`"not solved"`, while the tiers the solve already
/// knew keep their stale readings. The millimetre scale is read from the cached solve only
/// when it was solved for this same layout ([`LastSolve::is_for`]): another layout's stone
/// gives no scale here.
///
/// Falls back to [`tier_items_stale`] when `last_solve` is `None`. `n_d` is the design's
/// effective index, as in [`tier_items_stale`].
///
/// [`TierId`]: pleochroma_cut_core::TierId
#[must_use]
pub fn tier_items_stale_with_last_solved(
    design: &Design,
    n_d: f64,
    last_solve: Option<&LastSolve>,
    dirty: &std::collections::BTreeSet<usize>,
) -> Vec<TierRow> {
    let Some(last_solve) = last_solve else {
        return tier_items_stale(design, n_d);
    };
    // The cached solve may be one edit old, so the mast-free checks are tagged "(pre-solve)".
    let row_context = RowContext::new(design, TierWarnings::of(design, None));
    let over_cap = design.exceeds_plane_cap();
    let mm_per_unit = (last_solve.is_for(design) && usable_geometry(design, last_solve.solved()))
        .then(|| design.mm_per_unit_from_solved(last_solve.solved()))
        .flatten();
    let mut rows: Vec<TierRow> = design
        .tiers
        .iter()
        .enumerate()
        .map(|(index, tier)| {
            let info = design
                .tier_id_at(index)
                .and_then(|id| last_solve.of_tier(id))
                .filter(|_| !dirty.contains(&index))
                .map_or_else(TierSolveInfo::unsolved, |cached| {
                    let mut info =
                        TierSolveInfo::from_reading(design, index, cached, over_cap, mm_per_unit);
                    info.strategy = format!("stale ({})", info.strategy);
                    info.strategy_is_uncertain = true;
                    info.state = TierSolveState::Stale;
                    info
                });
            build_tier_row(design, index, tier, n_d, info, &row_context)
        })
        .collect();
    rows.extend(concave_tier_rows(design, &row_context.warnings.concave));
    rows
}

/// Patches [`TierRow::proposed_angle`] onto the rows that `changes` targets.
///
/// Runs after the row list is built, as [`super::row_format::apply_multi_selection`] does.
/// Rows `changes` does not name keep the empty default. The value is formatted like
/// `angle_deg`, so the ghost reads like the real cell beside it.
pub fn apply_proposed_angles(tiers: &mut [TierRow], changes: &[pleochroma_cut_core::AngleChange]) {
    for change in changes {
        if let Some(row) = tiers.get_mut(change.index) {
            row.proposed_angle = format_angle_cell(change.to_deg.abs());
        }
    }
}

/// Maps each tier index that [`MissingAnchor::block_details`] names to its [`Block`].
///
/// Lets [`tier_items`] mark only the tiers that lack an anchor, not every tier in the design.
fn missing_anchor_tier_blocks(missing: &MissingAnchor, design: &Design) -> BTreeMap<usize, Block> {
    missing
        .block_details(design)
        .into_iter()
        .flat_map(|(block, indices)| indices.into_iter().map(move |index| (index, block)))
        .collect()
}

/// The meet partners that [`Design::all_facet_meets`] resolved tier `index`'s constraint
/// against, as text (e.g. `"meets tier 3 (C1)"`), or `""` when none resolves, as for a
/// `ScaleReference` tier. Reads the partner list and the code list the row list's
/// [`RowContext`] resolved once, so it shows the partners the solver used and formats each
/// name from that one list. It needs no solve, so [`tier_items`] and [`tier_items_stale`]
/// both fill it.
fn meet_partners_text(design: &Design, context: &RowContext, index: usize) -> String {
    if matches!(depth_source(design, index), Some(DepthSource::Target(_))) {
        return String::new();
    }
    let Some(targets) = context.facet_meets.get(index) else {
        return String::new();
    };
    if targets.is_empty() {
        return String::new();
    }
    format!(
        "meets {}",
        targets
            .iter()
            .map(|&target| {
                crate::tier_label::numbered_label_in(design, &context.tier_labels, target)
            })
            .collect::<Vec<_>>()
            .join(", ")
    )
}

/// [`SolveStrategy`]'s label for the SOLVE column, and whether that label is flagged uncertain.
/// `LeastSquaresFallback` is an estimate and `Failed` is not to be trusted; the others are not
/// flagged.
const fn strategy_label(strategy: SolveStrategy) -> (&'static str, bool) {
    match strategy {
        SolveStrategy::ScaleReference => ("Scale reference", false),
        SolveStrategy::DependencyOrder => ("Dependency order", false),
        SolveStrategy::JointGroup => ("Joint group", false),
        SolveStrategy::LeastSquaresFallback => ("Least-squares est.", true),
        SolveStrategy::Failed => ("FAILED (untrusted)", true),
    }
}

/// Converts `design`'s tier list into the rows the editor's list renders, with each tier's
/// solved mast and [`SolveStrategy`] label.
///
/// `index` is the tier's position in `design.tiers`; the UI sends it back on save and remove.
///
/// Solves `design` once. Only a tier that the [`MissingAnchor`] error names (see
/// [`missing_anchor_tier_blocks`]) reads `"?"` as having no anchor. Other tiers, blocked by
/// another block's missing anchor, read `"-"`/`"blocked"`.
///
/// For a full solve (New, Load, an explicit Solve); after an edit use [`tier_items_stale`].
/// `n_d` is the design's effective refractive index (`Design::effective_refractive_index_with`).
#[must_use]
pub fn tier_items(design: &Design, n_d: f64) -> Vec<TierRow> {
    tier_items_from_result(design, &design.solve(), n_d)
}

/// [`tier_items`] for a caller that already ran [`Design::solve`].
///
/// An `Err` result gives the same rows [`tier_items`] builds for a failed solve, without
/// solving a second time.
///
/// An `Ok` list of the wrong length gives [`tier_items_stale`] rows. `n_d` is the design's
/// effective index, as in [`tier_items_stale`].
#[must_use]
pub fn tier_items_from_result(
    design: &Design,
    solved: &Result<Vec<SolvedTier>, DesignSolveError>,
    n_d: f64,
) -> Vec<TierRow> {
    match solved {
        Ok(rows) => tier_items_from_solved(design, rows, n_d),
        Err(err) => {
            // Only `MissingAnchor` names individual tiers. Any other failure blocks the whole
            // design, so every tier takes the generic "blocked" arm.
            let missing_tier_blocks = match err {
                DesignSolveError::MissingAnchor(missing) => {
                    missing_anchor_tier_blocks(missing, design)
                }
                DesignSolveError::Mismatch(_)
                | DesignSolveError::Solve(_)
                | DesignSolveError::Preservation(_)
                | DesignSolveError::Target(_)
                | DesignSolveError::WorkerSpawn(_) => BTreeMap::new(),
            };
            let blocked_detail = if matches!(err, DesignSolveError::MissingAnchor(_)) {
                "Another block of this design has no anchor.".to_string()
            } else {
                err.to_string()
            };
            // Tagged "(pre-solve)": there is no completed solve to report warnings from.
            let row_context = RowContext::new(design, TierWarnings::of(design, None));
            let mut rows: Vec<TierRow> = design
                .tiers
                .iter()
                .enumerate()
                .map(|(index, tier)| {
                    let info = missing_tier_blocks.get(&index).map_or_else(
                        || TierSolveInfo {
                            mast: "-".to_string(),
                            mast_mm: String::new(),
                            mast_full: String::new(),
                            strategy: "blocked".to_string(),
                            strategy_is_uncertain: true,
                            strategy_detail: blocked_detail.clone(),
                            needs_anchor: false,
                            state: TierSolveState::Blocked,
                        },
                        |&block| TierSolveInfo {
                            mast: "?".to_string(),
                            mast_mm: String::new(),
                            mast_full: String::new(),
                            strategy: "no anchor yet".to_string(),
                            strategy_is_uncertain: true,
                            strategy_detail: MissingAnchor::block_sentence(block),
                            needs_anchor: true,
                            state: TierSolveState::NeedsAnchor,
                        },
                    );
                    build_tier_row(design, index, tier, n_d, info, &row_context)
                })
                .collect();
            rows.extend(concave_tier_rows(design, &row_context.warnings.concave));
            rows
        }
    }
}

/// [`tier_items`] for a caller that already has an up-to-date `solved` mast list.
///
/// Builds each row from `solved` instead of solving again, so the solid-preview replan and
/// the background auto-solve feed the same masts to the tier table without a second solve.
///
/// The caller supplies tiers in design order. A length mismatch gives
/// [`tier_items_stale`] rows. Failed masts cannot supply the scale of any row. `n_d` is the
/// design's effective index, as in [`tier_items_stale`].
#[must_use]
pub fn tier_items_from_solved(design: &Design, solved: &[SolvedTier], n_d: f64) -> Vec<TierRow> {
    tier_items_from_solved_and(design, solved, n_d, TierWarnings::of(design, Some(solved)))
}

/// [`tier_items_from_solved`] for a caller on the UI thread, which must not run the pass itself.
///
/// The manufacturability pass builds meshes, slow for a design with concave tools, so `warnings`
/// comes from the worker's pass for this same `design` and `solved`
/// ([`solved_manufacturability_warnings`]). `None` (no worker pass) gives the full inline pass
/// with no tag for a design without concave tools; with concave tools it shows only the
/// mast-free findings, tagged `"(tools not checked yet) "`.
///
/// Mismatched and failed inputs have the same treatment as [`tier_items_from_solved`].
/// Only mast-free warnings apply to them, tagged `"(pre-solve) "`. `n_d` is the design's
/// effective index, as in [`tier_items_stale`].
#[must_use]
pub fn tier_items_from_solved_with_warnings(
    design: &Design,
    solved: &[SolvedTier],
    n_d: f64,
    warnings: Option<&[ManufacturabilityWarning]>,
) -> Vec<TierRow> {
    tier_items_from_solved_and(
        design,
        solved,
        n_d,
        TierWarnings::from_precomputed(design, solved, warnings),
    )
}

/// The inline pass's input when no worker pass exists: the masts for a design without concave
/// tools, where the pass is cheap; `None` with [`PassBasis::ToolsPending`] (mast-free checks
/// only, no mesh) for one with tools, whose check 6 builds a solid.
const fn without_tool_checks<'a>(
    design: &Design,
    solved: &'a [SolvedTier],
) -> (Option<&'a [SolvedTier]>, PassBasis) {
    if design.concave_tiers.is_empty() {
        (Some(solved), PassBasis::Solved)
    } else {
        (None, PassBasis::ToolsPending)
    }
}

/// The rows of [`tier_items_from_solved`] with `warnings` already split by row.
fn tier_items_from_solved_and(
    design: &Design,
    solved: &[SolvedTier],
    n_d: f64,
    warnings: TierWarnings,
) -> Vec<TierRow> {
    if solved.len() != design.tiers.len() {
        return tier_items_stale(design, n_d);
    }
    let row_context = RowContext::new(design, warnings);
    let over_cap = design.exceeds_plane_cap();
    let mm_per_unit = usable_geometry(design, solved)
        .then(|| design.mm_per_unit_from_solved(solved))
        .flatten();
    let mut rows: Vec<TierRow> = design
        .tiers
        .iter()
        .enumerate()
        .map(|(index, tier)| {
            let info =
                TierSolveInfo::from_reading(design, index, &solved[index], over_cap, mm_per_unit);
            build_tier_row(design, index, tier, n_d, info, &row_context)
        })
        .collect();
    rows.extend(concave_tier_rows(design, &row_context.warnings.concave));
    rows
}

/// [`TierRow::block`]'s one-word label for a [`Block`]. The side comes from the solver's block,
/// so a zero angle's side is never guessed from its formatted text.
const fn block_label(block: Block) -> &'static str {
    match block {
        Block::Crown => "Crown",
        Block::Pavilion => "Pavilion",
        Block::Girdle => "Girdle",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma::geometry::meet_solver::MeetConstraint;
    use pleochroma_cut_core::{ConstraintTier, Edit};

    #[test]
    fn inline_text_shortens_widened_floats_but_keeps_original_double_precision() {
        assert_eq!(full_precision(f64::from(34.7_f32)), "34.7");
        assert_eq!(full_precision(34.712_345_678_9), "34.7123456789");
        let wide = f64::MAX;
        assert_eq!(full_precision(wide), wide.to_string());
    }

    /// The `Err` rows from a held failed solve equal `tier_items`' rows; the `Ok` rows equal
    /// `tier_items_from_solved`.
    #[test]
    fn tier_items_from_result_matches_tier_items_for_failed_and_solved_designs() {
        let failing = crate::view_model::tests::one_tier_design(MeetConstraint::MeetExisting);
        let n_d = failing.effective_refractive_index();
        let failed = failing.solve();
        assert!(failed.is_err(), "an unanchored design must fail to solve");
        let rows = tier_items_from_result(&failing, &failed, n_d);
        assert_eq!(rows, tier_items(&failing, n_d));
        assert_eq!(rows[0].strategy.as_str(), "no anchor yet");

        let solving =
            crate::view_model::tests::one_tier_design(MeetConstraint::ScaleReference(0.65));
        let solved = solving.solve();
        let solved_rows = tier_items_from_result(&solving, &solved, n_d);
        assert_eq!(
            solved_rows,
            tier_items_from_solved(&solving, solved.as_ref().unwrap(), n_d)
        );
    }

    /// The row context holds each per-table read once: the resolved meet partners of every
    /// tier, the standard codes and the shown names. Each row's partner text is the text
    /// `Design::facet_meets` gives for that tier, and a named meet names its partner.
    #[test]
    fn the_row_context_resolves_every_tiers_partners_once() {
        let design = Design::new(
            pleochroma_cut_core::PreformSpec::block(2.0, 1.0, 2.0),
            pleochroma_cut_core::ScheduleMeta::standard_round_brilliant(),
            ConstraintTier::standard_round_brilliant(),
        );
        let context = RowContext::new(&design, TierWarnings::of(&design, None));
        assert_eq!(context.facet_meets, design.all_facet_meets());
        assert_eq!(
            context.tier_labels,
            pleochroma_cut_core::compute_tier_labels(&design.tiers)
        );
        assert_eq!(
            context.shown_names,
            crate::tier_label::shown_tier_names(&design)
        );
        for index in 0..design.tiers.len() {
            let targets = design.facet_meets(index).expect("the index is in range");
            let expected = if targets.is_empty() {
                String::new()
            } else {
                format!(
                    "meets {}",
                    targets
                        .into_iter()
                        .map(|target| crate::tier_label::numbered_tier_label(&design, target))
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            };
            assert_eq!(meet_partners_text(&design, &context, index), expected);
        }

        // A tier that meets a named tier by name: the context carries the resolved partner
        // and the row text names it from the table's shown names.
        let mut meeting = design;
        meeting
            .apply_edit(Edit::SetConstraint {
                index: 1,
                constraint: MeetConstraint::MeetNamed(vec!["Girdle".to_string()]),
            })
            .expect("the main can meet the girdle");
        let context = RowContext::new(&meeting, TierWarnings::of(&meeting, None));
        assert_eq!(context.facet_meets, meeting.all_facet_meets());
        assert!(
            !context.facet_meets[1].is_empty(),
            "the main meets the girdle"
        );
        assert_eq!(
            meet_partners_text(&meeting, &context, 1),
            "meets tier 5 (Girdle)"
        );
    }
}
