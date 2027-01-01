//! The window's side of an edit and of a delete: what a landed answer changes.

use super::{
    delete::{DELETE_REFUSED, DeleteContext, delete_job, question_job},
    edit::Edited,
    tests::{card, identity, library, local, target},
    *,
};
use crate::{
    DiagramDetailData, EditorModel,
    bridge::render_thread::RenderContext,
    gui::{
        background::Lost,
        editor::native_io::OpenRow,
        library::detail::target::{CommittedDetail, PaneChange},
        vault_desk::{self, Vault},
        window_local,
    },
    settings::WorkerSettings,
};
use pleochroma_cut_ui_units::{Calls, on_ui_thread};
use slint::{ModelRc, VecModel};

/// A stored edit of row `id` as the writer thread answers it.
fn edited(db: &Database, id: i64, change: PaneChange) -> Edited {
    let before = own_writes::loaded(db, id);
    let mut after = before.clone();
    after.updated_at = Some(before.updated_at.unwrap_or_default() + 1);
    Edited {
        before,
        after,
        vault: identity(db),
        journal: db.own_writes(),
        change,
    }
}

#[test]
fn a_landed_edit_refreshes_what_shows_it() {
    on_ui_thread(|| {
        let (_directory, db, _, second) = library();
        let source = local();
        let shown = i32::try_from(second).unwrap();
        let other = second + 3;
        let new_title = || PaneChange::Title("New".to_owned());
        // Asked entry, planner, epoch, change, requested, picture there; then the selections,
        // the refresh and the title of the pane.
        for (entry, planner, epoch, change, requested, ready, selects, refreshed, title) in [
            (second, false, 1, new_title(), shown, true, 0, true, "New"),
            (second, false, 1, new_title(), shown, false, 1, true, "Old"),
            (second, false, 1, PaneChange::Nothing, shown, false, 0, true, "Old"),
            (second, false, 1, new_title(), shown + 3, true, 0, true, "Old"),
            (other, false, 1, new_title(), shown, true, 0, true, "Old"),
            (other, true, 1, new_title(), shown, true, 0, true, "Old"),
            (second, false, 0, new_title(), shown, true, 0, false, "Old"),
        ] {
            let case = format!("{entry} {epoch} {change:?} {requested} {ready}");
            let ui = MainWindow::new().expect("the window is built");
            let calls = Calls::<i32>::default();
            let model = ui.global::<LibraryModel>();
            model.on_select_diagram(calls.sink());
            model.set_selected_entry_id(shown);
            model.set_requested_entry_id(requested);
            model.set_source_epoch(1);
            model.set_detail_geometry_ready(ready);
            model.set_current_detail(DiagramDetailData {
                id: shown,
                title: "Old".into(),
                ..DiagramDetailData::default()
            });
            let before = model.get_local_search_request();
            let asked = Asking {
                entry_id: entry,
                planner,
                source_epoch: epoch,
            };
            let answer = edited(&db.lock().unwrap(), second, change);

            RowEditor::new(&db, &source).land_edit(&ui, &asked, Ok(Ok(Some(answer))));

            assert_eq!(calls.take().len(), selects, "{case}");
            assert_eq!(model.get_local_search_request() != before, refreshed, "{case}");
            assert_eq!(model.get_current_detail().title.as_str(), title, "{case}");
            assert_eq!(ui.get_toast_message().as_str(), "", "{case}");
            assert!(!ui.global::<EditorModel>().get_is_dirty(), "{case}");
        }
    });
}

#[test]
fn a_landed_edit_without_a_row_says_why_or_stays_silent() {
    on_ui_thread(|| {
        let (_directory, db, first, _) = library();
        let source = local();
        let lost = Lost::NotStarted("refused".into());
        let refused = lost.sentence("The design could not be changed");
        for (answer, message) in [
            (Ok(Ok(None)), ""),
            (
                Ok(Err(anyhow::anyhow!("disk full"))),
                "The design could not be changed: disk full",
            ),
            (Err(lost), refused.as_str()),
        ] {
            let ui = MainWindow::new().expect("the window is built");
            let calls = Calls::<i32>::default();
            let model = ui.global::<LibraryModel>();
            model.on_select_diagram(calls.sink());
            let before = model.get_local_search_request();
            let asked = Asking {
                entry_id: first,
                planner: false,
                source_epoch: 0,
            };

            RowEditor::new(&db, &source).land_edit(&ui, &asked, answer);

            assert!(calls.take().is_empty(), "{message}");
            assert_eq!(model.get_local_search_request(), before, "{message}");
            assert_eq!(ui.get_toast_message().as_str(), message);
            if !message.is_empty() {
                assert_eq!(ui.get_toast_type().as_str(), "error", "{message}");
            }
            assert!(!ui.global::<EditorModel>().get_is_dirty(), "{message}");
        }
    });
}

