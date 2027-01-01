use super::*;
use crate::{
    TypedDrafts,
    gui::{
        background::{Posted, Reply},
        editor::native_io::AfterSave,
    },
};
use pleochroma_cut_ui_units::on_ui_thread;

const UNFINISHED: &str = "The file was saved. Finish the current edit before continuing.";

#[test]
fn a_failed_library_update_is_told_once_and_in_one_word() {
    assert_eq!(
        write_back_failed_text(
            "The design in the library was changed elsewhere. Load it again before saving to \
             the library"
        ),
        "The file is saved, but the library was not updated: The design in the library was \
         changed elsewhere. Load it again before saving to the library."
    );
    assert_eq!(
        write_back_failed_text("database is locked."),
        "The file is saved, but the library was not updated: database is locked."
    );
}

/// Both late ends of a Save As name the files.
#[test]
fn the_late_ends_name_the_files() {
    let new = Path::new("d/new.psdd");
    let old = Path::new("d/old.psdd");
    let overtaken = "A newer save of this design already wrote d/new.psdd.";
    assert_eq!(late_save_sentence(None, new, None), overtaken);
    assert_eq!(
        late_save_sentence(Some(new), new, Some(old)),
        "Saved a copy to d/new.psdd. The design stays at d/old.psdd, where a newer save went."
    );
    assert_eq!(
        late_save_sentence(Some(new), new, None),
        "Saved a copy to d/new.psdd."
    );

    let info = Some((overtaken.to_owned(), MessageKind::Info));
    assert_eq!(overtaken_message(Some(new), true), info);
    assert_eq!(overtaken_message(Some(new), false), info);
    assert_eq!(overtaken_message(None, true), None);
    assert_eq!(
        overtaken_message(None, false),
        Some((
            "A newer save replaced this request. Save again to continue.".to_owned(),
            MessageKind::Error,
        ))
    );
}

#[test]
fn every_outcome_of_the_library_update_has_its_sentence() {
    let said = |result: CatalogueResult| write_back_message("ring.asc", &result);
    assert_eq!(said(Ok((3, CatalogueWriteBack::UpdatedExisting))), None);
    assert_eq!(said(Ok((3, CatalogueWriteBack::NewRow))), None);
    assert_eq!(
        said(Ok((3, CatalogueWriteBack::SourceRowGoneNewRowCreated))),
        Some((
            "This design was no longer in the library (it may have been deleted), so it was \
             added as a new one."
                .to_owned(),
            MessageKind::Info,
        ))
    );
    assert_eq!(
        said(Ok((
            9,
            CatalogueWriteBack::UrlCollision {
                title: "Capps".to_owned(),
            },
        ))),
        Some((
            "The file is saved. The library was not updated: it already holds another design \
             named 'ring.asc' (\"Capps\"). Import the file to add it beside that one."
                .to_owned(),
            MessageKind::Warning,
        ))
    );
    assert_eq!(
        said(Err("x".to_owned())),
        Some((
            "The file is saved, but the library was not updated: x.".to_owned(),
            MessageKind::Error,
        ))
    );
}

#[test]
fn the_collision_message_names_the_other_design() {
    let sentence = "The file is saved. The library was not updated: it already holds another \
                    design named 'ring.asc' (\"Capps\"). Import the file to add it beside \
                    that one.";
    assert_eq!(collision_sentence("ring.asc", "Capps"), sentence);
    let outcome = Ok((
        7,
        CatalogueWriteBack::UrlCollision {
            title: "Capps".to_owned(),
        },
    ));
    assert_eq!(
        write_back_message("ring.asc", &outcome),
        Some((sentence.to_owned(), MessageKind::Warning))
    );
}

