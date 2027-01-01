use super::*;
use crate::{
    EditorSession,
    manipulate::dependents::MeetPlanError,
    test_support::named,
    tier_save::{other_tier_names_excluding, tests::tier, tier_save_edit},
};
use pleochroma_cut_core::{Edit, compute_tier_labels};

/// The Large Texas Star as the library opens it. Its file names the tiers 1, 2 (the
/// girdle), 3, 4, A and T, so the tier table shows P1, G1, P2, P3, C1 and T.
/// The file comes from the design library (`pleochroma_vault::test_designs`); `None` when it
/// is missing, and the test skips.
fn texas_star() -> Option<Design> {
    let asc = pleochroma_vault::test_designs::asc(
        pleochroma_vault::test_designs::TestDesign::LargeTexasStar,
    )?;
    Some(
        crate::loading::design_from_asc_text("texasstar.asc", &asc, None)
            .expect("the fixture parses")
            .design,
    )
}

/// A pavilion tier, a girdle, a crown tier and a table, none of them named: the tier table
/// shows P1, G1, C1 and T.
fn unnamed_design() -> Design {
    let asc = "GemCad 5.0\ng 96 0.0\ny 8 y\nI 1.54\n\
               a -41.000000 0.67000000 96 12 24 36 48 60 72 84\n\
               a -90.000000 1.00000000 96 12 24 36 48 60 72 84\n\
               a 35.000000 0.60000000 96 12 24 36 48 60 72 84\n\
               a 0.000000 0.35000000 96\n";
    crate::loading::design_from_asc_text("unnamed.asc", asc, None)
        .expect("the text parses")
        .design
}

/// A crown tier called `name` that meets `meets`, as the tier form hands it over.
fn crown_tier_meeting(name: &str, meets: &[&str]) -> ConstraintTier {
    let mut new = tier(name);
    new.angle_deg = 25.0;
    new.constraint = named(meets);
    new
}

#[test]
fn the_texas_star_is_shown_by_codes_that_differ_from_its_file_names() {
    let Some(design) = texas_star() else {
        return;
    };
    let names: Vec<&str> = design.tiers.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["1", "2", "3", "4", "A", "T"]);
    let codes: Vec<String> = compute_tier_labels(&design.tiers)
        .into_iter()
        .map(|label| label.code)
        .collect();
    assert_eq!(codes, ["P1", "G1", "P2", "P3", "C1", "T"]);
}

/// The defect: the solver's resolver alone reads `P3` as the pavilion tier named `3`, which
/// the table shows as P2, and knows no `P2` and no `C1` at all.
#[test]
fn a_meets_entry_names_the_tier_the_table_shows_under_it() {
    let Some(design) = texas_star() else {
        return;
    };
    assert_eq!(tier_shown_as(&design, "P1"), Some(0));
    assert_eq!(tier_shown_as(&design, "G1"), Some(1));
    assert_eq!(tier_shown_as(&design, "P2"), Some(2));
    assert_eq!(tier_shown_as(&design, "p3"), Some(3));
    assert_eq!(tier_shown_as(&design, "C1"), Some(4));
    assert_eq!(
        tier_shown_as(&design, "T"),
        None,
        "T is the table's own name"
    );
    assert_eq!(
        tier_shown_as(&design, "3"),
        None,
        "a name of its own always wins"
    );
    assert_eq!(tier_shown_as(&design, "P9"), None);
    assert_eq!(tier_shown_as(&design, " "), None);

    let typed = named(&["P2", "p3", "G1", "C1", "T", "PCP", "3"]);
    assert_eq!(
        meets_as_stored(&design, typed),
        named(&["3", "4", "2", "A", "T", "PCP"]),
        "each code becomes the tier's own name, and the repeat of 3 is dropped"
    );
    let stored = named(&["3", "4"]);
    assert_eq!(meets_as_stored(&design, stored.clone()), stored);
    assert_eq!(
        meets_as_stored(&design, MeetConstraint::MeetExisting),
        MeetConstraint::MeetExisting
    );
}

