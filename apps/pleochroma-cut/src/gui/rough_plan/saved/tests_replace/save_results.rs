//! What a save does to the session and the library: the binding after an edit or a partial save,
//! a source another window changed, and the Rough Color window's poses moving with the layouts.

use super::super::{
    fixtures::sample_layout,
    open::prepare_open,
    save::{prepare_save, snapshot, write_plan},
    source::{Landed, SaveLanding},
    tests_db::{load_saved, opened_session},
};
use super::{
    PlanState, add_color, fresh_session, library_with_designs, plan_state, save_fresh,
    stone_choice,
};
use crate::gui::{
    rough_colour::test_store::save_wizard_poses,
    rough_plan::{colour_link::shown_plan, session::Session},
};
use pleochroma_cut_core::rough_plan::orientation::StoneChoice;
use std::collections::BTreeMap;

const CHANGED_AQUA: &str = "\"Aqua\" was changed in another window. Save under another name to \
                            keep these layouts, or open it again.";

fn reason_choice(reason: &str) -> StoneChoice {
    StoneChoice {
        reason: reason.into(),
        ..StoneChoice::default()
    }
}

fn pose_choice(pose: u8) -> StoneChoice {
    StoneChoice {
        pose,
        ..StoneChoice::default()
    }
}

#[test]
fn a_save_that_ends_after_an_edit_still_binds_the_written_plan() {
    let db = library_with_designs();
    let id = save_fresh(&db, "Aqua");
    let mut session = opened_session(prepare_open(&db, id).expect("opens"));
    session.run.publish_revision(true, 1);
    let revision = session.run.revision;
    let asked = session.history.overrides.stones.clone();
    let taken = snapshot(&session, false).expect("snapshot");
    let committed = prepare_save(&db, "Aqua", &taken)
        .expect("prepared")
        .commit(&db)
        .expect("saved");
    let row = committed.revision.plan.clone();

    session
        .history
        .edit_overrides(|rules| rules.set_stone_choice(0, 0, reason_choice("late")));
    session.after_history();
    let landed = session.save_landed(SaveLanding {
        revision,
        complete: true,
        asked,
        committed,
    });

    assert_eq!(landed, Landed::Bound);
    assert!(session.run.results_unsaved);
    let source = session.saved.source.as_ref().expect("bound");
    assert_eq!(*source.row, row);
    let late = session.history.overrides.stone_choice(0, 0).expect("kept");
    assert_eq!(late.reason, "late");

    let taken = snapshot(&session, false).expect("snapshot");
    prepare_save(&db, "Aqua", &taken)
        .expect("the next save works")
        .commit(&db)
        .expect("saved");
    let opened = prepare_open(&db, id).expect("opens");
    let stored = opened.plan.overrides.stone_choice(0, 0).expect("stored");
    assert_eq!(stored.reason, "late");
}

/// Plan "Aqua" with three layouts, opened and shown as that saved plan.
fn three_layouts_opened(db: &super::super::tests_db::TestVault) -> (i64, Session) {
    let mut fresh = fresh_session();
    fresh.run.shown.layouts = vec![sample_layout(); 3];
    let id = write_plan(db, "Aqua", &snapshot(&fresh, false).expect("snapshot")).expect("saved");
    let mut session = opened_session(prepare_open(db, id).expect("opens"));
    assert!(shown_plan(&session).is_some());
    session.run.publish_revision(true, 3);
    session.run.keep = vec![true, false, true];
    (id, session)
}

/// Saves the starred layouts of `session` under `name` and lands the write.
fn save_starred(
    db: &super::super::tests_db::TestVault,
    session: &mut Session,
    name: &str,
) -> Landed {
    let revision = session.run.revision;
    let asked = session.history.overrides.stones.clone();
    let taken = snapshot(session, true).expect("snapshot");
    let committed = prepare_save(db, name, &taken)
        .expect("prepared")
        .commit(db)
        .expect("saved");
    session.save_landed(SaveLanding {
        revision,
        complete: false,
        asked,
        committed,
    })
}

#[test]
fn saving_two_of_three_over_their_plan_leaves_three_unsaved_layouts() {
    let db = library_with_designs();
    let (id, mut session) = three_layouts_opened(&db);

    assert_eq!(save_starred(&db, &mut session, "Aqua"), Landed::SourceLost);

    assert_eq!(prepare_open(&db, id).expect("opens").plan.layouts.len(), 2);
    assert!(session.run.results_unsaved);
    assert_eq!(shown_plan(&session), None);
    assert_eq!(session.run.shown.layouts.len(), 3);
    let taken = snapshot(&session, false).expect("snapshot");
    let all = prepare_save(&db, "All three", &taken)
        .expect("a new name is accepted")
        .commit(&db)
        .expect("saved");
    let opened = prepare_open(&db, all.revision.plan.id).expect("opens");
    assert_eq!(opened.plan.layouts.len(), 3);
}

