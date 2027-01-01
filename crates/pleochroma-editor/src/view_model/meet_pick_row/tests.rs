use super::*;
use crate::{session::EditorSession, test_support::brilliant_session};
use pleochroma_cut_core::{Edit, History, PickedFacet, TierId};

mod panel;

const GIRDLE: usize = 4;
const PAVILION_MAIN: usize = 5;
const LOWER_GIRDLE: usize = 6;

/// The brilliant with its lower girdle cut to the corner of the girdle and the pavilion
/// mains, and its solved masts.
fn picked() -> (Design, Vec<SolvedTier>) {
    picked_brilliant()
}

/// The display name of tier `index`.
fn label(design: &Design, index: usize) -> String {
    tier_display_names(design)[index].clone()
}

/// Replaces the lower girdle's stored pick.
fn set_pick(design: &mut Design, pick: TierMeetPick) {
    design
        .apply_edit(Edit::SetTierMeetPick {
            index: LOWER_GIRDLE,
            pick: Some(pick),
        })
        .expect("a pick can retain a broken reference");
}

#[test]
fn a_tier_without_a_pick_says_who_chooses_its_corner() {
    let mut design = brilliant_session().design;
    let label = label(&design, LOWER_GIRDLE);

    // An explicit scale has no corner to pick: the row is empty.
    assert_eq!(
        meet_pick_row(&design, &[], LOWER_GIRDLE),
        MeetPickRow::default()
    );

    design
        .apply_edit(Edit::SetConstraint {
            index: LOWER_GIRDLE,
            constraint: MeetConstraint::MeetNamed(vec!["Girdle".into()]),
        })
        .expect("the lower girdle can meet the girdle");
    let row = meet_pick_row(&design, &[], LOWER_GIRDLE);
    assert_eq!(row.state, MeetPickRowState::None);
    assert_eq!(row.chip, "Shallowest of the names");
    assert_eq!(
        row.note,
        format!(
            "No corner picked: {label} meets the shallowest point where its named facets \
             meet."
        )
    );

    design
        .apply_edit(Edit::SetConstraint {
            index: LOWER_GIRDLE,
            constraint: MeetConstraint::MeetExisting,
        })
        .expect("the lower girdle can let the solver choose its meet");
    let row = meet_pick_row(&design, &[], LOWER_GIRDLE);
    assert_eq!(row.chip, "Chosen by the solver");
    assert_eq!(row.state.code(), 0);

    assert_eq!(meet_pick_row(&design, &[], 99), MeetPickRow::default());
}

#[test]
fn a_met_pick_names_the_corner_and_says_it_follows_it() {
    let (design, solved) = picked();
    let label = label(&design, LOWER_GIRDLE);
    let row = meet_pick_row(&design, &solved, LOWER_GIRDLE);
    assert_eq!(row.state, MeetPickRowState::Met);
    assert_eq!(row.state.code(), 1);
    assert_eq!(row.chip, "Girdle \u{b7} Pavilion Main");
    assert_eq!(
        row.note,
        format!(
            "{label} is cut until it reaches the corner where Girdle and Pavilion Main \
             meet. The pick follows that corner when angles change."
        )
    );
    // The tiers without a pick keep the plain row.
    assert_eq!(
        meet_pick_row(&design, &solved, PAVILION_MAIN).state,
        MeetPickRowState::None
    );
}

#[test]
fn a_met_pick_names_only_the_tiers_of_its_corner() {
    let (design, _) = picked();
    let mut session = EditorSession::with_history(design, History::new());
    let mut tier = session.design.tiers[LOWER_GIRDLE].clone();
    tier.constraint = MeetConstraint::MeetNamed(vec![
        "Girdle".to_string(),
        "Pavilion Main".to_string(),
        "Crown Main".to_string(),
    ]);
    session
        .apply(Edit::ModifyTier {
            index: LOWER_GIRDLE,
            tier,
        })
        .expect("the lower girdle can name three tiers");
    let solved = session.design.solve().expect("the picked design solves");
    let row = meet_pick_row(&session.design, &solved, LOWER_GIRDLE);
    assert_eq!(row.state, MeetPickRowState::Met);
    assert_eq!(row.chip, "Girdle \u{b7} Pavilion Main");
}

