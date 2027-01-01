use super::*;
use crate::gui::rough_plan::saved::{
    fixtures::{plain_block, sample_layout, write},
    open::prepare_open,
    save::{prepare_save, snapshot},
    tests_db::{TestVault, library, store_plan_text},
};
use pleochroma::optics::{
    absorption::{AbsorptionBand, AbsorptionTensor},
    zoning::{ZoneAbsorption, ZonedAbsorption},
};
use pleochroma_cut_core::rough_plan::zoned_plan::{ZONING_FORMAT_VERSION, encode_zoned};
use pleochroma_vault::model::zoning::{RoughColourPhotoRow, RoughColourRow};

const fn wizard(layout: u32, stone: u32, pose: u8) -> PoseChoiceDto {
    PoseChoiceDto {
        layout,
        stone,
        pose,
    }
}

/// A wizard pose carried into a re-saved plan must still name a stone of the new plan with a
/// pose that exists; the others are dropped, not written.
#[test]
fn carried_wizard_poses_that_name_no_stone_of_the_new_plan_are_dropped() {
    let carried = vec![
        wizard(0, 0, 1),
        wizard(0, 2, 3),
        wizard(0, 3, 1),
        wizard(1, 0, 1),
        wizard(0, 1, 4),
        wizard(0, 1, 0),
    ];
    assert_eq!(
        valid_wizard_poses(carried, &[3]),
        vec![wizard(0, 0, 1), wizard(0, 2, 3)]
    );
    assert_eq!(
        valid_wizard_poses(vec![wizard(0, 0, 1)], &[]),
        [] as [PoseChoiceDto; 0]
    );
}

#[test]
fn a_damaged_pose_row_is_left_out_of_the_save() {
    let vault = library();
    let (id, _) = seed(&vault, "Original");
    let db = vault.lock().expect("lock");
    let mut writer = VaultWriter::bind(&db).expect("writer");
    let poses = writer
        .write(&db, |tx| {
            for (layout, stone, pose) in [(-1_i64, 0_i64, 1_i64), (0, 1, 300), (0, 2, 2)] {
                tx.execute(
                    "INSERT INTO stone_pose_choice
                     (plan_id, layout_index, stone_index, pose, wizard_pose)
                     VALUES (?1, ?2, ?3, 0, ?4)",
                    params![id, layout, stone, pose],
                )?;
            }
            wizard_poses_of(tx, id)
        })
        .expect("read");
    drop(db);
    assert_eq!(poses, vec![wizard(0, 2, 2)]);
}

#[test]
fn a_changed_version_date_or_id_is_another_plan() {
    let row = PlanRow {
        id: 4,
        name: "A".into(),
        created: 10,
        version: 1,
        payload: write(&plain_block(), &[]),
    };
    let renamed = crate::gui::rough_plan::saved::format::checked_payload_with_name(&row.payload, "B")
        .expect("renamed");
    let other_kerf = row.payload.replacen("kerf_mm = 0.3", "kerf_mm = 0.4", 1);
    assert_ne!(other_kerf, row.payload);
    let changed = |change: fn(&mut PlanRow)| {
        let mut other = row.clone();
        change(&mut other);
        row.is_same_plan(&other)
    };
    let mut other = row.clone();
    other.name = "B".into();
    assert!(row.is_same_plan(&other));
    other.payload = renamed;
    assert!(row.is_same_plan(&other));
    assert!(!changed(|row| row.id = 5));
    assert!(!changed(|row| row.created = 11));
    assert!(!changed(|row| row.version = 2));
    let mut other = row.clone();
    other.payload = other_kerf;
    assert!(!row.is_same_plan(&other));
}

fn choice(index: u32, pose: u8, reason: &str) -> StoneChoiceRow {
    StoneChoiceRow {
        layout_index: 0,
        stone_index: index,
        pose,
        free_pose_json: None,
        locked: index == 0,
        reason: reason.into(),
    }
}

