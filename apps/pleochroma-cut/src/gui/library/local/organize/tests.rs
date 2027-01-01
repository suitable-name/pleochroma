use super::{
    delete::{DELETE_REFUSED, bind_delete, checked_delete},
    *,
};
use crate::gui::{
    library::{
        detail::target::{CommittedDetail, PaneChange, local_revision},
        local::helpers::test_support::{open_temp_db, temp_db_path_for_test},
        row_write::{OutOfDate, stored_results},
    },
    vault_desk::Vault,
    vault_write::VaultIdentity,
};
use anyhow::Result;
use pleochroma_vault::model::{
    detail::FacetingDiagramDetail, field_set::FieldSet, metadata_update::MetadataUpdate,
};

/// A library file with two designs.
pub(super) fn library() -> (tempfile::TempDir, Arc<Mutex<Database>>, i64, i64) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("landing.db");
    let db = Database::new(path.to_str()).unwrap();
    let first = insert(&db, "Round");
    let second = insert(&db, "Oval");
    (directory, Arc::new(Mutex::new(db)), first, second)
}

pub(super) fn local() -> Arc<Mutex<LibrarySource>> {
    Arc::new(Mutex::new(LibrarySource::Local))
}

/// A list card of row `id` under `title`.
pub(super) fn card(id: i32, title: &str) -> DiagramItem {
    DiagramItem {
        id,
        title: title.into(),
        row_url: format!("local://{title}.asc").into(),
        row_revision: "7".into(),
        ..DiagramItem::default()
    }
}

/// A design with an empty detail row, titled `title`.
pub(super) fn insert(db: &Database, title: &str) -> i64 {
    db.save_design(
        &pleochroma_vault::model::entry::FacetingDiagramEntry {
            title: title.to_owned(),
            url: format!("local://{title}.asc"),
            design_id: String::new(),
        },
        &FacetingDiagramDetail::default(),
        pleochroma_vault::local::LOCAL_SOURCE_ID,
    )
    .unwrap()
}

/// The target a list card of row `id` gives now.
pub(super) fn target(db: &Database, id: i64) -> RowTarget {
    let row = own_writes::loaded(db, id);
    RowTarget {
        id,
        url: row.url.clone(),
        revision: local_revision(row.updated_at),
        title: Some(row.title),
    }
}

pub(super) fn identity(db: &Database) -> Arc<VaultIdentity> {
    row_write::bind(db).unwrap().identity()
}

/// Applies `edit` to row `id` as a card that is up to date; whether something was written.
fn apply(db: &Database, id: i64, edit: &RowEdit) -> Result<bool> {
    apply_guarded_edit(db, &target(db, id), edit, &identity(db)).map(|stored| stored.is_some())
}

fn set_diagram_shape(db: &Database, id: i64, shape: &str) -> Result<()> {
    apply(db, id, &RowEdit::Shape(shape.to_owned())).map(|_| ())
}

/// A shape edit changes the shape and no other column of the design.
#[test]
fn set_diagram_shape_changes_only_the_shape() {
    let db_arc = open_temp_db(temp_db_path_for_test("set_shape"));
    let db = db_arc.lock().expect("lock temp db");

    let entry = pleochroma_vault::model::entry::FacetingDiagramEntry {
        title: "Shape edit probe".to_string(),
        url: "local://shape_probe.asc".to_string(),
        design_id: String::new(),
    };
    let detail = FacetingDiagramDetail {
        refractive_index: Some("1.762".to_string()),
        index_gear: Some("96".to_string()),
        facets_count: Some("57".to_string()),
        symmetry_order: Some("8".to_string()),
        mirror_symmetry: Some(true),
        lw_ratio: Some("1.234".to_string()),
        hw_ratio: Some("0.617".to_string()),
        cw_ratio: Some("0.145".to_string()),
        pw_ratio: Some("0.431".to_string()),
        volume: Some("0.187".to_string()),
        designer_info: Some("Somebody; Some Journal".to_string()),
        shape: Some("Oval".to_string()),
        ..FacetingDiagramDetail::default()
    };
    let entry_id = db
        .save_diagram_entry(&entry, pleochroma_vault::local::LOCAL_SOURCE_ID)
        .expect("save entry");
    db.save_diagram_detail(&detail, entry_id)
        .expect("save detail");

    set_diagram_shape(&db, entry_id, "Cushion").expect("set shape");

    let after = db
        .get_diagram_full(entry_id)
        .expect("read back")
        .expect("row exists");
    drop(db);
    assert_eq!(after.shape.as_deref(), Some("Cushion"), "shape must change");
    // Every other field must be unchanged.
    assert_eq!(after.refractive_index.as_deref(), Some("1.762"));
    assert_eq!(after.index_gear.as_deref(), Some("96"));
    assert_eq!(after.facets_count.as_deref(), Some("57"));
    assert_eq!(after.symmetry_order.as_deref(), Some("8"));
    assert_eq!(after.mirror_symmetry, Some(true));
    assert_eq!(after.lw_ratio.as_deref(), Some("1.234"));
    assert_eq!(after.hw_ratio.as_deref(), Some("0.617"));
    assert_eq!(after.cw_ratio.as_deref(), Some("0.145"));
    assert_eq!(after.pw_ratio.as_deref(), Some("0.431"));
    assert_eq!(after.volume.as_deref(), Some("0.187"));
    assert_eq!(
        after.designer_info.as_deref(),
        Some("Somebody; Some Journal")
    );
}

