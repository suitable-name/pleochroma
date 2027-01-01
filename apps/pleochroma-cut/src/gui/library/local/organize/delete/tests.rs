use super::*;
use crate::{
    DiagramDetailData, DiagramItem, EditorModel,
    gui::{library::own_writes, window_local},
};
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_vault::model::detail::FacetingDiagramDetail;
use slint::{ModelRc, VecModel};

use super::super::tests::{card, library, local};

#[test]
fn a_checked_delete_rejects_revisions_changed_after_confirmation() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("delete.db");
    let db = Database::new(path.to_str()).unwrap();
    let insert = |title: &str| {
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
    };
    let first = insert("First");
    let second = insert("Second");
    let (mut writer, confirmed) = bind_delete(&db, first, None).unwrap();
    assert!(delete_question(&confirmed.title).contains("First"));
    db.rename_diagram_entry(first, "New title").unwrap();
    assert!(checked_delete(&mut writer, &db, &confirmed).is_err());
    assert!(db.get_diagram_full(first).unwrap().is_some());
    assert!(db.get_diagram_full(second).unwrap().is_some());

    let (mut writer, confirmed) = bind_delete(&db, first, None).unwrap();
    assert!(delete_question(&confirmed.title).contains("New title"));
    checked_delete(&mut writer, &db, &confirmed).unwrap();
    assert!(db.get_diagram_full(first).unwrap().is_none());
    assert!(db.get_diagram_full(second).unwrap().is_some());
}

/// A delete bound to the committed detail of A is refused when the
/// stored row is not that detail: another record, a moved URL or a newer revision. The
/// question is built from the freshly read row, so a confirmation never names a record other
/// than the one the checked delete removes.
#[test]
fn a_delete_bound_to_a_committed_detail_refuses_any_other_record_or_revision() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("delete_target.db");
    let db = Database::new(path.to_str()).unwrap();
    let insert = |title: &str| {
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
    };
    let (first, second) = (insert("First"), insert("Second"));
    let read = |id: i64| {
        let writer = row_write::bind(&db).unwrap();
        writer
            .read(&db, |conn| RowRevision::read(conn, id))
            .unwrap()
            .unwrap()
    };
    let a = read(first);
    let detail_of_a = CommittedDetail::for_test(first, &local_revision(a.updated_at), &a.url);

    let (_, bound) = bind_delete(&db, first, Some(&detail_of_a)).unwrap();
    assert_eq!(bound.id, first);
    assert!(delete_question(&bound.title).contains("First"));

    // B's id under A's committed detail: the URL (and the title the question shows) differ.
    assert!(bind_delete(&db, second, Some(&detail_of_a)).is_err());
    // A moved after the detail was committed.
    db.rename_diagram_entry(first, "Renamed").unwrap();
    let stale_revision = CommittedDetail::for_test(first, "legacy-null-or-older", &a.url);
    assert!(bind_delete(&db, first, Some(&stale_revision)).is_err());
    assert!(db.get_diagram_full(first).unwrap().is_some());
    assert!(db.get_diagram_full(second).unwrap().is_some());
}

/// The same numeric id and revision committed in another library
/// source (another source epoch, e.g. a remote record 7 against local row 7) is a different
/// target, and a confirmation asked before the switch cannot delete after it, for a detail
/// ask and for a card ask alike. Only the unchanged epoch with a current target deletes.
#[test]
fn equal_numeric_ids_in_another_source_never_inherit_a_delete_confirmation() {
    let local = CommittedDetail::for_test(7, "legacy-null", "local://seven.asc");
    let remote = local.clone().in_source_epoch(1);
    assert_ne!(
        local, remote,
        "same id, revision and URL, other source epoch"
    );
    assert_eq!(local, local.clone());

    assert!(
        confirmation_is_current(0, 0, Some(true), false),
        "detail ask, nothing moved"
    );
    assert!(
        confirmation_is_current(0, 0, None, true),
        "card ask, card still listed"
    );
    assert!(
        !confirmation_is_current(0, 1, Some(true), true),
        "detail ask after a source switch"
    );
    assert!(
        !confirmation_is_current(0, 1, None, true),
        "card ask after a source switch"
    );
    assert!(
        !confirmation_is_current(0, 0, Some(false), true),
        "detail no longer committed"
    );
    assert!(
        !confirmation_is_current(0, 0, None, false),
        "card no longer listed"
    );
}

