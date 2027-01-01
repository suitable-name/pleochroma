//! What the library keeps for a re-import: the two field sets on `diagram_entries`, the
//! one-transaction import, and the lookup of a local file name.

use super::{super::*, fixtures::temp_db_path};
use crate::{
    local::{
        self, ExtrasStated, ImportTarget, ImportedAsc, ImportedExtras, LOCAL_SOURCE_ID,
        SettleRules, free_local_name, reconcile_import_among, supplied_fields,
    },
    model::{
        entry::FullDiagramRecord,
        field_set::FieldSet,
        frosting::StoredTierFrosting,
        metadata_patch::{FieldEdit, MetadataPatch},
        metadata_update::MetadataUpdate,
    },
};

pub(super) fn in_memory_db() -> Database {
    Database::new(Some(":memory:")).expect("create in-memory db")
}

pub(super) fn asc_text(title: &str, ri: &str, gear: &str) -> String {
    format!(
        "GemCad 5.0\ng {gear} 0.0\ny 6 y\nI {ri}\nH {title}\n\
         a -41.000000 0.64991234 92 n 1 84 76 68 60\na 41.000000 0.5 92 n T\n"
    )
}

/// Imports `text` as `file_name` the way an import path does: the fields the file supplies are
/// taken before the merge, the stored row of the name settles the fresh parse, a file that is
/// another design goes under a free numbered name, and the result is written in one transaction.
/// `tweak` changes the parse before anything else (it stands for what a richer file states).
pub(super) fn import_into(
    db: &Database,
    file_name: &str,
    text: &str,
    tweak: impl FnOnce(&mut ImportedAsc),
) -> (ImportTarget, i64) {
    let mut imported = local::import_asc(file_name, text, None).expect("a valid .asc");
    tweak(&mut imported);
    store_as_import(db, file_name, imported)
}

/// [`import_into`] for a design file (`.psdd`).
pub(super) fn import_design_into(db: &Database, file_name: &str, text: &str) -> (ImportTarget, i64) {
    let imported =
        local::import_native_design(file_name, text.as_bytes()).expect("a valid design file");
    store_as_import(db, file_name, imported)
}

