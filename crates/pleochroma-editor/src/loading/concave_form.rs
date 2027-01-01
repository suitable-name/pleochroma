//! The concave tier form: its string fields, parsing them into a [`ConcaveTier`] and
//! reading a tier back into fields.
//!
//! A concave tier is authored as two lines (a facet line and a tool line), so its form
//! carries both: name, angle, indices and instructions for the facet, then tool code,
//! θ, X/Y/Z, D/W, tool angle and motion. A [`FormError`] identifies the control.
//! A field message names the field as the form shows it. An error about the
//! whole tier has [`FormField::General`] and names none.

use super::{
    FormError, FormField,
    number_expr::{NumberExprError, comma_message, echo, eval_number},
    parse_index_list,
};
use pleochroma_cut_core::design::{
    ConcaveTier, ConcaveTierError, ConcaveTool, ToolMotion,
    concave::{MAX_DIAMETER_RATIO, MAX_DISPLACEMENT_RATIO},
};

/// A concave tier form's fields, as typed.
///
/// `x`, `y`, `z` and `tool_azimuth_deg` may be left blank to mean `0` (the tool centred
/// on the facet); `angle_deg` and `diameter_ratio` must be given. `tool_angle_deg` is
/// required for a cone or disc and ignored for any other tool. [`Self::reciprocating`]
/// picks the motion: stroked back and forth, or plunged.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConcaveTierFormFields {
    /// Facet name, free text.
    pub name: String,
    /// φ, signed degrees from the girdle plane. Pavilion angles are negative.
    pub angle_deg: String,
    /// Index-wheel positions, in the flat form's own shorthand ([`parse_index_list`]).
    pub indices: String,
    /// Free-text cutting instructions, kept verbatim.
    pub instructions: String,
    /// Tool code (`CYL`, `CON`, `CIR`, `DSC`, `SPH`), case-insensitive.
    pub tool: String,
    /// θ, degrees.
    pub tool_azimuth_deg: String,
    /// X displacement, as a ratio of the girdle width.
    pub x: String,
    /// Y displacement.
    pub y: String,
    /// Z displacement.
    pub z: String,
    /// D/W: tool diameter over girdle width.
    pub diameter_ratio: String,
    /// Included angle of a cone or disc, degrees.
    pub tool_angle_deg: String,
    /// Whether the tool is stroked (`true`) or plunged (`false`).
    pub reciprocating: bool,
}

/// A refusal whose subject is the field's name.
fn about(field: FormField, rest: impl std::fmt::Display) -> FormError {
    field.error(format!("{} {rest}", field.concave_label()))
}

/// A refusal that stands behind the field's name.
fn noted(field: FormField, message: impl std::fmt::Display) -> FormError {
    field.error(format!("{}: {message}", field.concave_label()))
}

fn not_finite(field: FormField) -> FormError {
    about(field, "must be a finite number.")
}

/// A blank field takes its default when one is given.
fn parse_number(field: FormField, text: &str, default: Option<f64>) -> Result<f64, FormError> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return default.ok_or_else(|| about(field, "is required."));
    }
    match eval_number(trimmed, None) {
        Ok(value) if value.is_finite() => Ok(value),
        Ok(_) => Err(not_finite(field)),
        Err(NumberExprError::NotANumber) => Err(noted(
            field,
            format_args!("'{}' is not a number.", echo(trimmed)),
        )),
        Err(NumberExprError::CommaDecimal { corrected }) => {
            Err(noted(field, comma_message(&echo(trimmed), &corrected)))
        }
        Err(NumberExprError::Invalid(reason)) => Err(noted(
            field,
            format_args!("'{}' cannot be calculated: {reason}.", echo(trimmed)),
        )),
    }
}

const AXES: [FormField; 3] = [FormField::X, FormField::Y, FormField::Z];

fn displacement_error(field: FormField) -> FormError {
    about(
        field,
        format_args!("must be at most {MAX_DISPLACEMENT_RATIO} in either direction."),
    )
}

