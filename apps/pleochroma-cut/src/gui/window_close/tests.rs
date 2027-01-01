//! The close guard on the app's real window: the list of risks, the question and its answers.

use super::*;
use crate::{
    LibraryModel, MessageModel, RawTextModel, ViewportModel, gui::messages,
    settings::SettingsFile,
};
use pleochroma_cut_ui_units::on_ui_thread;
use slint::Model as _;

/// One dialog that asks before it closes itself.
struct Dialog {
    open: fn(&MainWindow, bool),
    dirty: fn(&MainWindow, bool),
    sentence: &'static str,
}

const DIALOGS: [Dialog; 3] = [
    Dialog {
        open: |ui, open| ui.global::<RawTextModel>().set_is_open(open),
        dirty: |ui, dirty| ui.global::<RawTextModel>().set_text_differs(dirty),
        sentence: "Edit as Text holds a text that was not applied to the design.",
    },
    Dialog {
        open: |ui, open| ui.global::<ViewportModel>().set_material_editor_open(open),
        dirty: |ui, dirty| ui.global::<ViewportModel>().set_material_editor_dirty(dirty),
        sentence: "The Material Editor has changes that are not saved.",
    },
    Dialog {
        open: |ui, open| ui.global::<LibraryModel>().set_metadata_editor_open(open),
        dirty: |ui, dirty| ui.global::<LibraryModel>().set_metadata_editor_dirty(dirty),
        sentence: "Edit Design Metadata has changes that are not saved.",
    },
];

fn unsaved(sentence: &str) -> Risk {
    Risk::Unsaved(sentence.to_owned())
}

#[test]
fn closing_names_every_editor_with_unsaved_edits() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let drafts = DraftSession::default();
        for dialog in &DIALOGS {
            for (open, dirty) in [(false, false), (true, false), (false, true), (true, true)] {
                (dialog.open)(&ui, open);
                (dialog.dirty)(&ui, dirty);
                let expected: Vec<Risk> = (open && dirty)
                    .then(|| unsaved(dialog.sentence))
                    .into_iter()
                    .collect();
                assert_eq!(dialog_risks(&ui), expected, "{open} {dirty}");
                assert_eq!(work_at_risk(&ui, &drafts), expected, "{open} {dirty}");
            }
            (dialog.open)(&ui, false);
            (dialog.dirty)(&ui, false);
        }
        assert_eq!(work_at_risk(&ui, &drafts), [] as [Risk; 0]);

        for dialog in &DIALOGS {
            (dialog.open)(&ui, true);
            (dialog.dirty)(&ui, true);
        }
        ui.global::<LibrarySessionModel>().set_temporary(true);
        ui.global::<TiltVideoExportModel>().set_is_exporting(true);
        let mut expected: Vec<Risk> = DIALOGS.iter().map(|d| unsaved(d.sentence)).collect();
        expected.push(unsaved(
            "Closing discards temporary library work. Export a copy to keep it.",
        ));
        expected.extend(super::super::export_run::work_at_risk(&ui));
        assert!(matches!(expected.last(), Some(Risk::Running(_))));
        assert_eq!(work_at_risk(&ui, &drafts), expected);

        ui.global::<EditorModel>().set_preform_edit_pending(true);
        expected.insert(0, unsaved("The Preform tab holds sizes that were not applied."));
        assert_eq!(work_at_risk(&ui, &drafts), expected);
        editor::discard_typed_edits(&ui);
        assert_eq!(work_at_risk(&ui, &drafts), expected);
    });
}

#[test]
fn save_is_not_offered_for_edits_of_another_editor_alone() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        CloseDecision::default().show_prompt(&ui, None, vec![unsaved("U.")], None);
        assert_eq!(ui.get_close_question().save_label.as_str(), "");
    });
}

#[test]
fn the_question_is_drawn_as_it_is_given() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let decision = CloseDecision::default();
        decision.show_prompt(&ui, None, Vec::new(), Some("Settings could not be saved."));
        assert!(ui.get_close_confirm_open());
        assert_eq!(
            ui.get_close_question().heading.as_str(),
            "Settings Not Saved"
        );

        let taken = decision.take_prompt(&ui).expect("the question was open");
        assert!(taken.close_without_settings);
        assert!(!ui.get_close_confirm_open());
        assert!(decision.take_prompt(&ui).is_none());

        decision.show_prompt(&ui, None, Vec::new(), None);
        ui.global::<RawTextModel>().set_is_open(true);
        ui.global::<RawTextModel>().set_text_differs(true);
        assert!(decision.take_prompt(&ui).is_none());
        assert!(ui.get_close_confirm_open());
        assert!(
            ui.get_close_question()
                .message
                .contains("Edit as Text holds a text that was not applied to the design.")
        );
    });
}

