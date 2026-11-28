//! What the library keeps for a re-import: the two field sets on `diagram_entries`, the
//! one-transaction import, and the lookup of a local file name.

use super::{super::*, fixtures::temp_db_path};
use crate::{
    local::{
        self, ExtrasStated, ImportTarget, ImportedAsc, ImportedExtras, LOCAL_SOURCE_ID,
        free_local_name, reconcile_import, supplied_fields,
    },
    model::{
        entry::FullDiagramRecord, field_set::FieldSet, frosting::StoredTierFrosting,
        metadata_update::MetadataUpdate,
    },
};

fn in_memory_db() -> Database {
    Database::new(Some(":memory:")).expect("create in-memory db")
}

fn asc_text(title: &str, ri: &str, gear: &str) -> String {
    format!(
        "GemCad 5.0\ng {gear} 0.0\ny 6 y\nI {ri}\nH {title}\n\
         a -41.000000 0.64991234 92 n 1 84 76 68 60\na 41.000000 0.5 92 n T\n"
    )
}

/// Imports `text` as `file_name` the way an import path does: the fields the file supplies are
/// taken before the merge, the stored row of the name settles the fresh parse, a file that is
/// another design goes under a free numbered name, and the result is written in one transaction.
/// `tweak` changes the parse before anything else (it stands for what a richer file states).
fn import_into(
    db: &Database,
    file_name: &str,
    text: &str,
    tweak: impl FnOnce(&mut ImportedAsc),
) -> (ImportTarget, i64) {
    let mut imported = local::import_asc(file_name, text, None).expect("a valid .asc");
    tweak(&mut imported);
    let supplied = supplied_fields(&imported.entry, &imported.detail);
    let existing = db
        .local_entry_id_for_file_name(file_name)
        .unwrap()
        .map(|id| db.get_diagram_full(id).unwrap().unwrap());
    let target = reconcile_import(
        &mut imported.entry,
        &mut imported.detail,
        existing.as_ref(),
        true,
    );
    match target {
        ImportTarget::Identical => return (target, existing.unwrap().entry_id),
        ImportTarget::OtherDesign => {
            let free = free_local_name(file_name, |name| {
                db.local_entry_id_for_file_name(name).unwrap().is_some()
            })
            .expect("a free name");
            imported = imported.renamed(&free);
        }
        ImportTarget::Absent | ImportTarget::Replaced => {}
    }
    let id = db
        .save_design_with_extras(
            &imported.entry,
            &imported.detail,
            &imported.extras,
            supplied,
            LOCAL_SOURCE_ID,
        )
        .expect("the import is stored");
    (target, id)
}

fn count_entries(db: &Database) -> i64 {
    db.conn
        .query_row("SELECT COUNT(*) FROM diagram_entries", [], |r| r.get(0))
        .unwrap()
}

/// The metadata update that changes nothing about `full`.
fn unchanged_update(full: &FullDiagramRecord) -> MetadataUpdate {
    MetadataUpdate {
        designer_info: full.designer_info.clone(),
        shape: full.shape.clone(),
        refractive_index: full.refractive_index.clone(),
        index_gear: full.index_gear.clone(),
        facets_count: full.facets_count.clone(),
        symmetry_order: full.symmetry_order.clone(),
        mirror_symmetry: full.mirror_symmetry,
        lw_ratio: full.lw_ratio.clone(),
        hw_ratio: full.hw_ratio.clone(),
        cw_ratio: full.cw_ratio.clone(),
        pw_ratio: full.pw_ratio.clone(),
        volume: full.volume.clone(),
    }
}

fn read(db: &Database, id: i64) -> FullDiagramRecord {
    db.get_diagram_full(id).unwrap().unwrap()
}

// ---- VC-2: hand edits and the fields a file supplied ------------------------------------

