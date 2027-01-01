//! The Retarget dialog's toolkit-free half.
//!
//! Resolving its TARGET material from the dialog's combo/RI fields, the table of a plan
//! ([`plan_view`]), the verdict block ([`CheckView`]) and the per-row display text and risk.
//!
//! Retarget needs an explicit species or a typed index. A blank choice returns
//! [`MaterialProblem::MissingTarget`] even when the source has a catalog match.

use super::{
    PlanRow, RetargetPlan,
    check::RetargetCheck,
    plan::tier_display_names,
    validity::{RetargetStrategy, ValidityStatus},
};
use crate::{
    material::{
        MATERIAL_CUSTOM_RI_LABEL, design_material_index_from_name, design_material_name_from_index,
        design_material_options,
        parse_design_material_form, same_material,
    },
    material_lookup::{
        EditorMaterialLookup, MaterialProblem, StoneMaterial, explicit_name, resolve_stone_material,
    },
};
use pleochroma::{geometry::meet_solver::Block, optics::materials::GemMaterial};
use pleochroma_cut_core::{Design, MaterialSelection, Risk, optics_hints::AngleGuard};

/// The risk label of a row whose tier is listed but not changed (the table, the culet).
pub const NOT_CHANGED_LABEL: &str = "Not changed";

/// The line added to an invalid Shift verdict: the way out.
pub const OPTIMIZE_HINT: &str = "Shift alone is not valid here. Use Optimize: it also adjusts the crown and pavilion angles within a range you choose.";

/// The text in a cell that has no value for its row (a flat tier's margin, a row with no
/// risk). A dash, not a symbol glyph: the UI font draws it.
pub const NO_VALUE: &str = "\u{2014}";

/// What the Risk column says about a row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowRisk {
    /// The retarget lists the tier and leaves it alone (the table, the culet).
    NotChanged,
    /// There is nothing to measure the margin against.
    NoMeasure,
    /// The margin's rating.
    Rated(Risk),
}

impl RowRisk {
    /// The word in the column.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::NotChanged => NOT_CHANGED_LABEL,
            Self::NoMeasure => NO_VALUE,
            Self::Rated(Risk::Safe) => "Safe",
            Self::Rated(Risk::Marginal) => "Marginal",
            Self::Rated(Risk::Windows) => "Windows",
        }
    }
}

/// Display view of one [`PlanRow`].
#[derive(Debug, Clone)]
pub struct RetargetRowView {
    /// The tier's position in `design.tiers`.
    pub tier_index: usize,
    /// `"Crown"`/`"Pavilion"`/`"Girdle"`.
    pub block: &'static str,
    /// The tier's name. [`RetargetView::with_tier_names`] swaps an empty or old-style name
    /// (`1`, `A`) for the tier's standard code, like the tier table's NAME column.
    pub name: String,
    /// The current angle as a magnitude, two decimals and a degree sign: a person reads
    /// positive angles and the block column names the side.
    pub old_angle: String,
    /// The proposed angle as a magnitude, two decimals and a degree sign (plus `(held)`
    /// when the angle guard stopped the shift at a limit).
    pub new_angle: String,
    /// The signed margin over the target's critical angle, or [`NO_VALUE`]. A margin is a
    /// difference, not an angle, so it keeps its sign.
    pub margin: String,
    /// What the Risk column says about the row.
    pub risk: RowRisk,
    /// `false` for a tier the retarget lists but does not change.
    pub changed: bool,
}

impl RetargetRowView {
    /// The tier's number as a person reads it ("Tier #1"). A retarget lists flat tiers only.
    #[must_use]
    pub fn place_text(&self) -> String {
        crate::snapshot::tier_place(self.tier_index, false)
    }
}

/// What the dialog's table shows: the rows and notes of a plan, or `solve_error`.
#[derive(Debug, Clone, Default)]
pub struct RetargetView {
    /// The plan's rows, empty on any error.
    pub rows: Vec<RetargetRowView>,
    /// The plan's notes, empty on any error.
    pub notes: Vec<String>,
    /// Why there is no plan to show.
    pub solve_error: String,
}

