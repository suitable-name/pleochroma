//! Tests of the `colour` and `pose_choices` sections of a plan file (schema version 4).
//!
//! The loader checks both sections. An export carries the library's color and stone orientations
//! and an import brings them back. A plan without them is written as a version 1 plan.

use super::{
    dto::{PoseChoiceDto, RoughColourDto, SavedPlanDto},
    fixtures::{block, expect_error, plain_block, sample_layout, sample_layout_in, write},
    format::{checked_payload_with_name, parse_and_validate_plan, payload_version_of},
    stone_choices::row_of,
    store,
    tests_db::{library, load_saved, store_plan_text},
    transfer::{export_text, import_text},
};
use pleochroma_cut_core::rough_plan::{
    Axis, PrimitivePose, PrimitiveShape, RoughBase, RoughCut, RoughModel,
    orientation::StoneChoice, primitive_mesh,
};

/// The document of `text`.
fn document(text: &str) -> SavedPlanDto {
    toml::from_str(text).expect("the document parses")
}

/// One orientation choice.
const fn choice(layout: u32, stone: u32, pose: u8) -> PoseChoiceDto {
    PoseChoiceDto {
        layout,
        stone,
        pose,
    }
}

/// The fixture plan (one layout of three stones) as a document with `colour` and `choices`
/// (`(layout, stone, pose)`), written by the TOML writer with the version its content needs.
fn sectioned(colour: Option<RoughColourDto>, choices: &[(u32, u32, u8)]) -> String {
    let mut dto = document(&write(&plain_block(), &[sample_layout()]));
    dto.colour = colour;
    dto.pose_choices = choices
        .iter()
        .map(|&(layout, stone, pose)| choice(layout, stone, pose))
        .collect();
    dto.version = dto.content_version();
    toml::to_string_pretty(&dto).expect("the document is written")
}

#[test]
fn a_plan_with_orientation_choices_is_version_4_and_the_choices_are_checked_against_its_layouts() {
    let good = sectioned(None, &[(0, 0, 1), (0, 2, 3)]);
    assert_eq!(payload_version_of(&good), Some(4), "{good}");
    assert!(
        good.contains("[[pose_choices]]\nlayout = 0\nstone = 0\npose = 1\n"),
        "{good}"
    );
    let loaded = parse_and_validate_plan(&good).expect("the choices fit the plan");
    assert_eq!(loaded.version, 4);
    assert_eq!(loaded.pose_choices, vec![choice(0, 0, 1), choice(0, 2, 3)]);
    assert_eq!(loaded.colour, None);
}

#[test]
fn a_choice_that_fits_no_stone_is_refused_by_the_loader() {
    // The fixture has one layout of three stones (0 to 2) and four poses (0 to 3).
    for (choices, wanted) in [
        (vec![(1, 0, 1)], "pose_choices[0].layout"),
        (vec![(0, 3, 1)], "pose_choices[0].stone"),
        (vec![(0, 0, 4)], "pose_choices[0].pose"),
        (vec![(0, 1, 1), (0, 1, 2)], "pose_choices[1]"),
    ] {
        let error = expect_error(&sectioned(None, &choices));
        assert!(error.contains(wanted), "{error}");
    }
}

#[test]
fn a_file_older_than_version_4_may_not_carry_a_section() {
    let downgraded = sectioned(None, &[(0, 0, 1)]).replacen("version = 4", "version = 3", 1);
    let error = expect_error(&downgraded);
    assert!(
        error.contains("pose_choices needs plan version 4"),
        "{error}"
    );
}

#[test]
fn an_import_of_a_bad_choice_names_the_file_and_stores_nothing() {
    for (choices, wanted) in [
        (vec![(1, 0, 1)], "pose_choices[0].layout"),
        (vec![(0, 9, 1)], "pose_choices[0].stone"),
        (vec![(0, 0, 4)], "pose_choices[0].pose"),
        (vec![(0, 2, 1), (0, 2, 3)], "pose_choices[1]"),
    ] {
        let db = library();
        let text = sectioned(None, &choices);
        let error = import_text(&db, "orient.toml", &text)
            .err()
            .expect("the choice does not fit the plan");
        assert!(error.contains("orient.toml"), "{error}");
        assert!(error.contains(wanted), "{error}");
        assert_eq!(store::list_saved(&db).expect("listed"), []);
    }
}

