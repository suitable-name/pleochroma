//! Arithmetic in the tier form's number fields (`40 + 1.5`), the names variant of the
//! inline angle parser, and the `=` relation form of the angle field.

use super::*;

fn form<'a>(angle: &'a str, constraint_text: &'a str) -> TierFormFields<'a> {
    TierFormFields {
        angle,
        constraint_kind: 2,
        constraint_text,
        name: "P1",
        indices: "0, 12",
        gear_teeth_abs: 96,
        imported_meet: None,
        original_notes: None,
        other_tier_names: Vec::new(),
    }
}

#[test]
fn the_angle_and_the_scale_reference_take_arithmetic() {
    let tier = parse_tier_form(form("-40 - 1.5", "0.5 + 0.25")).expect("parses");
    assert_eq!(tier.angle_deg, -41.5);
    assert_eq!(tier.constraint, MeetConstraint::ScaleReference(0.75));
    // Plain numbers come out exactly as parsed.
    let tier = parse_tier_form(form(" -41.0 ", "0.65")).expect("parses");
    assert_eq!(tier.angle_deg.to_bits(), (-41.0_f64).to_bits());
    assert_eq!(tier.constraint, MeetConstraint::ScaleReference(0.65));
}

#[test]
fn a_calculation_that_fails_keeps_the_field_and_its_label() {
    let error = parse_tier_form(form("abc", "1")).unwrap_err();
    assert_eq!(error.message, "Angle 'abc' is not a number.");
    assert_eq!(error.field, FormField::Angle);

    let error = parse_tier_form(form("40 +", "1")).unwrap_err();
    assert!(
        error
            .message
            .starts_with("Angle '40 +' cannot be calculated:"),
        "{error}"
    );
    assert_eq!(error.field, FormField::Angle);

    let error = parse_tier_form(form("40", "1 / 0")).unwrap_err();
    assert_eq!(
        error.message,
        "Scale reference '1 / 0' cannot be calculated: it divides by zero."
    );
    assert_eq!(error.field, FormField::Constraint);

    // The range check applies to a calculated value too.
    let error = parse_tier_form(form("100 - 5", "1")).unwrap_err();
    assert!(error.message.contains("exceeds 90"), "{error}");
}

#[test]
fn a_target_takes_arithmetic_and_keeps_its_wording() {
    assert_eq!(
        parse_tier_target(3, "2 + 0.5"),
        Ok(Some(TierTarget::DepthMm(2.5)))
    );
    assert_eq!(
        parse_tier_target(5, "3 * 1.5"),
        Ok(Some(TierTarget::TableWidthMm(4.5)))
    );
    assert_eq!(
        parse_tier_target(4, "1 - 2"),
        Err(FormError {
            field: FormField::Constraint,
            message: "Girdle thickness must be a positive number.".to_string(),
        })
    );
    assert_eq!(
        parse_tier_target(3, "x"),
        Err(FormError {
            field: FormField::Constraint,
            message: "Depth 'x' is not a number.".to_string(),
        })
    );
    let error = parse_tier_target(3, "1 / 0").unwrap_err();
    assert_eq!(
        error.message,
        "Depth '1 / 0' cannot be calculated: it divides by zero."
    );
    assert_eq!(error.field, FormField::Constraint);
    // A kind that is not a target still reads nothing.
    assert_eq!(parse_tier_target(2, "1 / 0"), Ok(None));
}

#[test]
fn the_inline_angle_takes_arithmetic_and_optionally_names() {
    assert_eq!(parse_angle_only("90 - 0.5"), Ok(89.5));
    assert_eq!(parse_angle_only("-(40 + 1)"), Ok(-41.0));
    assert!(
        parse_angle_only("100 - 5")
            .unwrap_err()
            .message
            .contains("exceeds 90")
    );
    assert_eq!(
        parse_angle_only("x"),
        Err(FormError {
            field: FormField::Angle,
            message: "Angle 'x' is not a number.".to_string(),
        })
    );

    let names = |name: &str| {
        (name == "C1").then_some(40.0).ok_or_else(|| {
            pleochroma_cut_core::design::ExprError::UnknownName(format!(
                "there is no tier called '{name}'"
            ))
        })
    };
    assert_eq!(
        parse_angle_only_with_names("C1 - 4", Some(&names)),
        Ok(36.0)
    );
    assert_eq!(parse_angle_only_with_names("41.5", Some(&names)), Ok(41.5));
    assert_eq!(
        parse_angle_only_with_names("C2 - 4", Some(&names)),
        Err(FormError {
            field: FormField::Angle,
            message: "Angle 'C2 - 4' cannot be calculated: there is no tier called 'C2'."
                .to_string(),
        })
    );
    // Without a lookup, a name is not a number.
    assert!(parse_angle_only("C1 - 4").is_err());
    // A leading `=` is a relation, which only the angle field of a form can carry.
    let error = parse_angle_only("=C1").unwrap_err();
    assert!(
        error
            .message
            .starts_with("Angle '=C1' cannot be calculated:"),
        "{error}"
    );
}

