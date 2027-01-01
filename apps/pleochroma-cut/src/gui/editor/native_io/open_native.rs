//! The "Open" command: loads a `.psdd` design file, a bare `.asc` or a `.gem`/`.gcs`.
//!
//! [`setup_open_native_callback`] and [`open_recent_native_path`] are the entry points. A
//! chosen file is read, parsed and measured on a worker ([`super::open_picker`]); what comes
//! back is handed to the replace-state paths in [`super::open_commit`].

use crate::gui::messages::MessageKind;
use super::{
    open_commit::{
        DesignFileLoad, ReplaceGuard, open_converted_design, open_design_file, open_plain_asc,
    },
    open_picker::{PickedNative, read_picked_path_then},
    picker::{PickKind, pick_file},
};
use crate::{
    EditorModel, MainWindow,
    bridge::render_thread::RenderContext,
    gui::{
        editor::{
            callbacks::{ask, replace_question},
            landing::{self, Landing},
            state::{EditorState, LoadRequest, PendingUnsavedAction},
        },
        show_toast,
    },
};
use pleochroma_vault::db::sqlite::Database;
use slint::ComponentHandle;
use std::{
    cell::RefCell,
    path::PathBuf,
    rc::Rc,
    sync::{Arc, Mutex},
};

/// Wires the "Open" command and File > Open Recent.
///
/// Open replaces the whole editor state the way "New" and "Load Selected" do: a fresh
/// `History`, and no printed proportions unless the file carries them, since a locally
/// opened file has no catalogue row to verify Deep Solve against.
///
/// The check runs before the file picker opens, as in New and Load Selected: unsaved changes, a
/// filled form or a run on the design stash [`PendingUnsavedAction::OpenNative`] and ask.
/// `setup_unsaved_guard_dispatch` (in `gui::editor::callbacks::tier_actions::lifecycle`)
/// resumes by calling [`do_open_native`] once Save or Discard is chosen. The picker and the
/// file read are asynchronous and the editor stays interactive, so the edits made meanwhile
/// are looked for again ([`ReplaceGuard`]) before anything is replaced. The answer to a
/// question that came up after a file was chosen opens that file, without a second dialog.
pub(in crate::gui::editor) fn setup_open_native_callback(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    _db: &Arc<Mutex<Database>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
) {
    let state_open = Rc::clone(state);
    let render_ctx_open = Arc::clone(render_ctx);
    let ui_weak = ui.as_weak();
    ui.global::<EditorModel>().on_open_native(move || {
        let Some(ui) = ui_weak.upgrade() else {
            return;
        };
        crate::gui::editor::stall_guard::stall_guard("open_native", || {
            // A second Open would replace the load request the first dialog answers to.
            if crate::gui::pickers::refused_while_open(&ui) {
                return;
            }
            if !crate::gui::editor::drain_pending_edits(&ui) {
                return;
            }
            let dirty = state_open.borrow().is_dirty();
            if let Some(question) = replace_question(
                &ui,
                dirty,
                "Opening a file will discard the current design's unsaved changes.",
            ) {
                state_open.borrow_mut().begin_load_request(&ui);
                state_open.borrow_mut().pending_unsaved_action =
                    Some(PendingUnsavedAction::OpenNative);
                ask(&ui, question);
                return;
            }
            do_open_native(&ui, &state_open, &render_ctx_open);
        });
    });

    // File > Open Recent (`MainWindow.open_recent_native_file` in `ui/app.slint`). It is a
    // root-component callback because the recent list lives on `MainWindow`. Opening an
    // entry moves it to the front of the list (see `open_design_file`).
    let state_recent = Rc::clone(state);
    let render_ctx_recent = Arc::clone(render_ctx);
    let ui_weak_recent = ui.as_weak();
    ui.on_open_recent_native_file(move |path| {
        let Some(ui) = ui_weak_recent.upgrade() else {
            return;
        };
        crate::gui::editor::stall_guard::stall_guard("open_recent_native_file", || {
            open_recent_native_path(
                &ui,
                &state_recent,
                &render_ctx_recent,
                PathBuf::from(path.as_str()),
                Landing::ShowEditView,
            );
        });
    });
}

/// File > Open Recent's click handler, and the startup path for "reopen last design", the
/// leftover-autosave offer and a design given on the command line. Loads `native_path`
/// without a file picker, through the same read as [`do_open_native`] (a `.psdd`, `.asc`
/// or `.gem`/`.gcs`).
///
/// When something would be lost, the chosen path is kept until the question is answered.
///
/// `landing` says whether the design takes the cutter to the Design place when it lands: Open
/// Recent and the restore prompt do, a design given on the command line does not (the app
/// starts on the Design place).
pub(in crate::gui::editor) fn open_recent_native_path(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    native_path: PathBuf,
    landing: Landing,
) {
    if !crate::gui::editor::drain_pending_edits(ui) {
        return;
    }
    let dirty = state.borrow().is_dirty();
    if let Some(question) = replace_question(
        ui,
        dirty,
        "Opening a recent file will discard the current design's unsaved changes.",
    ) {
        let mut st = state.borrow_mut();
        st.begin_load_request(ui);
        st.pending_unsaved_action = Some(open_file_action(native_path, landing));
        drop(st);
        ask(ui, question);
        return;
    }
    open_recent_authorized(ui, state, render_ctx, native_path, landing);
}

fn open_file_action(path: PathBuf, landing: Landing) -> PendingUnsavedAction {
    PendingUnsavedAction::OpenFile {
        path,
        show_edit: landing == Landing::ShowEditView,
    }
}

