//! Replacing a saved plan: what the confirmation names, which color is kept, and
//! that a plan moved between libraries keeps its ids, locks, color and reasons while a failed
//! save changes nothing.

mod namesakes;
mod save_results;

use super::{
    atomic::tests::revision,
    dto::SavedDesignDto,
    fixtures::{plain_block, sample_layout, settings, write},
    format::{parse_and_validate_plan, plan_summary},
    open::{opened_list, prepare_open},
    save::{prepare_save, snapshot, write_plan},
    store,
    tests_db::{StoredPlan, TestVault, add_design, library, load_saved, opened_session},
    transfer::{export_text, import_text},
};
use crate::gui::rough_colour::{store::PoseChoices, test_store::save_wizard_poses};
use crate::gui::rough_plan::{
    axis::rows_need_refresh,
    format::effective_id,
    run::{DesignStatus, ListKind, ResultsSource, ShownLayouts, ShownPlan, install_list},
    session::Session,
};
use pleochroma::optics::{
    absorption::{AbsorptionBand, AbsorptionTensor},
    zoning::{ZoneAbsorption, ZonedAbsorption},
};
use pleochroma_cut_core::rough_plan::{
    orientation::{RuleChoice, RuleSetting, StoneChoice},
    zoned_plan::{ZONING_FORMAT_VERSION, encode_zoned},
};
use pleochroma_vault::model::zoning::{
    RoughColourPhotoRow, RoughColourRow, StoneChoiceRow, StonePoseChoiceRow,
};
use std::collections::BTreeMap;

const REPLACE_COLOR: &str = "Existing color fits and cached photos will be discarded.";
const REPLACE_CHOICES: &str = "Existing stone orientations, locks and reasons will be replaced";

pub(super) fn library_with_designs() -> TestVault {
    let db = library();
    assert_eq!(add_design(&db, "Barion Oval", 3.0), 1);
    assert_eq!(add_design(&db, "Emerald", 4.0), 2);
    db
}

/// The plan of the fixture layout, as the planner holds it right after planning.
pub(super) fn fresh_session() -> Session {
    let mut session = Session::default();
    session.run.shown.layouts = vec![sample_layout()];
    session.run.shown.plan_model = Some(plain_block());
    session.run.shown.plan_settings = Some(settings());
    session.run.shown.material_name = "Aquamarine".into();
    session.run.shown.titles = BTreeMap::from([(1, "Barion Oval".to_owned()), (2, "Emerald".to_owned())]);
    session
}

pub(super) fn stone_choice(index: u32, pose: u8, locked: bool, reason: &str) -> StoneChoiceRow {
    StoneChoiceRow {
        layout_index: 0,
        stone_index: index,
        pose,
        free_pose_json: None,
        locked,
        reason: reason.into(),
    }
}

/// The color fit every test stores for plan `id`, byte for byte.
fn color_row(id: i64) -> RoughColourRow {
    let zones = ZonedAbsorption::new(ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(vec![
        AbsorptionBand::new(480.0, 40.0, 0.05),
    ])));
    RoughColourRow {
        plan_id: id,
        version: ZONING_FORMAT_VERSION,
        created: 1_700_000_123,
        zoned_json: encode_zoned(&zones).expect("valid zones"),
        fit_json: "{\"fit\":true}".into(),
    }
}

/// The cached photo every test stores for plan `id`.
fn photo_row(id: i64) -> RoughColourPhotoRow {
    RoughColourPhotoRow {
        plan_id: id,
        view: 4,
        kind: "mask".into(),
        width: 2,
        height: 2,
        encoding: "u8".into(),
        data: vec![0, 1, 0, 2],
    }
}

/// Gives plan `id` a color fit and one cached photo.
pub(super) fn add_color(db: &TestVault, id: i64) {
    crate::gui::rough_colour::test_store::save_rows(
        &db.lock().expect("lock"),
        &color_row(id),
        &[photo_row(id)],
    );
}