#[test]
fn removing_a_tag_that_does_not_exist_does_nothing() {
    let db_arc = open_temp_db(temp_db_path_for_test("remove_unknown_tag"));
    let db = db_arc.lock().expect("lock temp db");
    let id = insert(&db, "Tagged");
    db.add_tag_to_entry(id, "Mine").expect("a tag");
    let tags = || db.tags_for_entries(&[id]).expect("the tags").remove(&id);
    let remove = |name: &str| RowEdit::Tag {
        name: name.to_owned(),
        add: false,
    };

    assert!(!apply(&db, id, &remove("Nowhere")).expect("no edit"));
    assert_eq!(tags(), Some(vec!["Mine".to_owned()]));
    assert!(apply(&db, id, &remove("mine")).expect("an edit"));
    assert_eq!(tags(), None);
    drop(db);
}

/// A shape edit must not change a stored double, not even its last digit.
///
/// Text with only 15 significant digits would turn `0.30000000000000004` into `0.3`.
#[test]
fn set_diagram_shape_keeps_every_digit_of_a_stored_double() {
    let db_arc = open_temp_db(temp_db_path_for_test("set_shape_digits"));
    let db = db_arc.lock().expect("lock temp db");

    let entry = pleochroma_vault::model::entry::FacetingDiagramEntry {
        title: "Digits probe".to_string(),
        url: "local://digits_probe.asc".to_string(),
        design_id: String::new(),
    };
    let entry_id = db
        .save_diagram_entry(&entry, pleochroma_vault::local::LOCAL_SOURCE_ID)
        .expect("save entry");
    db.save_diagram_detail(&FacetingDiagramDetail::default(), entry_id)
        .expect("save detail");
    // Both need 17 significant digits: 0.1 + 0.2, and 1 + 2^-52.
    let update = MetadataUpdate {
        shape: Some("Oval".to_string()),
        lw_ratio: Some("0.30000000000000004".to_string()),
        refractive_index: Some("1.0000000000000002".to_string()),
        ..MetadataUpdate::clear_all()
    };
    db.update_diagram_metadata(entry_id, &update)
        .expect("store the doubles");

    let before = db
        .get_diagram_full(entry_id)
        .expect("read back")
        .expect("row exists");
    assert_eq!(before.lw_ratio.as_deref(), Some("0.30000000000000004"));
    assert_eq!(
        before.refractive_index.as_deref(),
        Some("1.0000000000000002")
    );

    set_diagram_shape(&db, entry_id, "Cushion").expect("set shape");

    let after = db
        .get_diagram_full(entry_id)
        .expect("read back")
        .expect("row exists");
    drop(db);
    assert_eq!(after.shape.as_deref(), Some("Cushion"));
    assert_eq!(after.lw_ratio, before.lw_ratio);
    assert_eq!(after.refractive_index, before.refractive_index);
}

