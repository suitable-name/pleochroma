//! Parses the tier-edit form's text/enum fields into a
//! [`pleochroma_cut_core::ConstraintTier`] and a [`TierTarget`].
//!
//! It also reads the shorthand index notations: colon-separated arithmetic sequences and
//! the orbit "xN" fold-count suffix.

mod indices;
mod sequence;

pub use indices::{MAX_INDEX_LIST_LEN, parse_index_list};

use super::{
    FormError, FormField,
    naming::name_tokens,
    number_expr::{NameValues, NumberExprError, eval_number},
};
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::{ConstraintTier, TierTarget, orbit::INDEX_TOLERANCE};

/// Parses just the angle text an inline tier-list cell commits (`inline_set_angle`).
///
/// It applies the same validation as the angle field of [`parse_tier_form`], without the
/// other fields a whole form would need.
///
/// # Errors
///
/// A message when `angle` is not a finite number, or its magnitude exceeds 90
/// degrees. The text may be arithmetic over constants (`41 + 0.5`); see
/// [`eval_number`].
pub fn parse_angle_only(angle: &str) -> Result<f64, FormError> {
    parse_angle_only_with_names(angle, None)
}

/// [`parse_angle_only`], with tier angle magnitudes supplied by `names` for a single
/// name (`P1`, `[Main Cut]`) or an expression (`P1 - 2`).
///
/// # Errors
///
/// As [`parse_angle_only`]. Lookup failures retain the reason returned by `names`,
/// including whether a name is missing or shared by multiple tiers.
pub fn parse_angle_only_with_names(
    angle: &str,
    names: Option<NameValues<'_>>,
) -> Result<f64, FormError> {
    let angle_deg = eval_number(angle, names)
        .map_err(|error| FormField::Angle.error(error.message("Angle", angle)))?;
    if !angle_deg.is_finite() {
        return Err(FormField::Angle.error("Angle must be a finite number."));
    }
    reject_angle_over_90(angle_deg)?;
    Ok(angle_deg)
}

/// Refuses a magnitude beyond 90 degrees.
///
/// No crown or pavilion facet is steeper than a right angle, since angles are measured from
/// the girdle plane. Checking here refuses a mistyped digit (`410` for `41.0`) at entry.
fn reject_angle_over_90(angle_deg: f64) -> Result<(), FormError> {
    if angle_deg.abs() > 90.0 {
        // The message reads the magnitude (`-91` and `91` both read `91.00`): the side of the
        // girdle is the block's, not a sign.
        return Err(FormField::Angle.error(format!(
            "Angle {:.2}\u{b0} exceeds 90\u{b0} -- angles are measured from the girdle \
             plane, so no crown or pavilion facet can be steeper than that.",
            angle_deg.abs()
        )));
    }
    Ok(())
}

/// [`parse_tier_form`]'s bundled input.
///
/// The form's text and enum fields (`angle`, `constraint_kind`, `constraint_text`, `name`,
/// `indices`), the design's `gear_teeth_abs` that `indices` is checked against, the carried
/// `imported_meet` and `original_notes` an existing row keeps across a save, and the other
/// tiers' names. A struct keeps [`parse_tier_form`] under clippy's argument limit.
pub struct TierFormFields<'a> {
    /// Signed degrees from the girdle plane, negative on the pavilion and positive
    /// on the crown. Exactly zero (either sign) is horizontal.
    pub angle: &'a str,
    /// Meets choice, including the target kinds described by [`parse_tier_form`].
    pub constraint_kind: i32,
    /// The constraint text field, meaning depending on `constraint_kind`.
    pub constraint_text: &'a str,
    /// Slash-delimited names. Each token is trimmed and empty tokens are dropped.
    pub name: &'a str,
    /// Typed positions and shorthands, at most [`MAX_INDEX_LIST_LEN`] positions in total.
    pub indices: &'a str,
    /// The design's own index-wheel tooth count, used to validate `indices`.
    pub gear_teeth_abs: u32,
    /// The tier's current `imported_meet`, threaded straight through unchanged.
    pub imported_meet: Option<MeetConstraint>,
    /// The tier's current `original_notes`, threaded straight through unchanged.
    pub original_notes: Option<String>,
    /// Names that can conflict with this tier, excluding the row being saved.
    /// Supply flat names as stored or as individual aliases. Concave labels are literal,
    /// so only include those without a slash. A label containing a slash cannot match
    /// an individual flat alias. The form trims tokens and compares case-insensitively.
    /// `MeetNameResolver::name_match` binds a `MeetNamed` reference to the FIRST tier bearing
    /// a name, so an undetected clash silently redirects another tier's constraint.
    ///
    /// This checks only the tier being saved. Other tiers that name a RENAMED tier are
    /// rewritten by `crate::tier_save::tier_save_edit`, and
    /// `crate::tier_save::unnaming_blocked_message` refuses to leave a met tier unnamed.
    pub other_tier_names: Vec<String>,
}