#[test]
fn a_legacy_labelled_corner_reads_the_codes_the_table_shows() {
    let (design, _) = picked();
    let mut session = EditorSession::with_history(design, History::new());
    for (index, name) in [(GIRDLE, "2"), (PAVILION_MAIN, "3")] {
        let mut tier = session.design.tiers[index].clone();
        tier.name = name.to_string();
        session
            .apply(Edit::ModifyTier { index, tier })
            .expect("the tier can be renamed");
    }
    let mut tier = session.design.tiers[LOWER_GIRDLE].clone();
    tier.constraint = MeetConstraint::MeetNamed(vec!["2".to_string(), "3".to_string()]);
    session
        .apply(Edit::ModifyTier {
            index: LOWER_GIRDLE,
            tier,
        })
        .expect("the lower girdle can meet the renamed tiers");
    let d = session.design;
    let solved = d.solve().expect("the renamed design solves");
    let girdle = label(&d, GIRDLE);
    let main = label(&d, PAVILION_MAIN);
    assert_ne!(girdle, "2");
    assert_ne!(main, "3");
    let row = meet_pick_row(&d, &solved, LOWER_GIRDLE);
    assert_eq!(row.state, MeetPickRowState::Met);
    assert_eq!(row.chip, format!("{girdle} \u{b7} {main}"));
    let mut lost = d;
    let mut removed = *lost
        .tier_meet_pick(LOWER_GIRDLE)
        .expect("the tier is picked");
    removed.facets[0].tier = TierId(9_999);
    set_pick(&mut lost, removed);
    let row = meet_pick_row(&lost, &solved, LOWER_GIRDLE);
    assert_eq!(row.state, MeetPickRowState::Lost);
    assert!(
        row.note.ends_with(&format!(
            "meets the shallowest point of {girdle} and {main} until you pick again."
        )),
        "{}",
        row.note
    );
}

#[test]
fn a_corner_cut_away_before_the_tier_says_the_tier_still_passes_through_the_point() {
    let (design, solved) = picked();
    let label = label(&design, LOWER_GIRDLE);
    let mut deeper = solved;
    deeper[LOWER_GIRDLE].mast += 0.02;
    let row = meet_pick_row(&design, &deeper, LOWER_GIRDLE);
    assert_eq!(row.state, MeetPickRowState::OffStone);
    assert_eq!(row.state.code(), 3);
    assert_eq!(row.chip, "corner cut away");
    assert_eq!(
        row.note,
        format!(
            "The picked corner is cut away before {label} is cut. {label} still passes \
             through that point, but there is no corner to stop at."
        )
    );
}

#[test]
fn a_lost_pick_says_why_and_what_the_tier_meets_instead() {
    let (mut design, solved) = picked();
    let label = label(&design, LOWER_GIRDLE);
    let stored = *design
        .tier_meet_pick(LOWER_GIRDLE)
        .expect("the tier is picked");
    let shallowest = format!(
        "{label} meets the shallowest point of Girdle and Pavilion Main until you pick again."
    );

    let mut removed = stored;
    removed.facets[0].tier = TierId(9_999);
    set_pick(&mut design, removed);
    let row = meet_pick_row(&design, &solved, LOWER_GIRDLE);
    assert_eq!(row.state, MeetPickRowState::Lost);
    assert_eq!(row.state.code(), 4);
    assert_eq!(row.chip, "corner lost");
    assert_eq!(
        row.note,
        format!(
            "The picked corner of {label} no longer exists: one of its tiers was removed. \
             {shallowest}"
        )
    );

    let mut facet_removed = stored;
    facet_removed.facets[0].index = 1.5;
    set_pick(&mut design, facet_removed);
    let row = meet_pick_row(&design, &solved, LOWER_GIRDLE);
    assert_eq!(row.state, MeetPickRowState::Lost);
    let first_tier = design
        .index_of_tier_id(stored.facets[0].tier)
        .expect("the tier exists");
    assert_eq!(
        row.note,
        format!(
            "The picked corner of {label} no longer exists: {} has no facet at index 1.50 any \
             more. {shallowest}",
            label_at(&tier_display_names(&design), first_tier)
        )
    );

    let girdle = design.tier_id_at(GIRDLE).expect("the tier has an id");
    let on_girdle = |index: f64| PickedFacet {
        tier: girdle,
        index,
    };
    set_pick(
        &mut design,
        TierMeetPick {
            facets: [on_girdle(0.0), on_girdle(6.0), on_girdle(12.0)],
        },
    );
    let row = meet_pick_row(&design, &solved, LOWER_GIRDLE);
    assert_eq!(row.state, MeetPickRowState::Lost);
    assert_eq!(
        row.note,
        format!(
            "The picked corner of {label} no longer exists: its facets no longer meet in one \
             point. {shallowest}"
        )
    );
}