#[test]
fn a_plan_without_sections_is_exported_and_imported_exactly_as_before() {
    let first = library();
    let text = format!(
        "future_key = \"kept\"\n{}",
        write(&plain_block(), &[sample_layout()])
    );
    let id = store_plan_text(&first, "Test plan", &text);
    store::rename_saved(&first, id, "Renamed").expect("renamed");

    // The export is the stored text with its name line replaced, byte for byte.
    let stored = load_saved(&first, id).expect("loaded");
    let exported = export_text(&first, id).expect("exported");
    assert_eq!(
        exported,
        checked_payload_with_name(&stored.payload, &stored.name).expect("renamed payload")
    );
    assert_eq!(payload_version_of(&exported), Some(1));
    assert!(exported.contains("future_key = \"kept\""), "{exported}");

    // The import stores the file's text as it is, unknown keys included.
    let second = library();
    let opened = import_text(&second, "plan.toml", &exported).expect("imported");
    let again = load_saved(&second, opened.plan_id).expect("loaded");
    assert_eq!(again.payload, exported);
    assert_eq!(again.payload_version, 1);
    assert!(
        opened
            .staleness
            .warnings
            .iter()
            .all(|w| !w.contains("rough color")),
        "{:?}",
        opened.staleness.warnings
    );
}

#[test]
fn versions_1_to_3_still_import_and_a_newer_file_is_refused() {
    let current = write(&plain_block(), &[sample_layout()]);
    for version in 1..=3_u32 {
        let text = current.replacen("version = 1", &format!("version = {version}"), 1);
        let db = library();
        let opened = import_text(&db, "old.toml", &text).expect("an older plan imports");
        assert_eq!(opened.plan.version, version);
        let stored = load_saved(&db, opened.plan_id).expect("loaded");
        assert_eq!(stored.payload, text, "the file is stored as it is");
        assert_eq!(stored.payload_version, version);
    }

    let db = library();
    // 7 is the current schema (locked tail); 8 is the first newer one.
    let newer = current.replacen("version = 1", "version = 8", 1);
    let error = import_text(&db, "new.toml", &newer)
        .err()
        .expect("a version 8 file is refused");
    assert!(error.contains("newer Pleochroma"), "{error}");
    assert!(error.contains("new.toml"), "{error}");
    assert_eq!(store::list_saved(&db).expect("listed"), []);
}

#[test]
fn an_export_writes_every_array_on_one_line() {
    let db = library();
    let layouts = [sample_layout()];
    let payload = write(&plain_block(), &layouts);
    let id = store_plan_text(&db, "Free", &payload);
    let free = StoneChoice {
        free_pose: Some(layouts[0].stones[0].pose),
        ..StoneChoice::default()
    };
    let row = row_of(0, 0, &free).expect("a row");
    db.lock()
        .expect("lock")
        .set_stone_choice(id, &row)
        .expect("the free pose is stored");

    let text = export_text(&db, id).expect("exported");
    assert!(!text.contains("[\n"), "{text}");
    let (_, stones) = text.split_once("[[axis.stones").expect("the free pose");
    assert!(
        stones.lines().any(|line| line.starts_with("center_mm = [")
            && line.ends_with(']')
            && line.matches(',').count() == 2),
        "{text}"
    );
}

/// The three kinds of rough, each with a face cut, one sphere and its 0.3 mm margin: the
/// block of the fixtures, a cylinder 12 mm across and 30 mm long, and an 18.4 x 11 x 9.6 mm
/// pebble.
fn kinds_with_a_sphere() -> Vec<(&'static str, RoughModel)> {
    let cut = |normal| RoughCut::Face {
        normal,
        depth_mm: 1.0,
    };
    let cylinder = RoughModel::new(
        RoughBase::Cylinder {
            diameter_mm: 12.0,
            length_mm: 30.0,
            axis: Axis::Z,
        },
        vec![cut([0.0, 1.0, 0.0])],
    );
    let pebble = RoughModel::new(
        RoughBase::Pebble {
            x_mm: 18.4,
            y_mm: 11.0,
            z_mm: 9.6,
        },
        vec![cut([1.0, 0.0, 0.0])],
    );
    [
        (
            "block",
            block(vec![cut([0.0, 1.0, 0.0])]),
            [5.0, 6.0, 5.0],
            2.0,
        ),
        ("cylinder", cylinder, [6.0, 6.0, 22.0], 1.5),
        ("pebble", pebble, [13.0, 5.5, 4.8], 1.2),
    ]
    .into_iter()
    .map(|(kind, model, center_mm, radius_mm)| {
        let shell = primitive_mesh(
            PrimitiveShape::Sphere { radius_mm },
            PrimitivePose::at(center_mm),
        )
        .expect("a sphere");
        let model = model
            .with_inclusions_added(&[shell], 0.3)
            .expect("the inclusion fits the rough");
        (kind, model)
    })
    .collect()
}

