//! The causes a refused write-back names and the binding a concurrent edit leaves.

use super::{
    super::recovery::ContentRevision, CatalogueSaves, CatalogueSource, CatalogueWriteBack,
    SavedCatalogue, SavedFiles, StagedWriteBack,
};
use crate::gui::library::own_writes;
use pleochroma_cut_core::{
    ConstraintTier, Design, PreformSpec, ScheduleMeta, catalogue_asc,
    native::{AttachmentBlob, AttachmentRole, DesignExtras, DesignMetadata, design_from_str, design_to_string},
};
use pleochroma_vault::{
    db::sqlite::Database,
    local::{LOCAL_SOURCE_ID, import_asc, supplied_fields},
    model::entry::FullDiagramRecord,
};
use std::sync::{Arc, Mutex};

/// The cutting instructions and the design file of a round brilliant with the design id `id`.
fn files_of(id: &str) -> (String, String) {
    let design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    let asc = catalogue_asc(&design, None, None).expect("an asc").asc_text;
    let metadata = DesignMetadata {
        id: id.to_owned(),
        title: "Ring".to_owned(),
        ..DesignMetadata::default()
    };
    let attachments = [AttachmentBlob::new("bench.pdf", AttachmentRole::Pdf, b"%PDF".to_vec())];
    let extras = DesignExtras {
        metadata: Some(&metadata),
        attachments: &attachments,
        ..DesignExtras::default()
    };
    let text = design_to_string(&design, None, &extras).expect("a design file");
    (asc, text)
}

fn saved_files<'a>(asc: &'a str, design: &'a str) -> SavedFiles<'a> {
    SavedFiles {
        asc_filename: "ring.asc",
        asc_text: asc,
        design_filename: "ring.psdd",
        design_text: design,
    }
}

fn cause(saves: &CatalogueSaves, db: &Arc<Mutex<Database>>, order: u64, id: Option<i64>, files: &SavedFiles<'_>) -> String {
    saves
        .write(db, order, ContentRevision::default(), id, files)
        .expect("the newest write")
        .expect_err("a refused write-back")
}

fn assert_bench_pdf(row: &FullDiagramRecord) {
    let mut files = row.attached_files.iter().filter(|file| file.name == "bench.pdf");
    assert_eq!(files.next().expect("the row has bench.pdf").content.as_slice(), b"%PDF");
    assert!(files.next().is_none(), "bench.pdf must be stored exactly once");
}

/// Saves `files` as a new row and returns its id and the source an editor that loads it holds.
fn saved_row(db: &Arc<Mutex<Database>>, files: &SavedFiles<'_>) -> (i64, CatalogueSource) {
    let (id, outcome) = CatalogueSaves::default()
        .write(db, 1, ContentRevision::default(), None, files)
        .expect("the newest write")
        .expect("a new row");
    assert!(matches!(outcome, CatalogueWriteBack::NewRow));
    let vault = db.lock().expect("vault");
    let source = CatalogueSource::capture(&vault, id).expect("the row reads").expect("the row is there");
    let row = vault.get_diagram_full(id).expect("read the seeded attachments").expect("seeded row");
    drop(vault);
    assert_bench_pdf(&row);
    (id, source)
}

#[test]
fn each_refusal_of_the_write_back_says_its_cause_only() {
    let folder = tempfile::tempdir().expect("library folder");
    let library = folder.path().join("vault.sqlite");
    let db = Arc::new(Mutex::new(Database::new(library.to_str()).expect("vault")));
    let (asc, design) = files_of("11111111-1111-4111-8111-111111111111");
    let files = saved_files(&asc, &design);
    let mut causes = Vec::new();

    let unconfirmed = cause(&CatalogueSaves::default(), &db, 1, Some(5), &files);
    assert_eq!(
        unconfirmed,
        "The library design this file belongs to could not be confirmed. Load it again before \
         saving"
    );
    causes.push(unconfirmed);

    let unreadable = cause(
        &CatalogueSaves::default(),
        &db,
        1,
        None,
        &saved_files(&asc, "this is not a design file"),
    );
    assert_ne!(unreadable, "");
    assert!(!unreadable.contains("Saved to disk"), "{unreadable}");
    causes.push(unreadable);

    let (id, source) = saved_row(&db, &files);
    let (other_asc, other_design) = files_of("22222222-2222-4222-8222-222222222222");
    let other = import_asc(
        "ring.asc",
        &other_asc,
        Some(("ring.psdd", other_design.as_bytes())),
    )
    .expect("the other design imports");
    {
        let db = db.lock().expect("vault");
        let supplied = supplied_fields(&other.entry, &other.detail);
        own_writes::keeping_design(&db, &[id], || {
            db.save_design_with_extras(
                &other.entry,
                &other.detail,
                &other.extras,
                supplied,
                LOCAL_SOURCE_ID,
            )
        })
        .expect("the other design takes the row");
    }
    let saves = CatalogueSaves::default();
    saves.seed(source.clone(), None);
    let taken = cause(&saves, &db, 1, Some(id), &files);
    assert_eq!(taken, "The library holds a different design in this place now");
    causes.push(taken);

    let saves = CatalogueSaves::default();
    saves.seed(source, None);
    let elsewhere = folder.path().join("other.sqlite");
    *db.lock().expect("vault") = Database::new(elsewhere.to_str()).expect("another library");
    let replaced = cause(&saves, &db, 1, Some(id), &files);
    assert_eq!(
        replaced,
        "The library was replaced since this design was opened"
    );
    causes.push(replaced);

    for text in causes {
        assert!(!text.contains("atalog"), "{text}");
    }
}

