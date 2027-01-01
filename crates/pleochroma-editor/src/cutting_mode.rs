//! Cutting mode's pure model: a solved design's cutting instructions as steps, one per page.
//!
//! [`build_plan`] turns a design and its masts into a [`CuttingPlan`]: one [`CuttingStep`] per
//! tier, in the order the cutting sheet lists them -- [`Design::cutting_order`] for every
//! design, planar or concave, the very order [`Design::preview_steps`] gives the Cut slider --
//! with the figures a cutter reads at the machine: the tier's code (`P1`, `G1`, `C1`, `T`),
//! side, the angle as the sheet prints it (unsigned), the indices, the instruction (the tier's
//! name, then what it meets), depth and mast, the cheater offset, the cutter's note and, for a
//! concave tier, the tool line.
//!
//! Marks do not live in the design file. Each step carries a [`CuttingStep::key`] (the stable
//! tier id) and a [`CuttingStep::signature`], the fingerprint `2:<hash>:<mast>:<depth>` of
//! `fingerprint.rs`: an FNV-1a hash of the values a cutter works to (side, angle, indices,
//! the gear's signed tooth count, the cheater offset and the tool and its physical scale), with
//! the solved mast and the cutting depth stored beside it and compared with half the step the
//! page shows. [`progress::Progress`] matches the fingerprint stored with a mark to the one
//! now: a tier whose angle, indices, gear, depth or tool changed since it was marked reads
//! "changed", not "done". A note, a rename or a different meet wording changes no figure at the
//! machine, so none of them touches the signature.
//!
//! - [`progress`]: marks, ticks, counting and the resume position.
//! - [`display`]: the texts one page shows.
//! - [`dial`]: the index wheel with a step's indices marked.
//!
//! No GUI types, clock or filesystem: the desktop maps these to its own rows and stores the
//! marks in the library.

pub mod axis_picture;
pub mod dial;
pub mod display;
mod fingerprint;
pub mod progress;
mod refusal;

pub use refusal::PlanRefusal;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_orientation;
#[cfg(test)]
mod tests_support;

use fingerprint::{fixed, signature_v1, signature_v2};

use crate::{
    solve_policy::{failed, too_many_planes_message, usable_geometry},
    view_model::row_format::format_index_value,
};
use pleochroma::{
    geometry::meet_solver::{Block, SolvedTier},
    optics::materials::GemMaterial,
};
use pleochroma_cut_core::{
    ConcaveRowInfo, CrystalOrientation, CutSheetRow, Design, SheetOrientation, TierId,
    design::TierRef, format_sheet_index_on_gear,
};
use std::{collections::BTreeMap, fmt::Write as _};

/// Which part of the stone a step cuts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepSide {
    /// Above the girdle.
    Crown,
    /// Below the girdle.
    Pavilion,
    /// The girdle itself.
    Girdle,
}

impl StepSide {
    /// The word the page and the cutting sheet use.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Crown => "Crown",
            Self::Pavilion => "Pavilion",
            Self::Girdle => "Girdle",
        }
    }

    const fn from_block(block: Block) -> Self {
        match block {
            Block::Crown => Self::Crown,
            Block::Pavilion => Self::Pavilion,
            Block::Girdle => Self::Girdle,
        }
    }
}

/// One index-wheel position a step cuts at.
#[derive(Debug, Clone, PartialEq)]
pub struct StepIndex {
    /// The position on the wheel (a whole tooth, or a fraction of one).
    pub value: f64,
    /// The position as the printed sheet writes it on this gear: `96` for tooth 0 of a 96 gear,
    /// `08`, `11.50`.
    pub text: String,
    /// The key its tick is stored under: `<step key>#<position>` with the position in its value
    /// form (`12`, `11.50`), never derived from the display text.
    pub key: String,
    /// Another tick key listed for this position before grouping, e.g. `t1#12.00` for `t1#12`.
    pub(crate) alternate_key: Option<String>,
}

