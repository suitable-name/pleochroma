//! Pairing of the shown results with the rough being edited.

use super::{
    StoredPlan, library, results_fit_rough, saved_plan, shown_plan, stored_plan_mesh_id,
};
use crate::gui::{
    rough_plan::{
        editor_link::pick_stone,
        obj_import::{C_SHAPE_OBJ, mesh_base_of},
        run::{ResultsSource, Screen, ShownPlan, store_new_list},
        saved::{
            fixtures::{plain_block, sample_layout, write},
            tests_db::library as saved_library,
        },
        session::Session,
        zoning_hooks::plan_of,
    },
    vault_desk,
    window_release::release_window_state,
};
use pleochroma_cut_core::rough_plan::{RoughBase, orientation::StoneChoice, shape::RoughModel};
use pleochroma_vault::db::sqlite::Database;
use std::sync::{Arc, Mutex};

fn hull(id: u64) -> RoughModel {
    RoughModel::new(
        RoughBase::Hull {
            id,
            x_mm: 10.0,
            y_mm: 8.0,
            z_mm: 6.0,
        },
        Vec::new(),
    )
}

fn loaded_session(plan_id: i64, mesh_id: u64) -> Session {
    let mut session = Session::default();
    session.history.model = hull(mesh_id);
    session.run.shown.plan_model = Some(hull(mesh_id));
    session.run.shown.source = ResultsSource::Loaded {
        plan_id,
        name: "Scan A".to_owned(),
        created_at: 1,
    };
    session
}

/// The loaded plan's id pairs with the editable rough only while that rough is the one the
/// plan was made for; replacing scan A by B ends the pairing, so a fit of B can never be saved
/// against A's plan (the id is never paired with whatever rough the planner holds).
#[test]
fn a_loaded_plan_pairs_with_its_own_rough_only() {
    let mut session = loaded_session(5, 1);
    assert!(results_fit_rough(&session));
    assert_eq!(shown_plan(&session), Some((5, "Scan A".to_owned())));

    session.history.model = hull(2);
    assert!(!results_fit_rough(&session));
    assert_eq!(shown_plan(&session), None, "scan B is not the plan's rough");

    session.history.model = hull(1);
    assert_eq!(
        shown_plan(&session),
        Some((5, "Scan A".to_owned())),
        "switching back restores the pairing"
    );
}

/// Results without a recorded model, and planned results that were never saved, belong to
/// no saved plan.
#[test]
fn results_without_a_plan_pair_with_no_saved_plan() {
    let mut session = loaded_session(5, 1);
    session.run.shown.plan_model = None;
    assert_eq!(shown_plan(&session), None);

    let mut planned = Session::default();
    planned.history.model = hull(1);
    planned.run.shown.plan_model = Some(hull(1));
    planned.run.shown.source = ResultsSource::Planned;
    assert_eq!(shown_plan(&planned), None);
}

/// Planned results of `plan_id`, saved here once at the results' current revision.
fn planned_and_saved(mesh_id: u64, plan_id: i64) -> Session {
    let vault = saved_library();
    let mut session = Session::default();
    session.history.model = hull(mesh_id);
    session.run.shown.plan_model = Some(hull(mesh_id));
    session.run.shown.material_name = "Aquamarine".to_owned();
    session.run.shown.layouts = vec![sample_layout()];
    session.run.publish_revision(false, 1);
    session
        .saved
        .bind_for_test(&vault, plan_id, &format!("Plan {plan_id}"), hull(mesh_id));
    let revision = session.run.revision;
    assert!(session.run.checkpoint(revision));
    session
}

/// Two plans with identical totals (the same layouts) are told apart by the saved plan
/// they were saved as, not by their numbers, and the mapping that colors and stone orientations
/// are read through (`plan_of`) follows it.
#[test]
fn two_plans_with_identical_totals_map_to_their_own_saved_plan() {
    let first = planned_and_saved(1, 7);
    let second = planned_and_saved(1, 8);
    assert_eq!(first.run.shown.layouts, second.run.shown.layouts, "identical totals");
    assert_eq!(shown_plan(&first), Some((7, "Plan 7".to_owned())));
    assert_eq!(shown_plan(&second), Some((8, "Plan 8".to_owned())));
    assert_eq!(plan_of(&second), Some((8, "Aquamarine".to_owned())));
}

#[test]
fn a_plan_saved_here_names_itself_in_the_hand_off() {
    let session = planned_and_saved(1, 7);
    assert_eq!(saved_plan(&session), Some((7, "Plan 7".to_owned())));
    assert_eq!(plan_of(&session), Some((7, "Aquamarine".to_owned())));
    let picked = pick_stone(&session, 0, 0).expect("a stone");
    assert_eq!(picked.plan_name.as_deref(), Some("Plan 7"));
}