/// A row action built from a list card writes only when the card is
/// still the stored row. A revised revision, a renamed title, a moved URL and a deleted row are
/// each refused before anything is written; the matching card is written.
#[test]
fn a_card_action_is_refused_unless_the_card_is_still_the_stored_row() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("card_target.db");
    let db = Database::new(path.to_str()).unwrap();
    let id = db
        .save_design(
            &pleochroma_vault::model::entry::FacetingDiagramEntry {
                title: "Card".to_owned(),
                url: "local://card.asc".to_owned(),
                design_id: String::new(),
            },
            &FacetingDiagramDetail::default(),
            pleochroma_vault::local::LOCAL_SOURCE_ID,
        )
        .unwrap();
    let card = || target(&db, id);
    let tag = RowEdit::Tag {
        name: "Probe".to_owned(),
        add: true,
    };
    let expected = identity(&db);
    let attempt = |card: RowTarget| apply_guarded_edit(&db, &card, &tag, &expected);
    let revised = RowTarget {
        revision: "a-newer-revision".to_owned(),
        ..card()
    };
    let renamed = RowTarget {
        title: Some("Another title".to_owned()),
        ..card()
    };
    let moved = RowTarget {
        url: "local://elsewhere.asc".to_owned(),
        ..card()
    };
    let deleted = RowTarget {
        id: id + 100,
        ..card()
    };
    for (case, stale) in [
        ("revised", revised),
        ("renamed", renamed),
        ("moved", moved),
        ("deleted", deleted),
    ] {
        let Err(error) = attempt(stale) else {
            panic!("{case} card must be refused");
        };
        let expected_type = if case == "deleted" {
            OutOfDate::Gone
        } else {
            OutOfDate::Changed
        };
        assert_eq!(
            error.downcast_ref::<OutOfDate>(),
            Some(&expected_type),
            "{case}"
        );
        assert!(
            db.tags_for_entry(id).unwrap().is_empty(),
            "{case} card wrote a tag"
        );
    }
    attempt(card()).expect("the matching card is written");
    assert_eq!(db.tags_for_entry(id).unwrap()[0].name, "Probe");

    let refused = |result: Result<()>| {
        let error = result.expect_err("refused");
        error.downcast_ref::<OutOfDate>().copied()
    };
    let other_revision = CommittedDetail::for_test(id, "1", "local://card.asc");
    let missing = bind_delete(&db, id + 100, None).map(|_| ());
    assert_eq!(refused(missing), Some(OutOfDate::Gone));
    let stale = bind_delete(&db, id, Some(&other_revision)).map(|_| ());
    assert_eq!(refused(stale), Some(OutOfDate::Changed));

    let (mut writer, confirmed) = bind_delete(&db, id, None).unwrap();
    db.rename_diagram_entry(id, "Changed").unwrap();
    let changed = checked_delete(&mut writer, &db, &confirmed);
    assert_eq!(refused(changed), Some(OutOfDate::Changed));
    let (mut writer, confirmed) = bind_delete(&db, id, None).unwrap();
    Database::new(path.to_str())
        .unwrap()
        .delete_diagram_entry(id)
        .unwrap();
    let gone = checked_delete(&mut writer, &db, &confirmed);
    assert_eq!(refused(gone), Some(OutOfDate::Gone));
}

#[test]
fn the_reasons_equal_the_refusals() {
    let model = include_str!("../../../../../ui/models/library.slint");
    assert_eq!(EDIT_REFUSED, "Switch to the local library to edit a design.");
    assert_eq!(DELETE_REFUSED, "Switch to the local library to delete a design.");
    for sentence in [EDIT_REFUSED, DELETE_REFUSED] {
        assert_eq!(
            model.matches(&format!("\"{sentence}\"")).count(),
            1,
            "{sentence}"
        );
    }
}

#[test]
fn a_rename_names_its_design_and_says_when_it_is_late() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        for committed in [false, true] {
            let directory = tempfile::tempdir().unwrap();
            let path = directory.path().join("late_rename.db");
            let db = Database::new(path.to_str()).unwrap();
            let id = db
                .save_design(
                    &pleochroma_vault::model::entry::FacetingDiagramEntry {
                        title: "Kept".to_owned(),
                        url: "local://kept.asc".to_owned(),
                        design_id: String::new(),
                    },
                    &FacetingDiagramDetail::default(),
                    pleochroma_vault::local::LOCAL_SOURCE_ID,
                )
                .unwrap();
            let db = Arc::new(Mutex::new(db));
            let source = Arc::new(Mutex::new(LibrarySource::Local));
            let ui = MainWindow::new().expect("the window is built");
            setup_rename_callback(&ui, &db, &source);
            let model = ui.global::<LibraryModel>();
            if committed {
                model.set_selected_entry_id(7);
                model.set_requested_entry_id(7);
                model.set_current_detail(crate::DiagramDetailData {
                    id: 7,
                    ..crate::DiagramDetailData::default()
                });
                model.set_detail_revision("legacy-null".into());
            } else {
                model.set_requested_entry_id(5);
            }

            model.invoke_rename_diagram(5, "New".into());

            assert_eq!(ui.get_toast_message().as_str(), RENAME_LATE, "{committed}");
            assert_eq!(ui.get_toast_type().as_str(), "warning", "{committed}");
            let title = own_writes::loaded(&db.lock().unwrap(), id).title;
            assert_eq!(title.as_str(), "Kept", "{committed}");
        }
    });
}

