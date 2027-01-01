use super::*;
use crate::gui::rough_plan::{
    editing::undo_shape,
    editor_link::tests::memory_db,
    host::{close_planner_window, host_for_test},
    plan_color::PlanColor,
    run::Screen,
    saved::fixtures::{plain_block, sample_layout, settings},
};
use pleochroma_cut_core::{
    crystal_axis::CrystalOrientation,
    rough_plan::{
        PlanSettings, RoughBase, RoughModel, fit::DesignHull, job::FreeKit,
        orientation::PlanSettingsOverrides, saved::fixtures::exact_fit_layout_in,
    },
};
use pleochroma_editor::rough_planner::axis::{
    landing::commit_turn, state::FreeEdit, stone::NO_FIT_NOTE,
};
use pleochroma_vault::{
    db::sqlite::Database,
    model::{
        entry::FacetingDiagramEntry,
        solid_extents::{SolidExtents, SolidExtentsSource},
        solid_hull::SolidHull,
    },
};
use slint::Model;
use std::sync::Mutex;

mod landing;
mod window;

/// A session that shows `layouts`, planned as they are.
fn shown(layouts: &[RoughLayout]) -> Session {
    let mut session = Session::default();
    session.run.shown.base = layouts.to_vec();
    session.run.shown.layouts = layouts.to_vec();
    session
}

/// The kit for turning a cube by hand in a 10 mm cube of rough.
pub(in crate::gui::rough_plan) fn cube_kit() -> FreeKit {
    let corner = |bit: usize, at: usize| if (bit >> at) & 1 == 0 { -1.0 } else { 1.0 };
    FreeKit {
        hull: DesignHull {
            entry_id: 1,
            volume: 8.0,
            width: 2.0,
            vertices: (0..8)
                .map(|b| [corner(b, 0), corner(b, 1), corner(b, 2)])
                .collect(),
        },
        region: vec![
            (DVec3::X, 10.0),
            (DVec3::NEG_X, 0.0),
            (DVec3::Y, 10.0),
            (DVec3::NEG_Y, 0.0),
            (DVec3::Z, 10.0),
            (DVec3::NEG_Z, 0.0),
        ],
        ctx: None,
        settings: settings(),
        model_volume_mm3: 1000.0,
        tail: Vec::new(),
        offset_mm: [0.0; 3],
    }
}

/// Makes `session` show one layout of one stone as a new list, with that stone under the hand.
pub(in crate::gui::rough_plan) fn start_turn(session: &mut Session) {
    let layout = exact_fit_layout_in(&plain_block());
    session.run.shown.base = vec![layout.clone()];
    session.run.shown.layouts = vec![layout];
    session.run.publish_revision(true, 1);
    session.axis.free = Some(FreeEdit {
        results: session.run.revision.identity(),
        key: StoneKey {
            result: 0,
            stone: 0,
        },
        kit: cube_kit(),
    });
}

/// A session without a window that has a turn under way.
fn turning_session() -> Session {
    let mut session = Session::default();
    start_turn(&mut session);
    session
}

/// Puts `layout` into the history as the changed layout of result `result`.
fn store(session: &mut Session, result: u32, layout: RoughLayout) {
    session.history.edit_stones(|_, edits| {
        edits.insert(result, layout);
    });
    session.after_history();
}

/// Whether a fresh turn still goes on, with `selected` chosen in the window, after `change`.
fn goes_on_after(change: impl FnOnce(&mut Session), selected: i32) -> bool {
    let mut session = turning_session();
    change(&mut session);
    turn_goes_on(&session, selected)
}

/// The choice of a locked stone.
fn lock() -> StoneChoice {
    StoneChoice {
        locked: true,
        ..StoneChoice::default()
    }
}