#[test]
fn an_export_and_an_import_keep_the_inclusions_of_a_block() {
    for (kind, model) in kinds_with_a_sphere() {
        let layouts = vec![sample_layout_in(&model)];
        let text = write(&model, &layouts);
        let first = library();
        let id = store_plan_text(&first, "Test plan", &text);
        assert_eq!(
            load_saved(&first, id).expect("loaded").payload_version,
            6,
            "{kind}"
        );
        let exported = export_text(&first, id).expect("exported");
        assert_eq!(exported, text, "{kind}");

        let second = library();
        let opened = import_text(&second, "plan.toml", &exported).expect("imported");
        assert_eq!(opened.plan.version, 6, "{kind}");
        assert_eq!(opened.plan.model, model, "{kind}");
        let stored = load_saved(&second, opened.plan_id).expect("loaded");
        assert_eq!(stored.payload_version, 6, "{kind}");
        assert_eq!(
            export_text(&second, opened.plan_id).expect("exported"),
            text,
            "{kind}"
        );
    }
}

/// The tests that read and write the library's side tables.
mod with_colour {
    use super::*;
    use crate::gui::rough_colour::{
        store::{load_pose_choices, load_rough_colour},
        test_store::{save_colour, save_wizard_poses, watermelon},
    };
    use pleochroma_cut_core::rough_plan::zoned_plan::{
        RoughColour, ZONING_FORMAT_VERSION, encode_zoned,
    };
    use std::collections::BTreeMap;

    /// The color the tests give their plans, as the library holds it.
    fn colour() -> RoughColour {
        RoughColour {
            zoned: watermelon(),
            fit_json: "{\"fit\":true}".to_string(),
            version: ZONING_FORMAT_VERSION,
            created: 1_700_000_123,
        }
    }

    /// The same color as a file section.
    fn colour_dto() -> RoughColourDto {
        RoughColourDto {
            version: ZONING_FORMAT_VERSION,
            zoned_json: encode_zoned(&watermelon()).expect("the zones are valid"),
            fit_json: "{\"fit\":true}".to_string(),
            created: 1_700_000_123,
        }
    }

    #[test]
    fn an_import_whose_color_cannot_be_stored_leaves_the_library_unchanged() {
        let text = sectioned(Some(colour_dto()), &[(0, 0, 1)]);
        // The first plan of a library gets id 1; a row of that id stands in the way.
        let refused = |db: &super::super::tests_db::TestVault| {
            let error = import_text(db, "c.psrd", &text)
                .err()
                .expect("a row is in the way");
            assert!(error.contains("c.psrd could not be imported"), "{error}");
            assert!(error.contains("UNIQUE constraint failed"), "{error}");
            assert_eq!(store::list_saved(db).expect("listed"), []);
        };

        let db = library();
        save_colour(&db.lock().expect("lock"), 1, &colour(), &[]);
        refused(&db);
        let kept = load_rough_colour(&db.lock().expect("lock"), 1).expect("readable");
        assert_eq!(kept, Some(colour()));

        let db = library();
        db.lock()
            .expect("lock")
            .set_stone_pose_choice(1, 0, 0, 2)
            .expect("the choice is stored");
        refused(&db);
        let database = db.lock().expect("lock");
        assert_eq!(load_rough_colour(&database, 1).expect("readable"), None);
        assert_eq!(
            load_pose_choices(&database, 1).expect("readable"),
            BTreeMap::from([((0, 0), 2)])
        );
    }

