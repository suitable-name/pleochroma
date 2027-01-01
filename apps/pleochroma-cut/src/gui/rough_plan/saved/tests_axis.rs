//! Tests of the Crystal Axis part of a saved plan against a library: the stone choices travel
//! through the library's side table, an export and an import, and the rules come back on open.

use super::{
    axis::{AxisDto, axis_to_dto},
    fixtures::{
        busy_overrides, edited, free_pose, plain_block, sample_layout, settings, stone_dto,
    },
    format::{parse_and_validate_plan, payload_version_of},
    open::prepare_open,
    save::{prepare_save, snapshot, write_plan},
    stone_choices::{StoneChoices, load_stone_choices, row_of},
    tests_db::{TestVault, library, load_saved, opened_session, store_plan_text},
    tests_replace::{add_color, fresh_session, stone_choice},
    transfer::{export_text, import_text},
};
use crate::gui::rough_colour::test_store::save_wizard_poses;
use pleochroma_cut_core::rough_plan::orientation::{
    PlanSettingsOverrides, RuleChoice, RuleSetting, StoneChoice,
};
use pleochroma_editor::rough_planner::axis::stone::with_pose;
use pleochroma_vault::db::sqlite::Database;

/// Stores `stones` as the stone choices of plan `id`, one row each.
fn seed_choices(db: &Database, id: i64, stones: &StoneChoices) {
    for (&(layout, stone), choice) in stones {
        let row = row_of(layout, stone, choice).expect("a row");
        db.set_stone_choice(id, &row).expect("stored");
    }
}

/// Saves the session over the plan `name` of `db`.
fn save_over(db: &TestVault, name: &str, session: &crate::gui::rough_plan::session::Session) {
    let taken = snapshot(session, false).expect("a snapshot");
    let prepared = prepare_save(db, name, &taken).expect("prepared");
    prepared.commit(db).expect("saved");
}

#[test]
fn stone_choices_save_to_the_library_and_travel_through_an_export_and_an_import() {
    let first = library();
    let layouts = [sample_layout()];
    let mut overrides = busy_overrides();
    let rich = StoneChoice {
        pose: 2,
        free_pose: Some(free_pose()),
        locked: true,
        reason: "keep".to_string(),
    };
    overrides.set_stone_choice(
        0,
        1,
        StoneChoice {
            free_pose: None,
            ..rich.clone()
        },
    );
    overrides.set_stone_choice(
        0,
        2,
        StoneChoice {
            pose: 3,
            ..StoneChoice::default()
        },
    );
    overrides.set_stone_choice(0, 0, rich);
    // The payload carries the rules, not the stones.
    let payload = edited(|dto| dto.axis = axis_to_dto(&overrides));
    let id = store_plan_text(&first, "Axis plan", &payload);
    {
        let database = first.lock().expect("lock");
        seed_choices(&database, id, &overrides.stones);
        assert_eq!(
            load_stone_choices(&database, id).expect("read"),
            overrides.stones
        );
    }

    let text = export_text(&first, id).expect("exported");
    assert_eq!(payload_version_of(&text), Some(5), "{text}");
    assert!(text.contains("[[axis.stones]]"), "{text}");
    assert!(text.contains("[[pose_choices]]"), "{text}");
    let loaded = parse_and_validate_plan(&text).expect("the export is a plan");
    assert_eq!(loaded.layouts, layouts);
    assert_eq!(loaded.overrides, overrides);

    // An import stores the rules in the payload and the stones in the side table.
    let second = library();
    let opened = import_text(&second, "plan.toml", &text).expect("imported");
    let stored = load_saved(&second, opened.plan_id).expect("loaded");
    assert!(
        !stored.payload.contains("axis.stones"),
        "{}",
        stored.payload
    );
    assert!(stored.payload.contains("[axis.rule]"), "{}", stored.payload);
    assert_eq!(stored.payload_version, 5);
    {
        let database = second.lock().expect("lock");
        assert_eq!(
            load_stone_choices(&database, opened.plan_id).expect("read"),
            overrides.stones
        );
    }
    assert_eq!(
        export_text(&second, opened.plan_id).expect("exported"),
        text
    );
}

