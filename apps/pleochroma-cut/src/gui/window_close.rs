//! Authorizes shutdown against the installed document and this window's close request.

mod question;
mod risk;
#[cfg(test)]
mod tests;

pub(in crate::gui) use risk::Risk;

use crate::gui::messages::MessageKind;
use crate::{
    BatchModel, EditorModel, ExportModel, LibraryModel, LibrarySessionModel, MainWindow,
    RawTextModel, RiBatchModel, TiltVideoExportModel, ViewportModel,
    bridge::render_thread::RenderContext,
    settings::{SettingsPersister, persist::SettingsWriteError},
};
use slint::{CloseRequestResponse, ComponentHandle};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

use super::{
    editor,
    editor::native_io::{self, CloseDocument, CloseState},
    optics::draft_session::DraftSession,
};

static NEXT_CLOSE_REQUEST: AtomicU64 = AtomicU64::new(1);

struct Prompt {
    /// The installed document, or `None` when the window has none (its editor state was
    /// already let go): only work at risk remains to ask about then.
    document: Option<CloseDocument>,
    risks: Vec<Risk>,
    close_without_settings: bool,
}

/// A save that was asked for before closing.
struct Saving {
    request: u64,
    /// The document as it was when Save was pressed.
    document: CloseDocument,
    /// The risks on screen that pressing Save accepted.
    accepted: Vec<Risk>,
}

#[derive(Default)]
struct CloseDecision {
    prompt: RefCell<Option<Prompt>>,
    saving: RefCell<Option<Saving>>,
    stopped: Cell<bool>,
    /// This window's drafts, which hold its Color Pattern editor (closed with the app).
    drafts: DraftSession,
}

impl CloseDecision {
    fn prompt(&self, ui: &MainWindow, document: Option<CloseDocument>, risks: Vec<Risk>) {
        self.show_prompt(ui, document, risks, None);
    }

    fn show_prompt(
        &self,
        ui: &MainWindow,
        document: Option<CloseDocument>,
        risks: Vec<Risk>,
        settings_risk: Option<&str>,
    ) {
        let dirty = document.as_ref().is_some_and(|document| document.dirty);
        ui.set_close_question(question::question(dirty, &risks, settings_risk));
        self.prompt.replace(Some(Prompt {
            document,
            risks,
            close_without_settings: settings_risk.is_some(),
        }));
        ui.set_close_confirm_open(true);
    }

    fn take_prompt(&self, ui: &MainWindow) -> Option<Prompt> {
        if !ui.get_close_confirm_open() {
            return None;
        }
        // Pending edits that cannot drain leave the prompt and the window as they are.
        let current = match drained_document(ui) {
            DrainedDocument::Undrained => return None,
            DrainedDocument::Absent => None,
            DrainedDocument::Installed(document) => Some(document),
        };
        let prompt = self.prompt.borrow_mut().take()?;
        let risks = work_at_risk(ui, &self.drafts);
        if !same_document(prompt.document.as_ref(), current.as_ref())
            || risk::adds_to(&risks, &prompt.risks)
        {
            self.prompt(ui, current, risks);
            return None;
        }
        ui.set_close_confirm_open(false);
        Some(Prompt {
            document: current,
            ..prompt
        })
    }

    fn owns_receipt(&self, request: u64) -> Option<Saving> {
        self.saving
            .borrow_mut()
            .take_if(|saving| saving.request == request)
    }

    fn finish(
        &self,
        ui: &MainWindow,
        render_ctx: &Arc<Mutex<RenderContext>>,
        settings: &SettingsPersister,
        close_without_settings: bool,
    ) -> bool {
        if self.stopped.get() {
            return true;
        }
        if ui.global::<LibrarySessionModel>().get_busy() {
            super::show_toast(
                ui,
                "Finish or cancel the temporary library export first.",
                MessageKind::Warning,
            );
            return false;
        }
        if close_without_settings {
            settings.close_without_flushing();
        } else if let Err(error) = settings.try_flush() {
            let document = match drained_document(ui) {
                DrainedDocument::Undrained => return false,
                DrainedDocument::Absent => None,
                DrainedDocument::Installed(document) => Some(document),
            };
            let sentence = settings_risk(&error);
            let risks = work_at_risk(ui, &self.drafts);
            self.show_prompt(ui, document, risks, Some(&sentence));
            return false;
        }
        self.stopped.set(true);
        super::radv_workaround::note_open_design(native_io::open_design_file());
        // The design is saved or discarded by now. The one place where the window thread
        // removes a recovery file: see the function.
        native_io::end_recovery_for_close();
        crate::bridge::shader_cache::cancel();
        super::render_jobs::stop_for_app_close();
        editor::stop_measurements_for_close();
        let batch = ui.global::<BatchModel>();
        batch.invoke_preview_cancel();
        batch.invoke_tilt_cancel();
        batch.invoke_tilt_single_cancel();
        ui.global::<RiBatchModel>().invoke_cancel();
        let activity = super::export_run::ExportActivity::read(ui);
        if activity.still {
            ui.global::<ExportModel>().invoke_cancel_export();
        }
        if activity.video {
            ui.global::<TiltVideoExportModel>()
                .invoke_cancel_video_export();
        }
        RenderContext::stop(render_ctx);
        super::window_release::close_secondary_windows();
        super::color_pattern::close_window(&self.drafts);
        true
    }
}