/// Check each component before moving to the next, including for mixed failures.
fn displacements(fields: &ConcaveTierFormFields) -> Result<[f64; 3], FormError> {
    let mut values = [0.0; 3];
    for ((value, field), text) in values
        .iter_mut()
        .zip(AXES)
        .zip([&fields.x, &fields.y, &fields.z])
    {
        *value = parse_number(field, text, Some(0.0))?;
        if value.abs() > MAX_DISPLACEMENT_RATIO {
            return Err(displacement_error(field));
        }
    }
    Ok(values)
}

/// Parses a concave tier form into a validated [`ConcaveTier`].
///
/// Beyond reading each field, this runs [`ConcaveTier::validate`] against
/// `gear_teeth`, so a tier it returns is one an `Edit::AddConcaveTier` accepts (except
/// for a name clash with a flat tier, which needs the whole design and is reported by
/// the edit itself).
///
/// # Errors
///
/// A [`FormError`] identifying the offending control or a general geometry issue.
/// Displacements are checked in X, Y, Z order, including their range limits.
pub fn parse_concave_tier_form(
    fields: &ConcaveTierFormFields,
    gear_teeth: i32,
) -> Result<ConcaveTier, FormError> {
    let tool = fields
        .tool
        .parse::<ConcaveTool>()
        .map_err(|_| noted(FormField::Tool, "Choose CYL, CON, CIR, DSC or SPH."))?;
    let angle_deg = parse_number(FormField::Angle, &fields.angle_deg, None)?;
    let indices = parse_index_list(&fields.indices, gear_teeth.unsigned_abs())
        .map_err(|message| noted(FormField::Indices, message))?;
    let tool_azimuth_deg = parse_number(FormField::Theta, &fields.tool_azimuth_deg, Some(0.0))?;
    let displacement = displacements(fields)?;
    let diameter_ratio = parse_number(FormField::Diameter, &fields.diameter_ratio, None)?;
    // A tool without an angle greys the field out but keeps its text, so a leftover value is
    // ignored rather than refused on a control the cutter cannot edit.
    let tool_angle_deg = if !tool.takes_angle() || fields.tool_angle_deg.trim().is_empty() {
        None
    } else {
        Some(parse_number(
            FormField::ToolAngle,
            &fields.tool_angle_deg,
            None,
        )?)
    };
    let tier = ConcaveTier {
        name: fields.name.trim().to_owned(),
        angle_deg,
        indices,
        instructions: fields.instructions.clone(),
        tool,
        tool_azimuth_deg,
        displacement,
        diameter_ratio,
        tool_angle_deg,
        motion: if fields.reciprocating {
            ToolMotion::Reciprocating
        } else {
            ToolMotion::Plunge
        },
    };
    tier.validate(gear_teeth)
        .map_err(|error| validation_message(&error, displacement))?;
    Ok(tier)
}

/// The first thing that keeps a concave form from being saved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConcaveGap {
    /// The control the refusal is about.
    pub field: FormField,
    /// That control is empty: the cutter has not come to it yet.
    pub blank: bool,
    /// The parser's sentence.
    pub message: String,
}

/// What [`parse_concave_tier_form`] refuses first, or `None` for a form it takes. A name another
/// tier has is not looked up: that needs the design.
#[must_use]
pub fn concave_form_gap(fields: &ConcaveTierFormFields, gear_teeth: i32) -> Option<ConcaveGap> {
    let error = parse_concave_tier_form(fields, gear_teeth).err()?;
    let blank = field_text(fields, error.field).is_some_and(|text| text.trim().is_empty());
    Some(ConcaveGap {
        field: error.field,
        blank,
        message: error.message,
    })
}