/// Pose 1 against Best Color is stored as a fixed pose of a stone of a sawn layout.
#[test]
fn a_kept_planner_pose_survives_the_library() {
    let planned = sample_layout().stones[1].pose;
    let kept = with_pose(&StoneChoice::default(), "0", Some(&planned)).expect("pose 1");
    let mut overrides = PlanSettingsOverrides::default();
    overrides.set_stone_choice(0, 1, kept);

    let first = library();
    let id = store_plan_text(&first, "Kept pose", &edited(|_| {}));
    {
        let database = first.lock().expect("lock");
        seed_choices(&database, id, &overrides.stones);
        assert_eq!(
            load_stone_choices(&database, id).expect("read"),
            overrides.stones
        );
    }

    let text = export_text(&first, id).expect("exported");
    let second = library();
    let opened = import_text(&second, "plan.toml", &text).expect("imported");
    let database = second.lock().expect("lock");
    assert_eq!(
        load_stone_choices(&database, opened.plan_id).expect("read"),
        overrides.stones
    );
}

#[test]
fn a_box_only_choice_under_axis_stones_is_normalized_and_kept_by_import() {
    let source = edited(|dto| {
        let mut choice = stone_dto(0, 0, false);
        choice.pose = Some(3);
        choice.reason.clear();
        choice.free_pose = None;
        dto.axis = Some(AxisDto {
            stones: vec![choice],
            ..AxisDto::default()
        });
    });
    let vault = library();
    let opened = import_text(&vault, "box-overrides.psrd", &source).expect("import");
    assert_eq!(
        opened
            .plan
            .overrides
            .stone_choice(0, 0)
            .expect("stored choice")
            .pose,
        3
    );
    let exported = export_text(&vault, opened.plan_id).expect("export");
    assert!(exported.contains("[[pose_choices]]") && !exported.contains("axis.stones"));
    let loaded = parse_and_validate_plan(&exported).expect("open");
    assert_eq!(
        loaded
            .overrides
            .stone_choice(0, 0)
            .expect("normalized choice")
            .pose,
        3
    );
}

#[test]
fn a_save_merges_its_choices_with_those_stored_since_the_open() {
    let lib = library();
    let taken = snapshot(&fresh_session(), false).expect("a snapshot");
    let id = write_plan(&lib, "Merge plan", &taken).expect("stored");
    add_color(&lib, id);
    save_wizard_poses(&lib.lock().expect("lock"), id, 0, &[0, 0, 2]);
    let mut session = opened_session(prepare_open(&lib, id).expect("opens"));

    // Another writer locks stone 0 while the plan is open here.
    lib.lock()
        .expect("lock")
        .set_stone_choice(id, &stone_choice(0, 0, true, "theirs"))
        .expect("stored");
    session.history.overrides.set_stone_choice(
        0,
        1,
        StoneChoice {
            pose: 3,
            ..StoneChoice::default()
        },
    );
    save_over(&lib, "Merge plan", &session);

    let database = lib.lock().expect("lock");
    let merged = load_stone_choices(&database, id).expect("read");
    let poses = database.stone_pose_choices(id).expect("read");
    drop(database);
    assert!(merged[&(0, 0)].locked, "their lock stays");
    assert_eq!(merged[&(0, 0)].reason, "theirs");
    assert_eq!(merged[&(0, 1)].pose, 3);
    assert!(
        poses
            .iter()
            .any(|row| row.stone_index == 2 && row.pose == 2),
        "{poses:?}"
    );
}

#[test]
fn a_reason_edited_after_planning_survives_a_save_and_an_open() {
    use crate::gui::rough_plan::session::Session;

    // The results were planned with no rules; the cutter then gives the plan a rule and a Reason
    // and a stone a Reason, and saves.
    let mut session = Session::default();
    session.run.shown.layouts = vec![sample_layout()];
    session.run.shown.plan_model = Some(plain_block());
    // The fixture layout's carats follow its own specific gravity (`fixtures::settings`).
    session.run.shown.plan_settings = Some(settings());
    session.run.shown.plan_overrides = PlanSettingsOverrides::default();
    session.run.shown.material_name = "Sapphire".to_string();
    let mut edited_rules = busy_overrides();
    edited_rules.set_stone_choice(
        0,
        0,
        StoneChoice {
            reason: "kept the color".to_string(),
            ..StoneChoice::default()
        },
    );
    session.history.overrides = edited_rules.clone();

    let taken = snapshot(&session, false).expect("a snapshot");
    let lib = library();
    let id = write_plan(&lib, "Edited after planning", &taken).expect("saved");
    let opened = prepare_open(&lib, id).expect("opens");
    assert_eq!(opened.plan.overrides.plan, edited_rules.plan);
    assert_eq!(opened.plan.overrides.designs, edited_rules.designs);
    assert_eq!(
        opened.plan.overrides.stones[&(0, 0)].reason,
        "kept the color"
    );
}

