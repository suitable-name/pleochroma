//! The clean-up of the optimizer's shared rules and errors, pinned by behaviour.

use super::super::{
    candidate, materialize::MaterializeError, pool::similar, space::MIN_HINGE_MAST,
};
use crate::{
    design::is_horizontal_angle, edit::EditRefusal, meet_preservation::PreservationViolation,
};

/// The CrackOtto-derived fixtures of the optimizer tests are read from the
/// design library (`pleochroma_vault::test_designs`), never inlined, so no test file of the
/// optimizer repeats the designer's name or e-mail header lines of a `.asc` file.
#[test]
fn the_optimizer_fixtures_carry_no_inlined_asc_header_lines() {
    for (name, text) in [
        ("fixtures.rs", include_str!("fixtures.rs")),
        ("cost_probe.rs", include_str!("cost_probe.rs")),
        ("timing_axial.rs", include_str!("timing_axial.rs")),
    ] {
        for line in text.lines() {
            let header = line.starts_with("H ") || line.starts_with("GemCad ");
            assert!(!header, "{name} inlines a .asc line: {line}");
        }
        assert!(
            text.contains("test_designs"),
            "{name} does not read its designs from the library"
        );
    }
}

/// One horizontal limit. The search's "can this tier move" test and the design's
/// "is this tier flat" test read the same threshold, so no tier is both angle-variable and a
/// flat depth (a tier at `5e-9` degrees lay between the two old limits `1e-9` and `1e-8`).
#[test]
fn no_angle_is_both_variable_and_horizontal() {
    for angle in [
        0.0, 5e-10, 2e-9, 5e-9, -5e-9, 9e-9, 2e-8, 1e-3, 0.5, 30.0, -30.0, 89.4,
    ] {
        assert_eq!(
            candidate::angle_is_variable(angle),
            !is_horizontal_angle(angle),
            "angle {angle}"
        );
    }
    assert!(candidate::angle_is_variable(5e-9));
}

/// The vertical limit is the one named constant, shared by the variable test and the
/// safe-angle test at the limit itself and on both sides of it.
#[test]
fn the_vertical_limit_is_one_constant_for_both_tests() {
    let limit = candidate::MAX_SAFE_CANDIDATE_ANGLE_DEG;
    for (angle, variable) in [(limit - 0.01, true), (limit, false), (limit + 0.01, false)] {
        assert_eq!(candidate::angle_is_variable(angle), variable, "{angle}");
        assert_eq!(
            candidate::candidate_angle_is_safe(30.0, angle),
            variable,
            "{angle}"
        );
        assert_eq!(candidate::angle_is_variable(-angle), variable, "{angle}");
    }
}

/// The hinge mast floor is one named constant (its value is `1e-9`).
#[test]
fn the_hinge_mast_floor_is_the_one_named_constant() {
    assert_eq!(MIN_HINGE_MAST.to_bits(), 1e-9_f64.to_bits());
}

/// A geometry refusal that names no tier reaches an apply as a refusal about the whole
/// design with the design's own tier count, not as "tier 0 of 0"; a stale-parameter error passes
/// through unchanged.
#[test]
fn a_preservation_refusal_becomes_a_whole_design_edit_error() {
    let refusal = MaterializeError::Preservation(PreservationViolation::StaleCandidate);
    let error = refusal.into_edit_error(12);
    assert_eq!(error.reason, EditRefusal::WholeDesign);
    assert_eq!(error.tier_count, 12);

    let stale = crate::edit::EditError::at(7, 12);
    let passed = MaterializeError::Edit(stale.clone()).into_edit_error(99);
    assert_eq!(passed, stale);
}

/// A geometry failure names no tier: its `index()` is `None` (not tier 0), a
/// stale-parameter error names its own tier.
#[test]
fn a_geometry_refusal_reports_no_tier_index() {
    let refusal = MaterializeError::Preservation(PreservationViolation::StaleCandidate);
    assert_eq!(refusal.index(), None, "a geometry failure is not tier 0");
    let stale = MaterializeError::Edit(crate::edit::EditError::at(7, 12));
    assert_eq!(stale.index(), Some(7));
    let first = MaterializeError::Edit(crate::edit::EditError::at(0, 12));
    assert_eq!(first.index(), Some(0), "tier 0 itself is still tier 0");
}

/// The pool and the multi-start driver read one rule for "the same start": states closer
/// than the separation in every angle resemble each other, and exactly the separation apart is
/// distinct.
#[test]
fn one_rule_says_which_states_resemble_each_other() {
    assert!(similar(0.5, &[0.0, 0.0], &[0.2, 0.2]));
    assert!(!similar(0.5, &[0.0, 0.0], &[0.0, 0.5]));
    assert!(!similar(0.5, &[0.0, 0.0], &[0.0, 1.0]));
}
