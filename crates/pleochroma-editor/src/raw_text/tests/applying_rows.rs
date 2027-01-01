//! Tests of where the tier rows go when an edited text is applied.

use super::*;
use crate::session::EditorSession;
use pleochroma_cut_core::History;
use std::collections::BTreeSet;

#[test]
fn an_applied_text_says_where_each_row_went() {
    let design = fixture();
    let base = text_of(&design);
    let without_c1: String = base
        .lines()
        .filter(|line| !line.contains("n C1"))
        .flat_map(|line| [line, "\n"])
        .collect();
    let edited = without_c1.replace("a -41 0.67", "a -42 0.67");
    let plan = plan_apply(&design, &base, &edited, &[]).expect("plans");
    let mut session = EditorSession::with_history(design.clone(), History::new());
    session.multi_selected = BTreeSet::from([3]);

    let (change, map) = apply_plan_mapped(&mut session, plan.clone())
        .expect("the session takes the plan")
        .expect("it changed something");
    assert_eq!(change.tier_count_after, 4);
    let rows: Vec<Option<usize>> = (0..5).map(|row| map.map_table_row(row, 5, 4, 0)).collect();
    assert_eq!(rows, [Some(0), None, Some(1), Some(2), Some(3)]);
    assert_eq!(session.multi_selected, BTreeSet::from([2]));

    let mut other = EditorSession::with_history(design, History::new());
    assert_eq!(apply_plan(&mut other, plan), Ok(Some(change)));
}

#[test]
fn a_plan_that_changes_nothing_or_no_longer_fits_moves_no_row() {
    let design = fixture();
    let base = text_of(&design);
    let unchanged = plan_apply(&design, &base, &base, &[]).expect("plans");
    let angle = plan_apply(
        &design,
        &base,
        &base.replace("a 34.5 0.59", "a 35 0.59"),
        &[],
    )
    .expect("plans");
    let rename = plan_apply(&design, &base, &base.replace("n P1", "n Q1"), &[]).expect("plans");
    let mut session = EditorSession::with_history(design, History::new());
    assert_eq!(apply_plan_mapped(&mut session, unchanged), Ok(None));
    assert!(!session.is_dirty());

    apply_plan_mapped(&mut session, angle)
        .expect("the session takes the first plan")
        .expect("the angle changes");
    let before = session.design.clone();
    assert_eq!(
        apply_plan_mapped(&mut session, rename),
        Err(ApplyError::DesignMoved)
    );
    assert_eq!(session.design, before, "the refused plan changes nothing");
}