#[test]
fn the_save_adopts_its_committed_row_on_either_side_of_the_edit_reply() {
    for replies_before_commit in 0..=2_u8 {
        let folder = tempfile::tempdir().expect("library folder");
        let library = folder.path().join("vault.sqlite");
        let db = Arc::new(Mutex::new(Database::new(library.to_str()).expect("vault")));
        let (asc, design) = files_of("11111111-1111-4111-8111-111111111111");
        let files = saved_files(&asc, &design);
        let (id, original) = saved_row(&db, &files);
        assert_eq!(original.row.title, "Ring");

        let saves = CatalogueSaves::default();
        saves.seed(original.clone(), Some(ContentRevision::default()));
        let (renamed, changed, journal) = {
            let db = db.lock().expect("vault");
            own_writes::keeping_design(&db, &[id], || {
                db.rename_diagram_entry(id, "Renamed ring").expect("rename");
            });
            let middle = CatalogueSource::capture(&db, id).expect("capture").expect("renamed row");
            own_writes::keeping_design(&db, &[id], || {
                db.add_tag_to_entry(id, "Bench").expect("tag");
                db.set_planner_excluded(id, true).expect("exclusion");
            });
            let final_row = CatalogueSource::capture(&db, id).expect("capture").expect("marked row");
            (middle, final_row, db.own_writes())
        };
        let replies = [(&original.row, &renamed.row), (&renamed.row, &changed.row)];
        let rebind = |(before, after)| saves.rebind_edit(&journal, before, after, &changed.vault);
        // Stage against the actual edited predecessor while the pending Save still holds A.
        let staged = StagedWriteBack::prepare(&db, Some(&original), &files).expect("stage write");
        assert_eq!(staged.own.as_ref(), Some(&changed.row));
        for &reply in &replies[..usize::from(replies_before_commit)] {
            assert!(rebind(reply));
        }
        let revision = ContentRevision { geometry: 1, metadata: u64::from(replies_before_commit) };
        let completed = SavedCatalogue { content_revision: revision, file_content: files.fingerprint() };
        let committed = {
            let db = db.lock().expect("vault");
            assert!(matches!(
                saves.commit_staged(&db, &staged, Some(&original), false, completed)
                    .expect("staging checked").expect("no renewal needed"),
                Ok((stored, CatalogueWriteBack::UpdatedExisting)) if stored == id
            ));
            CatalogueSource::capture(&db, id).expect("capture").expect("committed binding")
        };
        assert_ne!(committed, changed);
        assert_eq!(saves.source(), Some(committed.clone()));
        assert_eq!(saves.saved_entry_at(revision), Some(committed.clone()));
        for &reply in &replies[usize::from(replies_before_commit)..] {
            assert!(rebind(reply), "the late edit still changes the file's metadata revision");
            assert_eq!(saves.source(), Some(committed.clone()));
            assert_eq!(saves.saved_entry_at(revision), None);
        }
        let db = db.lock().expect("vault");
        let row = db.get_diagram_full(id).expect("read").expect("row");
        assert_eq!(row.title, "Renamed ring");
        assert!(db.planner_excluded_ids().expect("exclusions").contains(&id));
        let tags: Vec<_> = db.tags_for_entry(id).expect("tags").into_iter().map(|tag| tag.name).collect();
        drop(db);
        assert_eq!(tags, ["Bench"]);
        assert_bench_pdf(&row);
    }
}