/// The tiers a lost pick falls back to are named as the tier table shows them: an old-style
/// label reads as the tier's code, never as the raw name.
#[test]
fn a_lost_pick_names_the_tiers_it_meets_by_their_codes() {
    let (design, _) = picked();
    let mut session = EditorSession::with_history(design, History::new());
    for (index, name) in [(GIRDLE, "1"), (PAVILION_MAIN, "2")] {
        let mut tier = session.design.tiers[index].clone();
        tier.name = name.to_string();
        session
            .apply(Edit::ModifyTier { index, tier })
            .expect("the tier can be renamed");
    }
    let mut tier = session.design.tiers[LOWER_GIRDLE].clone();
    tier.constraint = MeetConstraint::MeetNamed(vec!["1".to_string(), "2".to_string()]);
    session
        .apply(Edit::ModifyTier {
            index: LOWER_GIRDLE,
            tier,
        })
        .expect("the lower girdle can meet the renamed tiers");
    let mut design = session.design;
    let solved = design.solve().expect("the renamed design solves");
    let codes = crate::tier_label::shown_tier_names(&design);
    let met = join_names(&[codes[GIRDLE].clone(), codes[PAVILION_MAIN].clone()]);
    assert_ne!(
        met, "1 and 2",
        "the two tiers show codes, not the typed names"
    );
    let mut removed = *design
        .tier_meet_pick(LOWER_GIRDLE)
        .expect("the tier is picked");
    removed.facets[0].tier = TierId(9_999);
    set_pick(&mut design, removed);
    let row = meet_pick_row(&design, &solved, LOWER_GIRDLE);
    assert_eq!(row.state, MeetPickRowState::Lost);
    let label = label(&design, LOWER_GIRDLE);
    assert_eq!(
        row.note,
        format!(
            "The picked corner of {label} no longer exists: one of its tiers was removed. \
             {label} meets the shallowest point of {met} until you pick again."
        )
    );
    assert!(!row.note.contains("1 and 2"), "{}", row.note);
}

/// A bare legacy letter the solver resolves to a crown tier is shown as that tier.
#[test]
fn a_lost_pick_shows_a_legacy_letter_as_the_crown_tier_it_names() {
    let (mut design, _) = picked();
    let crown = design
        .tiers
        .iter()
        .position(|tier| tier.name == "Crown Main")
        .expect("the round brilliant has a crown main");
    let mut renamed = design.tiers[crown].clone();
    renamed.name = "C1".to_string();
    design
        .apply_edit(Edit::ModifyTier {
            index: crown,
            tier: renamed,
        })
        .expect("the crown main can be renamed");
    design
        .apply_edit(Edit::SetConstraint {
            index: LOWER_GIRDLE,
            constraint: MeetConstraint::MeetNamed(vec!["Girdle".to_string(), "A".to_string()]),
        })
        .expect("the lower girdle can meet the girdle and a legacy letter");
    let mut pick = *design.tier_meet_pick(LOWER_GIRDLE).unwrap();
    pick.facets[0].tier = TierId(9_999);
    set_pick(&mut design, pick);
    let row = meet_pick_row(&design, &[], LOWER_GIRDLE);
    assert_eq!(row.state, MeetPickRowState::Lost);
    let label = label(&design, LOWER_GIRDLE);
    assert_eq!(
        row.note,
        format!(
            "The picked corner of {label} no longer exists: one of its tiers was removed. \
             {label} meets the shallowest point of Girdle and C1 until you pick again."
        )
    );
    assert!(!row.note.contains("Girdle and A"), "{}", row.note);
}

