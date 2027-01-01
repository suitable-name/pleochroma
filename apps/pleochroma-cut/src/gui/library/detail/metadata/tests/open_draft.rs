//! Reaching Edit metadata from an out-of-date detail, then trying it again.

use super::*;
use std::cell::Cell;

const CHANGED: &str =
    "This design was changed elsewhere. The list shows it as it is now; try again.";
const GONE: &str = "This design is no longer in the library.";

#[derive(Clone, Copy, Debug)]
enum OtherWrite {
    Fields,
    UrlOnly,
    Delete,
}

impl OtherWrite {
    fn apply(self, path: &Path, id: i64) {
        let connection = Connection::open(path).expect("an independent connection");
        pleochroma_vault::db::sqlite::register_sql_functions(&connection)
            .expect("register the vault's SQLite functions");
        connection.execute_batch("PRAGMA foreign_keys = ON").unwrap();
        let sql = match self {
            Self::Fields => {
                let changed = connection
                    .execute(
                        "UPDATE diagram_details SET designer_info = 'Another designer' WHERE entry_id = ?1",
                        [id],
                    )
                    .unwrap();
                assert_eq!(changed, 1);
                "UPDATE diagram_entries SET title = 'Updated', updated_at = coalesce(updated_at, 0) + 1
                 WHERE id = ?1"
            }
            Self::UrlOnly => "UPDATE diagram_entries SET url = 'local://moved.asc' WHERE id = ?1",
            Self::Delete => "DELETE FROM diagram_entries WHERE id = ?1",
        };
        assert_eq!(connection.execute(sql, [id]).unwrap(), 1);
    }
}

fn press_and_land(
    ui: &MainWindow,
    pending: &RefCell<Option<(MetadataContext, DraftSlot, CommittedDetail)>>,
    expected: Option<OutOfDate>,
) {
    let model = ui.global::<LibraryModel>();
    model.invoke_open_metadata_editor();
    assert!(model.get_metadata_editor_opening());
    assert!(!model.get_metadata_editor_open());
    let (context, origin, target) = pending.take().expect("Edit metadata started a read");
    let captured = DraftOrigin::capture(&context.db.lock().unwrap(), target.clone());
    let reason = captured.as_ref().err().and_then(|error| error.downcast_ref::<OutOfDate>());
    assert_eq!(reason.copied(), expected);
    land_draft(ui, &context, &origin, &target, Ok(captured));
    assert!(!model.get_metadata_editor_opening());
}

fn a_stale_draft_is_repaired(write: OtherWrite) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("metadata_changed.db");
    let db = Arc::new(Mutex::new(open_library(&path)));
    let id = design(&db.lock().unwrap(), "First", &FacetingDiagramDetail::default());
    let ui = MainWindow::new().expect("the window");
    let model = ui.global::<LibraryModel>();
    vault_desk::install(&db);
    let shown = committed(&ui, &db.lock().unwrap(), id);
    let reselected = Rc::new(Cell::new(0));
    let before_refresh = model.get_local_search_request();
    let pending = Rc::new(RefCell::new(None));
    let held = Rc::clone(&pending);
    let context = MetadataContext {
        db: Arc::clone(&db),
        source: Arc::new(Mutex::new(LibrarySource::Local)),
    };
    wire_metadata_open(&ui, context, Rc::default(), move |_, context, origin, target| {
        assert!(held.replace(Some((context, origin, target))).is_none());
    });
    model.on_select_diagram({
        let weak = ui.as_weak();
        let db = Arc::clone(&db);
        let reselected = Rc::clone(&reselected);
        move |selected| {
            assert_eq!(i64::from(selected), id);
            reselected.set(reselected.get() + 1);
            committed(&weak.upgrade().expect("the window"), &db.lock().unwrap(), id);
        }
    });

    write.apply(&path, id);
    let expected = match write {
        OtherWrite::Delete => OutOfDate::Gone,
        OtherWrite::Fields | OtherWrite::UrlOnly => OutOfDate::Changed,
    };
    press_and_land(&ui, &pending, Some(expected));
    assert!(!model.get_metadata_editor_open());
    assert_ne!(model.get_local_search_request(), before_refresh);
    assert_eq!(ui.get_toast_type(), "warning");
    if matches!(write, OtherWrite::Delete) {
        assert_eq!(ui.get_toast_message(), GONE);
        assert!(CommittedDetail::capture(&ui).is_none());
        assert_eq!(reselected.get(), 0);
        model.invoke_open_metadata_editor();
        assert!(!model.get_metadata_editor_opening());
        assert!(pending.borrow().is_none());
    } else {
        assert_eq!(ui.get_toast_message(), CHANGED);
        assert_eq!(reselected.get(), 1);
        let current = CommittedDetail::capture(&ui).expect("the changed row is committed again");
        if matches!(write, OtherWrite::UrlOnly) {
            assert_eq!(current.url, "local://moved.asc");
            assert_eq!(current.revision, shown.revision);
        } else {
            assert_ne!(current.revision, shown.revision);
        }
        press_and_land(&ui, &pending, None);
        assert!(model.get_metadata_editor_open());
        let seed = model.get_metadata_editor_seed();
        assert_eq!(seed.id, i32::try_from(id).unwrap());
        if matches!(write, OtherWrite::Fields) {
            assert_eq!(seed.title, "Updated");
            assert_eq!(seed.designer, "Another designer");
        } else {
            assert_eq!(seed.url, "local://moved.asc");
            assert_eq!(seed.title, "First");
        }
    }
    crate::gui::window_local::release_all();
}

#[test]
fn an_out_of_date_design_is_read_again_before_its_metadata_is_edited() {
    for case in [OtherWrite::Fields, OtherWrite::UrlOnly, OtherWrite::Delete] {
        on_ui_thread(move || a_stale_draft_is_repaired(case));
    }
}