/// The finding's case: import, rename, type the index by hand, import a changed file again.
#[test]
fn a_rename_and_a_typed_index_survive_a_re_import_of_a_changed_file() {
    let db = in_memory_db();
    let (target, id) = import_into(&db, "round.asc", &asc_text("Round", "1.72", "96"), |_| {});
    assert_eq!(target, ImportTarget::Absent);
    assert_eq!(read(&db, id).hand_edits, FieldSet::EMPTY);

    db.rename_diagram_entry(id, "My round").unwrap();
    let stored = read(&db, id);
    db.update_diagram_metadata(
        id,
        &MetadataUpdate {
            refractive_index: Some("1.54".to_owned()),
            ..unchanged_update(&stored)
        },
    )
    .unwrap();
    assert_eq!(
        read(&db, id).hand_edits,
        FieldSet::TITLE.with(FieldSet::REFRACTIVE_INDEX),
        "the rename and the typed index are marked, and nothing else"
    );

    let (target, again) = import_into(&db, "round.asc", &asc_text("Round", "1.80", "120"), |_| {});
    assert_eq!(target, ImportTarget::Replaced);
    assert_eq!(again, id);
    assert_eq!(count_entries(&db), 1);
    let after = read(&db, id);
    assert_eq!(after.title, "My round");
    assert_eq!(after.refractive_index.as_deref(), Some("1.54"));
    assert_eq!(
        after.index_gear.as_deref(),
        Some("120"),
        "a field nobody edited follows the file"
    );
    assert_eq!(
        after.hand_edits,
        FieldSet::TITLE.with(FieldSet::REFRACTIVE_INDEX)
    );
    assert!(after.file_fields.contains(FieldSet::INDEX_GEAR));
}

#[test]
fn saving_the_metadata_unchanged_or_renaming_to_the_same_title_marks_nothing() {
    let db = in_memory_db();
    let (_, id) = import_into(&db, "a.asc", &asc_text("Same", "1.72", "96"), |_| {});
    let stored = read(&db, id);
    db.update_diagram_metadata(id, &unchanged_update(&stored))
        .unwrap();
    db.rename_diagram_entry(id, "  Same ").unwrap();
    assert_eq!(read(&db, id).hand_edits, FieldSet::EMPTY);
}

#[test]
fn a_changed_designer_text_marks_the_split_it_clears() {
    let db = in_memory_db();
    let (_, id) = import_into(&db, "a.asc", &asc_text("A", "1.72", "96"), |imported| {
        imported.detail.designer_info = Some("Ada; Journal".to_owned());
        imported.detail.designer = Some("Ada".to_owned());
        imported.detail.source_citation = Some("Journal".to_owned());
    });
    let stored = read(&db, id);
    db.update_diagram_metadata(
        id,
        &MetadataUpdate {
            designer_info: Some("Grace; Other Journal".to_owned()),
            ..unchanged_update(&stored)
        },
    )
    .unwrap();
    let after = read(&db, id);
    assert_eq!(after.designer, None);
    assert_eq!(
        after.hand_edits,
        FieldSet::DESIGNER_INFO
            .with(FieldSet::DESIGNER)
            .with(FieldSet::SOURCE_CITATION)
    );
}

#[test]
fn a_value_the_new_file_no_longer_has_is_cleared_and_a_row_without_sets_keeps_it() {
    let db = in_memory_db();
    let with_designer = |imported: &mut ImportedAsc| {
        imported.detail.designer = Some("Ada".to_owned());
    };
    let (_, id) = import_into(&db, "a.asc", &asc_text("A", "1.72", "96"), with_designer);
    assert_eq!(read(&db, id).designer.as_deref(), Some("Ada"));
    assert!(read(&db, id).file_fields.contains(FieldSet::DESIGNER));

    // A row stored before the sets existed: the designer stays when the file is blank.
    db.conn
        .execute("UPDATE diagram_entries SET file_fields = 0", [])
        .unwrap();
    import_into(&db, "a.asc", &asc_text("A", "1.73", "96"), |_| {});
    assert_eq!(read(&db, id).designer.as_deref(), Some("Ada"));

    // The last file supplied it again; the next one does not: it is cleared.
    import_into(&db, "a.asc", &asc_text("A", "1.74", "96"), with_designer);
    assert!(read(&db, id).file_fields.contains(FieldSet::DESIGNER));
    import_into(&db, "a.asc", &asc_text("A", "1.75", "96"), |_| {});
    assert_eq!(read(&db, id).designer, None);
}

#[test]
fn the_sets_are_columns_added_once_with_nothing_set() {
    let path = temp_db_path("import_identity_columns");
    let path = path.to_str().unwrap();
    let db = Database::new(Some(path)).expect("create");
    let (_, id) = import_into(&db, "a.asc", &asc_text("A", "1.72", "96"), |_| {});
    db.conn
        .execute_batch(
            "ALTER TABLE diagram_entries DROP COLUMN hand_edits;
             ALTER TABLE diagram_entries DROP COLUMN file_fields;",
        )
        .expect("an old library without the columns");
    drop(db);

    for open in 0..2 {
        let db = Database::new(Some(path)).expect("open and migrate");
        for column in ["hand_edits", "file_fields"] {
            assert!(
                Database::column_exists(&db.conn, "diagram_entries", column).unwrap(),
                "{column} after open {open}"
            );
        }
        let stored = read(&db, id);
        assert_eq!(stored.hand_edits, FieldSet::EMPTY);
        assert_eq!(stored.file_fields, FieldSet::EMPTY);
    }
    let _ = std::fs::remove_file(path);
}