/// A tier whose Meets setting is the solver's own choice is told so, not given named facets.
#[test]
fn a_lost_pick_of_a_meet_existing_tier_says_the_solver_chooses() {
    let (mut design, _) = picked();
    let mut tier = design.tiers[LOWER_GIRDLE].clone();
    tier.constraint = MeetConstraint::MeetExisting;
    design
        .apply_edit(Edit::ModifyTier {
            index: LOWER_GIRDLE,
            tier,
        })
        .expect("the lower girdle can let the solver choose its meet");
    let dormant = meet_pick_row(&design, &[], LOWER_GIRDLE);
    assert_eq!(dormant.state, MeetPickRowState::Dormant);
    assert!(
        dormant
            .note
            .contains("no longer include Girdle and Pavilion Main.")
    );
    assert_eq!(
        meet_pick_row_while_solving(&design, &[], LOWER_GIRDLE),
        dormant
    );

    let mut pick = *design.tier_meet_pick(LOWER_GIRDLE).unwrap();
    pick.facets[0].tier = TierId(9_999);
    set_pick(&mut design, pick);
    let row = meet_pick_row(&design, &[], LOWER_GIRDLE);
    assert_eq!(meet_pick_row_while_solving(&design, &[], LOWER_GIRDLE), row);
    let solved = design.solve().expect("the solver chooses a meet");
    assert!(SolvedWalk::new(&design, &solved).is_some());
    assert_eq!(meet_pick_row(&design, &solved, LOWER_GIRDLE), row);
    assert_eq!(row.state, MeetPickRowState::Lost);
    let label = label(&design, LOWER_GIRDLE);
    assert_eq!(
        row.note,
        format!(
            "The picked corner of {label} no longer exists: one of its tiers was removed. \
             {label} meets the shallowest vertex the solver finds until you pick again."
        )
    );
    assert!(!row.note.contains("its named facets"), "{}", row.note);
}

#[test]
fn a_pick_with_a_removed_tier_is_lost_even_when_not_in_use() {
    let (mut design, _) = picked();
    let owner = design.tier_id_at(LOWER_GIRDLE).unwrap();
    design
        .apply_edit(Edit::SetConstraint {
            index: LOWER_GIRDLE,
            constraint: MeetConstraint::MeetExisting,
        })
        .unwrap();
    for index in [PAVILION_MAIN, GIRDLE] {
        design.apply_edit(Edit::RemoveTier { index }).unwrap();
        let current = design
            .index_of_tier_id(owner)
            .expect("the picking tier remains");
        let row = meet_pick_row(&design, &[], current);
        assert_eq!(row.state, MeetPickRowState::Lost);
        assert_eq!(row.chip, "corner lost");
        assert!(row.note.contains("one of its tiers was removed."));
        assert!(!row.note.contains("include ."));
        assert!(!row.note.contains("restore the names"));
        assert_eq!(meet_pick_row_while_solving(&design, &[], current), row);
        assert_eq!(meet_pick_row_from_states(&design, Some(&[]), current), row);
    }
}

#[test]
fn a_pick_the_meets_setting_no_longer_covers_is_not_in_use() {
    let (mut design, solved) = picked();
    design
        .apply_edit(Edit::SetConstraint {
            index: LOWER_GIRDLE,
            constraint: MeetConstraint::MeetNamed(vec!["Girdle".into()]),
        })
        .expect("the lower girdle can meet the girdle");
    let row = meet_pick_row(&design, &solved, LOWER_GIRDLE);
    assert_eq!(row.state, MeetPickRowState::Dormant);
    assert_eq!(row.state.code(), 2);
    assert_eq!(row.chip, "not in use");
    assert!(
        row.note
            .contains("no longer include Girdle and Pavilion Main. Clear the pick"),
        "{}",
        row.note
    );
}

