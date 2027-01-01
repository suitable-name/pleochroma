//! The words of the Meets kinds and the side of zero a tier goal asks for.

use super::{Goal, MeetKind, default_perform, design_with, met, tier};
use crate::guide::{Perform, TierEntry};

#[test]
fn a_meet_kind_names_its_segment_and_its_value_field() {
    assert_eq!(MeetKind::Unspecified.segment(), "Vertex");
    assert_eq!(MeetKind::Unspecified.value_field(), None);
    assert_eq!(MeetKind::Named.segment(), "Facets");
    assert_eq!(MeetKind::Named.value_field(), Some("Facet Names"));
    assert_eq!(MeetKind::ExactScale.segment(), "Scale");
    assert_eq!(MeetKind::ExactScale.value_field(), Some("Scale Value"));
    assert_eq!(MeetKind::Target.value_field(), None);
}

#[test]
fn a_tier_goal_at_minus_zero_refuses_a_table() {
    let table = design_with(&[tier("Culet", 0.0, &[])]);
    let culet = design_with(&[tier("Culet", -0.0, &[])]);
    let goal = Goal::tier("Culet", -0.0);
    assert!(!met(&goal, &table), "a table at +0 is not the culet");
    assert!(met(&goal, &culet), "a tier at -0 is the culet");
    let goal = Goal::tier("Culet", 0.0);
    assert!(met(&goal, &table));
    assert!(!met(&goal, &culet), "a culet at -0 is not the table");
    // The recipe derived from a culet goal keeps the minus zero the goal asks for.
    assert_eq!(
        default_perform(&Goal::tier("Culet", -0.0)),
        Some(Perform::Tier(TierEntry::of("Culet").angle("-0")))
    );
}