#[test]
fn an_edit_that_lands_late_does_not_take_the_next_selection_back() {
    on_ui_thread(|| {
        for (selected, requested, ready, reads, title) in [
            (5, 5, false, 1, "Old"),
            (5, 7, false, 0, "Old"),
            (7, 7, false, 0, "Old"),
            (5, -1, false, 0, "Old"),
            (5, 5, true, 0, "New"),
            (5, 7, true, 0, "Old"),
        ] {
            let (_directory, db, first, _) = library();
            let source = local();
            let ui = MainWindow::new().expect("the window is built");
            let calls = Calls::<i32>::default();
            let model = ui.global::<LibraryModel>();
            model.on_select_diagram(calls.sink());
            model.set_selected_entry_id(selected);
            model.set_requested_entry_id(requested);
            model.set_detail_geometry_ready(ready);
            model.set_current_detail(DiagramDetailData {
                id: 5,
                title: "Old".into(),
                ..DiagramDetailData::default()
            });
            let editor = RowEditor::new(&db, &source);
            let asked = Asking {
                entry_id: 5,
                planner: false,
                source_epoch: 0,
            };
            let change = PaneChange::Title("New".to_owned());
            let answer = edited(&db.lock().unwrap(), first, change);

            editor.land_edit(&ui, &asked, Ok(Ok(Some(answer))));

            assert_eq!(calls.take().len(), reads, "{selected} {requested} {ready}");
            if ready {
                assert_eq!(model.get_current_detail().title.as_str(), title);
            }
        }
    });
}

#[test]
fn an_unchanged_title_is_silent() {
    on_ui_thread(|| {
        let (_directory, db, first, _) = library();
        let ui = MainWindow::new().expect("the window is built");
        let calls = Calls::<i32>::default();
        let model = ui.global::<LibraryModel>();
        model.on_select_diagram(calls.sink());
        let row = i32::try_from(first).unwrap();
        model.set_selected_entry_id(row);
        model.set_requested_entry_id(row);
        let before = model.get_local_search_request();
        let asked = Asking {
            entry_id: first,
            planner: false,
            source_epoch: 0,
        };

        RowEditor::new(&db, &local()).land_edit(&ui, &asked, Ok(Ok(None)));

        assert_eq!(calls.take(), [] as [i32; 0]);
        assert_eq!(model.get_local_search_request(), before);
        assert_eq!(ui.get_toast_message().as_str(), "");
        assert!(!ui.global::<EditorModel>().get_is_dirty());
    });
}

#[test]
fn a_remote_library_is_not_edited() {
    on_ui_thread(|| {
        let db = Arc::new(Mutex::new(Database::new(Some(":memory:")).unwrap()));
        let remote = Arc::new(Mutex::new(LibrarySource::Remote(WorkerSettings::default())));
        let row = || RowTarget {
            id: 1,
            url: "local://row.asc".to_owned(),
            revision: "1".to_owned(),
            title: None,
        };
        let ui = MainWindow::new().expect("the window is built");
        RowEditor::new(&db, &remote).update(&ui, row(), RowEdit::Ignored(true));
        assert_eq!(ui.get_toast_message().as_str(), EDIT_REFUSED);

        let ui = MainWindow::new().expect("the window is built");
        vault_desk::install(&db);
        RowEditor::new(&db, &local()).update(&ui, row(), RowEdit::Ignored(true));
        let message = ui.get_toast_message();
        assert!(
            message.starts_with("The design could not be changed: "),
            "{message}"
        );

        let ui = MainWindow::new().expect("the window is built");
        let render_ctx = Arc::new(Mutex::new(RenderContext::default()));
        Arc::new(DeleteContext::new(&db, &remote, &render_ctx)).ask(&ui, 1, None);
        assert_eq!(ui.get_toast_message().as_str(), DELETE_REFUSED);
        assert!(!ui.global::<EditorModel>().get_write_confirm_open());
    });
}