pub(super) fn save_fresh(db: &TestVault, name: &str) -> i64 {
    write_plan(
        db,
        name,
        &snapshot(&fresh_session(), false).expect("snapshot"),
    )
    .expect("saved")
}

/// Opening a plan sets every field a save reads; a planned list after it forgets the plan.
#[test]
fn an_opened_plan_is_installed_whole() {
    let db = library_with_designs();
    let mut saved = fresh_session();
    saved.run.shown.weighed_ct = Some(8.9);
    saved.history.overrides.set_design(
        1,
        RuleSetting {
            choice: RuleChoice::Ignore,
            reason: "Rule for one".into(),
            remembered_weight: None,
        },
    );
    let id = write_plan(&db, "Whole", &snapshot(&saved, false).expect("snapshot")).expect("saved");
    add_color(&db, id);
    save_wizard_poses(&db.lock().expect("lock"), id, 0, &[1, 0, 0]);

    let mut session = opened_session(prepare_open(&db, id).expect("opens"));

    let shown = &session.run.shown;
    assert_eq!(shown.layouts, [sample_layout()]);
    assert_eq!(shown.plan_model, Some(session.history.model.clone()));
    assert_eq!(shown.plan_settings, Some(settings()));
    assert_eq!(shown.material_name, "Aquamarine");
    assert_eq!(shown.weighed_ct, Some(8.9));
    assert_eq!(
        shown.titles,
        BTreeMap::from([(1, "Barion Oval".to_owned()), (2, "Emerald".to_owned())])
    );
    assert_eq!(
        shown.statuses,
        BTreeMap::from([(1, DesignStatus::Unchanged), (2, DesignStatus::Unchanged)])
    );
    assert!(matches!(
        &shown.source,
        ResultsSource::Loaded { plan_id, name, .. } if *plan_id == id && name == "Whole"
    ));
    assert_eq!(shown.plan_overrides.design_reason(1), None);
    assert_eq!(shown.color.poses(), &PoseChoices::from([((0, 0), 1)]));
    assert_eq!(
        session.history.overrides.design_reason(1),
        Some("Rule for one")
    );
    assert_eq!(session.saved.source_plan(), Some((id, "Whole")));
    let stored = load_saved(&db, id).expect("stored");
    let shapes: BTreeMap<_, _> = parse_and_validate_plan(&stored.payload)
        .expect("the stored plan")
        .designs
        .iter()
        .map(|design| (design.entry_id, design.shape()))
        .collect();
    let loaded = session.saved.loaded.as_ref().expect("loaded");
    assert_eq!(loaded.plan_id, id);
    assert_eq!(
        loaded.library_id,
        db.lock().expect("lock").library_stamp().ok()
    );
    assert_eq!(loaded.shapes, shapes);
    assert!(!session.run.results_unsaved);
    assert!(!rows_need_refresh(
        &session,
        session.run.shown.color.poses()
    ));

    let opened = opened_list(
        session.saved.open_seq,
        prepare_open(&db, id).expect("opens"),
    );
    assert!(install_list(&mut Session::default(), opened).is_some());
    assert_planned_list_forgets_the_plan(&mut session);
}

/// Installs a planned list over an opened plan.
fn assert_planned_list_forgets_the_plan(session: &mut Session) {
    let planned = ShownLayouts {
        plan: ShownPlan {
            layouts: vec![sample_layout()],
            ..ShownPlan::default()
        },
        poses: None,
        rows_were: None,
        kind: ListKind::Planned,
    };
    assert!(install_list(session, planned).is_none());
    assert!(session.saved.source.is_none());
    assert!(session.saved.loaded.is_none());
    assert!(session.run.results_unsaved);
    assert!(session.run.shown.color.poses().is_empty());
}