/// Parses the tier-edit form's five text/enum fields into a [`ConstraintTier`].
///
/// A [`FormError`] identifies the control and explains the issue. The form has
/// no mast field. [`pleochroma_cut_core::Design::solve`] computes the mast.
///
/// `constraint_kind` encodes the Meets choice, the inverse of `constraint_kind_and_text` in
/// the view model:
/// - `0` -- [`MeetConstraint::MeetExisting`] (`constraint_text` ignored).
/// - `1` -- [`MeetConstraint::MeetNamed`], `constraint_text` a comma-separated name list.
/// - `2` -- [`MeetConstraint::ScaleReference`], a positive finite scale on either side.
///   Zero is also allowed on an exactly horizontal tier.
/// - `3`/`4`/`5`/`6` -- an authored `TierTarget` (depth, girdle thickness, table width, center
///   point; see [`parse_tier_target`]; `6` ignores `constraint_text`). The returned constraint is a `ScaleReference(0.0)` placeholder:
///   `Design::resolved_meet_tier_inputs` overwrites it with the resolved mast before
///   solving, and this function has no `Design` to resolve it against. The caller calls
///   [`parse_tier_target`] with the same fields to get the `TierTarget`.
/// - anything else -- rejected as an `Err`, never coerced to a default kind.
///
/// Indices split on comma, space or semicolon, as
/// `pleochroma_vault::local::reconstruct_asc_schedule_checked` splits the same field, so a value
/// copied from its indices column round-trips. [`parse_index_list`] accepts decimal
/// sequences and orbit shorthands within the same [`MAX_INDEX_LIST_LEN`] total as
/// ordinary entries. The shorthand `12 x8` gives eight evenly spaced positions starting
/// at 12. The ORBIT column's `orbit x8` counts members of a complete orbit. A mirrored
/// orbit can have eight members with unequal gaps.
/// Each position must be finite and within `0.0..=gear_teeth_abs`.
/// Repeats include positions within the orbit tolerance around the ring. A closing
/// tooth counts as zero for this check and is kept as typed.
///
/// Fractional positions occur in imported schedules. Call
/// [`non_integral_index_warning`] to flag them after a successful parse.
///
/// The name field is stored as trimmed, nonempty tokens joined by a single slash. Interior
/// spaces are preserved, and a field without any name tokens is stored as an empty string.
///
/// `imported_meet` is passed through to the built [`ConstraintTier`] unchanged, so editing
/// another field does not discard the file's stated meet instruction. The caller passes the
/// current tier's value for an existing row and `None` for a new tier. Adopting
/// the imported meet is a separate edit.
///
/// # Errors
///
/// A message naming the offending field: an angle that is not a finite number or
/// exceeds 90 degrees, a name another tier already holds, an invalid index list
/// (see [`parse_index_list`]), an empty "meet named" list, a scale reference that
/// is nonfinite, negative or zero on a slope, or an unknown constraint kind.
pub fn parse_tier_form(form: TierFormFields<'_>) -> Result<ConstraintTier, FormError> {
    parse_fields(form, false)
}