#[test]
fn another_rough_ends_the_wizards_pairing_and_not_the_plans_name() {
    let mut session = loaded_session(5, 1);
    let paired = Some((5, "Scan A".to_owned()));
    let check = |session: &Session, wizard: Option<(i64, String)>| {
        assert_eq!(shown_plan(session), wizard);
        assert_eq!(saved_plan(session), Some((5, "Scan A".to_owned())));
        assert_eq!(plan_of(session).map(|(id, _)| id), Some(5));
    };
    check(&session, paired);
    session.history.model = hull(2);
    check(&session, None);
    session.run.shown.plan_model = None;
    check(&session, None);
}

#[test]
fn an_edit_keeps_planned_layouts_paired_with_their_save() {
    let choose = |session: &mut Session, choice: StoneChoice| {
        session
            .history
            .edit_overrides(|rules| rules.set_stone_choice(0, 0, choice));
        session.after_history();
    };
    for row in 0..4 {
        let mut session = planned_and_saved(1, 7);
        match row {
            0 => choose(
                &mut session,
                StoneChoice {
                    locked: true,
                    ..StoneChoice::default()
                },
            ),
            1 => choose(
                &mut session,
                StoneChoice {
                    reason: "A flaw".to_owned(),
                    ..StoneChoice::default()
                },
            ),
            2 => choose(
                &mut session,
                StoneChoice {
                    pose: 2,
                    ..StoneChoice::default()
                },
            ),
            _ => session.run.edit_revision(),
        }
        assert!(session.run.results_unsaved, "row {row}");
        assert_eq!(
            saved_plan(&session),
            Some((7, "Plan 7".to_owned())),
            "row {row}"
        );
        assert_eq!(
            plan_of(&session),
            Some((7, "Aquamarine".to_owned())),
            "row {row}"
        );
    }
}

/// The binding is the pairing: a save replaces it, a new list ends it and a cancelled run keeps
/// it.
#[test]
fn resaving_maps_the_new_save_and_a_new_list_drops_it() {
    let mut session = planned_and_saved(1, 7);
    session
        .saved
        .bind_for_test(&saved_library(), 9, "Plan 9", hull(1));
    let nine = Some((9, "Plan 9".to_owned()));
    assert_eq!(saved_plan(&session), nine);
    session.begin_result_run(Screen::default());
    assert_eq!(saved_plan(&session), None, "nothing is on screen");
    assert!(session.run.restore_replaced().is_some());
    assert_eq!(saved_plan(&session), nine);
    store_new_list(
        &mut session,
        ShownPlan {
            layouts: vec![sample_layout()],
            source: ResultsSource::Planned,
            ..ShownPlan::default()
        },
    );
    assert_eq!(saved_plan(&session), None);

    let mut cleared = planned_and_saved(1, 7);
    cleared.run.shown.layouts.clear();
    assert_eq!(saved_plan(&cleared), None);
    // Another rough ends the wizard's pairing only.
    let mut other = planned_and_saved(1, 7);
    other.history.model = hull(2);
    assert_eq!(saved_plan(&other), Some((7, "Plan 7".to_owned())));
    assert_eq!(shown_plan(&other), None);
    let mut unbound = planned_and_saved(1, 7);
    unbound.saved.forget_source();
    assert_eq!(shown_plan(&unbound), None);
    let mut detached = loaded_session(5, 1);
    detached.run.shown.source = ResultsSource::Detached;
    assert_eq!(shown_plan(&detached), None);
}

/// The wizard opens only over the library of the window: without one the planner says so.
#[test]
fn a_wizard_without_a_library_is_refused_with_a_sentence() {
    std::thread::spawn(|| {
        assert_eq!(library().err(), Some("The library is not open yet."));
        let db = Database::new(Some(":memory:")).expect("in-memory vault");
        vault_desk::install(&Arc::new(Mutex::new(db)));
        let vault = library().expect("the desk has the library");
        assert!(
            vault
                .write(|db| db.save_rough_plan("P", 1, "{}", "s", 1))
                .is_ok()
        );
        release_window_state();
    })
    .join()
    .expect("the thread ran through");
}

/// The Accept check reads the mesh a saved plan was made for from the plan's text; a plan that
/// is gone reads as absent, so Accept refuses instead of storing a color against nothing.
#[test]
fn the_mesh_of_a_stored_plan_is_read_from_its_text() {
    assert_eq!(stored_plan_mesh_id(None), Ok(StoredPlan::Gone));

    let block = write(&plain_block(), &[]);
    assert_eq!(stored_plan_mesh_id(Some(&block)), Ok(StoredPlan::NotMesh));

    let base = mesh_base_of(C_SHAPE_OBJ);
    let RoughBase::Hull { id, .. } = base else {
        panic!("an imported mesh is a hull, not {base:?}");
    };
    let scan = write(&RoughModel::new(base, Vec::new()), &[]);
    assert_eq!(stored_plan_mesh_id(Some(&scan)), Ok(StoredPlan::Mesh(id)));

    assert!(stored_plan_mesh_id(Some("not a plan")).is_err());
}