#[test]
fn a_pick_whose_solve_has_not_landed_says_solving() {
    let mut session = brilliant_session();
    let before = session.design.solve().expect("every tier is pinned");
    let corner = session
        .design
        .pick_corners(&before, LOWER_GIRDLE)
        .expect("the stone closes")
        .into_iter()
        .find(|corner| corner.tiers == [GIRDLE, PAVILION_MAIN])
        .expect("the girdle and the mains form a corner");
    session
        .pick_meet_corner(LOWER_GIRDLE, &corner)
        .expect("the corner can be picked")
        .expect("the first pick makes an edit");
    let design = session.design;

    // Judged by the masts of the solve before the pick, the tier misses its corner.
    assert_eq!(
        meet_pick_row(&design, &before, LOWER_GIRDLE).state,
        MeetPickRowState::OffStone
    );
    // The row of those masts waits for the solve instead.
    let row = meet_pick_row_while_solving(&design, &before, LOWER_GIRDLE);
    assert_eq!(row.state, MeetPickRowState::Solving);
    assert_eq!(row.state.code(), 5);
    assert_eq!(row.chip, "Solving...");
    assert_eq!(row.chip, MEET_PICK_SOLVING_CHIP);
    assert_eq!(
        row.note,
        "The design is being solved. This row shows how the picked corner stands when the \
         solve is done."
    );
    // So does a row without masts, and one whose old masts happen to pass through the corner.
    assert_eq!(meet_pick_row_while_solving(&design, &[], LOWER_GIRDLE), row);
    let solved = design.solve().expect("the picked design solves");
    assert_eq!(
        meet_pick_row_while_solving(&design, &solved, LOWER_GIRDLE),
        row
    );
    // The masts of the pick's own solve give the row its state.
    assert_eq!(
        meet_pick_row(&design, &solved, LOWER_GIRDLE).state,
        MeetPickRowState::Met
    );
}

#[test]
fn what_the_masts_do_not_decide_reads_the_same_while_solving() {
    let (mut design, solved) = picked();
    let stored = *design
        .tier_meet_pick(LOWER_GIRDLE)
        .expect("the tier is picked");

    // A tier without a pick.
    assert_eq!(
        meet_pick_row_while_solving(&design, &solved, PAVILION_MAIN),
        meet_pick_row(&design, &solved, PAVILION_MAIN)
    );
    assert_eq!(
        meet_pick_row_while_solving(&design, &solved, 99),
        MeetPickRow::default()
    );

    // A lost pick.
    let mut removed = stored;
    removed.facets[0].tier = TierId(9_999);
    set_pick(&mut design, removed);
    let row = meet_pick_row_while_solving(&design, &solved, LOWER_GIRDLE);
    assert_eq!(row.state, MeetPickRowState::Lost);
    assert_eq!(row, meet_pick_row(&design, &solved, LOWER_GIRDLE));

    // A pick that is not in use.
    set_pick(&mut design, stored);
    design
        .apply_edit(Edit::SetConstraint {
            index: LOWER_GIRDLE,
            constraint: MeetConstraint::MeetNamed(vec!["Girdle".into()]),
        })
        .expect("the lower girdle can meet the girdle");
    let row = meet_pick_row_while_solving(&design, &solved, LOWER_GIRDLE);
    assert_eq!(row.state, MeetPickRowState::Dormant);
    assert_eq!(row, meet_pick_row(&design, &solved, LOWER_GIRDLE));
}

