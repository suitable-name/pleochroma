//! Resolving flat and concave tier entries into Save fields on the open design.

use super::{ConcaveEntry, TierEntry, TierSave};
use crate::{
    loading::{ConcaveTierFormFields, concave_tier_form_fields, naming::name_tokens},
    view_model::row_format::tier_form_fields,
};
use pleochroma_cut_core::{ConstraintTier, Design, design::ToolMotion};

/// Whether `tier` is known by `name` (any of its names; case and surrounding spaces do not
/// matter).
#[must_use]
pub fn tier_is_called(tier: &ConstraintTier, name: &str) -> bool {
    name_tokens(&tier.name).any(|known| known.eq_ignore_ascii_case(name.trim()))
}

/// The tier called `name` (any of its names; case and surrounding spaces do not matter).
#[must_use]
pub fn tier_position(design: &Design, name: &str) -> Option<usize> {
    design
        .tiers
        .iter()
        .position(|tier| tier_is_called(tier, name))
}

/// The concave tier called `name` (case and surrounding spaces do not matter).
#[must_use]
pub fn concave_position(design: &Design, name: &str) -> Option<usize> {
    design
        .concave_tiers
        .iter()
        .position(|tier| tier.name.trim().eq_ignore_ascii_case(name.trim()))
}

/// Loads the concave row at full precision, then applies just the requested changes.
/// The index is relative to the concave rows, excluding the flat tiers.
///
/// # Errors
///
/// Reports a missing or ambiguous row, or a name that Save would silently trim.
pub fn resolve_concave(
    design: &Design,
    name: &str,
    change: &ConcaveEntry,
) -> Result<(usize, ConcaveTierFormFields), String> {
    let name = name.trim();
    let at = concave_position(design, name)
        .ok_or_else(|| format!("There is no concave tier called '{name}' to change."))?;
    if design.concave_tiers[at + 1..]
        .iter()
        .any(|tier| tier.name.trim().eq_ignore_ascii_case(name))
    {
        return Err(format!("More than one concave tier is called '{name}'."));
    }
    let row = &design.concave_tiers[at];
    if change.name.is_none() && row.name.trim() != row.name {
        return Err(format!(
            "Remove the extra spaces around the name '{name}' first."
        ));
    }
    let mut fields = concave_tier_form_fields(row);
    if let Some(value) = &change.name {
        fields.name.clone_from(value);
    }
    if let Some(value) = &change.angle {
        fields.angle_deg.clone_from(value);
    }
    if let Some(value) = &change.indices {
        fields.indices.clone_from(value);
    }
    if let Some(tool) = change.tool {
        tool.code().clone_into(&mut fields.tool);
    }
    if let Some(value) = &change.tool_angle {
        fields.tool_angle_deg.clone_from(value);
    }
    if let Some(value) = &change.diameter_ratio {
        fields.diameter_ratio.clone_from(value);
    }
    if let Some(motion) = change.motion {
        fields.reciprocating = motion == ToolMotion::Reciprocating;
    }
    Ok((at, fields))
}

/// An index list as the Indices field shows it, for the indices a goal names.
pub(super) fn index_text(indices: &[f64]) -> String {
    indices
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

/// The values the Tier form's Save action receives for `entry` in `design`.
///
/// An edit starts from the row's fields as the Tier form shows them (`tier_form_fields`), a
/// driven tier's relation included, and replaces the fields the entry names.
///
/// # Errors
///
/// A sentence for the learner: the row to edit does not exist, or a new tier has no angle.
pub fn resolve_tier(design: &Design, entry: &TierEntry) -> Result<TierSave, String> {
    let Some(wanted) = entry.edit.as_deref() else {
        let angle = entry
            .angle
            .clone()
            .ok_or_else(|| "A new tier needs an angle.".to_owned())?;
        let (constraint_kind, constraint_text) = entry.meets.clone().unwrap_or((0, String::new()));
        return Ok(TierSave {
            index: -1,
            angle,
            constraint_kind,
            constraint_text,
            name: entry.name.clone().unwrap_or_default(),
            indices: entry.indices.clone().unwrap_or_default(),
        });
    };
    let position = tier_position(design, wanted)
        .ok_or_else(|| format!("There is no tier called '{}' to change.", wanted.trim()))?;
    let form = tier_form_fields(design, position)
        .ok_or_else(|| "The design has too many tiers.".to_owned())?;
    let (constraint_kind, constraint_text) = entry
        .meets
        .clone()
        .unwrap_or((form.constraint_kind, form.constraint_text));
    Ok(TierSave {
        index: form.index,
        angle: entry.angle.clone().unwrap_or(form.angle),
        constraint_kind,
        constraint_text,
        name: entry.name.clone().unwrap_or(form.name),
        indices: entry.indices.clone().unwrap_or(form.indices),
    })
}