#[test]
fn a_saved_meets_list_reaches_the_tiers_the_table_shows() {
    let Some(design) = texas_star() else {
        return;
    };
    let mut session = EditorSession::fresh();
    session.design = design;
    let typed = vec!["P2".to_owned(), "P3".to_owned()];
    assert_eq!(
        crate::view_model::row_format::first_unresolved_meet_name(&session.design, &typed),
        None,
        "a code the table shows is no unknown facet"
    );
    let (at, edit) = tier_save_edit(
        &session.design,
        -1,
        crown_tier_meeting("Star", &["P2", "P3"]),
        None,
    )
    .unwrap();
    assert!(
        matches!(edit, Edit::AddTier { .. }),
        "every tier named has a name of its own, so nothing else changes: {edit:?}"
    );
    session.apply(edit).expect("the save applies");
    assert_eq!(at, 6);
    let saved = &session.design.tiers[at];
    assert_eq!(saved.constraint, named(&["3", "4"]));
    assert_eq!(
        saved.meet_target_indices(&session.design.tiers),
        [2, 3],
        "the tiers the table shows as P2 and P3"
    );
    // The file's own names are untouched, so its notes keep their meaning.
    let names: Vec<&str> = session.design.tiers[..6]
        .iter()
        .map(|t| t.name.as_str())
        .collect();
    assert_eq!(names, ["1", "2", "3", "4", "A", "T"]);
}

#[test]
fn the_meets_field_shows_a_stored_list_as_the_table_shows_the_tiers() {
    let Some(mut design) = texas_star() else {
        return;
    };
    assert_eq!(
        meets_as_shown(&design, &named(&["3", "4", "T", "1-3", "PCP"])),
        Some(named(&["P2", "P3", "T", "1-3", "PCP"])),
        "T is shown as it is named, and a compound entry stays as the file wrote it"
    );
    assert_eq!(meets_as_shown(&design, &named(&["T", "PCP"])), None);
    assert_eq!(
        meets_as_shown(&design, &MeetConstraint::ScaleReference(0.5)),
        None
    );
    // What the field shows reads back as what is stored.
    let stored = named(&["3", "4", "2", "A"]);
    let shown = meets_as_shown(&design, &stored).expect("four codes");
    assert_eq!(shown, named(&["P2", "P3", "G1", "C1"]));
    assert_eq!(meets_as_stored(&design, shown), stored);

    // The tier table's own row carries the shown list.
    design.tiers[4].constraint = named(&["3", "4"]);
    let rows = crate::view_model::rows::tier_items_stale(&design, 1.61);
    assert_eq!(rows[4].constraint_kind, 1);
    assert_eq!(rows[4].constraint_text, "P2, P3");
}

#[test]
fn a_tier_reached_only_by_its_code_is_named_by_the_save() {
    let mut session = EditorSession::fresh();
    session.design = unnamed_design();
    assert_eq!(tier_shown_as(&session.design, "C1"), Some(2));
    let typed = vec!["C1".to_owned(), "G1".to_owned(), "Nope".to_owned()];
    assert_eq!(
        crate::view_model::row_format::first_unresolved_meet_name(&session.design, &typed),
        Some("Nope".to_owned()),
        "a name that is neither a facet nor a shown code is still refused"
    );
    let (at, edit) = tier_save_edit(
        &session.design,
        -1,
        crown_tier_meeting("Star", &["C1", "G1"]),
        None,
    )
    .unwrap();
    assert!(
        matches!(&edit, Edit::Batch(steps) if steps.len() == 3),
        "{edit:?}"
    );
    session.apply(edit).expect("the save applies");
    assert_eq!(at, 4);
    let names: Vec<&str> = session
        .design
        .tiers
        .iter()
        .map(|t| t.name.as_str())
        .collect();
    assert_eq!(names, ["", "G1", "C1", "", "Star"]);
    assert_eq!(
        session.design.tiers[at].meet_target_indices(&session.design.tiers),
        [1, 2]
    );
    // One undo takes the new tier and both names back.
    session
        .undo()
        .expect("the undo applies")
        .expect("there was a step to undo");
    assert_eq!(session.design.tiers.len(), 4);
    assert!(session.design.tiers.iter().all(|t| t.name.is_empty()));
}