/// The settling and writing of [`import_into`] for one parsed file.
fn store_as_import(
    db: &Database,
    file_name: &str,
    mut imported: ImportedAsc,
) -> (ImportTarget, i64) {
    let supplied = supplied_fields(&imported.entry, &imported.detail);
    let family: Vec<FullDiagramRecord> = db
        .local_family_for_file_name(file_name)
        .unwrap()
        .into_iter()
        .map(|id| db.get_diagram_full(id).unwrap().unwrap())
        .collect();
    let (target, row) =
        reconcile_import_among(
            &mut imported.entry,
            &mut imported.detail,
            &family,
            &SettleRules {
                skip_identical: true,
                by_id_only: &[],
            },
        );
    match (target, row) {
        (ImportTarget::Identical, Some(row)) => return (target, row.entry_id),
        (ImportTarget::Replaced, Some(row)) => {
            // The row found keeps its own name (and so its url), also a numbered one.
            if let Some(name) = row.url.strip_prefix("local://") {
                imported = imported.renamed(name);
            }
        }
        (ImportTarget::OtherDesign, _) => {
            let free = free_local_name(file_name, |name| {
                db.local_entry_id_for_file_name(name).unwrap().is_some()
            })
            .expect("a free name");
            imported = imported.renamed(&free);
        }
        _ => {}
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

pub(super) fn count_entries(db: &Database) -> i64 {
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

pub(super) fn read(db: &Database, id: i64) -> FullDiagramRecord {
    db.get_diagram_full(id).unwrap().unwrap()
}

// ---- Hand edits and the fields a file supplied ------------------------------------

/// Import, rename, type the index by hand, import a changed file again.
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

    // Regearing changes the cut key, so carry the row's identity as an exported ASC does.
    let revised = format!(
        "{}F {}\n",
        asc_text("Round", "1.80", "120"),
        local::format_source_entry_footnote(id)
    );
    let (target, again) = import_into(&db, "round.asc", &revised, |_| {});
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
    let stamp = db.entry_updated_at(id).unwrap();
    db.update_diagram_metadata(id, &unchanged_update(&stored))
        .unwrap();
    assert!(db.entry_updated_at(id).unwrap() > stamp);
    let before = db.entry_updated_at(id).unwrap();
    db.rename_diagram_entry(id, "  Same ").unwrap();
    assert_eq!(db.entry_updated_at(id).unwrap(), before);
    assert_eq!(read(&db, id).hand_edits, FieldSet::EMPTY);
    // The metadata half of the combined call moves the stamp by itself.
    db.rename_and_update_metadata(id, "Same", &unchanged_update(&stored))
        .unwrap();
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

/// A new designer line is kept by a later import, and the file's old designer stays away.
#[test]
fn a_patched_designer_marks_the_split_it_clears_and_survives_a_re_import() {
    let old = |imported: &mut ImportedAsc| {
        imported.detail.designer_info = Some("Ada; Journal".to_owned());
        imported.detail.designer = Some("Ada".to_owned());
        imported.detail.source_citation = Some("Journal".to_owned());
    };
    let db = in_memory_db();
    let (_, id) = import_into(&db, "a.asc", &asc_text("A", "1.72", "96"), old);
    let split = FieldSet::DESIGNER_INFO
        .with(FieldSet::DESIGNER)
        .with(FieldSet::SOURCE_CITATION);

    let tx = db.conn.unchecked_transaction().unwrap();
    let patch = MetadataPatch {
        designer_info: FieldEdit::Set("Grace".into()),
        ..MetadataPatch::default()
    };
    let changed = Database::apply_metadata_patch(&tx, id, &patch).unwrap();
    tx.commit().unwrap();
    assert_eq!(changed, split);
    assert_eq!(read(&db, id).hand_edits, split);

    import_into(&db, "a.asc", &asc_text("A", "1.73", "96"), old);
    let after = read(&db, id);
    assert_eq!(after.designer_info.as_deref(), Some("Grace"));
    assert_eq!(after.designer, None);
    assert_eq!(after.source_citation, None);
    assert_eq!(after.refractive_index.as_deref(), Some("1.73"));
}

/// A value the new file no longer has is cleared, and a row without sets keeps it.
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

// ---- The key of a local design ----------------------------------------------------

/// Two different schedules imported under one name are two rows, the second under a
/// numbered name; an edited copy of the first replaces its own row.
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

/// A folder imported twice settles the second design against its own numbered row, not
/// only against the first row of the name: no `round (3).asc` appears.
#[test]
fn importing_the_same_two_files_again_adds_no_row() {
    let db = in_memory_db();
    let first_text = asc_text("Round A", "1.72", "96");
    let second_text = asc_text("Brilliant B", "1.72", "96");
    let (_, first) = import_into(&db, "round.asc", &first_text, |_| {});
    let (_, second) = import_into(&db, "round.asc", &second_text, |_| {});
    assert_eq!(count_entries(&db), 2);

    let (target, again_first) = import_into(&db, "round.asc", &first_text, |_| {});
    assert_eq!(target, ImportTarget::Identical);
    assert_eq!(again_first, first);
    let (target, again_second) = import_into(&db, "round.asc", &second_text, |_| {});
    assert_eq!(target, ImportTarget::Identical, "found in row 2, not row 1");
    assert_eq!(again_second, second);
    assert_eq!(count_entries(&db), 2, "no `round (3).asc`");
}

/// An edited copy of the design stored as `round (2).asc` replaces that row, which keeps
/// its id and its url.
#[test]
fn an_edited_numbered_sibling_replaces_its_own_row() {
    let db = in_memory_db();
    import_into(&db, "round.asc", &asc_text("Round A", "1.72", "96"), |_| {});
    let (_, second) = import_into(
        &db,
        "round.asc",
        &asc_text("Brilliant B", "1.72", "96"),
        |_| {},
    );
    let (target, edited) = import_into(
        &db,
        "round.asc",
        &asc_text("Brilliant B", "1.80", "96"),
        |_| {},
    );
    assert_eq!(target, ImportTarget::Replaced);
    assert_eq!(edited, second);
    assert_eq!(count_entries(&db), 2);
    let row = read(&db, second);
    assert_eq!(row.url, "local://round (2).asc");
    assert_eq!(row.refractive_index.as_deref(), Some("1.8"));
    assert_eq!(row.attached_files[0].name, "round (2).asc");
}

/// The family is every numbered row, gaps in the numbers included.
#[test]
fn a_gap_in_the_numbers_is_still_one_family() {
    let db = in_memory_db();
    let (_, one) = import_into(&db, "round.asc", &asc_text("Round A", "1.72", "96"), |_| {});
    let (_, three) = import_into(
        &db,
        "round (3).asc",
        &asc_text("Cushion C", "1.72", "96"),
        |_| {},
    );
    import_into(&db, "other.asc", &asc_text("Other", "1.72", "96"), |_| {});
    assert_eq!(
        db.local_family_for_file_name("round.asc").unwrap(),
        [one, three]
    );
    let (target, again) = import_into(
        &db,
        "round.asc",
        &asc_text("Cushion C", "1.80", "96"),
        |_| {},
    );
    assert_eq!(target, ImportTarget::Replaced);
    assert_eq!(again, three);
    assert_eq!(count_entries(&db), 3);
}

/// `Round.asc` and a decomposed accent find the row of the same file name.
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

/// A design file finds the row of its schedule, and another design under its name is stored
/// under its own name, ahead of the schedule's row in the family of that name.
#[test]
fn a_design_file_finds_the_row_of_its_schedule() {
    let db = in_memory_db();
    let ring = local::design_text(local::ID_ONE, "Ring");
    let imported = local::import_asc(
        "ring.asc",
        &asc_text("Ring", "1.54", "96"),
        Some(("ring.psdd", ring.as_bytes())),
    )
    .unwrap();
    let (_, first) = store_as_import(&db, "ring.asc", imported);

    let same = import_design_into(&db, "ring.psdd", &ring);
    assert_eq!(same, (ImportTarget::Identical, first));

    let newer = local::design_text(local::ID_ONE, "Ring, new");
    let replaced = import_design_into(&db, "ring.psdd", &newer);
    assert_eq!(replaced, (ImportTarget::Replaced, first));
    assert_eq!(count_entries(&db), 1);
    let row = read(&db, first);
    assert_eq!(row.url, "local://ring.asc");
    let names: Vec<&str> = row
        .attached_files
        .iter()
        .map(|file| file.name.as_str())
        .collect();
    assert_eq!(names, ["ring.psdd"]);

    let other = local::design_text(local::ID_TWO, "Ring");
    let (target, second) = import_design_into(&db, "ring.psdd", &other);
    assert_eq!(target, ImportTarget::OtherDesign);
    assert_eq!(count_entries(&db), 2);
    assert_eq!(read(&db, second).url, "local://ring.psdd");
    assert_eq!(
        db.local_family_for_file_name("ring.psdd").unwrap(),
        [second, first],
        "the own kind first, although its id is higher"
    );
}

/// The mark of one design is read for that design alone.
#[test]
fn one_designs_planner_mark_is_its_own() {
    let db = in_memory_db();
    let (_, a) = import_into(&db, "a.asc", &asc_text("A", "1.72", "96"), |_| {});
    let (_, b) = import_into(&db, "b.asc", &asc_text("B", "1.72", "96"), |_| {});
    let before = db.family_row(a).unwrap();
    db.set_planner_excluded(b, true).unwrap();
    assert_eq!(db.family_row(a).unwrap().side_state, before.side_state);
    db.set_planner_excluded(a, true).unwrap();
    assert_ne!(db.family_row(a).unwrap().side_state, before.side_state);
}

// ---- The import in one transaction ------------------------------------------------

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

/// One call writes the entry, the detail and every extra.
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

/// The guarded write reads the family again inside its transaction. A row
/// added, edited or removed after the decision stops it with nothing written; an unchanged
/// family is written.
///
/// Fails when `store_import` writes or deletes caches without comparing the rows.
#[test]
fn a_guarded_import_writes_only_over_the_family_it_was_decided_about() {
    let db = in_memory_db();
    let (_, id) = import_into(&db, "m.asc", &asc_text("M", "1.72", "96"), |_| {});
    let seen = db.local_family_revisions("m.asc").unwrap();
    assert_eq!(seen.iter().map(|row| row.id).collect::<Vec<_>>(), [id]);
    let new = local::import_asc("m.asc", &asc_text("New", "1.90", "96"), None).unwrap();
    let extras = ImportedExtras::default();
    let write = |rows: &[FamilyRow]| {
        db.store_import(
            Some(FamilyGuard {
                file_name: "m.asc",
                rows,
            }),
            &import_write(&new, &extras, ImportEffect::NewDesign),
        )
        .unwrap()
    };
    store_picture(&db, id);

    db.rename_diagram_entry(id, "Renamed").unwrap();
    assert_eq!(write(&seen), None, "edited");
    assert_eq!(read(&db, id).title, "Renamed");

    let edited = db.local_family_revisions("m.asc").unwrap();
    import_into(&db, "m (2).asc", &asc_text("Two", "1.54", "96"), |_| {});
    assert_eq!(write(&edited), None, "a sibling added");
    assert_eq!(read(&db, id).title, "Renamed");

    let both = db.local_family_revisions("m.asc").unwrap();
    db.delete_diagram_entry(both[1].id).unwrap();
    assert_eq!(write(&both), None, "a row removed");
    assert_eq!(
        db.get_preview_images(id).unwrap().generated_at,
        Some(5),
        "a refused write deletes nothing"
    );

    let now = db.local_family_revisions("m.asc").unwrap();
    let stored = write(&now).expect("an unchanged family is written");
    assert_eq!(stored.id, id);
    assert_eq!(read(&db, id).title, "New");
    assert_eq!(count_entries(&db), 1);
}

// ---- one import, one transaction ----------------------------------------------------------

/// The write of `imported` with no file fields, from the local source.
pub(super) fn import_write<'a>(
    imported: &'a ImportedAsc,
    extras: &'a ImportedExtras,
    effect: ImportEffect<'a>,
) -> ImportWrite<'a> {
    ImportWrite {
        entry: &imported.entry,
        detail: &imported.detail,
        extras,
        file_fields: FieldSet::EMPTY,
        source_id: LOCAL_SOURCE_ID,
        effect,
    }
}

/// Stores one preview picture of `id`, generated at 5.
pub(super) fn store_picture(db: &Database, id: i64) {
    let revision = db.entry_updated_at(id).unwrap();
    assert!(
        db.save_preview_images(id, Some(&[1]), None, 5, "fp", revision)
            .unwrap()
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