/// An edit that changes nothing writes nothing: no flag, no stamp, no lost picture.
#[test]
fn an_edit_without_a_change_leaves_the_row_alone() {
    let db_arc = open_temp_db(temp_db_path_for_test("unchanged_edit"));
    let db = db_arc.lock().expect("lock temp db");
    let id = insert(&db, "Same");
    set_diagram_shape(&db, id, "Oval").unwrap();
    let stamp = db.entry_updated_at(id).unwrap();
    assert!(
        db.save_preview_images(id, Some(&[1]), None, 1, "fp", stamp)
            .unwrap()
    );
    let raw = rusqlite::Connection::open_with_flags(
        db_arc.path(),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .expect("read previews from the same test library");
    let previews = || -> Vec<rusqlite::types::Value> {
        raw.query_row(
            "SELECT * FROM diagram_previews WHERE entry_id = ?1",
            [id],
            |row| {
                (0..row.as_ref().column_count())
                    .map(|column| row.get(column))
                    .collect()
            },
        )
        .unwrap()
    };
    let noted = || {
        let marks = db.get_diagram_full(id).unwrap().unwrap().hand_edits;
        (marks, db.entry_updated_at(id).unwrap(), previews())
    };

    let nothing = [
        RowEdit::Title("Same".to_owned()),
        RowEdit::Title("  Same ".to_owned()),
        RowEdit::Shape("Oval".to_owned()),
        RowEdit::Shape(" Oval ".to_owned()),
    ];
    for edit in &nothing {
        let before = (noted(), own_writes::loaded(&db, id));
        assert!(!apply(&db, id, edit).unwrap(), "{edit:?}");
        assert_eq!((noted(), own_writes::loaded(&db, id)), before, "{edit:?}");
    }
    let before = noted();
    let refused = apply(&db, id, &RowEdit::Title("   ".to_owned())).unwrap_err();
    assert_eq!(refused.to_string(), "Enter a design title");
    assert_eq!(noted(), before);

    for (edit, field) in [
        (RowEdit::Title("New".to_owned()), FieldSet::TITLE),
        (RowEdit::Shape("Pear".to_owned()), FieldSet::SHAPE),
    ] {
        let older = db.entry_updated_at(id).unwrap();
        assert!(apply(&db, id, &edit).unwrap(), "{edit:?}");
        let marks = db.get_diagram_full(id).unwrap().unwrap().hand_edits;
        assert!(marks.contains(field), "{edit:?}");
        assert!(db.entry_updated_at(id).unwrap() > older, "{edit:?}");
    }
    drop(db);
}

/// The shape is a label: a new one keeps every stored result of the design.
#[test]
fn a_shape_label_keeps_the_stored_results() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("label.db");
    let db = Database::new(path.to_str()).unwrap();
    let id = insert(&db, "Labeled");
    stored_results::store(&db, id);
    assert_eq!(stored_results::rows(&path, id), [1; 5]);

    assert!(apply(&db, id, &RowEdit::Shape("Oval".to_owned())).unwrap());

    let shape = db.get_diagram_full(id).unwrap().unwrap().shape;
    assert_eq!(shape.as_deref(), Some("Oval"));
    assert_eq!(stored_results::rows(&path, id), [1; 5]);
}

#[test]
fn a_mark_or_a_tag_leaves_the_edit_stamp_alone() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("marks.db");
    let db = Database::new(path.to_str()).unwrap();
    let id = insert(&db, "Marked");
    let tag = |add| RowEdit::Tag {
        name: "Mine".to_owned(),
        add,
    };
    let preview = |stamp| {
        db.save_preview_images(id, Some(&[1]), None, 1, "fp", stamp)
            .unwrap()
    };
    for edit in [
        RowEdit::Ignored(true),
        RowEdit::PlannerExcluded(true),
        tag(true),
        tag(false),
        RowEdit::PlannerExcluded(false),
        RowEdit::Ignored(false),
    ] {
        let before = db.entry_updated_at(id).unwrap();
        assert!(apply(&db, id, &edit).unwrap(), "{edit:?}");
        match &edit {
            RowEdit::Ignored(wanted) => {
                assert_eq!(db.is_diagram_ignored(id).unwrap(), *wanted);
            }
            RowEdit::PlannerExcluded(wanted) => {
                let excluded = db.planner_excluded_among(&[id]).unwrap();
                assert_eq!(excluded.contains(&id), *wanted);
            }
            RowEdit::Tag { add, .. } => {
                assert_eq!(db.tags_for_entry(id).unwrap().len(), usize::from(*add));
            }
            RowEdit::Title(_) | RowEdit::Shape(_) => {}
        }
        assert_eq!(db.entry_updated_at(id).unwrap(), before, "{edit:?}");
        assert!(preview(before), "{edit:?}: the picture is taken");
    }
    for edit in [
        RowEdit::Title("New".to_owned()),
        RowEdit::Shape("Pear".to_owned()),
    ] {
        let before = db.entry_updated_at(id).unwrap();
        assert!(apply(&db, id, &edit).unwrap(), "{edit:?}");
        assert!(db.entry_updated_at(id).unwrap() > before, "{edit:?}");
        assert!(!preview(before), "{edit:?}: an old picture is refused");
    }
}