/// The text of the control `field` names, `None` for a field without a text of its own.
const fn field_text(fields: &ConcaveTierFormFields, field: FormField) -> Option<&str> {
    match field {
        FormField::Name => Some(fields.name.as_str()),
        FormField::Angle => Some(fields.angle_deg.as_str()),
        FormField::Indices => Some(fields.indices.as_str()),
        FormField::Tool => Some(fields.tool.as_str()),
        FormField::Theta => Some(fields.tool_azimuth_deg.as_str()),
        FormField::X => Some(fields.x.as_str()),
        FormField::Y => Some(fields.y.as_str()),
        FormField::Z => Some(fields.z.as_str()),
        FormField::Diameter => Some(fields.diameter_ratio.as_str()),
        FormField::ToolAngle => Some(fields.tool_angle_deg.as_str()),
        FormField::General | FormField::Constraint => None,
    }
}

/// Keep component context for validation errors whose payload omits the axis.
fn validation_message(error: &ConcaveTierError, displacement: [f64; 3]) -> FormError {
    use ConcaveTierError as E;
    use FormField as F;

    let general = || F::General.error(error.to_string());
    match error {
        E::NonFinite {
            field: "angle_deg", ..
        } => not_finite(F::Angle),
        E::NonFinite {
            field: "indices", ..
        } => noted(F::Indices, "Each index must be a finite number."),
        E::NonFinite {
            field: "tool_azimuth_deg",
            ..
        } => not_finite(F::Theta),
        E::NonFinite {
            field: "diameter_ratio",
            ..
        } => not_finite(F::Diameter),
        E::NonFinite {
            field: "tool_angle_deg",
            ..
        } => not_finite(F::ToolAngle),
        E::NonFinite {
            field: "displacement",
            ..
        } => displacement
            .iter()
            .position(|value| !value.is_finite())
            .map_or_else(general, |i| not_finite(AXES[i])),
        E::AngleOutOfRange { .. } => about(
            F::Angle,
            "must be more than 0\u{b0} and less than 90\u{b0} from the girdle plane.",
        ),
        E::NoIndices => noted(F::Indices, "List at least one index."),
        E::IndexOutOfRange { index, gear_teeth } => noted(
            F::Indices,
            format_args!(
                "Index {index} is off the gear. Indices run from 0 to {} on this gear.",
                gear_teeth.unsigned_abs()
            ),
        ),
        E::DiameterNotPositive { .. } => about(F::Diameter, "must be more than 0."),
        E::DiameterTooLarge { .. } => about(
            F::Diameter,
            format_args!("must be at most {MAX_DIAMETER_RATIO}."),
        ),
        E::DisplacementTooLarge { value } => displacement
            .iter()
            .position(|component| {
                component.abs() > MAX_DISPLACEMENT_RATIO && component.to_bits() == value.to_bits()
            })
            .map_or_else(general, |i| displacement_error(AXES[i])),
        E::ToolAngleMissing { tool } => noted(
            F::ToolAngle,
            format_args!("A {} needs a tool angle.", tool.code()),
        ),
        E::ToolAngleUnexpected { tool } => noted(
            F::ToolAngle,
            format_args!("A {} takes no tool angle.", tool.code()),
        ),
        E::ToolAngleOutOfRange { .. } => about(
            F::ToolAngle,
            "must be more than 0\u{b0} and less than 180\u{b0}.",
        ),
        E::ToolGeometry { reason } => {
            F::General.error(format!("The tool does not fit this facet: {reason}."))
        }
        E::NameClash { name } => noted(
            F::Name,
            format_args!("Another tier is already named '{name}'."),
        ),
        _ => general(),
    }
}