/// The rules the layouts were planned with travel in `[axis.planned]` only when they differ from
/// the rules the plan holds, and come back on open.
#[test]
fn the_rules_a_plan_was_planned_with_survive_a_save_and_an_open() {
    use super::axis::axis_to_dto_planned;
    use crate::gui::rough_plan::session::Session;

    // Not edited after planning: the planned rules equal the held ones and nothing is added.
    let held = busy_overrides();
    assert_eq!(
        axis_to_dto_planned(&held, Some(&held)),
        axis_to_dto(&held),
        "the same rules add no planned table"
    );
    assert_eq!(
        axis_to_dto_planned(&PlanSettingsOverrides::default(), None),
        None
    );

    // Edited after planning: the results were planned with no rules, the plan holds `held`.
    let mut session = Session::default();
    session.run.shown.layouts = vec![sample_layout()];
    session.run.shown.plan_model = Some(plain_block());
    // The fixture layout's carats follow its own specific gravity (`fixtures::settings`).
    session.run.shown.plan_settings = Some(settings());
    session.run.shown.plan_overrides = PlanSettingsOverrides::default();
    session.run.shown.material_name = "Sapphire".to_string();
    session.history.overrides = held.clone();
    let taken = snapshot(&session, false).expect("a snapshot");
    let lib = library();
    let id = write_plan(&lib, "Edited rules", &taken).expect("saved");
    let opened = prepare_open(&lib, id).expect("opens");
    assert_eq!(opened.plan.overrides.plan, held.plan);
    let planned = opened
        .plan
        .planned_rules
        .expect("the planned rules are kept");
    assert!(planned.is_default(), "planned with no rules: {planned:?}");

    // Planned with other rules than the plan holds now: both come back, and the window's warning
    // compares them.
    let mut earlier = PlanSettingsOverrides::default();
    earlier.set_plan(RuleSetting {
        choice: RuleChoice::Ignore,
        reason: String::new(),
        remembered_weight: None,
    });
    session.run.shown.plan_overrides = earlier.clone();
    let taken = snapshot(&session, false).expect("a snapshot");
    let id = write_plan(&lib, "Edited rules again", &taken).expect("saved");
    let opened = prepare_open(&lib, id).expect("opens");
    let planned = opened
        .plan
        .planned_rules
        .expect("the planned rules are kept");
    assert_eq!(planned.plan, earlier.plan);
    assert_eq!(opened.plan.overrides.designs, held.designs);

    // Planned with the rules the plan holds: no planned table, nothing on open.
    session.run.shown.plan_overrides = held;
    let taken = snapshot(&session, false).expect("a snapshot");
    let id = write_plan(&lib, "Unedited rules", &taken).expect("saved");
    let opened = prepare_open(&lib, id).expect("opens");
    assert_eq!(opened.plan.planned_rules, None);
}

#[test]
fn a_stone_set_back_to_the_planners_pose_loses_its_stored_row() {
    let lib = library();
    let taken = snapshot(&fresh_session(), false).expect("a snapshot");
    let id = write_plan(&lib, "Reset plan", &taken).expect("stored");
    let choice = |pose: u8| StoneChoice {
        pose,
        ..StoneChoice::default()
    };
    let stored = StoneChoices::from([((0, 0), choice(1)), ((0, 1), choice(2))]);
    seed_choices(&lib.lock().expect("lock"), id, &stored);

    let mut session = opened_session(prepare_open(&lib, id).expect("opens"));
    session.history.overrides.stones.remove(&(0, 1));
    save_over(&lib, "Reset plan", &session);

    let database = lib.lock().expect("lock");
    let left = load_stone_choices(&database, id).expect("read");
    drop(database);
    assert_eq!(left.keys().copied().collect::<Vec<_>>(), [(0, 0)]);
}