    #[test]
    fn a_color_and_two_orientations_travel_through_the_text_of_an_export_and_an_import() {
        let first = library();
        let layouts = [sample_layout()];
        let payload = write(&plain_block(), &layouts);
        let id = store_plan_text(&first, "Test plan", &payload);
        {
            let database = first.lock().expect("lock");
            save_colour(&database, id, &colour(), &[]);
            // Stones 0 and 2 turned, stone 1 as the planner placed it.
            save_wizard_poses(&database, id, 0, &[1, 0, 3]);
        }

        // The export is a version 4 document whose two sections parse back equal.
        let text = export_text(&first, id).expect("exported");
        assert_eq!(payload_version_of(&text), Some(4), "{text}");
        assert!(
            text.contains("[colour]\nversion = 1\nzoned_json = "),
            "{text}"
        );
        let dto = document(&text);
        assert_eq!(dto.colour, Some(colour_dto()));
        // The wizard's orientations are their own slot, not the planner's choices.
        assert_eq!(dto.pose_choices, []);
        assert_eq!(
            dto.wizard_pose_choices,
            vec![choice(0, 0, 1), choice(0, 2, 3)]
        );
        let loaded = parse_and_validate_plan(&text).expect("the export is a plan");
        assert_eq!(loaded.version, 4);
        assert_eq!(loaded.layouts, layouts);
        assert_eq!(loaded.colour, dto.colour);
        assert_eq!(loaded.pose_choices, dto.pose_choices);
        assert_eq!(loaded.wizard_pose_choices, dto.wizard_pose_choices);

        // The import into another library stores a plan without the sections and puts them in
        // the new plan's side tables.
        let second = library();
        let opened = import_text(&second, "plan.toml", &text).expect("imported");
        let stored = load_saved(&second, opened.plan_id).expect("loaded");
        assert!(!stored.payload.contains("[colour]"), "{}", stored.payload);
        assert!(
            !stored.payload.contains("pose_choices"),
            "{}",
            stored.payload
        );
        assert_eq!(stored.payload_version, 1);
        assert_eq!(payload_version_of(&stored.payload), Some(1));
        let reopened = parse_and_validate_plan(&stored.payload).expect("the payload is a plan");
        assert_eq!(reopened.layouts, layouts);
        assert_eq!(reopened.colour, None);
        assert_eq!(reopened.pose_choices, []);
        assert_eq!(reopened.wizard_pose_choices, []);
        {
            let database = second.lock().expect("lock");
            assert_eq!(database.stone_choices(opened.plan_id).expect("read"), []);
            assert_eq!(
                load_rough_colour(&database, opened.plan_id).expect("read"),
                Some(colour())
            );
            assert_eq!(
                load_pose_choices(&database, opened.plan_id).expect("read"),
                BTreeMap::from([((0, 0), 1), ((0, 2), 3)])
            );
        }

        // Exporting the imported plan gives the same file again.
        assert_eq!(
            export_text(&second, opened.plan_id).expect("exported"),
            text
        );
    }

    /// A stone's planner pose and the wizard's orientation are two slots of the file; an
    /// export writes both and an import restores both. A file with planner `pose_choices` only
    /// loads with those poses as planner choices and no wizard pose, and a wizard list that
    /// names no stone of the plan is refused.
    #[test]
    fn both_pose_slots_round_trip_and_an_old_file_loads_its_poses_as_planner_choices() {
        use pleochroma_vault::model::zoning::StoneChoiceRow;
        let first = library();
        let payload = write(&plain_block(), &[sample_layout()]);
        let id = store_plan_text(&first, "Both", &payload);
        {
            let database = first.lock().expect("lock");
            database
                .set_stone_choice(
                    id,
                    &StoneChoiceRow {
                        layout_index: 0,
                        stone_index: 1,
                        pose: 2,
                        free_pose_json: None,
                        locked: false,
                        reason: String::new(),
                    },
                )
                .expect("planner pose");
            save_wizard_poses(&database, id, 0, &[3, 0, 1]);
            drop(database);
        }
        let text = export_text(&first, id).expect("exported");
        assert!(text.contains("[[wizard_pose_choices]]"), "{text}");
        let dto = document(&text);
        assert_eq!(dto.pose_choices, vec![choice(0, 1, 2)]);
        assert_eq!(
            dto.wizard_pose_choices,
            vec![choice(0, 0, 3), choice(0, 2, 1)]
        );
        let second = library();
        let opened = import_text(&second, "both.toml", &text).expect("imported");
        let stored = load_saved(&second, opened.plan_id).expect("loaded");
        assert!(
            !stored.payload.contains("wizard_pose_choices"),
            "{}",
            stored.payload
        );
        assert_eq!(
            opened.wizard_poses,
            BTreeMap::from([((0, 0), 3), ((0, 2), 1)])
        );
        let database = second.lock().expect("lock");
        let planner = database.stone_choices(opened.plan_id).expect("read");
        assert_eq!(
            (planner.len(), planner[0].stone_index, planner[0].pose),
            (1, 1, 2)
        );
        drop(database);

        // An old file: planner choices only.
        let old = sectioned(None, &[(0, 0, 1)]);
        let third = library();
        let opened = import_text(&third, "old.toml", &old).expect("imported");
        assert!(opened.wizard_poses.is_empty());
        assert_eq!(opened.plan.overrides.stones.len(), 1);
        assert_eq!(
            opened.plan.overrides.stone_choice(0, 0).map(|c| c.pose),
            Some(1)
        );

        // A wizard list that fits no stone of the plan is refused.
        let mut bad = document(&old);
        bad.pose_choices.clear();
        bad.wizard_pose_choices = vec![choice(0, 9, 1)];
        let text = toml::to_string_pretty(&bad).expect("written");
        let error = parse_and_validate_plan(&text).expect_err("no such stone");
        assert!(error.contains("wizard_pose_choices[0].stone"), "{error}");
    }