/// Replacing a plan that has a color fit says that the color and the
/// cached photos go, and only a save of the same plan (same model, source frame and material)
/// keeps them.
#[test]
fn a_replacement_names_the_color_it_discards_and_only_the_same_source_keeps_it() {
    let db = library_with_designs();
    let id = save_fresh(&db, "Colored");
    add_color(&db, id);

    // A fresh plan under the name of the colored one: its color and photos are lost.
    let fresh = prepare_save(
        &db,
        "Colored",
        &snapshot(&fresh_session(), false).expect("snapshot"),
    )
    .expect("prepared");
    assert!(!fresh.keep_color);
    let message = fresh
        .replacement_message()
        .expect("an existing plan is replaced");
    assert!(message.contains(REPLACE_COLOR), "{message}");
    assert!(!message.contains(REPLACE_CHOICES), "{message}");

    // The same plan saved again from itself: the color stays and nothing is named as lost.
    let session = opened_session(prepare_open(&db, id).expect("opens"));
    let same = prepare_save(
        &db,
        "Colored",
        &snapshot(&session, false).expect("snapshot"),
    )
    .expect("prepared");
    assert!(same.keep_color);
    assert_eq!(
        same.replacement_message().as_deref(),
        Some(
            "A saved plan called \"Colored\" already exists. Saving replaces it with this layout."
        ),
        "no discard text"
    );

    // The same plan with another material is not the plan the color was fitted for.
    let mut other_material = opened_session(prepare_open(&db, id).expect("opens"));
    other_material.run.shown.material_name = "Quartz".into();
    let changed = prepare_save(
        &db,
        "Colored",
        &snapshot(&other_material, false).expect("snapshot"),
    )
    .expect("prepared");
    assert!(!changed.keep_color);
    assert!(
        changed
            .replacement_message()
            .is_some_and(|text| text.contains(REPLACE_COLOR))
    );
}

/// A target with stone choices that is not the source says that its
/// orientations, locks and reasons are replaced by the choices of this save.
#[test]
fn replacing_a_plan_with_choices_names_the_orientations_locks_and_reasons() {
    let db = library_with_designs();
    let id = save_fresh(&db, "Choices");
    db.lock()
        .expect("lock")
        .set_stone_choice(id, &stone_choice(0, 3, true, "Keep"))
        .expect("choice");
    let prepared = prepare_save(
        &db,
        "Choices",
        &snapshot(&fresh_session(), false).expect("snapshot"),
    )
    .expect("prepared");
    let message = prepared
        .replacement_message()
        .expect("an existing plan is replaced");
    assert!(message.contains(REPLACE_CHOICES), "{message}");
    assert!(
        !message.contains(REPLACE_COLOR),
        "no color to lose: {message}"
    );

    // The Rough Color window's orientations alone are choices too; a plan without rows has
    // none.
    let posed = save_fresh(&db, "Posed");
    save_wizard_poses(&db.lock().expect("lock"), posed, 0, &[0, 2, 0]);
    save_fresh(&db, "Bare");
    for (name, named) in [("Posed", true), ("Bare", false)] {
        let message = prepare_save(
            &db,
            name,
            &snapshot(&fresh_session(), false).expect("snapshot"),
        )
        .expect("prepared")
        .replacement_message()
        .expect("an existing plan is replaced");
        assert_eq!(message.contains(REPLACE_CHOICES), named, "{name}: {message}");
    }
}