#[test]
fn saving_a_selection_under_another_name_keeps_the_source() {
    let db = library_with_designs();
    let (id, mut session) = three_layouts_opened(&db);

    assert_eq!(
        save_starred(&db, &mut session, "Two of them"),
        Landed::Unchanged
    );

    assert_eq!(session.saved.source_plan(), Some((id, "Aqua")));
    assert!(!session.run.results_unsaved);
    assert_eq!(shown_plan(&session), Some((id, "Aqua".to_owned())));
    let taken = snapshot(&session, false).expect("snapshot");
    let again = prepare_save(&db, "Aqua", &taken)
        .expect("prepared")
        .commit(&db)
        .expect("saved");
    assert_eq!(again.revision.plan.id, id);
    assert_eq!(prepare_open(&db, id).expect("opens").plan.layouts.len(), 3);
}

/// Another window stores "Aqua" with another kerf.
fn change_elsewhere(db: &super::super::tests_db::TestVault, id: i64) {
    let stored = load_saved(db, id).expect("stored");
    let other = stored
        .payload
        .replacen("kerf_mm = 0.3", "kerf_mm = 0.4", 1);
    assert_ne!(other, stored.payload);
    db.lock()
        .expect("lock")
        .rename_saved_rough_plan(id, "Aqua", Some(&other), 9)
        .expect("changed elsewhere");
}

/// What the library holds for plan `id`, without the list of all plans.
fn rows_of(state: PlanState) -> impl PartialEq + std::fmt::Debug {
    (state.stored, state.color, state.photos, state.choices)
}

#[test]
fn a_plan_changed_elsewhere_can_be_saved_under_another_name() {
    let db = library_with_designs();
    let id = save_fresh(&db, "Aqua");
    add_color(&db, id);
    let mut session = opened_session(prepare_open(&db, id).expect("opens"));
    change_elsewhere(&db, id);
    session
        .history
        .overrides
        .set_stone_choice(0, 0, reason_choice("mine"));
    let taken = snapshot(&session, false).expect("snapshot");
    let before = rows_of(plan_state(&db, id));

    let refused = prepare_save(&db, "Aqua", &taken).err().expect("refused");
    assert_eq!(refused, CHANGED_AQUA);
    assert_eq!(rows_of(plan_state(&db, id)), before);

    let copy = prepare_save(&db, "Copy", &taken).expect("another name works");
    assert_eq!(
        copy.note.as_deref(),
        Some("The rough color was not copied, because \"Aqua\" was changed in another window.")
    );
    assert_eq!(copy.lost_source, None, "a released source is not a lost one");
    let new_id = copy.commit(&db).expect("saved").revision.plan.id;

    let opened = prepare_open(&db, new_id).expect("opens");
    let mine = opened.plan.overrides.stone_choice(0, 0).expect("choice");
    assert_eq!(mine.reason, "mine");
    let state = plan_state(&db, new_id);
    assert_eq!(state.color, None);
    assert_eq!(state.photos, [] as [pleochroma_vault::model::zoning::RoughColourPhotoRow; 0]);
    assert_eq!(rows_of(plan_state(&db, id)), before);
}

#[test]
fn a_changed_plan_without_a_color_leaves_no_note() {
    let db = library_with_designs();
    let id = save_fresh(&db, "Aqua");
    let session = opened_session(prepare_open(&db, id).expect("opens"));
    change_elsewhere(&db, id);
    let taken = snapshot(&session, false).expect("snapshot");
    let copy = prepare_save(&db, "Copy", &taken).expect("prepared");
    assert_eq!(copy.note, None);

    let db = library_with_designs();
    let id = save_fresh(&db, "Aqua");
    add_color(&db, id);
    let session = opened_session(prepare_open(&db, id).expect("opens"));
    let taken = snapshot(&session, false).expect("snapshot");
    let copy = prepare_save(&db, "Copy", &taken).expect("prepared");
    assert_eq!(copy.note, None);
    let new_id = copy.commit(&db).expect("saved").revision.plan.id;
    assert!(plan_state(&db, new_id).color.is_some());
}