fn seed(vault: &TestVault, name: &str) -> (i64, RoughColourPhotoRow) {
    let payload = write(&plain_block(), &[sample_layout()]);
    let id = store_plan_text(vault, name, &payload);
    let photo = RoughColourPhotoRow {
        plan_id: id,
        view: 4,
        kind: "mask".into(),
        width: 2,
        height: 2,
        encoding: "u8".into(),
        data: vec![0, 1, 0, 2],
    };
    let zones = ZonedAbsorption::new(ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(vec![
        AbsorptionBand::new(480.0, 40.0, 0.05),
    ])));
    let color = RoughColourRow {
        plan_id: id,
        version: ZONING_FORMAT_VERSION,
        created: 1_700_000_123,
        zoned_json: encode_zoned(&zones).expect("valid zones"),
        fit_json: "{\"fit\":true}".into(),
    };
    let db = vault.lock().expect("lock");
    crate::gui::rough_colour::test_store::save_rows(&db, &color, std::slice::from_ref(&photo));
    db.set_stone_choice(id, &choice(0, 3, "Original"))
        .expect("choice");
    drop(db);
    (id, photo)
}

pub(in crate::gui::rough_plan::saved) fn revision(db: &Database, id: i64) -> PlanRevision {
    let mut writer = VaultWriter::bind(db).expect("writer");
    writer
        .write(db, |tx| read_revision(tx, id))
        .expect("revision")
}

#[test]
fn failure_on_the_second_choice_write_rolls_back_the_previous_plan_and_every_child() {
    let vault = library();
    let (id, _) = seed(&vault, "Original");
    let db = vault.lock().expect("lock");
    let original = revision(&db, id);
    let mut claim = Claim::bind(&db, "Original", None).expect("approve exact target");
    let payload = write(&plain_block(), &[]);
    let choices = [choice(0, 1, "New 1"), choice(1, 2, "New 2")];
    let publication = Publication {
        payload: &payload,
        version: 1,
        summary: "Summary",
        choices: &choices,
        carry: None,
    };
    let mut writes = 0;
    let error = claim
        .commit_with(&db, &publication, |tx, id, row| {
            writes += 1;
            if writes == 2 {
                tx.execute(
                    "INSERT INTO stone_pose_choice (plan_id, layout_index, stone_index, pose)
                     VALUES (?1, 0, 1, NULL)",
                    [id],
                )?;
            }
            write_choice(tx, id, row)
        })
        .expect_err("second write fails");
    assert_eq!(writes, 2);
    assert!(error.to_string().contains("NOT NULL"), "{error}");
    let after = revision(&db, id);
    drop(db);
    assert_eq!(after, original);
}

#[test]
fn resaving_color_and_full_cached_photo_preserves_fit_poses_and_reason_on_reopen() {
    let vault = library();
    let (id, photo) = seed(&vault, "Original");
    let opened = prepare_open(&vault, id).expect("original opens");
    let saved = {
        let db = vault.lock().expect("lock");
        let original = revision(&db, id);
        let choices = [choice(0, 3, "Original"), choice(1, 2, "After planning")];
        let publication = Publication {
            payload: &opened.source_row.payload,
            version: opened.source_row.version,
            summary: "Summary",
            choices: &choices,
            carry: Some(Carried {
                ranks: &[1],
                stone_counts: &[3],
            }),
        };
        let mut claim = Claim::bind(&db, "Copy", Some(id)).expect("bind source");
        let saved = claim.commit(&db, &publication).expect("atomic copy");
        let color = db
            .load_rough_colour(saved.plan.id)
            .expect("color")
            .expect("present");
        assert_eq!(color.fit_json, "{\"fit\":true}");
        let mut found = db
            .load_rough_colour_photo(saved.plan.id, photo.view, &photo.kind)
            .expect("photo")
            .expect("present");
        found.plan_id = photo.plan_id;
        assert_eq!(found, photo);
        assert_eq!(saved.color, original.color);
        assert_eq!(saved.photos, original.photos);
        drop(db);
        saved
    };
    let reopened = prepare_open(&vault, saved.plan.id).expect("copy opens");
    assert_eq!(
        reopened
            .plan
            .overrides
            .stone_choice(0, 0)
            .expect("lock")
            .pose,
        3
    );
    let edited = reopened.plan.overrides.stone_choice(0, 1).expect("choice");
    assert_eq!(edited.pose, 2);
    assert_eq!(edited.reason, "After planning");
}