#[test]
fn the_saved_message_says_what_became_of_the_file() {
    let path = Path::new("d/ring.psdd");
    let said = |notice: Option<&str>, draft: Option<&DraftReason>, notes: [Option<&str>; 2]| {
        saved_message(path, notice, draft, notes)
    };
    let notice = "The design file could not be read.";
    let many = DraftReason::TooManyPlanes;
    let none = DraftReason::NoTiers;
    let rows = [
        (
            said(None, None, [None, None]),
            "Saved 'd/ring.psdd'.",
            MessageKind::Success,
        ),
        (
            said(None, Some(&many), [None, None]),
            "Saved 'd/ring.psdd' as a draft. It has more than 400 facet planes, which the \
             solver cannot check. Remove facets or split the design.",
            MessageKind::Warning,
        ),
        (
            said(Some(notice), Some(&many), [None, None]),
            "Saved 'd/ring.psdd'. The design file could not be read.",
            MessageKind::Warning,
        ),
        (
            said(None, None, [Some("A."), Some("B.")]),
            "Saved 'd/ring.psdd'. A. B.",
            MessageKind::Warning,
        ),
        (
            said(None, Some(&none), [Some("A."), None]),
            "Saved 'd/ring.psdd' as a draft. It has no tiers yet. Add the first one to go on. A.",
            MessageKind::Warning,
        ),
    ];
    for ((text, kind), expected, expected_kind) in rows {
        assert_eq!(text, expected);
        assert_eq!(kind, expected_kind, "{text}");
        assert!(!text.contains("scale-reference") && !text.contains("below"), "{text}");
    }
}

#[test]
fn a_saved_file_says_the_recovery_once() {
    let path = Path::new("a.psdd");
    let no_tiers = DraftReason::NoTiers;
    let said = |notice, draft, notes| saved_message(path, notice, draft, notes);
    let warning = |text: &str| (text.to_owned(), MessageKind::Warning);
    assert_eq!(
        said(Some("R."), None, [None, None]),
        warning("Saved 'a.psdd'. R.")
    );
    assert_eq!(
        said(None, None, [None, None]),
        ("Saved 'a.psdd'.".to_owned(), MessageKind::Success)
    );
    assert_eq!(
        said(None, None, [None, Some("N.")]),
        warning("Saved 'a.psdd'. N.")
    );
    let (text, kind) = said(None, Some(&no_tiers), [None, None]);
    assert!(text.starts_with("Saved 'a.psdd' as a draft"), "{text}");
    assert_eq!(kind, MessageKind::Warning);
    assert_eq!(
        said(Some("R."), Some(&no_tiers), [None, None]),
        warning("Saved 'a.psdd'. R.")
    );
}

/// What a waiting edit means for the answer that waited for the save.
#[test]
fn a_save_that_was_waited_for_goes_on_stops_or_says_why() {
    for (decided, settled, expected) in [
        (true, Settled::Done, AfterDrain::GoOn),
        (false, Settled::Done, AfterDrain::GoOn),
        (true, Settled::Busy, AfterDrain::StopAndSay),
        (false, Settled::Busy, AfterDrain::Stop),
        (true, Settled::Refused, AfterDrain::Stop),
        (false, Settled::Refused, AfterDrain::Stop),
    ] {
        assert_eq!(after_save(decided, &settled), expected, "{decided} {settled:?}");
    }

    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let state = Rc::new(RefCell::new(EditorState::fresh()));
        let receipts = Rc::new(RefCell::new(Vec::<(u64, bool)>::new()));
        let posted = Posted::default();
        let decision = || {
            let log = Rc::clone(&receipts);
            SaveDecision::with_receipt((Rc::new(AfterSave::CloseWindow(7)), 0), |request| {
                Reply::expect_with(posted.poster(), move |saved| {
                    log.borrow_mut().push((request, saved.unwrap_or(false)));
                })
            })
        };
        let finish = |decision: Option<SaveDecision>| {
            let revision = state.borrow().content_revision();
            finish_save_decision(&ui, &state, revision, decision);
            posted.land();
        };

        ui.global::<EditorModel>()
            .on_flush_pending_nudges(|| true);
        finish(Some(decision()));
        assert_eq!(*receipts.borrow(), [(7, false)]);
        assert_eq!(ui.get_toast_message().as_str(), UNFINISHED);
        crate::gui::messages::dismiss_test_window(&ui);

        ui.global::<EditorModel>()
            .on_flush_pending_nudges(|| false);
        ui.global::<TypedDrafts>().on_settle(|| 2);
        finish(Some(decision()));
        assert_eq!(*receipts.borrow(), [(7, false), (7, false)]);
        assert_eq!(ui.get_toast_message().as_str(), "");

        ui.global::<EditorModel>()
            .on_flush_pending_nudges(|| true);
        finish(None);
        assert_eq!(receipts.borrow().len(), 2);
        assert_eq!(ui.get_toast_message().as_str(), "");
    });
}