#[test]
fn a_name_field_that_shows_the_tiers_code_is_no_rename() {
    let Some(design) = texas_star() else {
        return;
    };
    let mut session = EditorSession::fresh();
    session.design = design;
    // The form of the tier labelled 3 shows P2 in its Name field; only the angle changed.
    let mut steeper = session.design.tiers[2].clone();
    steeper.name = "P2".to_owned();
    steeper.angle_deg = -68.0;
    let read = as_stored(&session.design, 2, steeper.clone());
    assert_eq!(read.name, "3");
    assert_eq!(as_stored(&session.design, 2, read.clone()), read);
    let (at, edit) = tier_save_edit(&session.design, 2, steeper, None).unwrap();
    assert!(
        matches!(edit, Edit::ModifyTier { index: 2, .. }),
        "{edit:?}"
    );
    session.apply(edit).expect("the save applies");
    assert_eq!(at, 2);
    let saved = &session.design.tiers[2];
    assert_eq!(saved.name, "3", "the label of the file stays");
    assert!((saved.angle_deg + 68.0).abs() < 1e-12);

    // Any other name is a rename, as before.
    let mut renamed = session.design.tiers[2].clone();
    renamed.name = "Star Point".to_owned();
    let (_, edit) = tier_save_edit(&session.design, 2, renamed, None).unwrap();
    session.apply(edit).expect("the rename applies");
    assert_eq!(session.design.tiers[2].name, "Star Point");

    // A tier without a name takes the code its form shows: a name lets others meet it.
    let unnamed = unnamed_design();
    let mut first = unnamed.tiers[0].clone();
    first.name = "P1".to_owned();
    assert_eq!(as_stored(&unnamed, 0, first).name, "P1");
    // A new tier is never read against a row.
    assert_eq!(as_stored(&unnamed, -1, tier("P1")).name, "P1");
}

#[test]
fn a_code_the_table_shows_is_taken_like_a_name() {
    let Some(design) = texas_star() else {
        return;
    };
    let all = other_tier_names_excluding(&design, -1);
    for taken in ["1", "2", "3", "4", "A", "T", "P1", "G1", "P2", "P3", "C1"] {
        assert!(all.iter().any(|name| name == taken), "{taken} in {all:?}");
    }
    // The row's own name and code are free for the row itself.
    let others = other_tier_names_excluding(&design, 2);
    assert!(
        !others.iter().any(|name| name == "3" || name == "P2"),
        "{others:?}"
    );
    assert!(others.iter().any(|name| name == "P3"));
}