fn parse_fields(
    form: TierFormFields<'_>,
    angle_is_placeholder: bool,
) -> Result<ConstraintTier, FormError> {
    let TierFormFields {
        angle,
        constraint_kind,
        constraint_text,
        name,
        indices,
        gear_teeth_abs,
        imported_meet,
        original_notes,
        other_tier_names,
    } = form;
    let angle_deg = parse_angle_only(angle)?;

    let tokens: Vec<_> = name_tokens(name).collect();
    for &token in &tokens {
        if let Some(existing) = other_tier_names
            .iter()
            .flat_map(|other| name_tokens(other))
            .find(|other| other.eq_ignore_ascii_case(token))
        {
            return Err(FormField::Name.error(format!(
                "Another tier is already named '{existing}' -- facet names must be unique so \
                 meet constraints resolve to the right tier."
            )));
        }
    }

    let parsed_indices = parse_index_list(indices, gear_teeth_abs)
        .map_err(|message| FormField::Indices.error(message))?;

    let constraint = match constraint_kind {
        0 => MeetConstraint::MeetExisting,
        1 => {
            let names: Vec<String> = constraint_text
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect();
            if names.is_empty() {
                return Err(
                    FormField::Constraint.error("\"Meet named\" needs at least one facet name.")
                );
            }
            MeetConstraint::MeetNamed(names)
        }
        2 => {
            let value = eval_number(constraint_text, None).map_err(|error| {
                FormField::Constraint.error(error.message("Scale reference", constraint_text))
            })?;
            if !value.is_finite() {
                return Err(FormField::Constraint.error("Scale reference must be a finite number."));
            }
            if value < 0.0 || (value == 0.0 && (angle_is_placeholder || angle_deg != 0.0)) {
                return Err(
                    FormField::Constraint.error("Scale reference must be a positive number.")
                );
            }
            MeetConstraint::ScaleReference(value)
        }
        // 3-6: an authored `TierTarget` ("cut to depth"/"girdle thickness"/
        // "table width"/"center point") -- see `parse_tier_form` and
        // `parse_tier_target` below. The tier's own `constraint` is a
        // `ScaleReference` placeholder that `Design::resolved_meet_tier_inputs`
        // always overwrites before solving; the real millimetre value is
        // validated and returned separately, by `parse_tier_target`, since this
        // function only ever returns a `ConstraintTier`.
        // 6 (center point) takes no number and is placed the same way.
        3..=6 => MeetConstraint::ScaleReference(0.0),
        other => {
            return Err(FormField::Constraint.error(format!("Unknown constraint kind {other}.")));
        }
    };

    Ok(ConstraintTier {
        angle_deg,
        name: tokens.join("/"),
        indices: parsed_indices,
        constraint,
        imported_meet,
        original_notes,
        detached: Vec::new(),
    })
}

/// [`parse_tier_form`] for a form whose angle field may hold a relation.
///
/// Text starting with `=` (`=C1-4`, `= (P1 + P3) / 2`) drives the tier's angle from other
/// tiers instead of fixing it.
///
/// Returns the tier and the relation text exactly as typed after the `=` (trimmed;
/// the caller turns it into a relation with `EditorSession::set_tier_relation`, which
/// reads the tier names against the design). The tier carries `placeholder_angle_deg`
/// -- the tier's current angle when editing, any valid angle for a new tier -- because
/// the relation, not this form, decides the real angle once it is applied. An angle
/// field that does not start with `=` behaves exactly as [`parse_tier_form`] and
/// returns no relation text. An explicit scale for a relation must be positive.
/// A zero placeholder cannot establish that the tier will be horizontal.
///
/// # Errors
///
/// As [`parse_tier_form`]; an angle field that is only `=` is an "Angle ..." error.
pub fn parse_tier_form_with_relation(
    form: TierFormFields<'_>,
    placeholder_angle_deg: f64,
) -> Result<(ConstraintTier, Option<String>), FormError> {
    let Some(relation) = form.angle.trim().strip_prefix('=') else {
        return parse_tier_form(form).map(|tier| (tier, None));
    };
    let relation = relation.trim().to_owned();
    if relation.is_empty() {
        return Err(FormField::Angle
            .error("Angle relation is empty -- type a calculation after '=', for example =C1-4."));
    }
    let placeholder = placeholder_angle_deg.to_string();
    let tier = parse_fields(
        TierFormFields {
            angle: &placeholder,
            ..form
        },
        true,
    )?;
    Ok((tier, Some(relation)))
}