/// Saving a fresh plan under the name of the only plan that has it keeps the row and removes
/// what belonged to the old content. Another plan keeps everything.
#[test]
fn the_only_plan_of_a_name_is_updated_in_place_and_its_children_are_replaced() {
    let db = library_with_designs();
    // An older row, with a date and a list description the new save has to replace.
    let text = write(&plain_block(), &[sample_layout()]);
    let id = db
        .lock()
        .expect("lock")
        .save_rough_plan("Colored", 1, &text, "old words", 100)
        .expect("stored");
    let other = save_fresh(&db, "Other");
    for plan in [id, other] {
        add_color(&db, plan);
        save_wizard_poses(&db.lock().expect("lock"), plan, 0, &[1, 0, 2]);
        db.lock()
            .expect("lock")
            .set_stone_choice(plan, &stone_choice(0, 3, true, "Keep"))
            .expect("choice");
    }
    let before = plan_state(&db, id);
    let other_before = plan_state(&db, other);
    // Listing may rewrite a description it cannot use, so the old words are put back.
    db.lock()
        .expect("lock")
        .set_saved_rough_plan_summary(id, "old words")
        .expect("summary written");

    let mut session = fresh_session();
    session.run.shown.weighed_ct = Some(8.9);
    let saved = prepare_save(
        &db,
        "Colored",
        &snapshot(&session, false).expect("snapshot"),
    )
    .expect("prepared")
    .commit(&db)
    .expect("saved");

    assert_eq!(saved.revision.plan.id, id);
    // Read before the plans are listed again.
    let row = db
        .lock()
        .expect("lock")
        .get_saved_rough_plan(id)
        .expect("read")
        .expect("stored");
    assert_eq!(row.meta.summary, Some(plan_summary(&row.payload)));
    let after = plan_state(&db, id);
    assert_eq!(after.plans.len(), before.plans.len());
    assert_ne!(after.stored.payload, before.stored.payload);
    assert_ne!(after.stored.created_at, 100);
    assert_eq!(after.color, None);
    assert_eq!(after.photos, [] as [RoughColourPhotoRow; 0]);
    assert_eq!(after.choices, [] as [StoneChoiceRow; 0]);
    assert_eq!(after.wizard_poses, [] as [StonePoseChoiceRow; 0]);
    let other_after = plan_state(&db, other);
    assert_eq!(other_after.stored, other_before.stored);
    assert_eq!(other_after.color, other_before.color);
    assert_eq!(other_after.photos, other_before.photos);
    assert_eq!(other_after.choices, other_before.choices);
    assert_eq!(other_after.wizard_poses, other_before.wizard_poses);
}

/// Orientations and locks that the save carries over are not announced as lost.
#[test]
fn a_plan_saved_over_itself_warns_of_no_lost_orientation() {
    let db = library_with_designs();
    let id = save_fresh(&db, "Colored");
    add_color(&db, id);
    save_wizard_poses(&db.lock().expect("lock"), id, 0, &[1, 0, 2]);
    let question = |session: &Session| {
        prepare_save(
            &db,
            "Colored",
            &snapshot(session, false).expect("snapshot"),
        )
        .expect("prepared")
        .replacement_message()
        .expect("the plan is replaced")
    };

    let text = question(&opened_session(prepare_open(&db, id).expect("opens")));
    assert!(!text.contains(REPLACE_COLOR), "{text}");
    assert!(!text.contains(REPLACE_CHOICES), "{text}");

    // Another material drops the color, and the orientations chosen for it.
    let mut other_material = opened_session(prepare_open(&db, id).expect("opens"));
    other_material.run.shown.material_name = "Quartz".into();
    let text = question(&other_material);
    assert!(text.contains(REPLACE_COLOR), "{text}");
    assert!(text.contains(REPLACE_CHOICES), "{text}");

    // A lock of the planner came with the open and is written back.
    db.lock()
        .expect("lock")
        .set_stone_choice(id, &stone_choice(0, 0, true, ""))
        .expect("the lock is stored");
    let text = question(&opened_session(prepare_open(&db, id).expect("opens")));
    assert!(!text.contains(REPLACE_CHOICES), "{text}");
}

/// The other library of the two-library test: the same two designs under permuted ids (the
/// Emerald is 1 here and the Barion Oval 3) and an unrelated design on id 2, which the plan's
/// Emerald has in the library that wrote it.
fn permuted_library() -> TestVault {
    let db = library();
    assert_eq!(add_design(&db, "Emerald", 4.0), 1);
    assert_eq!(add_design(&db, "Topaz", 5.0), 2);
    assert_eq!(add_design(&db, "Barion Oval", 3.0), 3);
    db
}

/// The locks of the plan: stone 0 is the Barion Oval, stone 1 the Emerald.
fn locks() -> Vec<StoneChoiceRow> {
    vec![
        stone_choice(0, 3, true, "Locked oval"),
        stone_choice(1, 1, true, "Locked emerald"),
    ]
}