/// One page of cutting mode: a tier to cut.
#[derive(Debug, Clone, PartialEq)]
pub struct CuttingStep {
    /// Position in the cutting sequence, from 1 (the cutting sheet's `#` column).
    pub number: usize,
    /// The stable key marks are stored under: `t<id>` for a flat tier, `c<id>` for a concave
    /// one, from the tier's never-reused id.
    pub key: String,
    /// The stored fingerprint, `2:<hash>:<mast>:<depth>`: the hash of the cutting
    /// values, then the solved mast (6 decimals) and the cutting depth (4 decimals), each `-`
    /// when it is not there; see the module docs.
    pub signature: String,
    /// The earlier v2 fingerprint when two tick spellings used to count as separate positions.
    pub(crate) previous_signature: Option<String>,
    /// The original 16-digit hex fingerprint, used only to upgrade matching v1 marks and ticks.
    /// It predates the gear token, so it cannot detect an earlier change of gear.
    pub legacy_signature: String,
    /// Which tier the step cuts.
    pub tier: TierRef,
    /// The tier's row in the tier table: the flat tiers first, the concave tiers after them.
    pub table_row: usize,
    /// The tier's code as the cutting sheet's label column shows it (`P1`, `G1`, `C1`, `T`,
    /// `Culet`, a concave tier's `P4`); the page heading and the stone caption use it.
    pub code: String,
    /// The tier table's Name column text: the tier's own name, or its code when the name is
    /// blank or an old-style label. The page shows it in front of
    /// the instruction text ([`Self::meet`]), not as the heading.
    pub name: String,
    /// Crown, pavilion or girdle.
    pub side: StepSide,
    /// The angle from the girdle plane in degrees, unsigned, as the sheet prints it.
    pub angle_deg: f64,
    /// The first occurrence of each position at two decimal places, in sheet order.
    /// An empty list requires no wheel setting.
    pub indices: Vec<StepIndex>,
    /// The sheet's instruction text: the tier's own name, then what the facet closes against
    /// (`Crown Main: Meet P1, P2`), or the concave tier's own instructions.
    pub meet: String,
    /// The solved mast in the design's units; `None` for a concave tier, which has none.
    pub mast: Option<f64>,
    /// The cutting depth in millimetres; `None` without a girdle width or for a concave tier.
    pub depth_mm: Option<f64>,
    /// The cheater (azimuth) offset in degrees, when the tier has one.
    pub cheater_offset_deg: Option<f64>,
    /// The cutter's own note on the tier; empty when there is none.
    pub notes: String,
    /// A concave tier's tool line: code, azimuth, displacement, size and motion, without the
    /// word Tool.
    pub tool_line: Option<String>,
}

/// All the steps of a design and what the index wheel needs to draw them.
#[derive(Debug, Clone, PartialEq)]
pub struct CuttingPlan {
    /// The steps in cutting order.
    pub steps: Vec<CuttingStep>,
    /// The index gear's tooth count.
    pub gear_teeth: u32,
    /// How the rough must sit for the stone's crystal axis (the cutting sheet's Orientation
    /// block), for a stone whose axis is set; shown on the first step. `None` otherwise.
    pub orientation: Option<SheetOrientation>,
}

impl CuttingPlan {
    /// The orientation line the first step shows: the shared sentence "Orient the rough so the
    /// crystal axis (c-axis) ..." (with the index of the azimuth), then the rule check when the
    /// material has a rule, then the Reason of an override when the plan gave one. `None` when the
    /// stone's axis is not set.
    #[must_use]
    pub fn orientation_note(&self) -> Option<String> {
        let block = self.orientation.as_ref()?;
        let mut text = block.sentence();
        if let Some(rule) = &block.rule {
            text.push_str("\nOrientation rule: ");
            text.push_str(&rule.text());
        }
        if let Some(reason) = &block.reason {
            text.push_str("\nReason: ");
            text.push_str(reason);
        }
        Some(text)
    }
}

/// Builds the cutting plan of `design` from its solved masts `solved` (one per flat tier).
/// `custom` is the caller's own catalogue materials, as for the cutting sheet.
///
/// # Errors
///
/// The [`PlanRefusal`] of a design with no tiers to cut, a solve that does not belong to it, a
/// design above the solver's plane limit, or a failed or nonfinite mast.
pub fn build_plan(
    design: &Design,
    solved: &[SolvedTier],
    custom: &[GemMaterial],
) -> Result<CuttingPlan, PlanRefusal> {
    build_plan_with_default(design, solved, custom, None)
}