/// Parses the tier form's Meets segment bar into a [`TierTarget`] when `constraint_kind` names
/// one of the four target kinds.
///
/// `3` [`TierTarget::DepthMm`], `4` [`TierTarget::GirdleThicknessMm`], `5`
/// [`TierTarget::TableWidthMm`], `6` [`TierTarget::CenterPoint`] -- the counterpart to
/// [`parse_tier_form`]'s own `0`/`1`/`2` handling for a plain [`MeetConstraint`].
///
/// `constraint_text` is the SAME single numeric field
/// [`parse_tier_form`] reads for kind `2` (`ScaleReference`); here it is
/// a millimetre figure, or, for kinds `4` and `5`, a share of the girdle width
/// when it ends with `%` (`2%` gives [`TierTarget::GirdleThicknessRatio`] with the ratio `0.02`;
/// spaces before the `%` are fine). Kind `6` ignores the text, and kind `3` with a
/// `%` is an error.
///
/// Returns `Ok(None)` for a plain meet or scale reference. Unknown kinds also
/// return `Ok(None)` here and are rejected by [`parse_tier_form`].
///
/// # Errors
///
/// Invalid, nonfinite or nonpositive targets mark [`FormField::Constraint`].
/// The message names the target as Depth, Girdle thickness or Table width.
pub fn parse_tier_target(
    constraint_kind: i32,
    constraint_text: &str,
) -> Result<Option<TierTarget>, FormError> {
    // (label, millimeter builder, share builder); a depth has no share.
    type Builder = fn(f64) -> TierTarget;
    let (label, millimeters, share): (&str, Builder, Option<Builder>) = match constraint_kind {
        3 => ("Depth", TierTarget::DepthMm as Builder, None),
        4 => (
            "Girdle thickness",
            TierTarget::GirdleThicknessMm as Builder,
            Some(TierTarget::GirdleThicknessRatio as Builder),
        ),
        5 => (
            "Table width",
            TierTarget::TableWidthMm as Builder,
            Some(TierTarget::TableWidthRatio as Builder),
        ),
        6 => return Ok(Some(TierTarget::CenterPoint)),
        _ => return Ok(None),
    };
    let text = constraint_text.trim();
    let (number_text, is_share) = text
        .strip_suffix('%')
        .map_or((text, false), |rest| (rest.trim_end(), true));
    if is_share && share.is_none() {
        return Err(FormField::Constraint.error(format!(
            "{label} is typed in millimeters, not in percent: remove the %."
        )));
    }
    let value = eval_number(number_text, None).map_err(|mut error| {
        let quoted = if let NumberExprError::CommaDecimal { corrected } = &mut error {
            // A correction without the original % would turn a share into millimeters.
            corrected.push_str(&text[number_text.len()..]);
            text
        } else {
            number_text
        };
        FormField::Constraint.error(error.message(label, quoted))
    })? / if is_share { 100.0 } else { 1.0 };
    if !value.is_finite() {
        return Err(FormField::Constraint.error(format!("{label} must be a finite number.")));
    }
    if value <= 0.0 {
        return Err(FormField::Constraint.error(format!("{label} must be a positive number.")));
    }
    Ok(Some(match share {
        Some(build) if is_share => build(value),
        _ => millimeters(value),
    }))
}

/// Control key for the remaining plain-text edit errors, or an empty key.
///
/// Use [`FormError::field`] for parser errors. This helper handles name clashes
/// reported by the save operation and missing meet names reported by an edit.
#[must_use]
pub fn tier_form_error_field(message: &str) -> &'static str {
    if message.starts_with("Another tier is already named") {
        FormField::Name.as_str()
    } else if message.starts_with("No facet named") {
        FormField::Constraint.as_str()
    } else {
        FormField::General.as_str()
    }
}

/// The warning shown for a non-integral index-wheel position, which is accepted anyway.
///
/// [`parse_tier_form`] deliberately ACCEPTS such a position, since real `.asc` files carry
/// some and a hand-typed fraction is sometimes exactly what was meant. Without this warning a
/// stray extra digit ("12.5" for "12") would only surface later as an obscure solver oddity.
/// A caller shows it after a successful parse, so a save is only flagged, never blocked.
/// A position within the orbit tolerance of a whole tooth gets no warning.
/// [`parse_index_list`] uses the same inclusive tolerance to detect repeats.
#[must_use]
pub fn non_integral_index_warning(indices: &[f64]) -> Option<String> {
    let mut fractional: Vec<String> = indices
        .iter()
        .filter(|v| (**v - v.round()).abs() > INDEX_TOLERANCE)
        .map(|v| format!("{v:.3}"))
        .collect();
    fractional.dedup();
    if fractional.is_empty() {
        return None;
    }
    Some(format!(
        "Note: non-integral index position(s) {} -- check this was intentional.",
        fractional.join(", ")
    ))
}

#[cfg(test)]
mod arithmetic_tests;
#[cfg(test)]
mod index_limit_tests;
#[cfg(test)]
mod target_tests;
#[cfg(test)]
mod tests;