    #[test]
    fn a_plan_with_only_a_color_or_only_orientations_exports_just_that_section() {
        let db = library();
        let payload = write(&plain_block(), &[sample_layout()]);
        let colour_only = store_plan_text(&db, "Color only", &payload);
        let with_poses = store_plan_text(&db, "Poses only", &payload);
        let with_neither = store_plan_text(&db, "Neither", &payload);
        {
            let database = db.lock().expect("lock");
            save_colour(&database, colour_only, &colour(), &[]);
            save_wizard_poses(&database, with_poses, 0, &[0, 2, 0]);
        }

        let text = export_text(&db, colour_only).expect("exported");
        assert!(text.contains("[colour]\n"), "{text}");
        assert!(!text.contains("pose_choices"), "{text}");
        assert_eq!(payload_version_of(&text), Some(4));

        let text = export_text(&db, with_poses).expect("exported");
        assert!(text.contains("[[wizard_pose_choices]]\n"), "{text}");
        assert!(!text.contains("[colour]"), "{text}");
        let loaded = parse_and_validate_plan(&text).expect("the export is a plan");
        assert_eq!(loaded.wizard_pose_choices, vec![choice(0, 1, 2)]);

        // A plan with neither is exported as stored, with only its name changed.
        let stored = load_saved(&db, with_neither).expect("loaded");
        assert_eq!(
            export_text(&db, with_neither).expect("exported"),
            checked_payload_with_name(&stored.payload, &stored.name).expect("renamed payload")
        );
    }

    /// Stores "Best Color" for plan `id` of `db` with no stone turned.
    fn choose_best_color(db: &super::super::tests_db::TestVault, id: i64) {
        let database = db.lock().expect("lock");
        let revision = database.pose_revision(id).expect("a revision");
        database
            .set_stone_pose_choices_if_unchanged(id, &revision, &[], true, &|| true)
            .expect("stored");
    }

    fn best_color(db: &super::super::tests_db::TestVault, id: i64) -> bool {
        db.lock()
            .expect("lock")
            .plan_best_color(id)
            .expect("readable")
    }

    #[test]
    fn the_chosen_orientation_survives_save_as_export_and_import() {
        use super::super::{
            save::{prepare_save, snapshot},
            tests_db::opened_session,
            tests_replace::library_with_designs,
        };
        use crate::gui::rough_colour::preview::PoseOption;

        let first = library_with_designs();
        let payload = write(&plain_block(), &[sample_layout()]);
        let id = store_plan_text(&first, "Test plan", &payload);
        save_colour(&first.lock().expect("lock"), id, &colour(), &[]);
        choose_best_color(&first, id);

        // The export says it.
        let text = export_text(&first, id).expect("exported");
        assert!(text.contains("wizard_best_color = true"), "{text}");
        assert_eq!(payload_version_of(&text), Some(4), "{text}");

        // The import stores it beside the plan, not in the payload.
        let second = library_with_designs();
        let opened = import_text(&second, "plan.toml", &text).expect("imported");
        let (imported, own) = (opened.plan_id, opened.name.clone());
        assert!(best_color(&second, imported));
        assert_eq!(opened.wizard_option, PoseOption::BestColour);
        let stored = load_saved(&second, imported).expect("loaded");
        assert!(
            !stored.payload.contains("wizard_best_color"),
            "{}",
            stored.payload
        );

        // It goes with the color: under another name, and not with another material.
        let mut session = opened_session(opened);
        let save = |session: &crate::gui::rough_plan::session::Session, name: &str| {
            let taken = snapshot(session, false).expect("snapshot");
            prepare_save(&second, name, &taken)
                .expect("prepared")
                .commit(&second)
                .expect("saved")
                .revision
                .plan
                .id
        };
        let copy = save(&session, "Copy");
        assert!(best_color(&second, copy));
        let material = std::mem::replace(&mut session.run.shown.material_name, "Quartz".into());
        let other = save(&session, "Other stone");
        assert!(!best_color(&second, other));
        session.run.shown.material_name = material;
        let again = save(&session, &own);
        assert!(best_color(&second, again), "saved over itself");

        // A file with poses and without the key says it too.
        {
            let database = first.lock().expect("lock");
            save_wizard_poses(&database, id, 0, &[1, 0, 0]);
        }
        let posed = export_text(&first, id)
            .expect("exported")
            .replacen("wizard_best_color = true\n", "", 1);
        assert!(posed.contains("[[wizard_pose_choices]]"), "{posed}");
        assert!(!posed.contains("wizard_best_color"), "{posed}");
        let loaded = parse_and_validate_plan(&posed).expect("a plan");
        assert!(loaded.wizard_best_color);

        // Without a color the key stands alone and needs no newer version.
        let third = library();
        let bare = store_plan_text(&third, "Bare", &payload);
        choose_best_color(&third, bare);
        let text = export_text(&third, bare).expect("exported");
        assert!(text.contains("wizard_best_color = true"), "{text}");
        assert_eq!(payload_version_of(&text), Some(1), "{text}");
        let fourth = library();
        let opened = import_text(&fourth, "bare.toml", &text).expect("imported");
        assert!(best_color(&fourth, opened.plan_id));
        let stored = load_saved(&fourth, opened.plan_id).expect("loaded");
        assert!(
            !stored.payload.contains("wizard_best_color"),
            "{}",
            stored.payload
        );
    }