/// A second connection to the library of `db` that holds its write lock.
fn foreign_writer(db: &Database) -> Connection {
    let other = Connection::open(db.path().expect("a file")).expect("a second connection");
    other.execute_batch("BEGIN IMMEDIATE").expect("locks");
    other
}

#[test]
fn an_import_writes_nothing_under_a_taken_name() {
    let vault = library();
    seed(&vault, "Original");
    let payload = write(&plain_block(), &[]);
    let publication = Publication {
        payload: &payload,
        version: 1,
        summary: "Summary",
        choices: &[],
        carry: None,
    };
    let db = vault.lock().expect("lock");
    let taken = import(&db, "Original", &publication, None, &[], false).expect("asked");
    assert_eq!(taken, None);
    assert_eq!(db.list_saved_rough_plans().expect("listed").len(), 1);
    let other_letters =
        import(&db, "original", &publication, None, &[], false).expect("stored");
    drop(db);
    assert!(other_letters.is_some());
}

#[test]
fn a_commit_stores_the_summary_it_was_given_and_reads_no_plan_text() {
    let vault = library();
    let (id, _) = seed(&vault, "Original");
    let db = vault.lock().expect("lock");
    crate::gui::rough_colour::test_store::save_wizard_poses(&db, id, 0, &[0, 0, 3]);
    let mut claim = Claim::bind(&db, "Copy", Some(id)).expect("bind");
    let mut publication = Publication {
        payload: "not a plan",
        version: 1,
        summary: "Given",
        choices: &[],
        carry: Some(Carried {
            ranks: &[1],
            stone_counts: &[3],
        }),
    };
    let copy = claim.commit(&db, &publication).expect("copied").plan.id;
    publication.carry = None;
    let imported = import(&db, "Imported", &publication, None, &[], false)
        .expect("stored")
        .expect("a free name");
    for plan in [copy, imported] {
        let stored = db
            .get_saved_rough_plan(plan)
            .expect("read")
            .expect("present");
        assert_eq!(stored.meta.summary.as_deref(), Some("Given"));
    }
    let poses = crate::gui::rough_colour::store::load_pose_choices(&db, copy).expect("poses");
    drop(db);
    assert_eq!(poses.get(&(0, 2)), Some(&3));
}

#[test]
fn the_two_kinds_of_choice_are_counted_apart() {
    let vault = library();
    let (id, _) = seed(&vault, "Original");
    let db = vault.lock().expect("lock");
    let other = Connection::open(db.path().expect("a file")).expect("a second connection");
    let clear = || {
        other
            .execute("DELETE FROM stone_pose_choice WHERE plan_id = ?1", [id])
            .expect("cleared");
    };
    // The columns `pose, free_pose_json, locked, reason, wizard_pose`, then the counts.
    let rows = [
        ("0, NULL, NULL, NULL, 2", (0, 1)),
        ("2, NULL, NULL, NULL, NULL", (0, 1)),
        ("2, NULL, NULL, NULL, 0", (1, 0)),
        ("2, NULL, NULL, NULL, 3", (1, 1)),
        ("0, '{}', NULL, NULL, 0", (1, 0)),
        ("0, NULL, 1, NULL, 0", (1, 0)),
        ("0, NULL, NULL, 'r', 0", (1, 0)),
        ("0, NULL, NULL, NULL, 0", (0, 0)),
        ("", (0, 0)),
    ];
    for (values, (planner, wizard)) in rows {
        clear();
        if !values.is_empty() {
            other
                .execute(
                    &format!(
                        "INSERT INTO stone_pose_choice (plan_id, layout_index, stone_index,
                         pose, free_pose_json, locked, reason, wizard_pose)
                         VALUES (?1, 0, 0, {values})"
                    ),
                    [id],
                )
                .expect("a row");
        }
        let found = revision(&db, id);
        assert_eq!(
            (found.planner_choices, found.wizard_poses),
            (planner, wizard),
            "{values}"
        );
        assert_eq!(found.has_planner_choices(), planner != 0, "{values}");
        assert_eq!(found.has_wizard_poses(), wizard != 0, "{values}");
    }
    drop(db);
}