/// [`build_plan`] with the stored default orientation of the design's material.
///
/// The orientation is `LibraryMaterial::default_orientation` of its library row, so a custom
/// material whose cutter explicitly set "tilt 0" still shows its orientation. With `None` it is
/// [`build_plan`]. Each step's side is the cutting sheet's own block for its row, so plan and
/// sheet put a tier in the same section. Requires the same usable solve as [`build_plan`].
///
/// # Errors
///
/// As [`build_plan`]: the first of these that holds names the [`PlanRefusal`].
pub fn build_plan_with_default(
    design: &Design,
    solved: &[SolvedTier],
    custom: &[GemMaterial],
    stored_default: Option<CrystalOrientation>,
) -> Result<CuttingPlan, PlanRefusal> {
    check_solve(design, solved)?;
    // The sheet's own error is about the number of masts only, which is checked above.
    let sheet = design
        .try_cutting_sheet_with_default(solved, custom, stored_default)
        .map_err(|_| PlanRefusal::SolveMismatch)?;
    // `preview_steps()` is `cutting_order()`, the order the sheet's rows come in.
    let order = design.preview_steps();
    let blocks = crate::cut_sheet::row_blocks(design);
    debug_assert_eq!(order.len(), sheet.rows.len());
    debug_assert_eq!(blocks.len(), order.len());
    let orientation = sheet.orientation.clone();
    let axis_width_mm = crate::cut_sheet::tool_width_mm(design, solved);
    let steps = order
        .into_iter()
        .zip(&sheet.rows)
        .zip(&blocks)
        .enumerate()
        .map(|(position, ((tier, row), &block))| {
            step_from_row(design, block, position, tier, row, axis_width_mm)
        })
        .collect();
    Ok(CuttingPlan {
        steps,
        gear_teeth: design.meta.gear_teeth_abs(),
        orientation,
    })
}

/// Whether the steps of `design` can be built from `solved`, and if not the first reason.
fn check_solve(design: &Design, solved: &[SolvedTier]) -> Result<(), PlanRefusal> {
    if design.tiers.is_empty() && design.concave_tiers.is_empty() {
        return Err(PlanRefusal::NoTiers);
    }
    if solved.len() != design.tiers.len() {
        return Err(PlanRefusal::SolveMismatch);
    }
    if design.exceeds_plane_cap() {
        return Err(PlanRefusal::too_many_planes(too_many_planes_message(
            design,
        )));
    }
    if solved.iter().any(failed) {
        let names = crate::tier_label::shown_tier_names(design)
            .into_iter()
            .zip(solved)
            .filter(|(_, tier)| failed(tier))
            .map(|(name, _)| name)
            .collect();
        return Err(PlanRefusal::Unsolved(names));
    }
    debug_assert!(usable_geometry(design, solved));
    Ok(())
}

/// One step from the sheet row of the tier at `position` in the cutting order, on the side
/// `block` of the cutting sheet's row.
fn step_from_row(
    design: &Design,
    block: Block,
    position: usize,
    tier: TierRef,
    row: &CutSheetRow,
    axis_width_mm: Option<f64>,
) -> CuttingStep {
    let (key, table_row, notes) = match tier {
        TierRef::Flat(i) => (
            id_key('t', design.tier_id_at(i), i),
            i,
            design.typed_note(i).unwrap_or_default().to_owned(),
        ),
        TierRef::Concave(i) => (
            id_key('c', design.concave_tier_ids.get(i).copied(), i),
            design.tiers.len() + i,
            String::new(),
        ),
    };
    let side = StepSide::from_block(block);
    let legacy_signature = signature_v1(design, side, row);
    let gear_teeth = design.meta.gear_teeth_abs();
    let indices = step_indices(&key, &row.indices, gear_teeth);
    let signature = signature_v2(design, side, row, &indices, axis_width_mm);
    let previous_signature = indices
        .iter()
        .any(|index| index.alternate_key.is_some())
        .then(|| {
            // Earlier v2 kept the first value of each distinct tick key, including both
            // spellings of a whole tooth. All other tokens, including the signed gear, apply.
            let previous = grouped_indices(&key, &row.indices, gear_teeth, format_index_value);
            signature_v2(design, side, row, &previous, axis_width_mm)
        });
    let is_concave = row.concave.is_some();
    let code = row.label().to_owned();
    let instruction = row.instruction_on_gear(gear_teeth);
    let name = match tier {
        TierRef::Flat(index) => crate::tier_label::shown_tier_name(design, index),
        TierRef::Concave(index) => crate::tier_label::shown_concave_name(design, index),
    };
    CuttingStep {
        number: position + 1,
        key,
        signature,
        previous_signature,
        legacy_signature,
        tier,
        table_row,
        code,
        name,
        side,
        angle_deg: row.angle_deg,
        indices,
        meet: instruction,
        mast: (!is_concave).then_some(row.mast),
        depth_mm: row.depth_mm,
        cheater_offset_deg: row.cheater_offset_deg,
        notes,
        tool_line: row
            .concave
            .as_ref()
            .map(|info| tool_line(info, axis_width_mm)),
    }
}