#[test]
fn an_equals_sign_makes_the_angle_a_relation() {
    let (tier, relation) =
        parse_tier_form_with_relation(form("=C1-4", "0.5"), 12.5).expect("parses");
    assert_eq!(relation.as_deref(), Some("C1-4"));
    // The relation, not the form, decides the angle; the tier carries a placeholder.
    assert_eq!(tier.angle_deg, 12.5);
    assert_eq!(tier.name, "P1");
    assert_eq!(tier.indices, vec![0.0, 12.0]);

    let (_, relation) =
        parse_tier_form_with_relation(form("= (C1 + C3) / 2 ", "0.5"), 12.5).expect("parses");
    assert_eq!(relation.as_deref(), Some("(C1 + C3) / 2"));

    // No `=`: exactly `parse_tier_form`, with no relation.
    let (tier, relation) = parse_tier_form_with_relation(form("41", "0.5"), 12.5).expect("parses");
    assert_eq!((tier.angle_deg, relation), (41.0, None));
}

#[test]
fn a_relation_form_is_still_checked_field_by_field() {
    let error = parse_tier_form_with_relation(form("=", "0.5"), 12.5).unwrap_err();
    assert_eq!(
        error.message,
        "Angle relation is empty -- type a calculation after '=', for example =C1-4."
    );
    assert_eq!(error.field, FormField::Angle);

    let mut bad_indices = form("=C1-4", "0.5");
    bad_indices.indices = "x";
    let error = parse_tier_form_with_relation(bad_indices, 12.5).unwrap_err();
    assert_eq!(error.field, FormField::Indices, "{error}");
    assert_eq!(error.message, "Index 'x' is not a number.");

    let error = parse_tier_form_with_relation(form("=C1-4", "1 / 0"), 12.5).unwrap_err();
    assert_eq!(error.field, FormField::Constraint);
    assert_eq!(
        error.message,
        "Scale reference '1 / 0' cannot be calculated: it divides by zero."
    );
}

#[test]
fn the_control_keys_do_not_depend_on_the_message() {
    for (field, key) in [
        (FormField::General, ""),
        (FormField::Angle, "angle"),
        (FormField::Name, "name"),
        (FormField::Indices, "indices"),
        (FormField::Constraint, "constraint"),
        (FormField::Tool, "tool"),
        (FormField::Theta, "theta"),
        (FormField::X, "x"),
        (FormField::Y, "y"),
        (FormField::Z, "z"),
        (FormField::Diameter, "diameter"),
        (FormField::ToolAngle, "tool_angle"),
    ] {
        let error = FormError {
            field,
            message: "Angle".into(),
        };
        assert_eq!(error.field.as_str(), key);
    }
    assert_eq!(tier_form_error_field("No facet named 'P1'."), "constraint");
    assert_eq!(tier_form_error_field("Angle 'abc' is not a number."), "");
    assert_eq!(tier_form_error_field("x: X must be a finite number."), "");
}

#[test]
fn an_angle_placeholder_cannot_authorize_a_zero_scale() {
    for placeholder in [0.0, -0.0, 30.0, -30.0] {
        let error = parse_tier_form_with_relation(form("=C1", "-0"), placeholder).unwrap_err();
        assert_eq!(error.field, FormField::Constraint);
        assert_eq!(error.message, "Scale reference must be a positive number.");
        let (tier, _) = parse_tier_form_with_relation(form("=C1", "1"), placeholder).unwrap();
        assert_eq!(tier.constraint, MeetConstraint::ScaleReference(1.0));
    }
    let (tier, _) = parse_tier_form_with_relation(form("0", "0"), 30.0).unwrap();
    assert_eq!(tier.constraint, MeetConstraint::ScaleReference(0.0));
}