/// A tier as form fields, at full precision.
///
/// Re-saving the fields never rounds a value the design still holds exactly:
/// [`parse_concave_tier_form`] of the result is the same tier (the `Display` of an
/// `f64` round-trips).
#[must_use]
pub fn concave_tier_form_fields(tier: &ConcaveTier) -> ConcaveTierFormFields {
    let [x, y, z] = tier.displacement;
    ConcaveTierFormFields {
        name: tier.name.clone(),
        angle_deg: format!("{}", tier.angle_deg),
        indices: tier
            .indices
            .iter()
            .map(|index| format!("{index}"))
            .collect::<Vec<_>>()
            .join(", "),
        instructions: tier.instructions.clone(),
        tool: tier.tool.code().to_owned(),
        tool_azimuth_deg: format!("{}", tier.tool_azimuth_deg),
        x: format!("{x}"),
        y: format!("{y}"),
        z: format!("{z}"),
        diameter_ratio: format!("{}", tier.diameter_ratio),
        tool_angle_deg: tier
            .tool_angle_deg
            .map_or_else(String::new, |angle| format!("{angle}")),
        reciprocating: tier.motion == ToolMotion::Reciprocating,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use FormField as F;

    mod gap;
    mod refusals;

    fn valid() -> ConcaveTierFormFields {
        ConcaveTierFormFields {
            name: "Groove".to_owned(),
            angle_deg: "-42".to_owned(),
            indices: "0 12 24 36".to_owned(),
            instructions: "meet: cut to depth".to_owned(),
            tool: "cyl".to_owned(),
            tool_azimuth_deg: "15".to_owned(),
            x: "0".to_owned(),
            y: "0.12".to_owned(),
            z: "0.05".to_owned(),
            diameter_ratio: "0.25".to_owned(),
            tool_angle_deg: String::new(),
            reciprocating: true,
        }
    }

    fn assert_error(error: &FormError, field: FormField, key: &str, message: &str) {
        assert_eq!(error.field, field, "{error}");
        assert_eq!(error.field.as_str(), key);
        assert_eq!(error.message, message);
    }

    fn check_form(
        edit: impl FnOnce(&mut ConcaveTierFormFields),
        field: FormField,
        key: &str,
        message: &str,
    ) {
        let mut fields = valid();
        edit(&mut fields);
        let error = parse_concave_tier_form(&fields, 96).unwrap_err();
        assert_error(&error, field, key, message);
    }

    #[test]
    fn parse_concave_tier_form_maps_each_hostile_input_to_its_field() {
        check_form(
            |f| f.x = "10.5".into(),
            F::X,
            "x",
            "Position X must be at most 10 in either direction.",
        );
        check_form(
            |f| f.y = "50".into(),
            F::Y,
            "y",
            "Position Y must be at most 10 in either direction.",
        );
        check_form(
            |f| f.z = "-11".into(),
            F::Z,
            "z",
            "Position Z must be at most 10 in either direction.",
        );
        check_form(
            |f| f.y = "inf".into(),
            F::Y,
            "y",
            "Position Y must be a finite number.",
        );
        check_form(
            |f| f.angle_deg = "NaN".into(),
            F::Angle,
            "angle",
            "Angle must be a finite number.",
        );
        check_form(
            |f| f.angle_deg.clear(),
            F::Angle,
            "angle",
            "Angle is required.",
        );
        check_form(
            |f| f.tool = "CON".into(),
            F::ToolAngle,
            "tool_angle",
            "Tool Angle: A CON needs a tool angle.",
        );
        check_form(
            |f| {
                f.tool = "DSC".into();
                f.tool_angle_deg = "180".into();
            },
            F::ToolAngle,
            "tool_angle",
            "Tool Angle must be more than 0\u{b0} and less than 180\u{b0}.",
        );
        check_form(
            |f| f.tool = "XYZ".into(),
            F::Tool,
            "tool",
            "Tool: Choose CYL, CON, CIR, DSC or SPH.",
        );
        check_form(
            |f| f.indices = "0 500".into(),
            F::Indices,
            "indices",
            "Indices: Index '500' is off the gear. Indices run from 0 to 96 on this gear.",
        );
        assert!(parse_concave_tier_form(&valid(), 96).is_ok());
    }

    #[test]
    fn concave_errors_read_as_sentences() {
        check_form(
            |f| f.angle_deg = "90".into(),
            F::Angle,
            "angle",
            "Angle must be more than 0\u{b0} and less than 90\u{b0} from the girdle plane.",
        );
        check_form(
            |f| f.indices.clear(),
            F::Indices,
            "indices",
            "Indices: List at least one index.",
        );
        check_form(
            |f| f.diameter_ratio = "-1".into(),
            F::Diameter,
            "diameter",
            "D/W must be more than 0.",
        );
        check_form(
            |f| f.diameter_ratio = "11".into(),
            F::Diameter,
            "diameter",
            "D/W must be at most 10.",
        );
        check_form(
            |f| f.diameter_ratio.clear(),
            F::Diameter,
            "diameter",
            "D/W is required.",
        );
        check_form(
            |f| f.diameter_ratio = "NaN".into(),
            F::Diameter,
            "diameter",
            "D/W must be a finite number.",
        );
        check_form(
            |f| f.tool_azimuth_deg = "inf".into(),
            F::Theta,
            "theta",
            "Turn must be a finite number.",
        );
        check_form(
            |f| {
                f.tool = "CON".into();
                f.tool_angle_deg = "inf".into();
            },
            F::ToolAngle,
            "tool_angle",
            "Tool Angle must be a finite number.",
        );
        check_form(
            |f| f.z = "é".repeat(41),
            F::Z,
            "z",
            &format!("Position Z: '{}...' is not a number.", "é".repeat(40)),
        );
    }

    #[test]
    fn displacement_limits_are_inclusive_and_checked_in_axis_order() {
        for (i, (field, key, axis)) in [(F::X, "x", "X"), (F::Y, "y", "Y"), (F::Z, "z", "Z")]
            .into_iter()
            .enumerate()
        {
            for sign in ["", "-"] {
                let mut fields = valid();
                *[&mut fields.x, &mut fields.y, &mut fields.z][i] = format!("{sign}10");
                let tier = parse_concave_tier_form(&fields, 96).unwrap();
                assert_eq!(
                    tier.displacement[i],
                    if sign.is_empty() { 10.0 } else { -10.0 }
                );
                check_form(
                    |f| *[&mut f.x, &mut f.y, &mut f.z][i] = format!("{sign}10.0001"),
                    field,
                    key,
                    &format!("Position {axis} must be at most 10 in either direction."),
                );
            }
            for bad in ["NaN", "inf", "-inf"] {
                check_form(
                    |f| *[&mut f.x, &mut f.y, &mut f.z][i] = bad.into(),
                    field,
                    key,
                    &format!("Position {axis} must be a finite number."),
                );
            }
        }
        check_form(
            |f| (f.x, f.y, f.z) = ("11".into(), "NaN".into(), "12".into()),
            F::X,
            "x",
            "Position X must be at most 10 in either direction.",
        );
        check_form(
            |f| (f.y, f.z) = ("-11".into(), "12".into()),
            F::Y,
            "y",
            "Position Y must be at most 10 in either direction.",
        );
    }

    /// The Tool angle field is greyed out for a tool without an angle but keeps its text, so
    /// a leftover value (typed for a cone, or loaded from a cone before the tool was changed)
    /// must not block Save on a control the cutter cannot edit.
    #[test]
    fn a_leftover_tool_angle_is_ignored_for_a_tool_without_one() {
        for code in ["CYL", "cyl", "SPH", "CIR"] {
            let mut fields = valid();
            fields.tool = code.to_owned();
            fields.tool_angle_deg = "60".to_owned();
            let tier = parse_concave_tier_form(&fields, 96)
                .unwrap_or_else(|message| panic!("{code} with a leftover angle: {message}"));
            assert_eq!(tier.tool_angle_deg, None, "{code}");
        }
        // A tool that takes an angle still needs one, and still checks its range.
        let mut cone = valid();
        cone.tool = "CON".to_owned();
        cone.tool_angle_deg = "60".to_owned();
        let tier = parse_concave_tier_form(&cone, 96).expect("a cone with its angle");
        assert_eq!(tier.tool_angle_deg, Some(60.0));
        cone.tool_angle_deg.clear();
        assert!(
            parse_concave_tier_form(&cone, 96)
                .unwrap_err()
                .message
                .starts_with("Tool Angle:")
        );
    }

    #[test]
    fn a_tool_that_does_not_fit_is_a_general_error() {
        let geometry = ConcaveTierError::ToolGeometry { reason: "r".into() };
        assert_error(
            &validation_message(&geometry, [0.0; 3]),
            F::General,
            "",
            "The tool does not fit this facet: r.",
        );
        let clash = ConcaveTierError::NameClash {
            name: "Table".into(),
        };
        assert_error(
            &validation_message(&clash, [0.0; 3]),
            F::Name,
            "name",
            "Name: Another tier is already named 'Table'.",
        );
    }

    #[test]
    fn validator_errors_retain_their_controls_and_labels() {
        use ConcaveTierError as E;

        let index = E::IndexOutOfRange {
            index: 97.0,
            gear_teeth: -96,
        };
        assert_error(
            &validation_message(&index, [0.0; 3]),
            F::Indices,
            "indices",
            "Indices: Index 97 is off the gear. Indices run from 0 to 96 on this gear.",
        );
        let angle = E::ToolAngleUnexpected {
            tool: ConcaveTool::Cylinder,
        };
        assert_error(
            &validation_message(&angle, [0.0; 3]),
            F::ToolAngle,
            "tool_angle",
            "Tool Angle: A CYL takes no tool angle.",
        );
        for (field, control, key, message) in [
            (
                "angle_deg",
                F::Angle,
                "angle",
                "Angle must be a finite number.",
            ),
            (
                "indices",
                F::Indices,
                "indices",
                "Indices: Each index must be a finite number.",
            ),
            (
                "tool_azimuth_deg",
                F::Theta,
                "theta",
                "Turn must be a finite number.",
            ),
            (
                "diameter_ratio",
                F::Diameter,
                "diameter",
                "D/W must be a finite number.",
            ),
            (
                "tool_angle_deg",
                F::ToolAngle,
                "tool_angle",
                "Tool Angle must be a finite number.",
            ),
            ("displacement", F::Y, "y", "Position Y must be a finite number."),
        ] {
            let error = E::NonFinite {
                field,
                value: f64::NAN,
            };
            assert_error(
                &validation_message(&error, [0.0, f64::NAN, 1.0]),
                control,
                key,
                message,
            );
        }
        let displacement = E::DisplacementTooLarge { value: -11.0 };
        assert_error(
            &validation_message(&displacement, [0.0, 0.0, -11.0]),
            F::Z,
            "z",
            "Position Z must be at most 10 in either direction.",
        );
        let no_indices = validation_message(&E::NoIndices, [0.0; 3]);
        assert_error(
            &no_indices,
            F::Indices,
            "indices",
            "Indices: List at least one index.",
        );
        let clash = E::NameClash {
            name: "Table".into(),
        };
        assert_error(
            &validation_message(&clash, [0.0; 3]),
            F::Name,
            "name",
            "Name: Another tier is already named 'Table'.",
        );
    }

    #[test]
    fn an_error_without_a_field_of_its_own_is_said_as_it_is() {
        use ConcaveTierError as E;

        let none_of_them = E::DisplacementTooLarge { value: 12.0 };
        assert_error(
            &validation_message(&none_of_them, [0.0; 3]),
            F::General,
            "",
            &none_of_them.to_string(),
        );
        let unknown = E::NonFinite {
            field: "other",
            value: f64::NAN,
        };
        assert_error(
            &validation_message(&unknown, [0.0; 3]),
            F::General,
            "",
            &unknown.to_string(),
        );
    }

    #[test]
    fn concave_form_accepts_the_gears_tooth_count_as_an_index() {
        // 96 is the same ring position as 0 on a 96-tooth gear, and is kept as typed.
        let mut fields = valid();
        fields.indices = "96, 24".to_owned();
        let tier = parse_concave_tier_form(&fields, 96).expect("96 is on a 96-tooth gear");
        assert_eq!(tier.indices, vec![96.0, 24.0]);
        // The same list survives a round trip through the form fields.
        assert_eq!(
            parse_concave_tier_form(&concave_tier_form_fields(&tier), 96),
            Ok(tier)
        );
        // One past the closing value is off the gear, and says what the range is.
        fields.indices = "24, 97".to_owned();
        let error = parse_concave_tier_form(&fields, 96).unwrap_err();
        assert!(error.message.starts_with("Indices:"), "{error:?}");
        assert!(error.message.contains("run from 0 to 96"), "{error:?}");
        // 0 and 96 are one position, so listing both is a repeat.
        fields.indices = "0, 96".to_owned();
        let error = parse_concave_tier_form(&fields, 96).unwrap_err();
        assert!(error.message.contains("more than once"), "{error:?}");
    }

    #[test]
    fn a_concave_decimal_correction_keeps_the_control_prefix() {
        check_form(
            |f| f.y = " 0,12 + 0.1 ".into(),
            FormField::Y,
            "y",
            "Position Y: '0,12 + 0.1' uses a comma as the decimal mark: type 0.12 + 0.1.",
        );
        check_form(
            |f| f.angle_deg = "-41,5 + 1.0".into(),
            FormField::Angle,
            "angle",
            "Angle: '-41,5 + 1.0' uses a comma as the decimal mark: type -41.5 + 1.0.",
        );
        let fields = ConcaveTierFormFields {
            angle_deg: "-41,5 + 1".into(),
            y: "0,12".into(),
            ..valid()
        };
        let tier = parse_concave_tier_form(&fields, 96).unwrap();
        assert_eq!(tier.angle_deg, -40.5);
        assert_eq!(tier.displacement[1], 0.12);
    }

    #[test]
    fn concave_number_fields_take_arithmetic_and_keep_their_prefixes() {
        let mut fields = valid();
        fields.angle_deg = "-40 - 2".to_owned();
        fields.y = "0.1 + 0.02".to_owned();
        let tier = parse_concave_tier_form(&fields, 96).expect("calculations parse");
        assert_eq!(tier.angle_deg, -42.0);
        assert_eq!(tier.displacement[1], 0.12);

        fields.x = "1 / 0".to_owned();
        let error = parse_concave_tier_form(&fields, 96).unwrap_err();
        assert_eq!(
            error.message,
            "Position X: '1 / 0' cannot be calculated: it divides by zero."
        );
        assert_eq!(error.field, F::X);
        fields.x = "0".to_owned();
        fields.z = "abc".to_owned();
        let error = parse_concave_tier_form(&fields, 96).unwrap_err();
        assert_eq!(error.field, F::Z);
        assert_eq!(error.message, "Position Z: 'abc' is not a number.");
    }

    #[test]
    fn concave_form_fields_round_trip_through_parse() {
        let cone = ConcaveTier {
            name: "Bowl".to_owned(),
            angle_deg: 33.333_333_333_333_336,
            indices: vec![0.0, 24.5, 48.0],
            instructions: "line one".to_owned(),
            tool: ConcaveTool::Cone,
            tool_azimuth_deg: -12.345_678_901_234_567,
            displacement: [0.1, -0.2, 0.3],
            diameter_ratio: 0.456_789_012_345_678_9,
            tool_angle_deg: Some(61.5),
            motion: ToolMotion::Plunge,
        };
        let fields = concave_tier_form_fields(&cone);
        assert_eq!(parse_concave_tier_form(&fields, 96), Ok(cone));
        let sphere = ConcaveTier {
            tool: ConcaveTool::Sphere,
            tool_angle_deg: None,
            motion: ToolMotion::Reciprocating,
            ..parse_concave_tier_form(&valid(), 96).unwrap()
        };
        assert_eq!(
            parse_concave_tier_form(&concave_tier_form_fields(&sphere), 96),
            Ok(sphere)
        );
    }
}