/// Everything a library holds about its saved plans and the rows beside plan `id`.
#[derive(Debug, PartialEq)]
struct PlanState {
    plans: Vec<store::ListedPlan>,
    stored: StoredPlan,
    color: Option<RoughColourRow>,
    photos: Vec<RoughColourPhotoRow>,
    choices: Vec<StoneChoiceRow>,
    wizard_poses: Vec<StonePoseChoiceRow>,
}

fn plan_state(db: &TestVault, id: i64) -> PlanState {
    let plans = store::list_saved(db).expect("listed");
    let stored = load_saved(db, id).expect("stored");
    let database = db.lock().expect("lock");
    let photos = database
        .list_rough_colour_photos(id)
        .expect("photo listing")
        .into_iter()
        .map(|photo| {
            database
                .load_rough_colour_photo(id, photo.view, &photo.kind)
                .expect("photo")
                .expect("the listed photo is stored")
        })
        .collect();
    PlanState {
        plans,
        stored,
        color: database.load_rough_colour(id).expect("color"),
        photos,
        choices: database.stone_choices(id).expect("choices"),
        wizard_poses: database.stone_pose_choices(id).expect("wizard poses"),
    }
}

/// Every design of the plan is found under its title at its id in the permuted library, and
/// its lock, reason and the fitted color are the ones the first library wrote.
fn assert_matched_by_identity(db: &TestVault, id: i64) {
    let opened = prepare_open(db, id).expect("opens");
    let statuses = &opened.staleness.statuses;
    let expected = BTreeMap::from([
        (
            1,
            DesignStatus::MatchedByTitle {
                resolved_entry_id: 3,
            },
        ),
        (
            2,
            DesignStatus::MatchedByTitle {
                resolved_entry_id: 1,
            },
        ),
    ]);
    assert_eq!(statuses, &expected);
    let stones = &opened.plan.layouts[0].stones;
    for (stone, title) in [(0, "Barion Oval"), (1, "Emerald")] {
        let local = effective_id(statuses, stones[stone].entry_id).expect("found here");
        let titles = db
            .lock()
            .expect("lock")
            .entry_titles_for(&[local])
            .expect("titles");
        assert_eq!(titles[&local], title, "stone {stone}");
    }
    let state = plan_state(db, id);
    assert_eq!(state.choices, locks());
    assert_eq!(state.color, Some(color_row(id)), "the fitted color bytes");
}

/// The words of the refusal when the stored plan holds other content than the session saw.
const SOURCE_CHANGED: &str = "was changed in another window";

/// A rename, in this window or another one, does not stop later saves of the opened plan.
#[test]
fn a_plan_renamed_after_it_was_opened_can_still_be_saved() {
    let db = library_with_designs();
    let id = save_fresh(&db, "Aqua");
    let mut session = opened_session(prepare_open(&db, id).expect("opens"));
    store::rename_saved(&db, id, "Aqua 2").expect("renamed");
    session.history.overrides.set_stone_choice(
        0,
        0,
        StoneChoice {
            reason: "keep".into(),
            ..StoneChoice::default()
        },
    );
    let before = load_saved(&db, id).expect("stored");
    let taken = snapshot(&session, false).expect("snapshot");
    let copy = prepare_save(&db, "Copy", &taken)
        .expect("prepared")
        .commit(&db)
        .expect("saved");
    assert_ne!(copy.revision.plan.id, id);
    assert_eq!(copy.revision.plan.name, "Copy");
    assert_eq!(load_saved(&db, id).expect("stored"), before);

    let again = prepare_save(&db, "Aqua 2", &taken)
        .expect("prepared")
        .commit(&db)
        .expect("saved");
    assert_eq!(again.revision.plan.id, id);
    for plan in [id, copy.revision.plan.id] {
        let opened = prepare_open(&db, plan).expect("opens");
        let choice = opened.plan.overrides.stone_choice(0, 0).expect("choice");
        assert_eq!(choice.reason, "keep");
    }
    assert_eq!(prepare_open(&db, id).expect("opens").name, "Aqua 2");
}