#[test]
fn a_claim_is_bound_by_reading() {
    let vault = library();
    let (id, _) = seed(&vault, "Original");
    let db = vault.lock().expect("lock");
    // The first call writes the library's stamp.
    db.library_stamp().expect("stamped");
    let other = foreign_writer(&db);
    Claim::bind(&db, "Copy", Some(id)).expect("reading needs no write lock");
    other.execute_batch("ROLLBACK").expect("lets go");
    other
        .execute_batch("CREATE INDEX x ON saved_rough_plans(name)")
        .expect("an index");
    let error = Claim::bind(&db, "Copy", Some(id)).err().expect("refused");
    drop(db);
    assert!(
        error.to_string().contains("added an index"),
        "{error}"
    );
}

#[test]
fn a_plan_whose_option_changed_elsewhere_is_noticed() {
    let vault = library();
    let (id, _) = seed(&vault, "Original");
    let db = vault.lock().expect("lock");
    let original = revision(&db, id);
    let mut claim = Claim::bind(&db, "Original", Some(id)).expect("bind");
    let other = Connection::open(db.path().expect("a file")).expect("a second connection");
    other
        .execute("INSERT INTO best_color_plan (plan_id) VALUES (?1)", [id])
        .expect("another writer");
    let publication = Publication {
        payload: &original.plan.payload,
        version: original.plan.version,
        summary: "Summary",
        choices: &[],
        carry: None,
    };
    let error = claim
        .commit(&db, &publication)
        .expect_err("the option changed");
    assert!(error.to_string().contains("Review the save again"), "{error}");

    let refused = |changes: &str, wanted: &str| {
        other.execute_batch(changes).expect("changed");
        let error = Claim::bind(&db, "Original", Some(id))
            .err()
            .expect("refused");
        assert!(error.to_string().contains(wanted), "{error}");
    };
    refused(
        "CREATE INDEX x ON best_color_plan(plan_id)",
        "added an index",
    );
    refused(
        "DROP TABLE best_color_plan; CREATE TABLE best_color_plan (plan_id INTEGER)",
        "cannot edit the library table best_color_plan",
    );
    drop(db);
}

#[test]
fn opening_a_plan_reads_no_cached_photo() {
    let vault = library();
    let (id, _) = seed(&vault, "Original");
    let db = vault.lock().expect("lock");
    let other = Connection::open(db.path().expect("a file")).expect("a second connection");
    drop(db);
    other
        .execute(
            "INSERT INTO rough_colour_photo (plan_id, view, kind, width, height, encoding,
             data_blob) VALUES (?1, 0, 'mask', 2, 2, 'u8', zeroblob(67108865))",
            [id],
        )
        .expect("an oversized photo");
    let opened = prepare_open(&vault, id).expect("an open hashes no photo");
    let session = crate::gui::rough_plan::saved::tests_db::opened_session(opened);
    let taken = snapshot(&session, false).expect("snapshot");
    let error = prepare_save(&vault, "Original", &taken)
        .err()
        .expect("a save that keeps the color reads it");
    assert!(error.contains("exceeds its storage limit"), "{error}");
}

#[test]
fn a_change_to_approved_photo_bytes_rejects_replacement() {
    let vault = library();
    let (id, photo) = seed(&vault, "Original");
    let db = vault.lock().expect("lock");
    let original = revision(&db, id);
    let mut claim =
        Claim::bind(&db, "Original", Some(original.plan.id)).expect("initial decision");
    let mut writer = VaultWriter::bind(&db).expect("other writer");
    writer
        .write(&db, |tx| {
            tx.execute(
                "UPDATE rough_colour_photo SET data_blob = ?1 WHERE plan_id = ?2",
                params![vec![2_u8; photo.data.len()], id],
            )?;
            Ok(())
        })
        .expect("photo changed");
    let current = revision(&db, id);
    let replacement = Publication {
        payload: &original.plan.payload,
        version: original.plan.version,
        summary: "Summary",
        choices: &[],
        carry: Some(Carried {
            ranks: &[1],
            stone_counts: &[3],
        }),
    };
    let error = claim
        .commit(&db, &replacement)
        .expect_err("stale photo revision");
    assert!(error.to_string().contains("changed"), "{error}");
    let after = revision(&db, id);
    drop(db);
    assert_eq!(after, current);
}