    #[test]
    fn a_file_with_a_color_this_build_cannot_use_is_refused_and_nothing_is_stored() {
        let good = sectioned(Some(colour_dto()), &[(0, 0, 1)]);
        parse_and_validate_plan(&good).expect("the good file loads");

        let mut undecodable = colour_dto();
        undecodable.zoned_json = "{ not json".to_string();
        let mut newer = colour_dto();
        newer.version = ZONING_FORMAT_VERSION + 1;
        for (section, wanted) in [(undecodable, "colour.zoned_json"), (newer, "newer")] {
            let db = library();
            let text = sectioned(Some(section), &[]);
            let error = import_text(&db, "color.toml", &text)
                .err()
                .expect("the color cannot be used");
            assert!(error.contains("color.toml"), "{error}");
            assert!(error.contains(wanted), "{error}");
            assert_eq!(store::list_saved(&db).expect("listed"), []);
        }
    }

    #[test]
    fn an_export_never_writes_a_file_this_build_would_refuse() {
        let db = library();
        let payload = write(&plain_block(), &[sample_layout()]);
        let id = store_plan_text(&db, "Stale", &payload);
        {
            // A choice for a layout the plan does not have.
            let database = db.lock().expect("lock");
            save_wizard_poses(&database, id, 4, &[1]);
        }
        let error = export_text(&db, id).expect_err("the choice names no layout of the plan");
        assert!(error.contains("would not open again"), "{error}");
        assert!(error.contains("pose_choices[0].layout"), "{error}");
    }

    #[test]
    fn importing_pose_seven_refuses_the_named_file_without_storing_a_plan() {
        let db = library();
        let text = sectioned(Some(colour_dto()), &[(0, 0, 7)]);
        let error = import_text(&db, "invalid-pose.psrd", &text)
            .err()
            .expect("pose 7 is invalid");
        assert!(
            error.contains("invalid-pose.psrd") && error.contains("pose_choices[0].pose"),
            "{error}"
        );
        assert_eq!(store::list_saved(&db).expect("list").len(), 0);
    }

    #[test]
    fn import_and_export_preserve_unknown_text_alongside_color_and_choices() {
        let db = library();
        let unknown = "future_control = \"\"\"\nname = \"another tool\"\n\"\"\"\n";
        let document = format!("{unknown}{}", sectioned(Some(colour_dto()), &[(0, 0, 3)]));
        let opened = import_text(&db, "future.psrd", &document).expect("import");
        let stored = load_saved(&db, opened.plan_id).expect("stored");
        assert!(stored.payload.starts_with(unknown));
        let exported = export_text(&db, opened.plan_id).expect("export");
        assert!(exported.starts_with(unknown));
        let restored = parse_and_validate_plan(&exported).expect("reads");
        assert_eq!(
            restored.overrides.stone_choice(0, 0).expect("chosen").pose,
            3
        );
    }
}