#[test]
fn padded_legacy_meets_share_the_rows_code_and_restore_the_exact_token() {
    use crate::{test_support::tier_with_indices, tier_label::probe::count_computations};

    let mut session = EditorSession::fresh();
    for (index, (name, angle, constraint)) in [
        ("", -40.0, MeetConstraint::ScaleReference(0.5)),
        (" 2 ", -41.0, MeetConstraint::ScaleReference(0.6)),
        ("Alpha", -42.0, named(&[" 2 "])),
        ("Delta", -43.0, named(&[" 2 "])),
        ("P1", -44.0, MeetConstraint::ScaleReference(0.7)),
    ]
    .into_iter()
    .enumerate()
    {
        let tier = tier_with_indices(name, angle, &[0.0, 24.0], constraint);
        session.apply(Edit::AddTier { index, tier }).unwrap();
    }
    let design = &session.design;
    let (rows, computed) = count_computations(|| {
        crate::view_model::rows::tier_items_stale(design, design.effective_refractive_index())
    });
    assert_eq!(computed, 1);
    let names = ["P1", "P2", "Alpha", "Delta", "P1"];
    let shown: Vec<_> = rows.iter().map(|row| row.name.as_str()).collect();
    assert_eq!(shown, names);
    assert_eq!(crate::retarget::plan::tier_display_names(design), names);
    assert_eq!(tier_shown_as(design, "P1"), None);
    assert_eq!(tier_shown_as(design, "P2"), Some(1));
    for index in [2, 3] {
        assert_eq!(design.facet_meets(index).unwrap(), [1]);
        assert_eq!(rows[index].constraint_text, "P2");
        assert_eq!(rows[index].meet_partners_text, "meets tier 2 (P2)");
    }

    let mut target = design.tiers[1].clone();
    target.name.clone_from(&rows[1].name);
    assert_eq!(as_stored(design, 1, target).name, " 2 ");
    let mut follower = design.tiers[2].clone();
    follower.constraint = named(&[&rows[2].constraint_text]);
    assert_eq!(as_stored(design, 2, follower.clone()), design.tiers[2]);
    assert_eq!(meets_as_shown(design, &named(&["2"])), None);

    let mut shadowed = design.clone();
    shadowed.tiers[4].name = "P2".into();
    assert_eq!(tier_shown_as(&shadowed, "P2"), None);
    assert_eq!(meets_as_shown(&shadowed, &named(&[" 2 "])), None);
    assert_eq!(meets_as_stored(&shadowed, named(&["P2"])), named(&["P2"]));

    // The raw token still binds row 2 here, but the trimmed spelling would bind row 1.
    let mut ambiguous = design.clone();
    ambiguous.tiers[0].name = "2".into();
    assert_eq!(ambiguous.facet_meets(2).unwrap(), [1]);
    let mut other = ambiguous.tiers[4].clone();
    other.angle_deg = -44.25;
    assert_eq!(
        tier_save_edit(&ambiguous, 4, other, None).unwrap_err(),
        MeetPlanError::Binding {
            index: 2,
            token: " 2 ".into(),
        }
    );

    let before = design.clone();
    follower.angle_deg = -42.5;
    let (at, edit) = tier_save_edit(design, 2, follower, None).unwrap();
    assert_eq!(at, 2);
    session.apply(edit).unwrap();
    assert_eq!(session.design.tiers[1].name, " 2 ");
    assert_eq!(session.design.tiers[2].angle_deg, -42.5);
    assert_eq!(session.design.tier_ids, before.tier_ids);
    for index in [2, 3] {
        assert_eq!(session.design.tiers[index].constraint, named(&[" 2 "]));
        assert_eq!(session.design.facet_meets(index).unwrap(), [1]);
    }
    session.undo().unwrap().unwrap();
    assert_eq!(session.design, before);
}

#[test]
fn padded_aliases_take_precedence_over_shown_codes_without_changing_the_source() {
    use crate::tier_save::concave_name_clash;

    let mut design = unnamed_design();
    design.tiers[0].name = "  c1 / / Star Point /  ".into();
    design.tiers[1].name = " /  / ".into();
    let before = design.clone();
    assert_eq!(first_tier_named(&design, "C1"), Some(0));
    assert_eq!(first_tier_named(&design, "Star Point"), Some(0));
    assert_eq!(first_tier_named(&design, ""), None);
    assert_eq!(tier_shown_as(&design, " C1 "), None);
    assert!(concave_name_clash(&design, None, " C1 ").is_some());
    assert!(concave_name_clash(&design, None, " star point ").is_some());
    let names = other_tier_names_excluding(&design, 2);
    assert!(names.iter().any(|name| name == "c1"));
    assert!(names.iter().any(|name| name == "Star Point"));
    assert!(names.iter().all(|name| !name.trim().is_empty()));
    assert_eq!(design, before);
}

#[test]
fn an_automatic_name_cannot_capture_an_imported_meet_or_be_taken_by_the_saved_row() {
    let mut session = EditorSession::fresh();
    session.design = unnamed_design();
    session.design.tiers[3].imported_meet = Some(named(&["C1"]));
    let before = session.design.clone();
    let generation = session.current_generation();
    for index in [-1, 0] {
        let saved = crown_tier_meeting("Star", &["C1"]);
        assert_eq!(
            tier_save_edit(&session.design, index, saved, Some(0)).unwrap_err(),
            MeetPlanError::Binding {
                index: 3,
                token: "C1".into()
            }
        );
    }
    assert_eq!(session.design, before);
    assert_eq!(session.design.tier_ids, before.tier_ids);
    assert_eq!(session.current_generation(), generation);

    let design = unnamed_design();
    let saved = crown_tier_meeting("Star/c1", &["c1"]);
    assert_eq!(
        tier_save_edit(&design, -1, saved, Some(0)).unwrap_err(),
        MeetPlanError::Binding {
            index: 1,
            token: "C1".into()
        }
    );
}
