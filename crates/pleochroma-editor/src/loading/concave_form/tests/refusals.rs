//! Every refusal of the parser names its field as the form shows it.

use super::*;

/// [`valid`] with one change, and the refusal it must get.
struct Refusal {
    edit: fn(&mut ConcaveTierFormFields),
    field: FormField,
    message: &'static str,
}

const fn case(
    edit: fn(&mut ConcaveTierFormFields),
    field: FormField,
    message: &'static str,
) -> Refusal {
    Refusal {
        edit,
        field,
        message,
    }
}

/// The refusals of the facet line.
fn facet_refusals() -> Vec<Refusal> {
    const RANGE: &str =
        "Angle must be more than 0\u{b0} and less than 90\u{b0} from the girdle plane.";
    vec![
        case(|f| f.angle_deg.clear(), F::Angle, "Angle is required."),
        case(|f| f.angle_deg = "95".into(), F::Angle, RANGE),
        case(|f| f.angle_deg = "0".into(), F::Angle, RANGE),
        case(
            |f| f.indices.clear(),
            F::Indices,
            "Indices: List at least one index.",
        ),
        case(
            |f| f.indices = "500".into(),
            F::Indices,
            "Indices: Index '500' is off the gear. Indices run from 0 to 96 on this gear.",
        ),
    ]
}

/// The refusals of the tool line.
fn tool_refusals() -> Vec<Refusal> {
    vec![
        case(
            |f| f.tool = "BOX".into(),
            F::Tool,
            "Tool: Choose CYL, CON, CIR, DSC or SPH.",
        ),
        case(
            |f| f.tool_azimuth_deg = "abc".into(),
            F::Theta,
            "Turn: 'abc' is not a number.",
        ),
        case(
            |f| f.tool_azimuth_deg = "inf".into(),
            F::Theta,
            "Turn must be a finite number.",
        ),
        case(
            |f| f.x = "1 / 0".into(),
            F::X,
            "Position X: '1 / 0' cannot be calculated: it divides by zero.",
        ),
        case(
            |f| f.y = "50".into(),
            F::Y,
            "Position Y must be at most 10 in either direction.",
        ),
        case(
            |f| f.z = "abc".into(),
            F::Z,
            "Position Z: 'abc' is not a number.",
        ),
        case(|f| f.diameter_ratio.clear(), F::Diameter, "D/W is required."),
        case(
            |f| f.diameter_ratio = "0".into(),
            F::Diameter,
            "D/W must be more than 0.",
        ),
        case(
            |f| f.diameter_ratio = "11".into(),
            F::Diameter,
            "D/W must be at most 10.",
        ),
        case(
            |f| f.tool = "CON".into(),
            F::ToolAngle,
            "Tool Angle: A CON needs a tool angle.",
        ),
        case(
            |f| {
                f.tool = "CON".into();
                f.tool_angle_deg = "180".into();
            },
            F::ToolAngle,
            "Tool Angle must be more than 0\u{b0} and less than 180\u{b0}.",
        ),
    ]
}

#[test]
fn every_concave_refusal_names_the_field_as_the_form_shows_it() {
    for Refusal {
        edit,
        field,
        message,
    } in facet_refusals().into_iter().chain(tool_refusals())
    {
        let mut fields = valid();
        edit(&mut fields);
        let error = parse_concave_tier_form(&fields, 96).unwrap_err();
        assert_error(&error, field, field.as_str(), message);
        assert!(error.message.starts_with(field.concave_label()), "{error}");
    }
}

#[test]
fn a_form_field_has_the_label_of_the_concave_form() {
    let labels = [
        (F::Name, "Name", "name"),
        (F::Angle, "Angle", "angle"),
        (F::Indices, "Indices", "indices"),
        (F::Tool, "Tool", "tool"),
        (F::Theta, "Turn", "theta"),
        (F::X, "Position X", "x"),
        (F::Y, "Position Y", "y"),
        (F::Z, "Position Z", "z"),
        (F::Diameter, "D/W", "diameter"),
        (F::ToolAngle, "Tool Angle", "tool_angle"),
        (F::General, "", ""),
        (F::Constraint, "", "constraint"),
    ];
    for (field, label, key) in labels {
        assert_eq!(
            (field.concave_label(), field.as_str()),
            (label, key),
            "{field:?}"
        );
    }
}