impl RetargetView {
    /// This view with every row's name replaced by what the tier table shows for that tier
    /// of `design`: the tier's own name, or its standard code when the name is empty or
    /// old-style (`1`, `A`). A row whose tier is not in `design` keeps its name.
    #[must_use]
    pub fn with_tier_names(mut self, design: &Design) -> Self {
        let names = tier_display_names(design);
        for row in &mut self.rows {
            if let Some(name) = names.get(row.tier_index) {
                row.name.clone_from(name);
            }
        }
        self
    }
}

/// The text of an angle in a retarget row: the magnitude with two decimals and a degree
/// sign. The block column names the side, so no sign is shown.
fn angle_text(angle_deg: f64) -> String {
    format!("{:.2}\u{b0}", angle_deg.abs())
}

/// The display view of one plan row.
///
/// - A tier the retarget does not move (`moves == false`: a flat tier, or one at 89.5 degrees
///   or steeper) reads [`NOT_CHANGED_LABEL`] with no margin.
/// - A row the angle guard held shows `(held)` after the new angle.
/// - A crown margin is the crown-window estimate, so it carries ` est.`.
/// - A row with no margin to show (a crown row of a design with no pavilion) reads
///   [`NO_VALUE`] for both the margin and the risk.
/// - A row that follows a relation shows its own margin and risk, with the relation text in
///   parentheses after the margin (`+2.00° (= P1 - 3)`), and the angle the relation gives.
#[must_use]
pub fn plan_row_view(row: &PlanRow) -> RetargetRowView {
    let block = match row.block {
        Block::Crown => "Crown",
        Block::Pavilion => "Pavilion",
        Block::Girdle => "Girdle",
    };
    let held = if row.guard == AngleGuard::Within {
        ""
    } else {
        " (held)"
    };
    let new_angle = format!("{}{held}", angle_text(row.new_angle));
    let old_angle = angle_text(row.old_angle);
    if let Some(relation) = &row.follows {
        let (margin, risk) = match (row.margin_deg, row.risk) {
            (Some(margin), Some(risk)) => (
                format!("{margin:+.2}° (= {relation})"),
                RowRisk::Rated(risk),
            ),
            _ => (NO_VALUE.to_string(), RowRisk::NoMeasure),
        };
        return RetargetRowView {
            tier_index: row.tier_index,
            block,
            name: row.name.clone(),
            old_angle,
            new_angle,
            margin,
            risk,
            changed: (row.new_angle - row.old_angle).abs() > 1e-9,
        };
    }
    if !row.moves {
        return RetargetRowView {
            tier_index: row.tier_index,
            block,
            name: row.name.clone(),
            old_angle,
            new_angle,
            margin: NO_VALUE.to_string(),
            risk: RowRisk::NotChanged,
            changed: false,
        };
    }
    let (margin, risk) = match (row.margin_deg, row.risk) {
        (Some(margin), Some(risk)) => {
            let suffix = if row.margin_is_estimate { " est." } else { "" };
            (
                format!("{margin:+.2}\u{b0}{suffix}"),
                RowRisk::Rated(risk),
            )
        }
        _ => (NO_VALUE.to_string(), RowRisk::NoMeasure),
    };
    RetargetRowView {
        tier_index: row.tier_index,
        block,
        name: row.name.clone(),
        old_angle,
        new_angle,
        margin,
        risk,
        changed: true,
    }
}

/// The rows and notes of a plan, as a [`RetargetView`] (no errors).
#[must_use]
pub fn plan_view(plan: &RetargetPlan) -> RetargetView {
    RetargetView {
        rows: plan.rows.iter().map(plan_row_view).collect(),
        notes: plan.notes.clone(),
        solve_error: String::new(),
    }
}

/// Where a retarget check stands, as the dialog needs to know it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CheckState {
    /// No check is relevant (Optimize mode, an error, nothing to apply).
    #[default]
    None,
    /// A check is running; Apply is disabled until it reports.
    Checking,
    /// The retargeted stone passed.
    Valid,
    /// The retargeted stone failed; Apply is disabled.
    Invalid,
    /// The current design could not be compared, so there is no candidate stone; Apply is
    /// disabled.
    Unchecked,
}