#[test]
fn a_receipt_belongs_to_its_own_request() {
    on_ui_thread(|| {
        native_io::remember_clean_document();
        let CloseState::Document(document) = native_io::close_state() else {
            panic!("a document is installed");
        };
        let decision = CloseDecision::default();
        decision.saving.replace(Some(Saving {
            request: 7,
            document,
            accepted: Vec::new(),
        }));
        assert!(decision.owns_receipt(8).is_none());
        assert_eq!(decision.owns_receipt(7).map(|saving| saving.request), Some(7));
        assert!(decision.owns_receipt(7).is_none());
        crate::gui::window_local::release_all();
    });
}

#[test]
fn a_busy_editor_keeps_the_window_open_and_says_so() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        messages::install(&ui);
        let said = || ui.global::<MessageModel>().get_rows().row_count();

        assert!(matches!(drained_document(&ui), DrainedDocument::Absent));
        native_io::remember_clean_document();
        assert!(matches!(drained_document(&ui), DrainedDocument::Installed(_)));
        assert_eq!(said(), 0);

        native_io::with_editor_held(|| {
            assert!(matches!(drained_document(&ui), DrainedDocument::Undrained));
        });
        assert_eq!(said(), 1);
        assert_eq!(ui.get_toast_message().as_str(), editor::BUSY_EDIT_TEXT);
        assert_eq!(ui.get_toast_type().as_str(), "warning");
        crate::gui::window_local::release_all();
    });
}

#[test]
fn a_refused_settle_is_not_said_twice() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        messages::install(&ui);
        let weak = ui.as_weak();
        ui.global::<crate::TypedDrafts>().on_settle(move || {
            let ui = weak.upgrade().expect("the window lives");
            crate::gui::show_toast(&ui, "Refused.", MessageKind::Warning);
            2
        });
        assert!(matches!(drained_document(&ui), DrainedDocument::Undrained));
        assert_eq!(ui.global::<MessageModel>().get_rows().row_count(), 1);
        assert_eq!(ui.get_toast_message().as_str(), "Refused.");
    });
}

#[test]
fn a_window_without_a_document_can_close_without_its_settings() {
    on_ui_thread(|| {
        let folder = tempfile::tempdir().expect("a folder");
        let blocker = folder.path().join("blocker");
        std::fs::write(&blocker, "a file, not a folder").expect("the blocker");
        let settings =
            SettingsPersister::spawn(blocker.join("settings.toml"), SettingsFile::default());
        settings.update(|file| file.settings.exposure = 2.5);
        let ui = MainWindow::new().expect("the window is built");
        messages::install(&ui);
        let ctx = Arc::new(Mutex::new(RenderContext::default()));
        let decision = CloseDecision::default();
        let cancelled = Rc::new(RefCell::new(Vec::new()));
        let record = |kind| {
            let cancelled = Rc::clone(&cancelled);
            move || cancelled.borrow_mut().push(kind)
        };
        let batch = ui.global::<BatchModel>();
        batch.on_preview_cancel(record("preview"));
        batch.on_tilt_cancel(record("tilt"));
        batch.on_tilt_single_cancel(record("open-design tilt"));
        ui.global::<RiBatchModel>().on_cancel(record("RI"));
        let asks = || {
            assert!(!decision.finish(&ui, &ctx, &settings, false));
            assert!(ui.get_close_confirm_open());
            let question = ui.get_close_question();
            assert_eq!(question.heading.as_str(), "Settings Not Saved");
            assert_eq!(question.close_label.as_str(), "Close Anyway");
            ui.set_close_confirm_open(false);
        };

        asks();
        native_io::remember_clean_document();
        asks();
        native_io::with_editor_held(|| {
            assert!(!decision.finish(&ui, &ctx, &settings, false));
        });
        assert!(!ui.get_close_confirm_open());
        assert_eq!(ui.get_toast_message().as_str(), editor::BUSY_EDIT_TEXT);

        ui.global::<LibrarySessionModel>().set_busy(true);
        assert!(!decision.finish(&ui, &ctx, &settings, true));
        assert_eq!(
            ui.get_toast_message().as_str(),
            "Finish or cancel the temporary library export first."
        );
        ui.global::<LibrarySessionModel>().set_busy(false);

        assert_eq!(cancelled.borrow().as_slice(), [] as [&str; 0]);
        assert!(decision.finish(&ui, &ctx, &settings, true));
        assert!(decision.finish(&ui, &ctx, &settings, false));
        assert_eq!(
            cancelled.borrow().as_slice(),
            ["preview", "tilt", "open-design tilt", "RI"],
        );
        crate::gui::window_local::release_all();
    });
}