#[test]
fn the_blocked_reasons_name_the_tier() {
    let design = brilliant_session().design;
    let girdle = label(&design, GIRDLE);
    assert_eq!(
        meet_pick_blocked_text(&design, GIRDLE, MeetPickBlock::NothingCutBefore),
        format!("Nothing is cut before {girdle}, so there is no corner to pick.")
    );
    assert_eq!(
        meet_pick_blocked_text(&design, GIRDLE, MeetPickBlock::SizingTier),
        format!("{girdle} sets the stone's size and cannot meet a corner.")
    );
    let main = label(&design, PAVILION_MAIN);
    let text = meet_pick_blocked_text(&design, PAVILION_MAIN, MeetPickBlock::SoleBlockAnchor);
    assert_eq!(
        text,
        format!(
            "{main} is the only tier that sets the size of the pavilion. Give another \
             pavilion tier an exact scale value first."
        )
    );
}

fn unavailable() -> MeetPickRow {
    MeetPickRow {
        state: MeetPickRowState::Unavailable,
        chip: "Corner not checked".to_string(),
        note: "The picked corner needs a solved, closed stone. Check the design and solve again."
            .to_string(),
    }
}

fn assert_no_walk(design: &Design, solved: &[SolvedTier]) {
    let walk = SolvedWalk::new(design, solved);
    assert!(walk.is_none());
    assert_eq!(meet_pick_row(design, solved, LOWER_GIRDLE), unavailable());
    assert_eq!(
        meet_pick_row_in(design, walk.as_ref(), LOWER_GIRDLE),
        unavailable()
    );
    assert_eq!(
        meet_pick_rows_in(design, walk.as_ref())[LOWER_GIRDLE],
        unavailable()
    );
    let pending = meet_pick_row_while_solving(design, solved, LOWER_GIRDLE);
    assert_eq!(pending.state, MeetPickRowState::Solving);
    assert_eq!(pending.state.code(), 5);
    assert_eq!(pending.chip, "Solving...");
    assert_eq!(
        pending.note,
        "The design is being solved. This row shows how the picked corner stands when the \
         solve is done."
    );
}

#[test]
fn the_corner_is_unavailable_without_a_valid_walk_and_met_on_a_complete_walk() {
    let (design, solved) = picked();
    let walk = SolvedWalk::new(&design, &solved).unwrap();
    let met = meet_pick_row(&design, &solved, LOWER_GIRDLE);
    assert_eq!(met.state, MeetPickRowState::Met);
    assert_eq!(meet_pick_rows_in(&design, Some(&walk))[LOWER_GIRDLE], met);
    // Even a supplied list cannot confirm the pick if it lacks this tier.
    assert_eq!(
        meet_pick_row_from_states(&design, Some(&[]), LOWER_GIRDLE),
        unavailable()
    );
    let mut previous = solved.clone();
    previous[LOWER_GIRDLE].mast += 0.02;
    let pending = meet_pick_row_while_solving(&design, &previous, LOWER_GIRDLE);
    assert_eq!(pending.state, MeetPickRowState::Solving);
    assert_eq!(
        pending,
        meet_pick_row_while_solving(&design, &[], LOWER_GIRDLE)
    );
    let panel = meet_pick_panel(&design, &[], Some(LOWER_GIRDLE), false, None);
    assert_eq!(panel.state, 6);
    assert_eq!(panel.chip, "Corner not checked");
    assert_eq!(panel.note, unavailable().note);
    assert_eq!(meet_pick_row_in(&design, None, LOWER_GIRDLE), unavailable());
    assert_eq!(
        meet_pick_rows_in(&design, None)[LOWER_GIRDLE],
        unavailable()
    );
    let other = design.clone();
    assert_eq!(
        meet_pick_row_in(&other, Some(&walk), LOWER_GIRDLE),
        unavailable()
    );
    assert_eq!(
        meet_pick_rows_in(&other, Some(&walk))[LOWER_GIRDLE],
        unavailable()
    );
    assert_no_walk(&design, &[]);
    assert_no_walk(&design, &solved[..solved.len() - 1]);
    let mut failed = solved.clone();
    failed[0].strategy = pleochroma::geometry::meet_solver::SolveStrategy::Failed;
    assert_no_walk(&design, &failed);
    let mut nonfinite = solved.clone();
    nonfinite[0].mast = f64::NAN;
    assert_no_walk(&design, &nonfinite);
    let mut over = design.clone();
    let detached = over.tiers[1].detached.clone();
    over.apply_edit(Edit::SetIndices {
        index: 1,
        indices: (0..401).map(f64::from).collect(),
        detached,
    })
    .expect("the indices are finite");
    assert!(over.exceeds_plane_cap());
    assert_no_walk(&over, &solved);
}