#[test]
fn a_stone_choice_changed_elsewhere_blocks_only_the_plan_itself() {
    let db = library_with_designs();
    let id = save_fresh(&db, "Aqua");
    let mut session = opened_session(prepare_open(&db, id).expect("opens"));
    db.lock()
        .expect("lock")
        .set_stone_choice(id, &stone_choice(0, 2, false, "theirs"))
        .expect("choice");
    session
        .history
        .overrides
        .set_stone_choice(0, 0, pose_choice(3));
    let taken = snapshot(&session, false).expect("snapshot");

    let refused = prepare_save(&db, "Aqua", &taken).err().expect("refused");
    assert_eq!(refused, CHANGED_AQUA);
    let copy = prepare_save(&db, "Copy", &taken)
        .expect("prepared")
        .commit(&db)
        .expect("saved");
    let opened = prepare_open(&db, copy.revision.plan.id).expect("opens");
    let kept = opened.plan.overrides.stone_choice(0, 0).expect("choice");
    assert_eq!(kept.pose, 3);

    // Another stone than the one changed elsewhere: both choices are stored.
    let db = library_with_designs();
    let id = save_fresh(&db, "Aqua");
    let mut session = opened_session(prepare_open(&db, id).expect("opens"));
    db.lock()
        .expect("lock")
        .set_stone_choice(id, &stone_choice(0, 2, false, "theirs"))
        .expect("choice");
    session
        .history
        .overrides
        .set_stone_choice(0, 1, pose_choice(3));
    let taken = snapshot(&session, false).expect("snapshot");
    prepare_save(&db, "Aqua", &taken)
        .expect("prepared")
        .commit(&db)
        .expect("saved");
    let opened = prepare_open(&db, id).expect("opens");
    let theirs = opened.plan.overrides.stone_choice(0, 0).expect("theirs");
    assert_eq!(theirs.reason, "theirs");
    let ours = opened.plan.overrides.stone_choice(0, 1).expect("ours");
    assert_eq!(ours.pose, 3);
}

/// Plan "Two" with two layouts, a color and wizard poses for a stone of each.
fn two_colored_layouts(db: &super::super::tests_db::TestVault) -> i64 {
    let mut session = fresh_session();
    session.run.shown.layouts = vec![sample_layout(); 2];
    let id = write_plan(db, "Two", &snapshot(&session, false).expect("snapshot")).expect("saved");
    add_color(db, id);
    let database = db.lock().expect("lock");
    save_wizard_poses(&database, id, 0, &[1, 0, 0]);
    save_wizard_poses(&database, id, 1, &[0, 0, 3]);
    id
}

/// The starred layouts of one save and the wizard poses the new plan keeps.
struct StarredSave {
    name: &'static str,
    keep: [bool; 2],
    poses: BTreeMap<(u32, u32), u8>,
}

#[test]
fn a_starred_layout_keeps_the_orientations_chosen_for_it() {
    let db = library_with_designs();
    let id = two_colored_layouts(&db);
    let mut session = opened_session(prepare_open(&db, id).expect("opens"));
    let rows = [
        StarredSave {
            name: "Second",
            keep: [false, true],
            poses: BTreeMap::from([((0, 2), 3)]),
        },
        StarredSave {
            name: "Both",
            keep: [true, true],
            poses: BTreeMap::from([((0, 0), 1), ((1, 2), 3)]),
        },
    ];
    for StarredSave { name, keep, poses } in rows {
        session.run.keep = keep.to_vec();
        let taken = snapshot(&session, true).expect("snapshot");
        let prepared = prepare_save(&db, name, &taken).expect("prepared");
        assert!(prepared.keep_color, "{name}");
        let new_id = prepared.commit(&db).expect("saved").revision.plan.id;
        let opened = prepare_open(&db, new_id).expect("opens");
        assert_eq!(opened.wizard_poses, poses, "{name}");
        assert!(plan_state(&db, new_id).color.is_some(), "{name}");
    }
}

#[test]
fn only_a_starred_save_over_its_source_names_the_layouts_it_removes() {
    let db = library_with_designs();
    let id = two_colored_layouts(&db);
    save_fresh(&db, "Other");
    let mut session = opened_session(prepare_open(&db, id).expect("opens"));
    session.run.keep = vec![false, true];
    let taken = snapshot(&session, true).expect("snapshot");
    for (name, named) in [("Two", true), ("Other", false)] {
        let message = prepare_save(&db, name, &taken)
            .expect("prepared")
            .replacement_message()
            .expect("an existing plan is replaced");
        assert_eq!(
            message.contains(" The layout without a star is removed from it."),
            named,
            "{name}: {message}"
        );
    }
}

#[test]
fn another_material_leaves_color_and_poses_behind() {
    let db = library_with_designs();
    let id = two_colored_layouts(&db);
    let mut session = opened_session(prepare_open(&db, id).expect("opens"));
    session.run.shown.material_name = "Quartz".into();
    let taken = snapshot(&session, false).expect("snapshot");
    let prepared = prepare_save(&db, "Other stone", &taken).expect("prepared");
    assert!(!prepared.keep_color);
    let new_id = prepared.commit(&db).expect("saved").revision.plan.id;
    let opened = prepare_open(&db, new_id).expect("opens");
    assert!(opened.wizard_poses.is_empty());
    assert_eq!(plan_state(&db, new_id).color, None);
}