/// A read-only open of a file an older build wrote has no migration: the record reads with two
/// empty sets instead of failing.
#[test]
fn a_library_without_the_columns_reads_with_empty_sets() {
    let db = in_memory_db();
    let (_, id) = import_into(&db, "a.asc", &asc_text("A", "1.72", "96"), |_| {});
    db.conn
        .execute_batch(
            "ALTER TABLE diagram_entries DROP COLUMN hand_edits;
             ALTER TABLE diagram_entries DROP COLUMN file_fields;",
        )
        .unwrap();
    let stored = read(&db, id);
    assert_eq!(stored.title, "A");
    assert_eq!(stored.hand_edits, FieldSet::EMPTY);
    assert_eq!(stored.file_fields, FieldSet::EMPTY);
}

// ---- VC-3: the key of a local design ----------------------------------------------------

#[test]
fn two_different_schedules_under_one_name_are_two_rows_and_an_edited_one_replaces() {
    let db = in_memory_db();
    let (_, first) = import_into(&db, "round.asc", &asc_text("Round A", "1.72", "96"), |_| {});
    let (target, second) = import_into(
        &db,
        "round.asc",
        &asc_text("Brilliant B", "1.72", "96"),
        |_| {},
    );
    assert_eq!(target, ImportTarget::OtherDesign);
    assert_ne!(first, second);
    assert_eq!(count_entries(&db), 2);
    let kept = read(&db, first);
    assert_eq!(kept.title, "Round A", "the first design is not replaced");
    assert_eq!(kept.attached_files[0].name, "round.asc");
    let numbered = read(&db, second);
    assert_eq!(numbered.url, "local://round (2).asc");
    assert_eq!(numbered.title, "Brilliant B");
    assert_eq!(numbered.attached_files[0].name, "round (2).asc");

    // The first design edited and imported again under its name replaces its own row.
    let (target, again) = import_into(&db, "round.asc", &asc_text("Round A", "1.80", "96"), |_| {});
    assert_eq!(target, ImportTarget::Replaced);
    assert_eq!(again, first);
    assert_eq!(count_entries(&db), 2);
    assert_eq!(read(&db, first).refractive_index.as_deref(), Some("1.8"));

    // A third design finds the next free number.
    let (_, third) = import_into(
        &db,
        "round.asc",
        &asc_text("Cushion C", "1.72", "96"),
        |_| {},
    );
    assert_eq!(read(&db, third).url, "local://round (3).asc");
}

#[test]
fn a_local_file_name_finds_its_row_in_another_case_or_unicode_form() {
    let db = in_memory_db();
    let (_, id) = import_into(&db, "round.asc", &asc_text("Round", "1.72", "96"), |_| {});
    assert_eq!(
        db.local_entry_id_for_file_name("round.asc").unwrap(),
        Some(id)
    );
    assert_eq!(
        db.local_entry_id_for_file_name("Round.asc").unwrap(),
        Some(id)
    );
    assert_eq!(
        db.local_entry_id_for_file_name("ROUND.ASC").unwrap(),
        Some(id)
    );
    assert_eq!(db.local_entry_id_for_file_name("rounds.asc").unwrap(), None);

    let (_, cafe) = import_into(
        &db,
        "caf\u{e9}.asc",
        &asc_text("Cafe", "1.72", "96"),
        |_| {},
    );
    assert_eq!(
        db.local_entry_id_for_file_name("cafe\u{301}.asc").unwrap(),
        Some(cafe),
        "a decomposed accent is the composed letter"
    );
    assert_eq!(db.local_entry_id_for_file_name("cafe.asc").unwrap(), None);

    // Two rows that differ in case only: the exact url wins.
    let upper = db
        .save_diagram_entry(
            &FacetingDiagramEntry {
                title: "Upper".to_owned(),
                url: "local://Round.asc".to_owned(),
                design_id: String::new(),
            },
            LOCAL_SOURCE_ID,
        )
        .unwrap();
    assert_eq!(
        db.local_entry_id_for_file_name("Round.asc").unwrap(),
        Some(upper)
    );
    assert_eq!(
        db.local_entry_id_for_file_name("round.asc").unwrap(),
        Some(id)
    );
    assert_eq!(
        db.local_entry_id_for_file_name("rOUND.asc").unwrap(),
        Some(id),
        "of several matches the lowest id"
    );
}

// ---- VC-8: the import in one transaction ------------------------------------------------