/// The comparison without the name still sees another content under the same id.
#[test]
fn a_plan_whose_layouts_changed_elsewhere_is_still_noticed() {
    let db = library_with_designs();
    let id = save_fresh(&db, "Aqua");
    let session = opened_session(prepare_open(&db, id).expect("opens"));
    let stored = load_saved(&db, id).expect("stored");
    let other = stored
        .payload
        .replacen("kerf_mm = 0.3", "kerf_mm = 0.4", 1);
    assert_ne!(other, stored.payload);
    db.lock()
        .expect("lock")
        .rename_saved_rough_plan(id, "Aqua", Some(&other), 9)
        .expect("changed elsewhere");
    let error = prepare_save(&db, "Aqua", &snapshot(&session, false).expect("snapshot"))
        .err()
        .expect("refused");
    assert!(error.contains(SOURCE_CHANGED), "{error}");
    assert_eq!(load_saved(&db, id).expect("stored").payload, other);
}

/// A list refresh that fills in the summary column does not block the next save.
#[test]
fn a_filled_in_summary_is_no_change_of_the_plan() {
    let db = library_with_designs();
    let id = save_fresh(&db, "Aqua");
    let session = opened_session(prepare_open(&db, id).expect("opens"));
    db.lock()
        .expect("lock")
        .set_saved_rough_plan_summary(id, "other words")
        .expect("summary written");
    let saved = prepare_save(&db, "Aqua", &snapshot(&session, false).expect("snapshot"))
        .expect("prepared")
        .commit(&db)
        .expect("saved");
    assert_eq!(saved.revision.plan.id, id);
}

/// The check of the library's identity stays.
#[test]
fn a_plan_of_another_library_file_is_not_saved_into_this_one() {
    let a = library_with_designs();
    let id = save_fresh(&a, "Aqua");
    let session = opened_session(prepare_open(&a, id).expect("opens"));
    let b = library_with_designs();
    assert_eq!(save_fresh(&b, "Aqua"), id);
    let error = prepare_save(&b, "Copy", &snapshot(&session, false).expect("snapshot"))
        .err()
        .expect("refused");
    assert_eq!(
        error,
        "The library changed since this plan was opened. Open the plan again before saving."
    );
    assert_eq!(store::list_saved(&b).expect("listed").len(), 1);
}

/// Layouts whose stored plan is gone are saved as a new plan with the shapes, the library id
/// and the choices they came with, whether this window or another one deleted it.
#[test]
fn the_layouts_of_a_deleted_plan_can_be_saved_again() {
    let original = library_with_designs();
    let id = save_fresh(&original, "Locked");
    for choice in locks() {
        original
            .lock()
            .expect("lock")
            .set_stone_choice(id, &choice)
            .expect("lock");
    }
    let file = export_text(&original, id).expect("export");
    let stamp = original.lock().expect("lock").library_stamp().expect("stamp");
    let designs = parse_and_validate_plan(&file).expect("the file").designs;

    for told in [true, false] {
        let foreign = permuted_library();
        let opened = import_text(&foreign, "locked.psrd", &file).expect("imported");
        let foreign_id = opened.plan_id;
        let mut session = opened_session(opened);
        assert_eq!(store::delete_saved(&foreign, foreign_id), Ok(true));
        if told {
            assert!(session.plan_deleted(foreign_id));
        }
        for name in ["Again", "Locked"] {
            let taken = snapshot(&session, false).expect("snapshot");
            let prepared = prepare_save(&foreign, name, &taken).expect("prepared");
            assert_eq!(prepared.replacement_message(), None, "{name} {told}");
            assert_eq!(
                prepared.lost_source,
                (!told).then_some(foreign_id),
                "{name} {told}"
            );
            let new_id = prepared.commit(&foreign).expect("saved").revision.plan.id;
            assert_ne!(new_id, foreign_id);
            let again = prepare_open(&foreign, new_id).expect("opens");
            assert_eq!(again.plan.library_id, Some(stamp));
            assert_eq!(
                again
                    .plan
                    .designs
                    .iter()
                    .map(SavedDesignDto::shape)
                    .collect::<Vec<_>>(),
                designs
                    .iter()
                    .map(SavedDesignDto::shape)
                    .collect::<Vec<_>>()
            );
            let state = plan_state(&foreign, new_id);
            assert_eq!(state.choices, locks());
            assert_eq!(state.color, None);
        }
    }
}

