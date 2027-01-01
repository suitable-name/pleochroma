//! View-model unit tests, split by topic: [`inline`] (the small formatting/helper
//! tests), [`rows`] (tier-row builders), [`cutting_rows`] (the tier a cutting row names), [`status`] (the validation-banner text),
//! [`target_masts`] (unresolved targets and stale mast lists), [`tier_form`] (the Tier form's
//! fields of a row) and [`worker_warnings`] (manufacturability finding badges), plus the
//! tierless checks for the `_from_solved` yield and proportion mirrors below.

mod cutting_rows;
mod inline;
mod rows;
mod status;
mod target_masts;
mod tier_form;
mod worker_warnings;

use super::yield_report::{
    girdle_and_ratio_texts_from_solved, proportions_texts_from_solved,
    yield_report_texts_from_solved,
};
use crate::{EditorSession, cut_sheet::SheetMaterials};
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::{ConstraintTier, Design, Edit};

/// A one-tier design; `MeetExisting` leaves its block without an anchor (the solve fails
/// with `MissingAnchor`), `ScaleReference` makes it solve. The tier is added through
/// [`Edit::AddTier`], so it carries a stable [`TierId`](pleochroma_cut_core::TierId).
pub(super) fn one_tier_design(constraint: MeetConstraint) -> Design {
    let mut session = EditorSession::fresh();
    session
        .apply(Edit::AddTier {
            index: 0,
            tier: ConstraintTier {
                angle_deg: -41.0,
                name: "P1".to_string(),
                indices: vec![0.0, 24.0],
                constraint,
                imported_meet: None,
                original_notes: None,
                detached: Vec::new(),
            },
        })
        .expect("a one-tier addition is valid");
    session.design
}

// The `_from_solved` mirrors must blank or dash out a tierless design too, not just
// their plain (internally-solving) counterparts: a tierless design still SOLVES (an
// empty mast list is a valid, closed, zero-plane solve), so a UI's hot path can hand
// them exactly that solved-empty list.

#[test]
fn proportions_texts_from_solved_dashes_out_a_design_with_no_tiers() {
    let design = EditorSession::fresh().design;
    let solved = design.solve().expect("a tierless design still solves");
    assert_eq!(
        proportions_texts_from_solved(&design, &solved),
        (
            "-".to_string(),
            "-".to_string(),
            "-".to_string(),
            "-".to_string(),
            "-".to_string(),
        ),
        "a tierless design's proportions must never show the bare preform \
         block's own numbers (table 100%, total depth = preform depth) as \
         if they were the stone's"
    );
}

#[test]
fn girdle_and_ratio_texts_from_solved_dashes_out_a_design_with_no_tiers() {
    let design = EditorSession::fresh().design;
    let solved = design.solve().expect("a tierless design still solves");
    assert_eq!(
        girdle_and_ratio_texts_from_solved(&design, &solved),
        (
            "-".to_string(),
            "-".to_string(),
            "-".to_string(),
            "-".to_string(),
        )
    );
}

#[test]
fn yield_report_texts_from_solved_is_empty_for_a_design_with_no_tiers() {
    let design = EditorSession::fresh().design;
    let solved = design.solve().expect("a tierless design still solves");
    assert_eq!(
        yield_report_texts_from_solved(&design, &solved, SheetMaterials::default()),
        (String::new(), String::new(), String::new(), String::new(),),
        "a design without tiers shows no yield, weight, specific gravity or fit text: the \
         rough's own figures are no stone"
    );
}
