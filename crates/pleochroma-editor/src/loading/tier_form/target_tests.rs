//! Depth, girdle thickness, table width and center point targets.

use super::*;

#[test]
fn parse_tier_target_kind_six_is_a_center_point_and_ignores_the_text() {
    assert_eq!(
        parse_tier_target(6, "").unwrap(),
        Some(TierTarget::CenterPoint)
    );
    assert_eq!(
        parse_tier_target(6, "not a number").unwrap(),
        Some(TierTarget::CenterPoint)
    );
}

#[test]
fn parse_tier_target_reads_a_trailing_percent_as_a_share() {
    assert_eq!(
        parse_tier_target(4, "2%").unwrap(),
        Some(TierTarget::GirdleThicknessRatio(0.02))
    );
    assert_eq!(
        parse_tier_target(5, "55 %").unwrap(),
        Some(TierTarget::TableWidthRatio(0.55))
    );
    assert_eq!(
        parse_tier_target(4, " 2.5% ").unwrap(),
        Some(TierTarget::GirdleThicknessRatio(0.025))
    );
    // Arithmetic in the number part works as it does for millimeters.
    assert_eq!(
        parse_tier_target(5, "50+5%").unwrap(),
        Some(TierTarget::TableWidthRatio(0.55))
    );
}

#[test]
fn parse_tier_target_share_errors_keep_their_label_and_the_constraint_field() {
    let err = parse_tier_target(4, "0%").unwrap_err();
    assert_eq!(err.message, "Girdle thickness must be a positive number.");
    let err = parse_tier_target(5, "wide%").unwrap_err();
    assert_eq!(err.message, "Table width 'wide' is not a number.");
    let err = parse_tier_target(5, "%").unwrap_err();
    assert!(err.message.starts_with("Table width"));
    assert_eq!(err.field, FormField::Constraint);
}

#[test]
fn parse_tier_target_refuses_a_percent_on_a_depth() {
    let err = parse_tier_target(3, "2%").unwrap_err();
    assert!(err.message.starts_with("Depth"));
    assert!(err.message.contains("millimeters"));
    assert_eq!(err.field, FormField::Constraint);
}

// --- parse_tier_target (depth/girdle-thickness/table-width targets) ---

#[test]
fn parse_tier_target_is_none_for_the_three_plain_constraint_kinds() {
    for kind in 0..=2 {
        assert_eq!(parse_tier_target(kind, "0.5").unwrap(), None);
    }
}

#[test]
fn parse_tier_target_parses_a_depth_target_in_mm() {
    assert_eq!(
        parse_tier_target(3, " 3.20 ").unwrap(),
        Some(TierTarget::DepthMm(3.20))
    );
}

#[test]
fn parse_tier_target_parses_a_girdle_thickness_target_in_mm() {
    assert_eq!(
        parse_tier_target(4, "0.25").unwrap(),
        Some(TierTarget::GirdleThicknessMm(0.25))
    );
}

#[test]
fn parse_tier_target_parses_a_table_width_target_in_mm() {
    assert_eq!(
        parse_tier_target(5, "4.10").unwrap(),
        Some(TierTarget::TableWidthMm(4.10))
    );
}

#[test]
fn parse_tier_target_rejects_a_non_numeric_value_with_the_scale_reference_wording_style() {
    // A plain word contains no arithmetic.
    let err = parse_tier_target(3, "abc").unwrap_err();
    assert_eq!(err.message, "Depth 'abc' is not a number.");
    // A hyphen starts a subtraction, so the error names the first invalid operand.
    let err = parse_tier_target(3, "not-a-number").unwrap_err();
    assert_eq!(
        err.message,
        "Depth 'not-a-number' cannot be calculated: 'not' is not a number."
    );
    let err = parse_tier_target(4, "wide").unwrap_err();
    assert_eq!(err.message, "Girdle thickness 'wide' is not a number.");
    let err = parse_tier_target(5, "wide").unwrap_err();
    assert_eq!(err.message, "Table width 'wide' is not a number.");
}

#[test]
fn parse_tier_target_rejects_a_non_finite_value() {
    let err = parse_tier_target(3, "NaN").unwrap_err();
    assert!(err.message.contains("finite"));
    let err = parse_tier_target(3, "inf").unwrap_err();
    assert!(err.message.contains("finite"));
}

#[test]
fn parse_tier_target_rejects_a_non_positive_value() {
    let err = parse_tier_target(4, "0.0").unwrap_err();
    assert!(err.message.contains("positive"));
    let err = parse_tier_target(5, "-1.0").unwrap_err();
    assert!(err.message.contains("positive"));
}