#[test]
fn a_question_is_asked_only_while_it_is_wanted() {
    on_ui_thread(|| {
        let (_directory, db, first, _) = library();
        let row = own_writes::loaded(&db.lock().unwrap(), first);

        let render_ctx = Arc::new(Mutex::new(RenderContext::default()));
        let listed = i32::try_from(first).unwrap();
        // Asked again, epoch, card listed, detail shown; then whether the question opens.
        for (again, epoch, in_list, detail, opens) in [
            (false, 0, true, false, true),
            (true, 0, true, false, false),
            (false, 1, true, false, false),
            (false, 0, false, false, false),
            (false, 0, false, true, true),
        ] {
            let case = format!("{again} {epoch} {in_list} {detail}");
            let ui = MainWindow::new().expect("the window is built");
            if in_list {
                let rows = vec![card(listed, "Round")];
                ui.global::<LibraryModel>()
                    .set_diagram_list(ModelRc::new(VecModel::from(rows)));
            }
            let shown = detail.then(|| {
                CommittedDetail::show_for_test(&ui, listed, &row.url, Vec::new());
                CommittedDetail::capture(&ui).expect("the detail is committed")
            });
            let context = Arc::new(DeleteContext::new(&db, &local(), &render_ctx));
            let asked = context.question.ask();
            if again {
                context.question.ask();
            }

            context.land_question(&ui, &asked, epoch, row.id, shown, Ok(Ok(row.clone())));

            let editor = ui.global::<EditorModel>();
            assert_eq!(editor.get_write_confirm_open(), opens, "{case}");
            if opens {
                assert!(editor.get_write_confirm_message().contains("Round"), "{case}");
            }
            // An unanswered question holds back the next one until its window is released.
            window_local::release_all();
        }
        for answer in [Ok(Err(anyhow::anyhow!("gone"))), Err(Lost::Closed)] {
            let ui = MainWindow::new().expect("the window is built");
            let context = Arc::new(DeleteContext::new(&db, &local(), &render_ctx));
            let asked = context.question.ask();
            context.land_question(&ui, &asked, 0, first, None, answer);
            assert!(!ui.global::<EditorModel>().get_write_confirm_open());
            let message = ui.get_toast_message();
            assert!(
                message.starts_with("The design could not be deleted"),
                "{message}"
            );
        }

        window_local::release_all();
    });
}

#[test]
fn a_landed_delete_clears_only_its_own_design() {
    on_ui_thread(|| {
        let (_directory, db, first, second) = library();
        let row = own_writes::loaded(&db.lock().unwrap(), first);
        let render_ctx = Arc::new(Mutex::new(RenderContext::default()));
        let context = DeleteContext::new(&db, &local(), &render_ctx);
        let show = |id: i64| {
            let ui = MainWindow::new().expect("the window is built");
            let shown = i32::try_from(id).unwrap();
            let model = ui.global::<LibraryModel>();
            model.set_requested_entry_id(shown);
            model.set_current_detail(DiagramDetailData {
                id: shown,
                ..DiagramDetailData::default()
            });
            let mut ctx = render_ctx.lock().unwrap();
            ctx.planes_owner = PlanesOwner::Catalogue { entry_id: id };
            ctx.dirty = false;
            drop(ctx);
            ui
        };

        for (requested, cleared) in [(first, true), (second, false)] {
            let ui = show(requested);
            let model = ui.global::<LibraryModel>();
            let before = model.get_local_search_request();

            context.land_delete(&ui, 0, &row, Ok(Ok(())));

            let detail = model.get_current_detail().id;
            assert_eq!(detail < 0, cleared, "{requested}");
            let ctx = render_ctx.lock().unwrap();
            let builtin = matches!(ctx.planes_owner, PlanesOwner::Builtin);
            assert_eq!(builtin, cleared, "{requested}");
            assert_eq!(ctx.dirty, cleared, "{requested}");
            drop(ctx);
            assert_eq!(ui.get_toast_message().as_str(), "Design deleted.");
            assert_ne!(model.get_local_search_request(), before);
        }

        let lost = Lost::NotStarted("refused".into());
        let refused = lost.sentence("The design could not be deleted");
        for (answer, message) in [
            (
                Ok(Err(anyhow::anyhow!("locked"))),
                "The design could not be deleted: locked",
            ),
            (Err(lost), refused.as_str()),
        ] {
            let ui = show(first);
            context.land_delete(&ui, 0, &row, answer);
            assert_eq!(ui.get_toast_message().as_str(), message);
            let detail = ui.global::<LibraryModel>().get_current_detail().id;
            assert_eq!(i64::from(detail), first, "{message}: nothing is cleared");
        }
    });
}

