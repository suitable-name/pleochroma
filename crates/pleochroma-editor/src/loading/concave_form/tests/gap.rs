//! What [`concave_form_gap`] answers: the parser's first refusal and whether its control is blank.

use super::super::{
    ConcaveTierFormFields, FormField, concave_form_gap, field_text, parse_concave_tier_form,
};
use super::valid;
use FormField as F;

/// [`valid`] with one change.
fn with(edit: fn(&mut ConcaveTierFormFields)) -> ConcaveTierFormFields {
    let mut fields = valid();
    edit(&mut fields);
    fields
}

/// A refused form: the control, whether it is blank and the sentence where it is pinned.
type Refusal = (ConcaveTierFormFields, FormField, bool, Option<&'static str>);

fn refused_forms() -> Vec<Refusal> {
    let blank = || ConcaveTierFormFields {
        tool: "CYL".into(),
        ..ConcaveTierFormFields::default()
    };
    vec![
        (blank(), F::Angle, true, Some("Angle is required.")),
        (
            ConcaveTierFormFields {
                angle_deg: "   ".into(),
                ..blank()
            },
            F::Angle,
            true,
            Some("Angle is required."),
        ),
        (with(|f| f.angle_deg = "90".into()), F::Angle, false, None),
        (with(|f| f.indices.clear()), F::Indices, true, None),
        (
            ConcaveTierFormFields {
                angle_deg: "-42".into(),
                indices: "0".into(),
                ..blank()
            },
            F::Diameter,
            true,
            Some("D/W is required."),
        ),
        (
            with(|f| f.tool = "CON".into()),
            F::ToolAngle,
            true,
            Some("Tool Angle: A CON needs a tool angle."),
        ),
        (with(|f| f.x = "50".into()), F::X, false, None),
        (with(|f| f.y = "abc".into()), F::Y, false, None),
        (
            with(|f| f.tool_azimuth_deg = "inf".into()),
            F::Theta,
            false,
            None,
        ),
        (with(|f| f.indices = "0 500".into()), F::Indices, false, None),
        (with(|f| f.tool = "XYZ".into()), F::Tool, false, None),
        (with(|f| f.z = "11".into()), F::Z, false, None),
        (
            with(|f| {
                f.tool = "CON".into();
                f.tool_angle_deg = "180".into();
            }),
            F::ToolAngle,
            false,
            None,
        ),
    ]
}

#[test]
fn the_gap_is_the_parsers_first_refusal() {
    for (fields, field, is_blank, sentence) in refused_forms() {
        let gap = concave_form_gap(&fields, 96).expect("a refusal");
        assert_eq!((gap.field, gap.blank), (field, is_blank), "{fields:?}");
        let error = parse_concave_tier_form(&fields, 96).unwrap_err();
        assert_eq!(gap.message, error.message, "{fields:?}");
        if let Some(sentence) = sentence {
            assert_eq!(gap.message, sentence, "{fields:?}");
        }
    }
    for field in [F::General, F::Constraint] {
        assert_eq!(field_text(&valid(), field), None);
    }
    assert_eq!(field_text(&valid(), F::Name), Some("Groove"));
    for fields in [valid(), with(|f| f.name.clear())] {
        assert_eq!(concave_form_gap(&fields, 96), None);
        assert!(parse_concave_tier_form(&fields, 96).is_ok());
    }
}