#[test]
fn a_turn_goes_on_until_the_cutter_ends_it() {
    assert!(goes_on_after(|_| {}, 0), "nothing changed");
    assert!(
        goes_on_after(|session| session.history.revision += 1, 0),
        "another count of edits"
    );
    assert!(
        goes_on_after(|session| session.run.edit_revision(), 0),
        "the content of the list was edited"
    );
    let finished_drag = |session: &mut Session| {
        let mut moved = session.run.shown.layouts[0].clone();
        moved.stones[0].pose.center_mm[0] += 0.5;
        session.history.edit_stones(|_, edits| {
            edits.insert(0, moved);
        });
        session.after_history();
    };
    assert!(goes_on_after(finished_drag, 0), "a finished drag");
    assert!(
        goes_on_after(
            |session| session.history.overrides.set_stone_choice(0, 1, lock()),
            0
        ),
        "another stone is locked"
    );
    assert!(!goes_on_after(|_| {}, 1), "another layout");
    assert!(!goes_on_after(|_| {}, -1), "no layout");
    let another_list = |session: &mut Session| {
        let old = session.run.revision.identity();
        session.begin_result_run(Screen::default());
        session.run.shown.layouts = vec![exact_fit_layout_in(&plain_block())];
        session.run.publish_revision(true, 1);
        session.axis.free = Some(FreeEdit {
            results: old,
            key: StoneKey {
                result: 0,
                stone: 0,
            },
            kit: cube_kit(),
        });
        assert_ne!(session.run.revision.identity(), old);
    };
    assert!(!goes_on_after(another_list, 0), "another list");
    assert!(
        !goes_on_after(
            |session| session.history.overrides.set_stone_choice(0, 0, lock()),
            0
        ),
        "the stone is locked"
    );
    assert!(
        !goes_on_after(|session| session.axis.free = None, 0),
        "no stone is turned"
    );
}

#[test]
fn a_turn_that_moved_nothing_is_no_edit() {
    let mut session = turning_session();
    let commit = |session: &mut Session| {
        let committed = committed_layout(session, 0).expect("a layout").clone();
        let shown = session.run.shown.layouts[0].clone();
        commit_turn(
            &mut session.history,
            &committed,
            &shown,
            StoneKey {
                result: 0,
                stone: 0,
            },
        )
    };
    assert!(!commit(&mut session), "as planned");
    let planned = session.run.shown.layouts[0].clone();
    session.run.shown.layouts[0].stones[0].pose.center_mm[0] += 0.5;
    assert!(commit(&mut session), "moved from the planned one");
    assert!(!commit(&mut session), "as edited");
    session.run.shown.layouts[0] = planned;
    assert!(commit(&mut session), "moved from the edited one");
}

#[test]
fn a_typed_reason_is_kept_by_lock_and_by_plan() {
    use crate::gui::rough_plan::{
        settle::{settle_inputs, settle_typed},
        test_host,
    };

    pleochroma_cut_ui_units::on_ui_thread(|| {
        let (_main, host) = host_for_test(&memory_db());
        test_host::sapphire(&host);
        test_host::block(&host, ["40", "30", "25"]);
        test_host::axis(&host, 10.0, 0.0);
        test_host::layout(&host);
        let model = host.window.global::<RoughPlanModel>();
        let row = || host.stone_rows.row_data(0).expect("a row");
        let drafts = || host.session.borrow().texts.reasons.clone().take().len();

        model.invoke_stone_reason_edited(0, "avoids a crack".into());
        assert_eq!(row().reason.as_str(), "avoids a crack");
        assert_eq!(drafts(), 1);
        // Rows that are built again still show the draft.
        crate::gui::rough_plan::axis::sync(&host);
        assert_eq!(row().reason.as_str(), "avoids a crack");
        model.invoke_stone_action(0, ACTION_LOCK, "".into());
        assert!(row().locked);
        assert_eq!(row().reason.as_str(), "avoids a crack");
        assert_eq!(drafts(), 0);

        model.invoke_stone_reason_edited(0, "avoids a crack at the tip".into());
        assert_eq!(settle_inputs(&host), Ok(()));
        assert_eq!(
            locked_reasons_for_plan(&host),
            ["avoids a crack at the tip"]
        );
        model.invoke_undo_shape();
        assert_eq!(row().reason.as_str(), "avoids a crack");

        let before = row();
        model.invoke_stone_reason_edited(9, "x".into());
        assert_eq!(settle_typed(&host), Ok(()));
        assert_eq!(drafts(), 0);
        assert_eq!(row(), before);

        // The draft of a stone that is gone by now is dropped.
        let gone = StoneKey {
            result: 0,
            stone: 9,
        };
        host.session
            .borrow_mut()
            .texts
            .reasons
            .type_into(gone, "x");
        assert_eq!(settle_typed(&host), Ok(()));
        assert_eq!(drafts(), 0);
        assert_eq!(row(), before);
        close_planner_window();
    });
}

