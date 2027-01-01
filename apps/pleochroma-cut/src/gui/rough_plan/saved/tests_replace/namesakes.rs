//! Several saved plans of one name: which one a save replaces, what the question says, and that
//! the others stay.

use super::{
    PlanState, add_color, fresh_session, library_with_designs, plan_state, save_fresh,
    stone_choice,
};
use crate::{
    gui::rough_plan::saved::{
        fixtures::{plain_block, sample_layout, write},
        open::prepare_open,
        save::{prepare_save, snapshot},
        store,
        tests_db::{TestVault, load_saved, opened_session},
    },
    local_time::with_test_offset,
};
use pleochroma_cut_core::rough_plan::orientation::StoneChoice;

/// Stores a plan called `name` beside those that have the name already.
fn stored_at(db: &TestVault, name: &str, time: i64) -> i64 {
    let text = write(&plain_block(), &[sample_layout()]);
    db.lock()
        .expect("lock")
        .save_rough_plan(name, 1, &text, "s", time)
        .expect("stored")
}

/// What a save can change of a plan: everything but the list.
fn assert_untouched(after: &PlanState, before: &PlanState) {
    assert_eq!(after.stored, before.stored);
    assert_eq!(after.color, before.color);
    assert_eq!(after.photos, before.photos);
    assert_eq!(after.choices, before.choices);
}

#[test]
fn a_replace_leaves_the_other_plans_of_the_name_alone() {
    let db = library_with_designs();
    // Just after midnight UTC on the last day of September.
    for (second, id) in [1_790_726_401, 1_790_726_402, 1_790_726_403]
        .into_iter()
        .zip([1, 2, 3])
    {
        assert_eq!(stored_at(&db, "Aqua", second), id);
    }
    add_color(&db, 1);

    let prepared = prepare_save(
        &db,
        "Aqua",
        &snapshot(&fresh_session(), false).expect("snapshot"),
    )
    .expect("prepared");
    let question = |offset| with_test_offset(offset, || prepared.replacement_message());
    for (offset, date) in [(43_200, "2026-09-30"), (-43_200, "2026-09-29")] {
        let expected = format!(
            "3 saved plans are called \"Aqua\". Saving replaces the one from {date} with this layout; the others stay."
        );
        assert_eq!(question(offset), Some(expected));
    }
    let first = plan_state(&db, 1);
    let second = plan_state(&db, 2);
    let saved = prepared.commit(&db).expect("saved");
    assert_eq!(saved.revision.plan.id, 3);
    assert_eq!(
        load_saved(&db, 3).expect("stored").payload,
        saved.revision.plan.payload
    );
    assert_untouched(&plan_state(&db, 1), &first);
    assert_untouched(&plan_state(&db, 2), &second);

    // The source wins over the newer plans of its name.
    let third = plan_state(&db, 3);
    let mut session = opened_session(prepare_open(&db, 1).expect("opens"));
    session.history.overrides.set_stone_choice(
        0,
        0,
        StoneChoice {
            reason: "keep".into(),
            ..StoneChoice::default()
        },
    );
    let own = prepare_save(&db, "Aqua", &snapshot(&session, false).expect("snapshot"))
        .expect("prepared")
        .commit(&db)
        .expect("saved");
    assert_eq!(own.revision.plan.id, 1);
    let names = store::list_saved(&db).expect("listed");
    assert_eq!(names.iter().filter(|row| row.name == "Aqua").count(), 3);
    assert_untouched(&plan_state(&db, 2), &second);
    assert_untouched(&plan_state(&db, 3), &third);

    // Of two plans of one second the later row is replaced.
    let db = library_with_designs();
    let older = stored_at(&db, "Twin", 5);
    let newer = stored_at(&db, "Twin", 5);
    let untouched = plan_state(&db, older);
    let saved = prepare_save(
        &db,
        "Twin",
        &snapshot(&fresh_session(), false).expect("snapshot"),
    )
    .expect("prepared")
    .commit(&db)
    .expect("saved");
    assert_eq!(saved.revision.plan.id, newer);
    assert_untouched(&plan_state(&db, older), &untouched);
}

#[test]
fn a_namesake_that_appears_before_the_answer_stops_the_replace() {
    let db = library_with_designs();
    let id = save_fresh(&db, "Aqua");
    let prepare = || {
        prepare_save(
            &db,
            "Aqua",
            &snapshot(&fresh_session(), false).expect("snapshot"),
        )
        .expect("prepared")
    };
    let choose = |plan: i64| {
        db.lock()
            .expect("lock")
            .set_stone_choice(plan, &stone_choice(0, 1, true, ""))
            .expect("the choice is stored");
    };

    let prepared = prepare();
    let other = stored_at(&db, "Aqua", 5);
    let error = prepared.commit(&db).err().expect("another namesake");
    assert!(
        error.contains("The saved plans with this name changed. Review the replacement again"),
        "{error}"
    );

    let prepared = prepare();
    choose(id);
    let error = prepared.commit(&db).err().expect("the replaced plan changed");
    assert!(error.contains("Review the save again"), "{error}");

    let prepared = prepare();
    choose(other);
    let saved = prepared.commit(&db).expect("the namesake is not replaced");
    assert_eq!(saved.revision.plan.id, id);
}
