//! "Build this design" on the desktop: reads a library design, has the editor crate turn it
//! into a step-by-step rebuild lesson off the UI thread, registers the lesson with the
//! guide catalogue and starts it, unless the learner has gone on in another tutorial
//! meanwhile: then it waits in the tutorial browser.
//!
//! The lesson itself is `pleochroma_editor::guide::build_this_design_guide` (pure, tested
//! there). This module is the shell around it:
//!
//! - **Reading the design.** A local library entry is read straight from the database, and a
//!   remote one with its design files as Load Selected reads it (`read_remote_entry`); the
//!   record of either goes to the loader of local designs
//!   (`loading::design_from_full_record`). Nothing is opened in the editor: the lesson holds
//!   the original in the goal of its last step, and the learner builds in a NEW design, which
//!   the New Design action (with its unsaved-changes question) makes in the lesson's first
//!   step.
//! - **Generating off the UI thread.** The generator may solve the design (a large one
//!   takes seconds), so it runs through [`run_in_background`]. The answer lands on the window
//!   thread. `BuildDesignModel.busy` is set meanwhile, so a second click
//!   cannot start a second run.
//! - **Completion.** The lesson's id is `build:<design key>`; the guide's `finished`
//!   callback records that id like any other, so the tutorial browser marks it done under
//!   "Built from the library".
//! - **The compare step.** On entering it, the original is held as the snapshot "Compare"
//!   and "Compare visually..." measure against ([`step_entered`]).

use crate::gui::messages::MessageKind;
use super::{
    launch::{self, Running},
    register_generated_guide, runtime,
};
use crate::{
    BuildDesignModel, GuideModel, MainWindow, TutorialsModel,
    bridge::library::{client::LibrarySession, mirror::MirrorHandle, source::LibrarySource},
    gui::{
        background::{Lost, run_in_background, settled},
        editor::{callbacks::hold_reference_snapshot, loading},
        library::remote::read_remote_entry,
        show_toast,
    },
};
use pleochroma::geometry::meet_solver::{SolveStrategy, SolvedTier};
use pleochroma_cut_core::Design;
use pleochroma_editor::guide::{
    BuildGuideError, Guide, build_this_design_guide, is_compare_step, original_label,
    reference_design,
};
use pleochroma_library_mirror::LibraryTransport;
use pleochroma_vault::{
    db::sqlite::Database,
    model::{
        design_key::{catalogue_design_uuid, normalize_design_uuid},
        entry::FullDiagramRecord,
    },
};
use slint::ComponentHandle;
use std::{
    fmt::Display,
    sync::{Arc, Mutex, PoisonError},
};

/// Why a design that only has an angle table cannot be turned into a lesson.
const PLACEHOLDER_REFUSAL: &str = "This library design only has an angle table, not cutting \
     instructions with depths, so a lesson cannot be built from it.";

/// What a lesson is made from.
#[derive(Debug)]
struct Target {
    /// The library design, as the editor would open it.
    design: Design,
    /// What the lesson calls the design.
    title: String,
    /// The library key the lesson's id and completion mark are made from.
    key: String,
}

/// The original a lesson holds while its compare step is open, ready to be held as the
/// editor's snapshot.
struct HeldReference {
    design: Design,
    solved: Vec<SolvedTier>,
    label: String,
}

/// Wires `BuildDesignModel.start`. `BuildDesignModel.start_selected` is answered in Slint
/// (it forwards the selected library entry's id to `start`).
pub(super) fn setup(
    ui: &MainWindow,
    db: &Arc<Mutex<Database>>,
    source: &Arc<Mutex<LibrarySource>>,
) {
    let db = Arc::clone(db);
    let source = Arc::clone(source);
    let ui_weak = ui.as_weak();
    ui.global::<BuildDesignModel>().on_start(move |entry_id| {
        if let Some(ui) = ui_weak.upgrade() {
            start(&ui, &db, &source, entry_id);
        }
    });
}