#[test]
fn a_press_without_a_turn_leaves_the_history_alone() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let (_main, host) = host_for_test(&memory_db());
        start_turn(&mut host.session.borrow_mut());
        let model = host.window.global::<RoughPlanModel>();
        model.set_selected_result(0);
        crate::gui::rough_plan::axis::sync(&host);
        let (unsaved, revision) = {
            let session = host.session.borrow();
            (session.run.results_unsaved, session.history.revision)
        };

        finish_turn(&host);
        {
            let session = host.session.borrow();
            assert!(session.history.edits.is_empty());
            assert!(session.history.overrides.stones.is_empty());
            assert_eq!(session.run.results_unsaved, unsaved);
            assert_eq!(session.history.revision, revision);
        }
        assert!(!model.get_can_undo());
        assert_eq!(model.get_free_stone(), 0);

        let moved = {
            let mut session = host.session.borrow_mut();
            session.run.shown.layouts[0].stones[0].pose.center_mm[0] += 0.5;
            session.run.shown.layouts[0].clone()
        };
        finish_turn(&host);
        let after = {
            let session = host.session.borrow();
            assert_eq!(session.history.edits[&0], moved);
            let choice = session
                .history
                .overrides
                .stone_choice(0, 0)
                .expect("a choice");
            assert_eq!(choice.free_pose, Some(moved.stones[0].pose));
            assert_eq!(choice.pose, 0);
            session.history.revision
        };
        assert!(model.get_can_undo());
        assert_eq!(model.get_free_stone(), 0);

        finish_turn(&host);
        assert_eq!(host.session.borrow().history.revision, after);
        host.session.borrow_mut().axis.free = None;
        finish_turn(&host);
        assert_eq!(host.session.borrow().history.revision, after);
        close_planner_window();
    });
}

#[test]
fn two_refits_of_one_layout_both_stay() {
    let mut session = shown(&[sample_layout()]);
    let mut first = session.run.shown.layouts[0].clone();
    first.stones[0].carat = 9.0;
    store(&mut session, 0, first);
    assert_eq!(session.run.shown.layouts[0].stones[0].carat, 9.0);

    let mut second = session.run.shown.layouts[0].clone();
    second.stones[1].carat = 8.0;
    store(&mut session, 0, second);
    for layout in [&session.history.edits[&0], &session.run.shown.layouts[0]] {
        assert_eq!(layout.stones[0].carat, 9.0);
        assert_eq!(layout.stones[1].carat, 8.0);
    }
    assert_eq!(session.run.shown.base[0], sample_layout());
}

#[test]
fn undo_and_redo_carry_the_shown_layout_along() {
    let mut session = shown(&[sample_layout(), sample_layout()]);
    let mut changed = sample_layout();
    changed.stones[0].carat = 9.0;
    store(&mut session, 1, changed.clone());

    assert!(session.history.undo_step());
    session.after_history();
    assert_eq!(session.run.shown.layouts[1], session.run.shown.base[1]);

    assert!(session.history.redo_step());
    session.after_history();
    assert_eq!(session.run.shown.layouts[1], changed);
    assert_eq!(session.run.shown.layouts[0], sample_layout());

    let both = session.run.shown.layouts.clone();
    assert!(session.history.edit_overrides(|overrides| overrides.set_stone_choice(
        0,
        0,
        StoneChoice {
            locked: true,
            ..StoneChoice::default()
        },
    )));
    session.after_history();
    assert_eq!(session.run.shown.layouts, both);

    let revision = session.run.revision;
    session.after_history();
    assert_eq!(session.run.shown.layouts, both);
    assert_eq!(session.run.revision, revision);

    let open = session.saved.open_seq;
    session.history.model = plain_block();
    session.history.commit();
    session.after_history();
    assert_eq!(session.run.shown.layouts, both);
    assert_eq!(session.saved.open_seq, open + 1);
}

#[test]
fn layouts_without_a_planned_one_are_left_alone() {
    let mut empty = Session::default();
    store(&mut empty, 0, sample_layout());
    assert_eq!(empty.run.shown.layouts, [] as [pleochroma_cut_core::rough_plan::RoughLayout; 0]);

    let mut other = sample_layout();
    other.total_carat += 1.0;
    let mut session = shown(&[sample_layout()]);
    session.run.shown.layouts.push(other.clone());
    let mut changed = sample_layout();
    changed.stones[0].carat = 9.0;
    store(&mut session, 0, changed);
    assert_eq!(session.run.shown.layouts[1], other);

    let mut dragged = shown(&[sample_layout()]);
    dragged.run.shown.layouts[0].stones[0].carat = 7.0;
    assert!(dragged.history.edit_overrides(|overrides| overrides.set_stone_choice(
        0,
        0,
        StoneChoice {
            reason: "crack".into(),
            ..StoneChoice::default()
        },
    )));
    dragged.after_history();
    assert_eq!(dragged.run.shown.layouts[0], dragged.run.shown.base[0]);
}