#[test]
fn a_foreign_edit_between_staging_and_commit_keeps_its_row() {
    let folder = tempfile::tempdir().expect("library folder");
    let path = folder.path().join("vault.sqlite");
    let db = Arc::new(Mutex::new(Database::new(path.to_str()).expect("vault")));
    let (asc, design) = files_of("11111111-1111-4111-8111-111111111111");
    let files = saved_files(&asc, &design);
    let (id, original) = saved_row(&db, &files);
    let staged = StagedWriteBack::prepare(&db, Some(&original), &files).expect("stage write");
    let outside = Database::new(path.to_str()).expect("another connection");
    outside.rename_diagram_entry(id, "Changed outside").expect("foreign edit");
    let db = db.lock().expect("vault");
    let foreign = CatalogueSource::capture(&db, id).expect("read revision").expect("row");
    assert_ne!(foreign, original);
    own_writes::keeping_design(&db, &[id], || {
        db.add_tag_to_entry(id, "After the foreign edit").expect("local tag");
    });
    let updated = CatalogueSource::capture(&db, id).expect("reread revision").expect("row");
    assert_ne!(updated, foreign);
    assert!(!staged.has_own_successor(&db).expect("classify the edit"));
    let error = staged.commit(&db, Some(&original), false).expect_err("foreign edit refuses");
    assert_eq!(error, "The design was changed elsewhere");
    assert_eq!(
        CatalogueSource::capture(&db, id).expect("reread revision"),
        Some(updated)
    );
    drop(db);
}

#[test]
fn an_edit_after_staging_renews_the_commit_without_restoring_removed_marks() {
    let folder = tempfile::tempdir().expect("library folder");
    let path = folder.path().join("vault.sqlite");
    let db = Arc::new(Mutex::new(Database::new(path.to_str()).expect("vault")));
    let (asc, design) = files_of("11111111-1111-4111-8111-111111111111");
    let mut loaded = design_from_str(&design).expect("loads");
    loaded.metadata.tags = vec!["Remove this".to_owned()];
    loaded.metadata.ignored = true;
    loaded.metadata.planner_excluded = true;
    let text = design_to_string(&loaded.design, None, &DesignExtras {
        metadata: Some(&loaded.metadata),
        attachments: &loaded.attachments,
        ..DesignExtras::default()
    }).expect("serializes the marks");
    let files = saved_files(&asc, &text);
    let (id, original) = saved_row(&db, &files);
    let saves = CatalogueSaves::default();
    saves.seed(original.clone(), Some(ContentRevision::default()));
    let staged = StagedWriteBack::prepare(&db, Some(&original), &files).expect("stage");
    {
        let db = db.lock().expect("vault");
        let tags = db.tags_for_entry(id).expect("tags");
        assert_eq!(tags.len(), 1);
        assert!(db.is_diagram_ignored(id).expect("ignored mark"));
        assert!(db.planner_excluded_ids().expect("exclusions").contains(&id));
        own_writes::keeping_design(&db, &[id], || {
            db.remove_tag_from_entry(id, tags[0].id).expect("remove tag");
            db.set_diagram_ignored(id, false).expect("unignore");
            db.set_planner_excluded(id, false).expect("include");
        });
        let completed = SavedCatalogue { content_revision: ContentRevision::default(), file_content: files.fingerprint() };
        assert!(saves.commit_staged(&db, &staged, Some(&original), false, completed)
            .expect("classify own edits").is_none());
        drop(db);
    }
    assert!(matches!(
        saves.write(&db, 1, ContentRevision { geometry: 1, metadata: 0 }, Some(id), &files)
            .expect("save request"),
        Ok((stored, CatalogueWriteBack::UpdatedExisting)) if stored == id
    ));
    let db = db.lock().expect("vault");
    let tags: Vec<_> = db.tags_for_entry(id).expect("tags").into_iter().map(|tag| tag.name).collect();
    assert_eq!(tags, Vec::<String>::new());
    assert!(!db.is_diagram_ignored(id).expect("ignored mark"));
    assert!(!db.planner_excluded_ids().expect("exclusions").contains(&id));
    let row = db.get_diagram_full(id).expect("read").expect("row");
    drop(db);
    assert_bench_pdf(&row);
}