/// `BuildDesignModel.start`: reads library entry `entry_id` and starts its lesson.
fn start(
    ui: &MainWindow,
    db: &Arc<Mutex<Database>>,
    source: &Arc<Mutex<LibrarySource>>,
    entry_id: i32,
) {
    let model = ui.global::<BuildDesignModel>();
    if model.get_busy() {
        show_toast(ui, "A lesson is already being prepared.", MessageKind::Info);
        return;
    }
    if entry_id < 0 {
        show_toast(ui, "Select a library design first.", MessageKind::Info);
        return;
    }
    // What runs at the press decides later whether the lesson may open by itself.
    let asked = launch::running(ui);
    let current_source = source
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    // The full-record read (every angle row and file) and its parse run on a worker, a local
    // one on a read-only connection that does not queue behind a writer holding the shared
    // lock. `busy` stays set until the lesson is generated or fails.
    let work: Box<dyn FnOnce() -> Result<Target, String> + Send> =
        if let Some(worker) = current_source.worker().cloned() {
            Box::new(move || {
                remote_target(
                    &LibrarySession::new(worker, MirrorHandle::new()),
                    i64::from(entry_id),
                )
            })
        } else {
            let db = Arc::clone(db);
            Box::new(move || local_target(&db, entry_id))
        };
    model.set_busy(true);
    run_in_background(
        "build-lesson-read",
        ui,
        work,
        move |ui: &MainWindow, answer| land_target(ui, answer, asked),
    );
}

fn land_target(
    ui: &MainWindow,
    answer: Result<Result<Target, String>, Lost>,
    asked: Option<Running>,
) {
    match settled(answer, "The lesson could not be started") {
        Ok(target) => generate(ui, target, asked),
        Err(message) => fail(ui, &message),
    }
}

/// The design of local library entry `entry_id`, read the way Load Selected reads it. Blocking
/// (database read plus parse): call it off the UI thread.
fn local_target(db: &Arc<Mutex<Database>>, entry_id: i32) -> Result<Target, String> {
    target_of_read(Database::with_read_connection_for(
        crate::gui::db_path().as_deref(),
        db,
        |database| database.get_diagram_full(i64::from(entry_id)),
    ))
}

/// The lesson's target from what the library answered for one entry.
fn target_of_read(read: anyhow::Result<Option<FullDiagramRecord>>) -> Result<Target, String> {
    match read {
        Err(error) => Err(format!("The library could not be read: {error:#}")),
        Ok(None) => Err("This design is no longer in the library.".to_owned()),
        Ok(Some(full)) => target_of(&full, |loaded| {
            lesson_key(&loaded.metadata.id, &full.url, full.entry_id)
        }),
    }
}

/// The design of remote library entry `entry_id`. Blocking: call it off the UI thread.
fn remote_target<T: LibraryTransport>(transport: &T, entry_id: i64) -> Result<Target, String>
where
    T::Error: Display,
{
    let full = read_remote_entry(transport, entry_id, None)?;
    target_of(&full, |loaded| {
        remote_lesson_key(entry_id, loaded.asc_filename.as_deref().unwrap_or_default())
    })
}

/// The lesson's target from the record of either library, opened as the editor opens it. A
/// design rebuilt from its angle table is refused.
fn target_of(
    full: &FullDiagramRecord,
    key: impl FnOnce(&loading::LoadedDesign) -> String,
) -> Result<Target, String> {
    let loaded = loading::design_from_full_record(full)?;
    if loaded.used_placeholder {
        return Err(PLACEHOLDER_REFUSAL.to_owned());
    }
    Ok(Target {
        key: key(&loaded),
        title: full.title.clone(),
        design: loaded.design,
    })
}

/// The library key a local entry's lesson is recorded under: the design's own id when its
/// file has a valid one, else the catalogue entry's name-based UUID -- the same id the
/// editor gives the design when it opens it, so one design has one key everywhere.
fn lesson_key(stored_id: &str, url: &str, entry_id: i64) -> String {
    if let Some(id) = normalize_design_uuid(stored_id) {
        return id;
    }
    if url.trim().is_empty() {
        catalogue_design_uuid(&format!("local://entry/{entry_id}"))
    } else {
        catalogue_design_uuid(url)
    }
}

/// The key of a remote entry's lesson. A remote entry has no address of its own on this
/// side, so the key is made from the entry's number on its library and its file's name.
fn remote_lesson_key(entry_id: i64, file_name: &str) -> String {
    catalogue_design_uuid(&format!("remote://library/{entry_id}/{file_name}"))
}