#[test]
fn clearing_the_picked_indices_names_the_lost_facet() {
    let (mut design, solved) = picked();
    let pick = design.tier_meet_pick(LOWER_GIRDLE).unwrap();
    let facet = *pick.facets.iter().find(|f| f.index > 0.0).unwrap();
    let index = design.index_of_tier_id(facet.tier).unwrap();
    assert_eq!(
        meet_pick_row(&design, &solved, LOWER_GIRDLE).state,
        MeetPickRowState::Met
    );
    design
        .apply_edit(Edit::SetIndices {
            index,
            indices: Vec::new(),
            detached: Vec::new(),
        })
        .unwrap();
    let row = meet_pick_row(&design, &[], LOWER_GIRDLE);
    assert_eq!(row.state, MeetPickRowState::Lost);
    let name = label(&design, index);
    let cause = format!("{name} has no facet at index {:.0} any more", facet.index);
    assert!(row.note.contains(&cause), "{}", row.note);
    assert_eq!(
        meet_pick_row_while_solving(&design, &solved, LOWER_GIRDLE),
        row
    );
}

#[test]
fn missing_geometry_preserves_structural_pick_facts_and_target_precedence() {
    let (mut design, solved) = picked();
    let stored = *design.tier_meet_pick(LOWER_GIRDLE).unwrap();
    let mut invalid = stored;
    invalid.facets[0].index = 1.5;
    set_pick(&mut design, invalid);
    assert_eq!(
        meet_pick_row(&design, &[], LOWER_GIRDLE).state,
        MeetPickRowState::Lost
    );
    set_pick(&mut design, stored);
    let named = design.tiers[LOWER_GIRDLE].constraint.clone();
    design
        .apply_edit(Edit::SetConstraint {
            index: LOWER_GIRDLE,
            constraint: MeetConstraint::MeetNamed(vec!["Girdle".into()]),
        })
        .expect("the lower girdle can meet the girdle");
    assert_eq!(
        meet_pick_rows_in(&design, None)[LOWER_GIRDLE].state,
        MeetPickRowState::Dormant
    );
    design
        .apply_edit(Edit::SetConstraint {
            index: LOWER_GIRDLE,
            constraint: named,
        })
        .expect("the lower girdle takes back its meet");
    design
        .apply_edit(Edit::SetTierTarget {
            index: LOWER_GIRDLE,
            target: Some(pleochroma_cut_core::TierTarget::DepthMm(1.0)),
        })
        .expect("a depth target is usable");
    let row = meet_pick_row(&design, &solved, LOWER_GIRDLE);
    assert_eq!(row.state, MeetPickRowState::Dormant);
    assert_eq!(row.chip, "not in use");
    assert_eq!(
        row.note,
        "A target sets this tier's depth. Restore its named meets to use the picked corner."
    );
    assert_eq!(meet_pick_rows_in(&design, None)[LOWER_GIRDLE], row);
    assert_eq!(meet_pick_row_while_solving(&design, &[], LOWER_GIRDLE), row);
    set_pick(&mut design, invalid);
    let lost = meet_pick_row(&design, &[], LOWER_GIRDLE);
    assert_eq!(lost.state, MeetPickRowState::Lost);
    assert!(lost.note.contains("has no facet at index 1.50"));
    assert!(lost.note.ends_with("A target sets this tier's depth."));
    assert_eq!(
        meet_pick_row_while_solving(&design, &[], LOWER_GIRDLE),
        lost
    );
    design
        .apply_edit(Edit::SetTierMeetPick {
            index: LOWER_GIRDLE,
            pick: None,
        })
        .unwrap();
    assert_eq!(
        meet_pick_row(&design, &[], LOWER_GIRDLE),
        MeetPickRow::default()
    );
}