impl CheckState {
    /// The number `ui/models/retarget.slint` uses for this state
    /// (`0` none, `1` checking, `2` valid, `3` invalid, `4` unchecked).
    #[must_use]
    pub const fn code(self) -> i32 {
        match self {
            Self::None => 0,
            Self::Checking => 1,
            Self::Valid => 2,
            Self::Invalid => 3,
            Self::Unchecked => 4,
        }
    }

    /// `true` when the dialog's Apply button may be enabled.
    #[must_use]
    pub const fn allows_apply(self) -> bool {
        matches!(self, Self::Valid)
    }
}

/// The text of the dialog's validity block and metrics table.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CheckView {
    /// Which state the block is in.
    pub state: CheckState,
    /// The one-line verdict (`Checking...` while a check runs).
    pub headline: String,
    /// Further reasons and warnings, one line each.
    pub details: Vec<String>,
    /// The checked outcome ([`RetargetStrategy::label`]).
    pub strategy: String,
    /// The nine metrics cells, row-major (windowing, brilliance, extinction; current,
    /// current in target, retargeted in target). Empty when there is nothing to show.
    pub metrics: Vec<String>,
}

impl CheckView {
    /// The view while a check is running.
    #[must_use]
    pub fn checking() -> Self {
        Self {
            state: CheckState::Checking,
            headline: "Checking...".to_string(),
            ..Self::default()
        }
    }

    /// This view with [`OPTIMIZE_HINT`] added when the retarget is not valid (the way out
    /// for Shift mode). Any other state is returned unchanged.
    #[must_use]
    pub fn with_optimize_hint(mut self) -> Self {
        if self.state == CheckState::Invalid {
            self.details.push(OPTIMIZE_HINT.to_string());
        }
        self
    }

    /// The view for a finished check.
    #[must_use]
    pub fn from_check(check: &RetargetCheck) -> Self {
        if check.validity.status == ValidityStatus::Valid && check.candidate.is_none() {
            return Self {
                state: CheckState::Unchecked,
                headline: "The check returned no candidate.".to_string(),
                strategy: RetargetStrategy::Failed.label().to_string(),
                ..Self::default()
            };
        }
        let state = match check.validity.status {
            ValidityStatus::Valid => CheckState::Valid,
            ValidityStatus::Invalid => CheckState::Invalid,
            ValidityStatus::Unchecked => CheckState::Unchecked,
        };
        let metrics = if check.metrics.any() {
            check.metrics.cells()
        } else {
            Vec::new()
        };
        let strategy = if state.allows_apply() {
            check.validity.strategy
        } else {
            RetargetStrategy::Failed
        };
        Self {
            state,
            headline: check.validity.headline(),
            details: check.validity.detail_lines(),
            strategy: strategy.label().to_string(),
            metrics,
        }
    }
}

/// The options actually shown when the user selected the target. An index
/// alone could name a different material after a catalog change.
#[derive(Clone, Copy, Debug)]
pub struct TargetForm<'a> {
    /// The displayed [`design_material_options`], before any catalog refresh.
    pub options: &'a [String],
    /// The chosen entry in [`Self::options`].
    pub combo_index: i32,
    /// An optional index expression, exactly as entered.
    pub ri_override_text: &'a str,
}

const STALE_CHOICE: &str = "The material list has changed. Pick a target material again.";

/// Validate the target before Apply or comparison, using the same checks as preview.
///
/// # Errors
///
/// Returns the same diagnostic as [`resolve_target`].
pub fn resolve_target_selection(
    design: &Design,
    custom: &[GemMaterial],
    form: TargetForm<'_>,
) -> Result<MaterialSelection, String> {
    resolve_target(design, custom, form).map(|(selection, _)| selection)
}

/// Return the exact selection to store on Apply and the reusable material to rate.
///
/// Only a selection of the same material can keep the design's color and specific
/// gravity. The settings panel has its own field for specific gravity.
///
/// # Errors
///
/// Preserves form errors verbatim. Reports a stale, missing or unusable target
/// before making a plan.
pub fn resolve_target(
    design: &Design,
    custom: &[GemMaterial],
    form: TargetForm<'_>,
) -> Result<(MaterialSelection, StoneMaterial), String> {
    let mut selection = parse_design_material_form(
        form.combo_index,
        form.ri_override_text,
        form.options,
        &design.material,
    )?;
    let index = usize::try_from(form.combo_index).map_err(|_| STALE_CHOICE.to_owned())?;
    let shown = form
        .options
        .get(index)
        .ok_or_else(|| STALE_CHOICE.to_owned())?;
    if design_material_options(custom).get(index) != Some(shown) {
        return Err(STALE_CHOICE.to_owned());
    }
    selection.specific_gravity_override = design
        .material
        .specific_gravity_override
        .filter(|_| same_material(selection.name.as_deref(), design.material.name.as_deref()));
    let target = resolved_material_from_selection_for_design(&selection, custom, design)
        .map_err(|error| error.sentence())?;
    Ok((selection, target))
}

