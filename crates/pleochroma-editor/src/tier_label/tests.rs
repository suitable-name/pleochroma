//! Tests for the shared tier names the table and editor messages use.

use super::*;
use crate::{EditorSession, test_support::tier_with_indices};
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::{Design, Edit};

mod messages;
mod rows_shared;

/// Five pavilion tiers in stored order, so their codes are `P1` to `P5` in order.
fn five_pavilion_tiers() -> Design {
    let mut session = EditorSession::fresh();
    let specs = [
        ("", -40.0),
        (" 2 ", -41.0),
        (" Crown Main ", -42.0),
        ("A", -43.0),
        ("P1", -44.0),
    ];
    for (index, (name, angle)) in specs.into_iter().enumerate() {
        let tier = tier_with_indices(
            name,
            angle,
            &[0.0, 24.0],
            MeetConstraint::ScaleReference(0.5),
        );
        session.apply(Edit::AddTier { index, tier }).unwrap();
    }
    session.design
}

#[test]
fn an_unnamed_tier_is_shown_by_its_code() {
    let design = five_pavilion_tiers();
    let n_d = design.effective_refractive_index();
    let rows = crate::view_model::rows::tier_items_stale(&design, n_d);
    let single: Vec<String> = (0..design.tiers.len())
        .map(|index| shown_tier_name(&design, index))
        .collect();
    let bulk = shown_tier_names(&design);
    let column: Vec<&str> = rows.iter().map(|row| row.name.as_str()).collect();
    assert_eq!(single, ["P1", "P2", " Crown Main ", "P4", "P1"]);
    assert_eq!(bulk, single, "the bulk helper matches the single one");
    assert_eq!(column, single, "the Name column is the shared rule");
    // The padded ordinary name keeps its stored spelling, and the last tier's real name
    // takes precedence over the code it would otherwise be shown by.
    assert_eq!(shown_tier_name(&design, 2), " Crown Main ");
    assert_eq!(shown_tier_name(&design, 4), "P1");
    // A missing position is counted safely from one.
    assert_eq!(shown_tier_name(&design, 5), "tier 6");
    assert_eq!(
        shown_tier_name(&design, usize::MAX),
        format!("tier {}", usize::MAX)
    );
    assert_eq!(position_label(usize::MAX), format!("tier {}", usize::MAX));
    assert_eq!(numbered_tier_label(&design, 1), "tier 2 (P2)");
    assert_eq!(numbered_tier_label(&design, 9), "tier 10");
}

#[test]
fn a_concave_tier_keeps_its_literal_name_and_shows_its_code_when_blank() {
    let mut design = Design::concave_fixture();
    assert_eq!(shown_concave_name(&design, 0), "Groove");
    design.concave_tiers[0].name = " Groove / Arc ".into();
    assert_eq!(shown_concave_name(&design, 0), " Groove / Arc ");
    design.concave_tiers[0].name.clear();
    let code = design.tier_codes().concave[0].code.clone();
    assert_eq!(shown_concave_name(&design, 0), code);
    assert_eq!(concave_reference(&design, 0), format!("1 ({code})"));
    assert_eq!(shown_concave_name(&design, 9), "tier 10");
}