pub(in crate::gui::editor) fn open_recent_authorized(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    native_path: PathBuf,
    landing: Landing,
) {
    let guard = ReplaceGuard::capture(&state.borrow());
    open_chosen(
        ui,
        state,
        render_ctx,
        Chosen {
            path: native_path,
            guard,
            landing,
        },
    );
}

/// A file the cutter chose, and what was decided about the design it replaces.
struct Chosen {
    path: PathBuf,
    guard: ReplaceGuard,
    landing: Landing,
}

/// Begins the request to load the chosen file and reads it: from here on a later choice
/// wins over this one.
fn open_chosen(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    chosen: Chosen,
) {
    let request = state.borrow_mut().begin_load_request(ui);
    let terms = OpenTerms::of(&chosen, request);
    let state = Rc::clone(state);
    let render_ctx = Arc::clone(render_ctx);
    read_picked_path_then(ui, chosen.path, move |ui, picked| {
        // The read is asynchronous: re-check for edits made since the dirty check
        // above before anything is replaced.
        dispatch_picked(ui, &state, &render_ctx, &terms, picked);
    });
}

/// What a picked or named file is opened with, bundled to keep [`dispatch_picked`] within
/// clippy's argument limit.
struct OpenTerms {
    /// The re-check for edits made while the file was chosen or read.
    guard: ReplaceGuard,
    request: LoadRequest,
    resume: PendingUnsavedAction,
    /// Whether the design shows the Design place when it lands.
    landing: Landing,
}

impl OpenTerms {
    /// The terms of a chosen file: what is resumed after a question is opening that file.
    fn of(chosen: &Chosen, request: LoadRequest) -> Self {
        Self {
            guard: chosen.guard,
            request,
            resume: open_file_action(chosen.path.clone(), chosen.landing),
            landing: chosen.landing,
        }
    }
}

/// What a finished read leaves to do, decided from the editor alone (no window).
enum Completion {
    /// A newer choice of the cutter replaced this one, and its own result is on screen:
    /// nothing may be replaced.
    Superseded,
    /// The read failed: the sentence for the toast.
    Failed(String),
    /// The file to open.
    Open(PickedNative),
}

/// The gate of every completion of the Open picker, Open Recent and the command line: only the
/// newest load request may go on, whatever order the reads finish in.
fn completion_of(
    editor: &EditorState,
    request: LoadRequest,
    picked: Result<PickedNative, String>,
) -> Completion {
    if !editor.owns_load_request(request) {
        return Completion::Superseded;
    }
    match picked {
        Ok(picked) => Completion::Open(picked),
        Err(message) => Completion::Failed(message),
    }
}

/// Commits whatever the Open picker (or Open Recent, or the command line) read: re-checks
/// for edits made since the unsaved-changes decision ([`ReplaceGuard`]), then hands
/// the picked design to the replace-state path for its kind. A failed read is told; a read
/// that a later choice replaced does nothing.
///
/// A design that landed is reported to [`landing::design_landed`], which shows the Design place
/// as `terms.landing` says. The open paths refresh at once (`finish_state_replace`), so the
/// view changes here, after that refresh: the design's first solve is running in the
/// background by then and claims the viewport when it lands.
fn dispatch_picked(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    terms: &OpenTerms,
    picked: Result<PickedNative, String>,
) {
    let picked = match completion_of(&state.borrow(), terms.request, picked) {
        Completion::Open(picked) => picked,
        Completion::Failed(message) => {
            show_toast(ui, &message, MessageKind::Error);
            return;
        }
        Completion::Superseded => return,
    };
    if !terms
        .guard
        .allows_replace(ui, state, terms.resume.clone())
    {
        return;
    }
    match picked {
        PickedNative::Design {
            native_path,
            loaded,
            version,
            file_digest,
            recovery,
        } => open_design_file(
            ui,
            state,
            render_ctx,
            DesignFileLoad {
                native_path,
                loaded: *loaded,
                version,
                file_digest,
                recovery,
            },
        ),
        PickedNative::AscOnly { asc_path, loaded } => {
            open_plain_asc(ui, state, render_ctx, &asc_path, *loaded);
        }
        PickedNative::Converted(converted) => {
            open_converted_design(ui, state, render_ctx, *converted);
        }
    }
    landing::design_landed(ui, state, terms.landing);
}

/// Shows the Open picker and dispatches the file the cutter picks (see [`dispatch_picked`]) to
/// [`open_design_file`], [`open_plain_asc`] or [`open_converted_design`]. The unsaved-changes
/// guard runs before this, not inside it (see [`setup_open_native_callback`]).
pub(in crate::gui::editor) fn do_open_native(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
) {
    // Captured now, after the dirty check (or the Save/Discard answer that resumed this call).
    // The picker is asynchronous and the editor stays interactive while it is open. The load
    // itself begins only with the chosen file, so a cancelled dialog stops nothing.
    // A design the cutter picks shows the Design place when it lands.
    let guard = ReplaceGuard::capture(&state.borrow());
    let state = Rc::clone(state);
    let render_ctx = Arc::clone(render_ctx);
    pick_file(ui, PickKind::OpenDesign, move |ui, picked_path| {
        let Some(path) = picked_path else {
            return;
        };
        open_chosen(
            ui,
            &state,
            &render_ctx,
            Chosen {
                path,
                guard,
                landing: Landing::ShowEditView,
            },
        );
    });
}

#[cfg(test)]
mod tests;