/// Resolve a Retarget choice. An explicit name or typed index is required even
/// when the original schedule index would identify a built-in material.
///
/// # Errors
///
/// Returns the exact [`MaterialProblem`] from the editor catalog.
pub fn resolved_material_from_selection(
    selection: &MaterialSelection,
    custom: &[GemMaterial],
    legacy_ri: f64,
) -> Result<StoneMaterial, MaterialProblem> {
    if explicit_name(selection).is_none() && selection.refractive_index_override.is_none() {
        return Err(MaterialProblem::MissingTarget);
    }
    resolve_stone_material(selection, legacy_ri, &EditorMaterialLookup::new(custom))
}

/// Resolve an explicit target for a design. Each [`StoneMaterial::rated`]
/// call takes the width, crystal axes and planes of the geometry under review.
///
/// # Errors
///
/// Reports the same failures as [`resolved_material_from_selection`].
pub fn resolved_material_from_selection_for_design(
    selection: &MaterialSelection,
    custom: &[GemMaterial],
    design: &Design,
) -> Result<StoneMaterial, MaterialProblem> {
    resolved_material_from_selection(selection, custom, design.meta.refractive_index)
}

pub(crate) fn missing_material(name: &str) -> String {
    format!("Material '{name}' is not in the library. Pick another material for this design.")
}

/// The target label reflects the selection even when the schedule suggests a species.
#[must_use]
pub fn target_display_name(selection: &MaterialSelection) -> String {
    explicit_name(selection).map_or_else(
        || {
            if selection.refractive_index_override.is_some() {
                "Custom RI".to_owned()
            } else {
                "(none)".to_owned()
            }
        },
        str::to_owned,
    )
}

/// The target fields and any refusal to show when the dialog opens.
pub struct InitialTarget {
    pub combo_index: i32,
    pub ri_text: String,
    pub error: Option<String>,
}

/// Seed the picker from the stored selection. A deleted name must never leave
/// its index override behind as a standalone typed target on the next rebuild.
#[must_use]
pub fn initial_target(material: &MaterialSelection, options: &[String]) -> InitialTarget {
    match initial_target_index(material, options) {
        Ok(combo_index) => InitialTarget {
            combo_index,
            ri_text: material
                .refractive_index_override
                .map_or_else(String::new, |index| index.to_string()),
            error: (combo_index == 0).then(|| MaterialProblem::MissingTarget.sentence()),
        },
        Err(message) => InitialTarget {
            combo_index: 0,
            ri_text: String::new(),
            error: Some(message),
        },
    }
}

/// Select the design's name, the final custom index entry for a typed index,
/// or the first entry for a truly unspecified selection.
///
/// # Errors
///
/// Reports a missing name or a missing entry for an unnamed selection.
pub fn initial_target_index(
    material: &MaterialSelection,
    options: &[String],
) -> Result<i32, String> {
    if let Some(name) = explicit_name(material) {
        let index = design_material_index_from_name(Some(name), options);
        return design_material_name_from_index(index, options)
            .filter(|found| found.eq_ignore_ascii_case(name))
            .map(|_| index)
            .ok_or_else(|| missing_material(name));
    }
    if material.refractive_index_override.is_some() {
        return options
            .last()
            .filter(|entry| entry.as_str() == MATERIAL_CUSTOM_RI_LABEL)
            .and_then(|_| i32::try_from(options.len() - 1).ok())
            .ok_or_else(|| STALE_CHOICE.to_owned());
    }
    options
        .first()
        .filter(|entry| entry.as_str() == "(none)")
        .map(|_| 0)
        .ok_or_else(|| STALE_CHOICE.to_owned())
}