/// What draining the pending edits found in the window.
enum DrainedDocument {
    /// An edit cannot be drained right now.
    Undrained,
    /// The window has no editor state installed (its document was already let go, so closing
    /// loses nothing).
    Absent,
    /// The installed document after the pending edits drained.
    Installed(CloseDocument),
}

fn drained_document(ui: &MainWindow) -> DrainedDocument {
    if !editor::drain_pending_edits(ui) {
        return DrainedDocument::Undrained;
    }
    match native_io::close_state() {
        CloseState::NoEditor => DrainedDocument::Absent,
        CloseState::Busy => {
            super::show_toast(ui, editor::BUSY_EDIT_TEXT, MessageKind::Warning);
            DrainedDocument::Undrained
        }
        CloseState::Document(document) => DrainedDocument::Installed(document),
    }
}

/// Whether a prompt taken for `prompt_document` still describes `current`: the same
/// installed document at the same revision, or no document on either side.
fn same_document(prompt_document: Option<&CloseDocument>, current: Option<&CloseDocument>) -> bool {
    match (prompt_document, current) {
        (Some(prompt), Some(current)) => prompt.same_revision(current),
        (None, None) => true,
        _ => false,
    }
}

/// What closing the app would lose or stop, the unsaved entries first.
fn work_at_risk(ui: &MainWindow, drafts: &DraftSession) -> Vec<Risk> {
    // A filled form comes first: it is what the cutter is looking at.
    let mut risks: Vec<Risk> = editor::unapplied_form(ui)
        .map(|sentence| Risk::Unsaved(sentence.to_owned()))
        .into_iter()
        .collect();
    risks.extend(super::rough_plan::planner_work_at_risk());
    risks.extend(super::color_pattern::work_at_risk(drafts));
    risks.extend(dialog_risks(ui));
    if ui.global::<LibrarySessionModel>().get_temporary() {
        risks.push(Risk::Unsaved(
            "Closing discards temporary library work. Export a copy to keep it.".to_owned(),
        ));
    }
    risks.extend(super::render_jobs::work_at_risk());
    risks.extend(super::render_jobs::script_work_at_risk(ui).map(Risk::Running));
    risks.extend(super::export_run::work_at_risk(ui));
    risk::unsaved_first(risks)
}

/// The edits of the dialogs that ask before they close themselves.
fn dialog_risks(ui: &MainWindow) -> Vec<Risk> {
    let text = ui.global::<RawTextModel>();
    let material = ui.global::<ViewportModel>();
    let metadata = ui.global::<LibraryModel>();
    [
        (
            text.get_is_open() && text.get_text_differs(),
            "Edit as Text holds a text that was not applied to the design.",
        ),
        (
            material.get_material_editor_open() && material.get_material_editor_dirty(),
            "The Material Editor has changes that are not saved.",
        ),
        (
            metadata.get_metadata_editor_open() && metadata.get_metadata_editor_dirty(),
            "Edit Design Metadata has changes that are not saved.",
        ),
    ]
    .into_iter()
    .filter(|&(held, _)| held)
    .map(|(_, sentence)| Risk::Unsaved(sentence.to_owned()))
    .collect()
}

pub(super) fn setup(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    settings: &Arc<SettingsPersister>,
    drafts: &DraftSession,
) {
    let decision = Rc::new(CloseDecision {
        drafts: drafts.clone(),
        ..CloseDecision::default()
    });
    let owner = Rc::clone(&decision);
    let ctx = Arc::clone(render_ctx);
    let settings_close = Arc::clone(settings);
    let weak = ui.as_weak();
    ui.window().on_close_requested(move || {
        let Some(ui) = weak.upgrade() else {
            return CloseRequestResponse::KeepWindowShown;
        };
        if owner.stopped.get() {
            return CloseRequestResponse::HideWindow;
        }
        super::radv_workaround::note_close_request();
        owner.saving.borrow_mut().take();
        let document = match drained_document(&ui) {
            DrainedDocument::Undrained => return CloseRequestResponse::KeepWindowShown,
            DrainedDocument::Absent => None,
            DrainedDocument::Installed(document) => Some(document),
        };
        let risks = work_at_risk(&ui, &owner.drafts);
        if prompt_needed(document.as_ref(), &risks) {
            owner.prompt(&ui, document, risks);
        } else if owner.finish(&ui, &ctx, &settings_close, false) {
            return CloseRequestResponse::HideWindow;
        }
        CloseRequestResponse::KeepWindowShown
    });
    setup_prompt_actions(ui, &decision, render_ctx, settings);
}