#[test]
fn the_target_is_a_plain_value() {
    fn is_send<T: Send + 'static>() {}
    is_send::<RowTarget>();
    is_send::<RowEdit>();
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let rows = vec![card(2, "Two"), card(-1, "Hidden")];
        ui.global::<LibraryModel>()
            .set_diagram_list(ModelRc::new(VecModel::from(rows)));

        let listed = RowTarget::card(&ui, 2).expect("row 2 is listed");
        assert_eq!(listed.url, "local://Two.asc");
        assert_eq!(listed.revision, "7");
        assert_eq!(listed.title.as_deref(), Some("Two"));
        assert!(RowTarget::card(&ui, 9).is_none());
        assert!(RowTarget::card(&ui, -1).is_none());
        assert!(RowTarget::detail(&ui).is_none());

        CommittedDetail::show_for_test(&ui, 7, "local://7", Vec::new());
        let detail = RowTarget::detail(&ui).expect("the detail is committed");
        assert_eq!(detail.id, 7);
        assert!(detail.title.is_none());
    });
}

#[test]
fn the_question_binds_the_row_and_the_delete_takes_only_that_row() {
    let (directory, db, first, second) = library();
    let expected = identity(&db.lock().unwrap());
    let other = Database::new(directory.path().join("other.db").to_str()).unwrap();
    let other_identity = identity(&other);
    let vault = Vault::for_test(Arc::clone(&db), None);
    let row = question_job(&vault, first, None, &expected).unwrap();
    assert_eq!(row.title, "Round");
    assert!(question_job(&vault, first + 900, None, &expected).is_err());
    let stale = CommittedDetail::for_test(first, "1", &row.url);
    assert!(question_job(&vault, first, Some(&stale), &expected).is_err());
    assert!(question_job(&vault, first, None, &other_identity).is_err());

    delete_job(&vault, &row, &expected).unwrap();
    assert!(db.lock().unwrap().get_diagram_full(first).unwrap().is_none());
    assert!(delete_job(&vault, &row, &expected).is_err());
    let kept = question_job(&vault, second, None, &expected).unwrap();
    assert!(delete_job(&vault, &kept, &other_identity).is_err());
    db.lock()
        .unwrap()
        .rename_diagram_entry(second, "Renamed")
        .unwrap();
    assert!(delete_job(&vault, &kept, &expected).is_err());
    assert!(db.lock().unwrap().get_diagram_full(second).unwrap().is_some());
}

/// The open design follows the row it is bound to through edits of this window, and only
/// through those.
#[test]
fn an_open_design_goes_on_with_the_edited_row() {
    on_ui_thread(|| {
        let (directory, db, first, second) = library();
        let expected = identity(&db.lock().unwrap());
        let vault = Vault::for_test(Arc::clone(&db), None);
        let ui = MainWindow::new().expect("the window is built");
        let editor = RowEditor::new(&db, &local());
        let open = OpenRow::open(&db.lock().unwrap(), first);
        let fresh = |id| target(&db.lock().unwrap(), id);
        let loaded = || own_writes::loaded(&db.lock().unwrap(), first);
        let model = ui.global::<EditorModel>();
        let land = |row: RowTarget, edit: RowEdit, source_epoch: i32| {
            model.set_is_dirty(false);
            let answer = edit_job(&vault, &row, &edit, &expected);
            assert!(matches!(answer, Ok(Some(_))), "{edit:?}");
            let asked = Asking {
                entry_id: row.id,
                planner: false,
                source_epoch,
            };
            editor.land_edit(&ui, &asked, Ok(answer));
            model.get_is_dirty()
        };
        let tag = |name: &str, add| RowEdit::Tag {
            name: name.to_owned(),
            add,
        };

        assert!(land(fresh(first), tag("A", true), 0));
        assert_eq!(open.row(), Some(loaded()));
        assert!(land(fresh(first), RowEdit::Title("New".to_owned()), 0));
        assert_eq!(open.row(), Some(loaded()));

        let library = ui.global::<LibraryModel>();
        library.set_source_epoch(1);
        let before = library.get_local_search_request();
        assert!(land(fresh(first), tag("A", false), 0));
        assert_eq!(open.row(), Some(loaded()));
        assert_eq!(library.get_local_search_request(), before);

        let held = open.row();
        assert!(!land(fresh(second), tag("A", true), 1));
        assert_eq!(open.row(), held);

        Database::new(directory.path().join("landing.db").to_str())
            .unwrap()
            .rename_diagram_entry(first, "Elsewhere")
            .unwrap();
        assert!(!land(fresh(first), tag("B", true), 1));
        assert_eq!(open.row(), held);
        window_local::release_all();
    });
}