#[test]
fn a_mark_that_another_window_set_is_no_error() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("other_window.db");
    let db = Database::new(path.to_str()).unwrap();
    let id = insert(&db, "Shared");
    let card = target(&db, id);
    let other = Database::new(path.to_str()).unwrap();
    other.set_diagram_ignored(id, true).unwrap();
    other.set_planner_excluded(id, true).unwrap();
    other.add_tag_to_entry(id, "Mine").unwrap();

    let expected = identity(&db);
    for edit in [
        RowEdit::Ignored(true),
        RowEdit::PlannerExcluded(true),
        RowEdit::Tag {
            name: "mine".to_owned(),
            add: true,
        },
        RowEdit::Tag {
            name: "Other".to_owned(),
            add: false,
        },
    ] {
        let stored = apply_guarded_edit(&db, &card, &edit, &expected).unwrap();
        assert!(stored.is_none(), "{edit:?}");
    }
    let tags = db.tags_for_entry(id).unwrap();
    assert_eq!(tags.len(), 1);
    assert_eq!(tags[0].name, "Mine");
}

#[test]
fn the_cards_pass_the_wanted_mark() {
    for shown in [false, true] {
        let card = DiagramItem {
            ignored: shown,
            planner_excluded: shown,
            ..DiagramItem::default()
        };
        let ignored = wanted_ignored(&card);
        let excluded = wanted_exclusion(&card);
        assert!(matches!(ignored, RowEdit::Ignored(wanted) if wanted != shown));
        assert!(matches!(excluded, RowEdit::PlannerExcluded(wanted) if wanted != shown));
    }
}

#[test]
fn an_edit_job_gives_both_revisions_or_nothing() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("job.db");
    let db = Database::new(path.to_str()).unwrap();
    let id = insert(&db, "Card");
    let expected = identity(&db);
    let other = Database::new(directory.path().join("other.db").to_str()).unwrap();
    let other_identity = identity(&other);
    let db = Arc::new(Mutex::new(db));
    let vault = Vault::for_test(Arc::clone(&db), None);
    let fresh = || target(&db.lock().unwrap(), id);

    for (edit, change) in [
        (
            RowEdit::Title(" New ".to_owned()),
            PaneChange::Title("New".to_owned()),
        ),
        (
            RowEdit::Shape("Oval".to_owned()),
            PaneChange::Shape("Oval".to_owned()),
        ),
        (
            RowEdit::Tag {
                name: "A".to_owned(),
                add: true,
            },
            PaneChange::Nothing,
        ),
    ] {
        let row = fresh();
        let edited = edit_job(&vault, &row, &edit, &expected)
            .unwrap()
            .expect("the edit changes the row");
        assert_eq!(edited.change, change);
        assert_eq!(Some(&edited.before.title), row.title.as_ref());
        assert!(
            edited
                .journal
                .lead(id, edited.before.token(), edited.after.token())
        );
        assert_eq!(edited.vault, expected);
    }
    assert_eq!(fresh().title.as_deref(), Some("New"));

    let same = RowEdit::Title("New".to_owned());
    assert!(
        edit_job(&vault, &fresh(), &same, &expected)
            .unwrap()
            .is_none()
    );
    let rename = RowEdit::Title("Refused".to_owned());
    let old = RowTarget {
        revision: "1".to_owned(),
        ..fresh()
    };
    assert!(edit_job(&vault, &old, &rename, &expected).is_err());
    assert!(edit_job(&vault, &fresh(), &rename, &other_identity).is_err());
    assert_eq!(fresh().title.as_deref(), Some("New"));
}