/// The plan locks the piece the history holds, also while the shown layout differs from it.
#[test]
fn a_plan_locks_the_layout_the_history_holds() {
    let planned = sample_layout();
    let mut refit = planned.clone();
    refit.stones[0].piece_size_mm = [9.0, 8.0, 7.0];
    let mut session = Session::default();
    session.run.shown.base = vec![planned.clone()];
    session.run.shown.layouts = vec![planned.clone()];
    assert_eq!(committed_layout(&session, 0), Some(&planned));
    session.history.edits.insert(0, refit.clone());
    assert_eq!(committed_layout(&session, 0), Some(&refit));
    assert_eq!(committed_layout(&session, 1), None);

    let mut shown_only = Session::default();
    shown_only.run.shown.layouts = vec![planned.clone()];
    assert_eq!(committed_layout(&shown_only, 0), Some(&planned));
}

/// A locked stone is found in the selected result only, and a pose is no lock.
#[test]
fn a_result_keeps_stones_when_one_of_them_is_locked() {
    let mut session = Session::default();
    assert!(!result_keeps_stones(&session, 0), "no result at all");
    session.run.shown.layouts = vec![sample_layout()];
    assert!(!result_keeps_stones(&session, -1), "nothing selected");
    assert!(!result_keeps_stones(&session, 0), "no choice");
    session.history.overrides.set_stone_choice(
        0,
        0,
        StoneChoice {
            pose: 2,
            ..StoneChoice::default()
        },
    );
    assert!(!result_keeps_stones(&session, 0), "a pose only");
    session.history.overrides.set_stone_choice(
        0,
        0,
        StoneChoice {
            locked: true,
            ..StoneChoice::default()
        },
    );
    assert!(result_keeps_stones(&session, 0));
    assert!(!result_keeps_stones(&session, 1), "no such result");
    assert!(!result_keeps_stones(&session, -1), "nothing selected");
}

/// The answer of a re-fit whose worker could not measure the rough.
fn refitted(stone: PlacedStone) -> Refitted {
    Refitted {
        stone,
        rough_volume_mm3: None,
    }
}

/// A library with one design: a box of width 2, length 3 and height 2 model units.
fn boxed_design() -> (Mutex<Database>, i64) {
    let db = Database::new(Some(":memory:")).expect("a vault");
    let entry = FacetingDiagramEntry {
        title: "Box".into(),
        url: "local://box.asc".into(),
        design_id: String::new(),
    };
    let id = db
        .save_diagram_entry(&entry, "local-import")
        .expect("saved");
    let corner = |bit: usize, at: usize, half: f32| if (bit >> at) & 1 == 0 { -half } else { half };
    let hull = SolidHull {
        vertices: (0..8)
            .map(|b| [corner(b, 0, 1.0), corner(b, 1, 1.0), corner(b, 2, 1.5)])
            .collect(),
    };
    let extents = SolidExtents {
        width_caliper: 2.0,
        length_caliper: 3.0,
        width_axis: 2.0,
        length_axis: 3.0,
        height: 2.0,
        volume: 12.0,
    };
    db.save_solid_extents_and_hull(
        id,
        Some(extents),
        SolidExtentsSource::DesignFile,
        Some(&hull),
        1,
    )
    .expect("cached");
    (Mutex::new(db), id)
}

/// The re-fit job of a stone that fills a block of 10 x 6 x 8 mm.
fn block_job(entry_id: i64, min_width_mm: f64) -> StoneJob {
    let before = PlacedStone {
        piece_origin_mm: [0.0; 3],
        piece_size_mm: [10.0, 6.0, 8.0],
        ..sample_layout().stones[0]
    };
    StoneJob {
        before,
        entry_id,
        model: RoughModel::new(
            RoughBase::Block {
                x_mm: 10.0,
                y_mm: 6.0,
                z_mm: 8.0,
            },
            Vec::new(),
        ),
        settings: PlanSettings {
            max_designs: 1,
            max_stones: 1,
            kerf_mm: 0.0,
            allowance_mm: 0.0,
            skin_mm: 0.0,
            min_width_mm,
            specific_gravity: 4.0,
        },
        rough: None,
        rules: PlanSettingsOverrides::default(),
        material: "Sapphire".into(),
        tail: Vec::new(),
        tail_local: Vec::new(),
    }
}