/// The checked delete of the app and the delete of the vault leave the same library behind.
#[test]
fn a_checked_delete_leaves_the_same_mark_as_the_vaults_own() {
    use pleochroma_vault::model::{file::AttachedFile, mirror::MirrorState};

    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("marks.db");
    let db = Database::new(path.to_str()).unwrap();
    let mirrored = |name: &str| {
        let url = format!("https://example.test/{name}");
        let detail = FacetingDiagramDetail {
            attached_files: vec![AttachedFile {
                name: format!("{name}.asc"),
                url: String::new(),
                content: b"GemCad 5.0\n".to_vec(),
            }],
            ..FacetingDiagramDetail::default()
        };
        let entry = pleochroma_vault::model::entry::FacetingDiagramEntry {
            title: name.to_owned(),
            url: url.clone(),
            design_id: String::new(),
        };
        let id = db
            .save_design(&entry, &detail, pleochroma_vault::local::LOCAL_SOURCE_ID)
            .unwrap();
        db.upsert_mirror_state(&MirrorState {
            url: url.clone(),
            source_id: "worker".to_owned(),
            summary_version: [1; 32],
            design_version: [2; 32],
            deleted_locally: false,
        })
        .unwrap();
        (id, url)
    };
    let (app, app_url) = mirrored("app");
    let (vault, vault_url) = mirrored("vault");

    let (mut writer, confirmed) = bind_delete(&db, app, None).unwrap();
    checked_delete(&mut writer, &db, &confirmed).unwrap();
    db.delete_diagram_entry(vault).unwrap();

    for (id, url) in [(app, app_url), (vault, vault_url)] {
        assert!(db.get_mirror_state(&url).unwrap().unwrap().deleted_locally);
        assert!(db.get_diagram_full(id).unwrap().is_none());
    }
    let conn = rusqlite::Connection::open(&path).unwrap();
    for table in ["diagram_details", "attached_files"] {
        let rows: i64 = conn
            .query_row(&format!("SELECT count(*) FROM {table}"), [], |row| row.get(0))
            .unwrap();
        assert_eq!(rows, 0, "{table}");
    }
}

/// The arguments of the context menu's Delete must name a card that is on screen.
#[test]
fn only_a_listed_card_can_be_deleted() {
    let card = |id: i32, title: &str| DiagramItem {
        id,
        title: title.into(),
        ..DiagramItem::default()
    };
    let list = ModelRc::new(VecModel::from(vec![card(3, "Round"), card(8, "Oval")]));
    for (id, title, listed) in [
        (3, "Round", true),
        (8, "Oval", true),
        (3, "Oval", false),
        (1, "Harness Design", false),
        (3, "round", false),
        (-1, "Round", false),
    ] {
        assert_eq!(is_listed_card(&list, id, title), listed, "{id} {title}");
    }
    let empty = ModelRc::new(VecModel::default());
    assert!(!is_listed_card(&empty, 3, "Round"));
}

/// The context menu's delete question names the design, and says so plainly when
/// the row has no title.
#[test]
fn the_delete_question_names_the_design_and_warns_it_cannot_be_undone() {
    let named = delete_question("  Emerald Estuary 21 ");
    assert!(named.starts_with("\u{201c}Emerald Estuary 21\u{201d} and the files"));
    assert!(named.ends_with("This cannot be undone."));
    assert!(delete_question("").starts_with("This design and the files"));
}