fn setup_prompt_actions(
    ui: &MainWindow,
    decision: &Rc<CloseDecision>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    settings: &Arc<SettingsPersister>,
) {
    let owner = Rc::clone(decision);
    let weak = ui.as_weak();
    ui.on_close_confirm_save(move || {
        let Some(ui) = weak.upgrade() else { return };
        let Some(prompt) = owner.take_prompt(&ui) else {
            return;
        };
        let Some(document) = prompt.document.filter(|document| document.dirty) else {
            return;
        };
        let request = NEXT_CLOSE_REQUEST.fetch_add(1, Ordering::Relaxed);
        owner.saving.replace(Some(Saving {
            request,
            document,
            accepted: risk::accepted_by_save(prompt.risks),
        }));
        native_io::request_save_then_close(request);
        ui.global::<EditorModel>().invoke_save_native();
        if native_io::revoke_unclaimed_close_save(request) {
            let _ = owner.owns_receipt(request);
        }
    });

    let owner = Rc::clone(decision);
    let weak = ui.as_weak();
    let ctx = Arc::clone(render_ctx);
    let store = Arc::clone(settings);
    ui.on_close_confirm_discard(move || {
        let Some(ui) = weak.upgrade() else { return };
        // A late second answer must not drop text that nobody gave up.
        if !ui.get_close_confirm_open() {
            return;
        }
        // Before the prompt is taken: reading the document settles, and typed text that cannot
        // be applied would keep the window open although the cutter chose Discard.
        editor::discard_typed_edits(&ui);
        if let Some(prompt) = owner.take_prompt(&ui)
            && owner.finish(&ui, &ctx, &store, prompt.close_without_settings)
        {
            let _ = ui.hide();
        }
    });

    let owner = Rc::clone(decision);
    let ctx = Arc::clone(render_ctx);
    let store = Arc::clone(settings);
    native_io::on_close_save_receipt(move |ui, request, accepted| {
        let Some(saving) = owner.owns_receipt(request) else {
            return;
        };
        let current = match drained_document(ui) {
            DrainedDocument::Undrained => return,
            DrainedDocument::Absent => None,
            DrainedDocument::Installed(document) => Some(document),
        };
        let risks = work_at_risk(ui, &owner.drafts);
        let same_revision = current
            .as_ref()
            .is_some_and(|current| saving.document.same_revision(current));
        let dirty = current.as_ref().is_some_and(|current| current.dirty);
        if risk::asks_again(accepted, same_revision, dirty, &risks, &saving.accepted) {
            owner.prompt(ui, current, risks);
        } else if owner.finish(ui, &ctx, &store, false) {
            let _ = ui.hide();
        }
    });
}

/// What closing anyway loses when the settings could not be saved as they are.
fn settings_risk(error: &SettingsWriteError) -> String {
    match error {
        SettingsWriteError::NotSaved(_) => {
            format!("{error} Closing anyway loses what is not saved.")
        }
        _ => format!(
            "Settings could not be saved. {error} Closing anyway may lose recent settings changes."
        ),
    }
}

/// Whether closing needs the close guard's prompt: a dirty installed document or work at risk.
fn prompt_needed(document: Option<&CloseDocument>, risks: &[Risk]) -> bool {
    document.is_some_and(|document| document.dirty) || !risks.is_empty()
}

#[cfg(test)]
mod close_message_tests {
    use super::*;

    fn said(dirty: bool, risks: &[Risk]) -> String {
        question::question(dirty, risks, None).message.into()
    }

    #[test]
    fn the_guard_names_what_is_at_risk() {
        let plan = Risk::Running("A rough plan is still running.".to_owned());
        assert_eq!(
            said(true, &[]),
            "Closing the window will discard the current design's unsaved changes."
        );
        assert_eq!(
            said(false, std::slice::from_ref(&plan)),
            "A rough plan is still running."
        );
        assert_eq!(
            said(true, &[plan]),
            "Closing the window will discard the current design's unsaved changes. A rough plan is still running."
        );
    }

    /// A rough plan and a render job both at risk give one message, planner first. A dirty
    /// design's sentence comes before both.
    #[test]
    fn the_guard_joins_the_planner_and_render_job_risks() {
        let both = [
            Risk::Running("A rough plan is still running.".to_owned()),
            Risk::Running("A render job is running.".to_owned()),
        ];
        assert_eq!(
            said(false, &both),
            "A rough plan is still running. A render job is running."
        );
        assert_eq!(
            said(true, &both),
            "Closing the window will discard the current design's unsaved changes. \
             A rough plan is still running. A render job is running."
        );
    }