#[test]
fn the_worker_brings_the_stone_and_the_volume() {
    let (db, id) = boxed_design();

    let found = refit_on_worker(&db, &block_job(id, 5.0)).expect("a stone fits");
    assert!((found.stone.pose.mm_per_unit - 3.0).abs() < 1e-3, "{found:?}");
    assert!((found.stone.volume_mm3 - 324.0).abs() < 1e-3, "{found:?}");
    let volume = found.rough_volume_mm3.expect("the rough is measured");
    assert!((volume - 480.0).abs() < 1e-6, "{volume}");

    let none = refit_on_worker(&db, &block_job(id, 50.0)).expect_err("too small");
    assert_eq!(none, NO_FIT_NOTE);

    let gone = refit_on_worker(&db, &block_job(id + 999, 5.0)).expect_err("no design");
    assert_eq!(
        gone,
        "This design has no usable measurement; plan again to measure it."
    );
}

#[test]
fn the_planners_pose_is_handed_on_only_when_the_color_turned_the_stone() {
    let planned = sample_layout().stones[0].pose;
    for (poses, stone, expected) in [
        (vec![((0, 0), 2)], 0, Some(planned)),
        (vec![((0, 0), 0)], 0, None),
        (Vec::new(), 0, None),
        (vec![((0, 9), 2)], 9, None),
    ] {
        let mut session = shown(&[sample_layout()]);
        let option = if poses.is_empty() {
            crate::gui::rough_colour::preview::PoseOption::Keep
        } else {
            crate::gui::rough_colour::preview::PoseOption::BestColour
        };
        session.run.shown.color = PlanColor::opened_with(poses.into_iter().collect(), option);
        let key = StoneKey { result: 0, stone };
        assert_eq!(planned_pose(&session, key), expected, "stone {stone}");
    }

    pleochroma_cut_ui_units::on_ui_thread(move || {
        let (_main, host) = host_for_test(&memory_db());
        {
            let mut session = host.session.borrow_mut();
            *session = shown(&[sample_layout()]);
            session.run.shown.color = PlanColor::opened_with(
                std::iter::once(((0, 0), 2)).collect(),
                crate::gui::rough_colour::preview::PoseOption::BestColour,
            );
            session.run.shown.material_name = "Sapphire".to_string();
            let mut block = plain_block();
            block.orientation = Some(CrystalOrientation::from_angles(0.0, 0.0, None));
            session.run.shown.plan_model = Some(block);
        }
        let model = host.window.global::<RoughPlanModel>();
        model.set_selected_result(0);
        crate::gui::rough_plan::axis::sync(&host);
        let shown_pose = || model.get_stone_rows().row_data(0).expect("a row").pose;
        assert_eq!(shown_pose(), 2);

        stone_action(&host, 0, ACTION_POSE, "0");
        let kept = host
            .session
            .borrow()
            .history
            .overrides
            .stone_choice(0, 0)
            .and_then(|choice| choice.free_pose);
        assert_eq!(kept, Some(planned));
        assert_eq!(shown_pose(), 0);
        assert!(host.session.borrow().history.can_undo());

        undo_shape(&host);
        assert!(!host.session.borrow().history.can_undo(), "one step");
        assert_eq!(shown_pose(), 2);
        close_planner_window();
    });
}

#[test]
fn a_pose_does_not_count_as_a_reason_given() {
    assert_eq!(guide_event(ACTION_POSE, "1", false), None);
    assert_eq!(guide_event(ACTION_REASON, "", false), None);
    assert_eq!(guide_event(ACTION_REASON, "   ", false), None);
    assert_eq!(
        guide_event(ACTION_REASON, "avoids the crack", false),
        Some(ROUGH_STONE_REASON_GIVEN)
    );
    assert_eq!(guide_event(ACTION_LOCK, "", false), None);
    assert_eq!(guide_event(ACTION_LOCK, "", true), Some(ROUGH_STONE_LOCKED));
}