/// The key of a tier: `prefix` and its stable id, or its position when the design has no id
/// for it (a design edited behind the edit history's back).
fn id_key(prefix: char, id: Option<TierId>, position: usize) -> String {
    id.map_or_else(
        || format!("{prefix}p{position}"),
        |id| format!("{prefix}{}", id.value()),
    )
}

/// Group by the position rounded to two decimals, including a single unsigned zero.
/// An empty list stays distinct from an explicit zero.
fn step_indices(step_key: &str, listed: &[f64], gear_teeth: u32) -> Vec<StepIndex> {
    grouped_indices(step_key, listed, gear_teeth, |value| fixed(value, 2))
}

/// Keep the first value, sheet label and stored tick key of each group. A whole tooth
/// can have both integer and decimal keys. Only remember keys actually listed on the row.
fn grouped_indices(
    step_key: &str,
    listed: &[f64],
    gear_teeth: u32,
    group: impl Fn(f64) -> String,
) -> Vec<StepIndex> {
    let mut positions = BTreeMap::new();
    let mut indices: Vec<StepIndex> = Vec::with_capacity(listed.len());
    for &value in listed {
        let key = tick_key(step_key, value);
        let slot = *positions.entry(group(value)).or_insert(indices.len());
        if let Some(first) = indices.get_mut(slot) {
            if key != first.key {
                first.alternate_key = Some(key);
            }
        } else {
            indices.push(StepIndex {
                value,
                text: format_sheet_index_on_gear(value, gear_teeth),
                key,
                alternate_key: None,
            });
        }
    }
    indices
}

/// The stored form of a tick; never derived from the display text, so changing the display
/// keeps every stored tick.
fn tick_key(step_key: &str, value: f64) -> String {
    format!("{step_key}#{}", format_index_value(value))
}

/// Width-relative settings in the order used by the tool line and the fingerprint.
const fn tool_ratios(info: &ConcaveRowInfo) -> [f64; 4] {
    let [x, y, z] = info.displacement;
    [x, y, z, info.diameter_ratio]
}

/// Tool displacement and diameter in millimetres to two decimal places. [`fixed`] writes
/// a displacement that rounds to zero as `0.00` without a sign.
fn tool_mm(ratios: [f64; 4], axis_width_mm: f64) -> [String; 4] {
    ratios.map(|ratio| fixed(ratio * axis_width_mm, 2))
}

/// Keep the relative settings even when the stone has no measurable physical scale.
fn tool_line(info: &ConcaveRowInfo, axis_width_mm: Option<f64>) -> String {
    let [code, theta, displacement, details] = info.second_line_fields();
    let mut line = format!("{code}  ·  azimuth {theta}  ·  {displacement}  ·  {details}");
    if let Some(width_mm) = axis_width_mm {
        let [x, y, z, diameter] = tool_mm(tool_ratios(info), width_mm);
        let _ = write!(line, "  ·  ({x}, {y}, {z} mm), tool diameter {diameter} mm");
    }
    line
}