/// Builds the lesson on a worker thread and finishes on the UI thread. `asked` is what ran
/// when the lesson was asked for.
fn generate(ui: &MainWindow, target: Target, asked: Option<Running>) {
    show_toast(
        ui,
        &format!(
            "Preparing the lesson for '{}'. A large design can take a few seconds.",
            target.title
        ),
        MessageKind::Info,
    );
    run_in_background(
        "build-lesson",
        ui,
        move || build(&target),
        move |ui: &MainWindow, answer| land_lesson(ui, answer, asked.as_ref()),
    );
}

/// The lesson for `target`.
fn build(target: &Target) -> Result<Guide, BuildGuideError> {
    build_this_design_guide(&target.design, None, &target.title, &target.key)
}

fn land_lesson(
    ui: &MainWindow,
    answer: Result<Result<Guide, BuildGuideError>, Lost>,
    asked: Option<&Running>,
) {
    match answer {
        Ok(outcome) => finish(ui, outcome, asked),
        Err(lost) => fail(ui, &lost.sentence("The lesson could not be built")),
    }
}

/// Clears the busy flag and says why no lesson was started.
fn fail(ui: &MainWindow, message: &str) {
    ui.global::<BuildDesignModel>().set_busy(false);
    show_toast(ui, message, MessageKind::Error);
}

/// Registers the finished lesson and starts it or says that it waits, or says why there is
/// none. `asked` is what ran when the lesson was asked for.
fn finish(ui: &MainWindow, outcome: Result<Guide, BuildGuideError>, asked: Option<&Running>) {
    ui.global::<BuildDesignModel>().set_busy(false);
    match outcome {
        Ok(guide) => add_lesson(ui, guide, asked),
        Err(error) => show_toast(ui, &error.to_string(), MessageKind::Error),
    }
}

/// Registers `guide`. It opens only when the learner is still waiting for it; else it stays
/// in the tutorial browser and a message says so.
fn add_lesson(ui: &MainWindow, guide: Guide, asked: Option<&Running>) {
    let id = guide.id.clone();
    let title = guide.title.clone();
    let section = guide.category.label();
    if let Err(reason) = register_generated_guide(guide) {
        show_toast(
            ui,
            &format!("The lesson could not be added: {reason}"),
            MessageKind::Error,
        );
        return;
    }
    let now = launch::running(ui);
    if launch::may_open_by_itself(asked, now.as_ref(), runtime::launch_pending()) {
        launch::start_guide(ui, &id);
        return;
    }
    show_toast(ui, &waiting_text(&title, section), MessageKind::Info);
    let browser = ui.global::<TutorialsModel>();
    if browser.get_browser_open() {
        browser.invoke_refresh();
    }
}

/// The message for a finished lesson that does not open by itself.
fn waiting_text(title: &str, section: &str) -> String {
    format!("The lesson '{title}' is ready. Start it from Help > Tutorials..., under {section}.")
}

/// The original `guide` holds while its step `index` is open, ready to be held as the
/// snapshot, or `None` when that step is not a "Build this design" lesson's compare step.
/// Every tier of the original is pinned to the depth the lesson states, so the compare
/// table reads the depths the learner is asked to reach.
fn reference_to_hold(guide: &Guide, index: usize) -> Option<HeldReference> {
    if !is_compare_step(guide, index) {
        return None;
    }
    let original = reference_design(guide)?;
    Some(HeldReference {
        design: original.design.clone(),
        solved: original
            .masts
            .iter()
            .map(|&mast| SolvedTier {
                mast,
                strategy: SolveStrategy::ScaleReference,
                detail: "stated by the lesson".to_owned(),
            })
            .collect(),
        label: original_label(guide),
    })
}

/// Called when a guide step has been entered. Entering the compare step of a "Build this
/// design" lesson holds the original design as the snapshot, so Compare (on the command bar)
/// and Compare visually... line it up against the learner's stone. This replaces a snapshot
/// the learner took earlier in the session.
pub(super) fn step_entered(ui: &MainWindow) {
    let model = ui.global::<GuideModel>();
    let Ok(index) = usize::try_from(model.get_step_index()) else {
        return;
    };
    let Some(guide) = runtime::guide(model.get_guide_id().as_str()) else {
        return;
    };
    if let Some(held) = reference_to_hold(&guide, index) {
        hold_reference_snapshot(ui, held.design, held.solved, &held.label);
    }
}

#[cfg(test)]
mod tests;