    #[test]
    fn the_close_question_says_what_is_not_saved() {
        assert_eq!(
            settings_risk(&SettingsWriteError::NotSaved(vec!["A.".into()])),
            "A. Closing anyway loses what is not saved."
        );
        assert_eq!(
            settings_risk(&SettingsWriteError::WriterTimedOut),
            "Settings could not be saved. The settings writer has not finished saving. \
             Closing anyway may lose recent settings changes."
        );
    }

    /// A window with its close guard and settings in a folder of their own.
    fn guarded_window(folder: &std::path::Path) -> (MainWindow, Arc<SettingsPersister>) {
        let ui = MainWindow::new().expect("the window is built");
        let settings = Arc::new(
            SettingsPersister::load(folder.join("settings.toml"))
                .expect("the settings load")
                .0,
        );
        let render_ctx = Arc::new(Mutex::new(RenderContext::default()));
        setup(&ui, &render_ctx, &settings, &DraftSession::default());
        (ui, settings)
    }

    /// Settings that cannot be saved are asked about also when the window has no document, so
    /// that "Close Anyway" can end it.
    #[test]
    fn a_window_without_a_document_asks_about_settings_that_cannot_be_saved() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let folder = tempfile::tempdir().expect("a folder");
            let (ui, settings) = guarded_window(folder.path());
            std::fs::write(folder.path().join("settings.toml"), "[settings").expect("a damaged file");
            settings.update(|file| file.settings.exposure = 2.5);
            ui.window()
                .dispatch_event(slint::platform::WindowEvent::CloseRequested);
            assert!(ui.get_close_confirm_open());
            let question = ui.get_close_question();
            assert_eq!(question.close_label.as_str(), "Close Anyway");
            assert_eq!(question.save_label.as_str(), "");
            assert_eq!(
                question.message.as_str(),
                settings_risk(&SettingsWriteError::RecoveryRequired)
            );
        });
    }

    /// After "Discard" a text that cannot be applied does not hold the window, and an answer
    /// without a question drops nothing.
    #[test]
    fn discard_drops_the_typed_text_before_the_prompt_is_taken() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let folder = tempfile::tempdir().expect("a folder");
            let (ui, _settings) = guarded_window(folder.path());
            let refusing = Rc::new(Cell::new(false));
            let dropped = Rc::new(Cell::new(0));
            let drafts = ui.global::<crate::TypedDrafts>();
            let answer = Rc::clone(&refusing);
            drafts.on_settle(move || if answer.get() { 2 } else { 0 });
            let (refused, count) = (Rc::clone(&refusing), Rc::clone(&dropped));
            drafts.on_discard_all(move || {
                refused.set(false);
                count.set(count.get() + 1);
            });

            ui.global::<LibrarySessionModel>().set_temporary(true);
            ui.window()
                .dispatch_event(slint::platform::WindowEvent::CloseRequested);
            assert!(ui.get_close_confirm_open());
            refusing.set(true);
            ui.global::<LibrarySessionModel>().set_busy(true);
            ui.invoke_close_confirm_discard();
            assert!(!ui.get_close_confirm_open());
            assert_eq!(dropped.get(), 1);
            assert_eq!(
                ui.get_toast_message().as_str(),
                "Finish or cancel the temporary library export first."
            );

            ui.invoke_close_confirm_discard();
            assert_eq!(dropped.get(), 1, "no question, nothing dropped");
        });
    }

    /// A filled form is work that can be lost, named before the other risks.
    #[test]
    fn the_close_question_and_a_library_click_see_a_filled_form() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let drafts = DraftSession::default();
            assert_eq!(work_at_risk(&ui, &drafts), [] as [Risk; 0]);
            ui.global::<EditorModel>().set_preform_edit_pending(true);
            let form = Risk::Unsaved("The Preform tab holds sizes that were not applied.".into());
            assert_eq!(work_at_risk(&ui, &drafts), std::slice::from_ref(&form));
            ui.global::<LibrarySessionModel>().set_temporary(true);
            let library = Risk::Unsaved(
                "Closing discards temporary library work. Export a copy to keep it.".into(),
            );
            assert_eq!(work_at_risk(&ui, &drafts), [form, library]);
        });
    }

    /// A window with no installed document (its editor state was already let go) closes
    /// cleanly when nothing is at risk, and still asks when work is at risk.
    #[test]
    fn a_window_without_a_document_needs_the_prompt_only_for_work_at_risk() {
        assert!(!prompt_needed(None, &[]));
        let job = Risk::Running("A render job is running.".to_owned());
        assert!(prompt_needed(None, &[job]));
        assert!(same_document(None, None), "no document on either side");
    }
}
