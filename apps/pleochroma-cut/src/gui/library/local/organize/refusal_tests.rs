//! What a refused action says, what it reads again, and what a replaced library file asks for.

use super::{
    delete::{delete_job, question_job},
    tests::{identity, insert, target},
    *,
};
use crate::{
    DiagramDetailData,
    gui::{
        library::row_write::LIBRARY_REPLACED,
        vault_desk::Vault,
        window_local,
    },
};
use pleochroma_cut_ui_units::{Calls, on_ui_thread};

const WHAT: &str = "The design could not be changed";
const CHANGED: &str =
    "This design was changed elsewhere. The list shows it as it is now; try again.";
const GONE: &str = "This design is no longer in the library.";

#[test]
fn a_refusal_is_told_from_a_failure() {
    let replaced = format!("{WHAT}: {LIBRARY_REPLACED}");
    for (error, kind, words, repair) in [
        (
            anyhow::Error::from(OutOfDate::Changed),
            MessageKind::Warning,
            CHANGED,
            Some(OutOfDate::Changed),
        ),
        (
            anyhow::Error::from(OutOfDate::Changed).context("while saving"),
            MessageKind::Warning,
            CHANGED,
            Some(OutOfDate::Changed),
        ),
        (
            anyhow::Error::from(OutOfDate::Gone),
            MessageKind::Warning,
            GONE,
            Some(OutOfDate::Gone),
        ),
        (
            anyhow::anyhow!("disk full"),
            MessageKind::Error,
            "The design could not be changed: disk full",
            None,
        ),
        (
            anyhow::anyhow!(LIBRARY_REPLACED),
            MessageKind::Error,
            replaced.as_str(),
            None,
        ),
    ] {
        assert_eq!(refusal(WHAT, &error), (kind, words.to_owned(), repair));
    }
}

#[test]
fn a_refused_card_is_read_again() {
    on_ui_thread(|| {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("refused.db");
        let db = Arc::new(Mutex::new(Database::new(path.to_str()).unwrap()));
        let source = Arc::new(Mutex::new(LibrarySource::Local));
        let other = format!("{WHAT}: The design was changed elsewhere");
        let failed = format!("{WHAT}: disk full");
        let changed = || anyhow::Error::from(OutOfDate::Changed);
        let gone = || anyhow::Error::from(OutOfDate::Gone);
        // The error, the row and the epoch of the request; then the selections, the refresh,
        // whether the detail stays and the message.
        for (error, entry, epoch, selects, refreshed, kept, said) in [
            (changed(), 2, 0, &[2][..], true, true, CHANGED),
            (changed(), 5, 0, &[], true, true, CHANGED),
            (gone(), 2, 0, &[], true, false, GONE),
            (gone(), 5, 0, &[], true, true, GONE),
            (
                anyhow::anyhow!("disk full"),
                2,
                0,
                &[],
                false,
                true,
                failed.as_str(),
            ),
            (changed(), 2, 1, &[], false, true, other.as_str()),
        ] {
            let case = format!("{error} {entry} {epoch}");
            let ui = MainWindow::new().expect("the window is built");
            let calls = Calls::<i32>::default();
            let model = ui.global::<LibraryModel>();
            model.on_select_diagram(calls.sink());
            model.set_selected_entry_id(2);
            model.set_requested_entry_id(2);
            model.set_current_detail(DiagramDetailData {
                id: 2,
                ..DiagramDetailData::default()
            });
            let before = model.get_local_search_request();

            refused(&ui, &db, &source, epoch, entry, WHAT, &error);

            assert_eq!(calls.take(), selects, "{case}");
            assert_eq!(model.get_local_search_request() != before, refreshed, "{case}");
            assert_eq!(model.get_current_detail().id == 2, kept, "{case}");
            assert_eq!(ui.get_toast_message().as_str(), said, "{case}");
        }
        window_local::release_all();
    });
}

#[test]
fn a_replaced_library_asks_for_a_restart_everywhere() {
    let directory = tempfile::tempdir().unwrap();
    let db = Database::new(directory.path().join("here.db").to_str()).unwrap();
    let id = insert(&db, "Card");
    let other = Database::new(directory.path().join("other.db").to_str()).unwrap();
    let other_identity = identity(&other);
    let row = target(&db, id);
    let stored = own_writes::loaded(&db, id);
    let vault = Vault::for_test(Arc::new(Mutex::new(db)), None);
    let edit = RowEdit::Title("New".to_owned());

    let Err(edited) = edit_job(&vault, &row, &edit, &other_identity) else {
        panic!("the edit of another library is refused");
    };
    let asked = question_job(&vault, id, None, &other_identity).expect_err("the question");
    let deleted = delete_job(&vault, &stored, &other_identity).expect_err("the delete");
    for error in [edited, asked, deleted] {
        assert_eq!(error.to_string(), LIBRARY_REPLACED);
        assert!(error.downcast_ref::<OutOfDate>().is_none(), "{error}");
    }
}