/// A locked, colored plan moved to a library whose ids mean other
/// designs finds each design by identity, a refused save changes nothing at all, and the way
/// back restores ids, locks, reasons and color. It fails when the foreign ids are trusted as
/// they are, or when a stored fit is replaced by other bytes.
#[test]
fn a_locked_colored_plan_survives_two_libraries_a_failed_save_and_an_overlapping_open() {
    let original = library_with_designs();
    let id = save_fresh(&original, "Locked");
    for choice in locks() {
        original
            .lock()
            .expect("lock")
            .set_stone_choice(id, &choice)
            .expect("lock");
    }
    add_color(&original, id);

    let file = export_text(&original, id).expect("export");
    let foreign = permuted_library();
    let stamp = |db: &TestVault| db.lock().expect("lock").library_stamp().expect("stamp");
    assert_ne!(stamp(&original), stamp(&foreign), "two libraries");
    let opened = import_text(&foreign, "locked.psrd", &file).expect("opens in the other library");
    let foreign_id = opened.plan_id;
    assert!(revision(&foreign.lock().expect("lock"), foreign_id).has_color_or_photos());
    assert_matched_by_identity(&foreign, foreign_id);
    // The cached photos are not part of a plan file; this library fits its own.
    assert_eq!(
        plan_state(&foreign, foreign_id).photos,
        [] as [RoughColourPhotoRow; 0]
    );

    // A save that would change a reason, decided before the color rows changed.
    let mut session = opened_session(opened);
    session
        .history
        .overrides
        .stones
        .get_mut(&(0, 0))
        .expect("the oval's lock")
        .reason = "Never stored".into();
    let prepared = prepare_save(
        &foreign,
        "Locked",
        &snapshot(&session, false).expect("snapshot"),
    )
    .expect("prepared");
    add_color(&foreign, foreign_id);
    let before = plan_state(&foreign, foreign_id);
    assert_eq!(before.photos, [photo_row(foreign_id)]);
    let error = prepared
        .commit(&foreign)
        .err()
        .expect("the stale save is refused");
    assert!(error.contains("photos or stone choices changed"), "{error}");
    assert_eq!(plan_state(&foreign, foreign_id), before);
    assert_matched_by_identity(&foreign, foreign_id);

    // Two opens of the same plan are the same plan.
    let first = prepare_open(&foreign, foreign_id).expect("an open");
    let second = prepare_open(&foreign, foreign_id).expect("a second open");
    assert_eq!(second.source_row, first.source_row);

    // The control: the same save decided on the rows as they are now goes through.
    let session = opened_session(second);
    let saved = prepare_save(
        &foreign,
        "Locked",
        &snapshot(&session, false).expect("snapshot"),
    )
    .expect("prepared")
    .commit(&foreign)
    .expect("saved");
    assert_eq!(saved.revision.plan.id, foreign_id);
    assert_matched_by_identity(&foreign, foreign_id);
    assert_eq!(
        plan_state(&foreign, foreign_id).photos,
        [photo_row(foreign_id)]
    );

    // And back: the first library's own ids name its designs again.
    let back_file = export_text(&foreign, foreign_id).expect("export back");
    let back = import_text(&original, "back.psrd", &back_file).expect("opens in the first library");
    assert_eq!(
        back.staleness.statuses,
        BTreeMap::from([(1, DesignStatus::Unchanged), (2, DesignStatus::Unchanged)])
    );
    let state = plan_state(&original, back.plan_id);
    assert_eq!(state.choices, locks());
    assert_eq!(state.color, Some(color_row(back.plan_id)));
}