fn extras(tag: &str, tier: u32, effects: &str) -> ImportedExtras {
    ImportedExtras {
        tags: vec![tag.to_owned()],
        ignored: true,
        planner_excluded: true,
        stated: ExtrasStated::Design,
        frosting: vec![StoredTierFrosting::whole(tier)],
        inclusion_effects: Some(effects.to_owned()),
        ..ImportedExtras::default()
    }
}

#[test]
fn an_import_writes_the_entry_the_detail_and_every_extra_together() {
    let db = in_memory_db();
    let imported = local::import_asc("m.asc", &asc_text("M", "1.72", "96"), None).unwrap();
    let supplied = supplied_fields(&imported.entry, &imported.detail);
    let id = db
        .save_design_with_extras(
            &imported.entry,
            &imported.detail,
            &extras("Competition", 2, "play of color"),
            supplied,
            LOCAL_SOURCE_ID,
        )
        .unwrap();
    let stored = read(&db, id);
    assert_eq!(stored.title, "M");
    assert_eq!(stored.file_fields, supplied);
    assert_eq!(stored.frosting, vec![StoredTierFrosting::whole(2)]);
    assert_eq!(
        db.diagram_inclusion_effects(id).unwrap().as_deref(),
        Some("play of color")
    );
    assert_eq!(db.tags_for_entry(id).unwrap()[0].name, "Competition");
    assert!(db.is_diagram_ignored(id).unwrap());
    assert!(db.planner_excluded_ids().unwrap().contains(&id));
}

/// A plain `.asc` states none of the four render-state fields and leaves the row's own alone.
#[test]
fn a_source_that_states_no_render_state_leaves_the_rows_alone() {
    let db = in_memory_db();
    let imported = local::import_asc("m.asc", &asc_text("M", "1.72", "96"), None).unwrap();
    let id = db
        .save_design_with_extras(
            &imported.entry,
            &imported.detail,
            &extras("Old", 1, "old effects"),
            FieldSet::EMPTY,
            LOCAL_SOURCE_ID,
        )
        .unwrap();
    db.save_design_with_extras(
        &imported.entry,
        &imported.detail,
        &ImportedExtras::default(),
        FieldSet::EMPTY,
        LOCAL_SOURCE_ID,
    )
    .unwrap();
    assert_eq!(
        db.diagram_frosting(id).unwrap(),
        vec![StoredTierFrosting::whole(1)]
    );
    assert_eq!(
        db.diagram_inclusion_effects(id).unwrap().as_deref(),
        Some("old effects")
    );
}

/// A failure in the middle of the extras leaves the old row and its old side rows.
#[test]
fn a_failure_in_the_middle_of_an_import_leaves_the_old_row_and_its_side_rows() {
    let db = in_memory_db();
    let old = local::import_asc("m.asc", &asc_text("Old", "1.72", "96"), None).unwrap();
    let old_supplied = supplied_fields(&old.entry, &old.detail);
    let id = db
        .save_design_with_extras(
            &old.entry,
            &old.detail,
            &extras("Old", 1, "old effects"),
            old_supplied,
            LOCAL_SOURCE_ID,
        )
        .unwrap();

    db.conn
        .execute_batch(
            "CREATE TRIGGER refuse_effects BEFORE INSERT ON diagram_inclusion_effects
             BEGIN SELECT RAISE(ABORT, 'effects refused'); END;",
        )
        .unwrap();
    let new = local::import_asc("m.asc", &asc_text("New", "1.90", "96"), None).unwrap();
    let error = db
        .save_design_with_extras(
            &new.entry,
            &new.detail,
            &extras("New", 5, "new effects"),
            FieldSet::EMPTY,
            LOCAL_SOURCE_ID,
        )
        .expect_err("the refused effects fail the import");
    assert!(
        format!("{error:#}").contains("effects refused"),
        "the cause reaches the caller: {error:#}"
    );

    assert_eq!(count_entries(&db), 1);
    let stored = read(&db, id);
    assert_eq!(stored.title, "Old", "the entry row was rolled back");
    assert_eq!(
        stored.refractive_index.as_deref(),
        Some("1.72"),
        "and the detail"
    );
    assert_eq!(stored.file_fields, old_supplied);
    assert_eq!(stored.frosting, vec![StoredTierFrosting::whole(1)]);
    assert_eq!(
        db.diagram_inclusion_effects(id).unwrap().as_deref(),
        Some("old effects")
    );
    let tags: Vec<String> = db
        .tags_for_entry(id)
        .unwrap()
        .into_iter()
        .map(|tag| tag.name)
        .collect();
    assert_eq!(tags, ["Old"]);
}
