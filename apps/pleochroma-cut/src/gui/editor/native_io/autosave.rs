//! The autosave timer, which writes a recovery snapshot while the design is dirty.
//!
//! The snapshot is written whether or not the design currently solves.
//! [`find_leftover_autosave`] is the startup recovery check.

use crate::gui::messages::MessageKind;
use super::{
    catalogue::{DesignRow, design_row},
    design_meta::{prepare_design_extras, read_design_row},
    design_paths::{epoch_id_of_snapshot, is_autosave_file_name},
    recovery::{DocumentEpoch, RecoveryFile},
    recovery_cleanup,
    save_helpers::{custom_material_snapshot_for_save, design_file_text_remembering},
};
use crate::{
    MainWindow,
    gui::{
        background::{self, Lost},
        editor::state::{DesignFileExtras, EditorState},
        show_toast,
        thread_start::start_thread,
        vault_desk,
    },
    live_marker::LiveMarker,
    settings::SettingsPersister,
};
use pleochroma::geometry::stone_metrics::ExternalProportions;
use pleochroma_cut_core::{Design, native::DesignExtras};
use pleochroma_vault::db::sqlite::{Database, MaterialsRevision};
use slint::ComponentHandle;
use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{Arc, Mutex},
    time::Duration,
};
use tracing::warn;

/// Interval of the autosave timer. Two minutes bounds what a crash can lose while staying
/// cheap enough not to hitch a slow disk. A tick writes only when [`EditorState::is_dirty`],
/// and writes into the application's recovery directory.
const AUTOSAVE_INTERVAL: Duration = Duration::from_secs(120);

/// How soon a tick that found an unfinished edit looks again.
const AUTOSAVE_RETRY: Duration = Duration::from_secs(5);

/// The ordinary tick, and the single retry after a postponed one.
struct AutosaveTimers {
    tick: slint::Timer,
    retry: slint::Timer,
}

crate::gui::window_local::window_local! {
    /// Keeps the autosave timers alive: a `Timer` stops when its value is dropped.
    static AUTOSAVE_TIMERS: Option<AutosaveTimers>, holds: Option::is_some;

    /// The snapshot error shown as a toast, until its message changes or a save succeeds.
    static LAST_SNAPSHOT_ERROR: Option<String>, holds: |_| false;

    /// Set while a question for the materials revision is on its way.
    static REVISION_ASKED: bool, holds: |_| false;
}

/// Marks a question for the materials revision as on its way; `false` when one is already.
fn begin_revision_question() -> bool {
    REVISION_ASKED.with_mut(|asked| !std::mem::replace(asked, true))
}

fn end_revision_question() {
    REVISION_ASKED.set(false);
}

/// Whether `message` is news: `true` once for each distinct `message`, recorded in `last`.
/// The same error on the next tick is not announced again.
fn announce_once(last: &mut Option<String>, message: &str) -> bool {
    if last.as_deref() == Some(message) {
        return false;
    }
    *last = Some(message.to_string());
    true
}

/// Forgets the announced snapshot error, so the same one shows again if it comes back.
fn clear_announced(last: &mut Option<String>) {
    *last = None;
}

pub(super) fn clear_last_snapshot_error() {
    LAST_SNAPSHOT_ERROR.with_mut(clear_announced);
}

/// Starts the autosave timer. Called from `setup_save_native_callback`, like the other
/// `setup_*` entry points here.
///
/// # Recovery
///
/// The autosave lands in the settings directory under a name containing its design ID,
/// installed epoch and revision. Startup can recover it, and File > Open can read it.
///
/// The autosave is a complete design file (see [`design_file_text_remembering`]) with every tier in
/// full, so restoring it needs nothing else on disk.
pub(super) fn setup_autosave_timer(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    db: &Arc<Mutex<Database>>,
) {
    let timers = AutosaveTimers {
        tick: slint::Timer::default(),
        retry: slint::Timer::default(),
    };
    timers.tick.start(
        slint::TimerMode::Repeated,
        AUTOSAVE_INTERVAL,
        autosave_tick(ui.as_weak(), Rc::clone(state), Arc::clone(db)),
    );
    AUTOSAVE_TIMERS.set(Some(timers));
}

/// What both timers run.
fn autosave_tick(
    ui: slint::Weak<MainWindow>,
    state: Rc<RefCell<EditorState>>,
    db: Arc<Mutex<Database>>,
) -> impl Fn() + 'static {
    move || {
        let Some(ui) = ui.upgrade() else {
            return;
        };
        crate::gui::editor::stall_guard::stall_guard("autosave_tick", || {
            run_autosave_tick(&ui, &state, &db);
        });
    }
}

/// One autosave timer tick: writes a recovery snapshot iff [`EditorState::is_dirty`].
///
/// The snapshot is a self-contained design file ([`design_file_text_remembering`]) holding each tier's
/// `angle_deg` and `indices`. It needs no cached solve, so every dirty tick produces a
/// recoverable file. It carries the custom-material snapshot and the history like a real
/// Save, so a recovered design keeps its material.
///
/// The tick does not wait for a solve: it reads the design and leaves the rest to a worker. An
/// edit that is still being applied postpones it by [`AUTOSAVE_RETRY`]. The tick only asks for
/// the library's materials revision; [`write_snapshot`] takes the snapshot when the answer is
/// there. The encoding and the write ([`spawn_autosave_write`]) run on a worker. A design
/// without unsaved changes has its snapshot removed.
fn run_autosave_tick(ui: &MainWindow, state: &Rc<RefCell<EditorState>>, db: &Arc<Mutex<Database>>) {
    if !goes_on(ui, state, db) || !begin_revision_question() {
        return;
    }
    let state = Rc::clone(state);
    let db = Arc::clone(db);
    // A `write` job although it writes nothing: the revision has a meaning on the shared
    // handle only. On a connection of its own it never moves, so a material stored in place
    // would never lead to a new snapshot.
    vault_desk::write(
        ui,
        |vault| vault.write(|db| db.materials_revision().ok()),
        move |ui: &MainWindow, answer| {
            end_revision_question();
            write_snapshot(ui, &state, &db, answer.ok().flatten());
        },
    );
}

/// What a tick does with the design.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TickStep {
    /// No design is open.
    Nothing,
    /// Queued edits are not applied yet.
    Later,
    /// The design has no unsaved changes: its snapshot goes.
    Clean,
    /// A snapshot is due.
    Write,
}

/// What a tick does with the design. `drained`: the queued edits are applied.
const fn tick_step(drained: bool, st: &EditorState) -> TickStep {
    if !st.has_design {
        TickStep::Nothing
    } else if !drained {
        TickStep::Later
    } else if st.is_dirty() {
        TickStep::Write
    } else {
        TickStep::Clean
    }
}

/// [`tick_step`] for the window as it is now.
fn due_now(ui: &MainWindow, state: &RefCell<EditorState>) -> TickStep {
    // A timer applies no typed text: the cutter may be in the middle of it.
    let drained = crate::gui::editor::drain_queued_edits(ui);
    tick_step(drained, &state.borrow())
}

/// When the next look comes before the ordinary tick.
const fn look_again_after(step: TickStep) -> Option<Duration> {
    match step {
        TickStep::Later => Some(AUTOSAVE_RETRY),
        TickStep::Nothing | TickStep::Clean | TickStep::Write => None,
    }
}

/// `Some(wait)` starts the single retry, `None` stops it.
fn arm_retry(timers: &AutosaveTimers, again: Option<Duration>, tick: impl FnMut() + 'static) {
    match again {
        Some(wait) => timers
            .retry
            .start(slint::TimerMode::SingleShot, wait, tick),
        None => timers.retry.stop(),
    }
}

/// The common look of both halves of a tick: arms or stops the retry and lets the snapshot of
/// a clean design go. `true` when a snapshot is to be written.
fn goes_on(ui: &MainWindow, state: &Rc<RefCell<EditorState>>, db: &Arc<Mutex<Database>>) -> bool {
    let step = due_now(ui, state);
    AUTOSAVE_TIMERS.with(|timers| {
        if let Some(timers) = timers {
            let tick = autosave_tick(ui.as_weak(), Rc::clone(state), Arc::clone(db));
            arm_retry(timers, look_again_after(step), tick);
        }
    });
    if step == TickStep::Clean {
        let (epoch, revision) = {
            let st = state.borrow();
            (Arc::clone(st.document_epoch()), st.content_revision())
        };
        recovery_cleanup::document_is_clean(&epoch, revision);
    }
    step == TickStep::Write
}

/// Whether a look for a vanished snapshot is followed by a tick at once: the file was gone and
/// its document is still the open one.
const fn snapshot_again(answer: &Result<bool, Lost>, live: bool) -> bool {
    matches!(answer, Ok(true)) && live
}

/// Asks a worker whether the snapshot that counts as written is still on disk, and writes it
/// again at once when it is not. A lost look is repeated by the next tick.
fn look_for_vanished(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    db: &Arc<Mutex<Database>>,
    epoch: Arc<DocumentEpoch>,
) {
    let asked = Arc::clone(&epoch);
    let state = Rc::clone(state);
    let db = Arc::clone(db);
    background::run_in_background(
        "recovery-check",
        ui,
        move || asked.forget_vanished(),
        move |ui: &MainWindow, answer| {
            if snapshot_again(&answer, super::is_live_document_epoch(&epoch)) {
                run_autosave_tick(ui, &state, &db);
            }
        },
    );
}

/// The second half of a tick. The design may have been saved or closed while the question was
/// out, so it looks again. `materials` is `None` when the revision could not be read.
fn write_snapshot(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    db: &Arc<Mutex<Database>>,
    materials: Option<MaterialsRevision>,
) {
    if !goes_on(ui, state, db) {
        return;
    }
    let epoch = Arc::clone(state.borrow().document_epoch());
    let job = {
        let st = state.borrow();
        epoch
            .snapshot(
                &autosave_dir(),
                st.design_uuid(),
                st.asc_filename.as_deref(),
                st.content_revision(),
                materials,
            )
            .map(|snapshot| AutosaveJob {
                design: st.design.clone(),
                printed_proportions: st.session.printed_proportions(),
                history_entries: st.history().description_log().to_vec(),
                file_extras: st.file_extras_for_write(),
                row: design_row(&st),
                db: Arc::clone(db),
                snapshot,
            })
    };
    // This revision counts as written already: is its file still there?
    let Some(job) = job else {
        look_for_vanished(ui, state, db, epoch);
        return;
    };
    let ui_weak = ui.as_weak();
    let start = |work: Box<dyn FnOnce() + Send>| start_thread("autosave-write", work);
    let spawned = spawn_autosave_write(job, start, move |result, path| {
        let _ = ui_weak.upgrade_in_event_loop(move |ui| {
            if !super::is_live_document_epoch(&epoch) {
                return;
            }
            match result {
                Ok(()) => clear_last_snapshot_error(),
                Err(error) if LAST_SNAPSHOT_ERROR.with_mut(|last| announce_once(last, &error)) => {
                    show_toast(
                        &ui,
                        &format!("Autosave to {} failed: {error}", path.display()),
                        MessageKind::Error,
                    );
                }
                Err(_) => {}
            }
        });
    });
    // The refused job was dropped, so the next tick takes this revision again.
    if let Err(error) = spawned {
        let message = error.to_string();
        if LAST_SNAPSHOT_ERROR.with_mut(|last| announce_once(last, &message)) {
            show_toast(ui, &format!("Autosave could not start: {message}"), MessageKind::Error);
        }
    }
}

/// Everything the autosave worker needs, owned so it can leave the UI thread.
struct AutosaveJob {
    design: Design,
    printed_proportions: Option<ExternalProportions>,
    history_entries: Vec<String>,
    file_extras: DesignFileExtras,
    row: DesignRow,
    db: Arc<Mutex<Database>>,
    snapshot: super::recovery::RecoveryWrite,
}

/// Hands the encoding (which reads the vault, and so can wait for its lock) and the write of one
/// autosave to a worker thread and returns at once; `done` runs on the worker with the outcome
/// and the path of the snapshot. `start` starts that thread; a refusal drops the job unrun.
fn spawn_autosave_write(
    job: AutosaveJob,
    start: impl FnOnce(Box<dyn FnOnce() + Send>) -> std::io::Result<std::thread::JoinHandle<()>>,
    done: impl FnOnce(Result<(), String>, PathBuf) + Send + 'static,
) -> std::io::Result<std::thread::JoinHandle<()>> {
    start(Box::new(move || {
        let AutosaveJob {
            design,
            printed_proportions,
            history_entries,
            file_extras,
            row,
            db,
            snapshot,
        } = job;
        let result = encode_autosave_design(
            design,
            printed_proportions.as_ref(),
            &history_entries,
            &file_extras,
            &row,
            &db,
        )
        .and_then(|text| snapshot.publish(snapshot.stage(&text)?));
        let path = snapshot.path().to_path_buf();
        drop(snapshot);
        done(result, path);
    }))
}

pub(super) fn encode_autosave_design(
    mut design: Design,
    printed_proportions: Option<&ExternalProportions>,
    history_entries: &[String],
    file_extras: &DesignFileExtras,
    row: &DesignRow,
    db: &Arc<Mutex<Database>>,
) -> Result<String, String> {
    let custom_material = custom_material_snapshot_for_save(&design, file_extras, db)?;
    // The library lock ends with this look: assembling copies the attachments.
    let look = read_design_row(
        &db.lock().unwrap_or_else(std::sync::PoisonError::into_inner),
        row,
    )?;
    let prepared = prepare_design_extras(look, file_extras)?;
    let extras = DesignExtras {
        custom_material: custom_material.as_ref(),
        history_entries,
        metadata: Some(&prepared.metadata),
        attachments: &prepared.attachments,
    };
    file_extras.restore_native_material_name(&mut design);
    design_file_text_remembering(
        &design,
        printed_proportions,
        &extras,
        false,
        &file_extras.compat_color,
    )
}

/// The settings directory autosaves live in, falling back to the OS temp directory on
/// the rare platform where even that can't be resolved -- either way, never a
/// location the cutter chose or the design's own files live at.
pub(super) fn autosave_dir() -> PathBuf {
    crate::settings::store::default_settings_path()
        .parent()
        .map_or_else(std::env::temp_dir, std::path::Path::to_path_buf)
}

/// The startup check for a leftover autosave, called by the editor's startup sequence
/// before [`EditorState::fresh`] replaces the previous session's state.
///
/// Returns the newest recovery file whose instance does not run any more: the work of a
/// session that ended without an answer about its unsaved changes. Discovery leaves all
/// recovery files in place. Delete in the prompt removes only the offered file
/// (`RecoveryFile::remove_abandoned`).
#[must_use]
pub(in crate::gui::editor) fn find_leftover_autosave() -> Option<RecoveryFile> {
    newest_abandoned(&autosave_dir())
}

/// The newest recovery file in `folder` that no running instance owns. A file whose owner
/// cannot be judged is not offered.
fn newest_abandoned(folder: &Path) -> Option<RecoveryFile> {
    find_all_leftover_autosaves(folder)
        .into_iter()
        .filter(|path| {
            epoch_id_of_snapshot(path).is_none_or(|id| !LiveMarker::is_held(folder, id))
        })
        .filter_map(|path| RecoveryFile::observe(path).ok())
        .max_by_key(|file| {
            std::fs::metadata(file.path())
                .and_then(|m| m.modified())
                .ok()
        })
}

/// Every autosave file in `directory`, before those of running instances are left out and the
/// newest is picked. Both versioned and legacy leftovers survive across process restarts.
fn find_all_leftover_autosaves(directory: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(directory)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(is_autosave_file_name)
        })
        .collect()
}

/// Records a design file whose native path can be represented by the recent-files list, then refreshes
/// File > Open Recent. Called after every successful Save and Open (through
/// `open_design_file`), never for `open_plain_asc`'s bare `.asc` path.
///
/// The entry goes through the application's [`SettingsPersister`], not the settings file:
/// every close path flushes the persister's snapshot over the file, so a direct write
/// would be erased on exit. With no persister installed nothing is recorded.
pub(super) fn record_recent_native_file(ui: &MainWindow, native_path: &Path) {
    let Some(native_path_display) = native_path.to_str() else {
        tracing::info!("The design's native path cannot be stored in Open Recent.");
        return;
    };
    let Some(persister) = SettingsPersister::installed_for_this_thread() else {
        warn!(
            "No settings persister is installed; not recording {native_path_display} as a recent file"
        );
        return;
    };
    persister.update(|file| {
        file.settings
            .record_recent_native_file(native_path_display.to_string());
    });
    show_recent_native_files(ui, &persister);
}

/// The startup offer's Discard: removes `native_path_display` from the recent design files
/// ([`crate::settings::model::AppSettings::forget_recent_native_file`]), through the same
/// [`SettingsPersister`] as [`record_recent_native_file`], and refreshes File > Open Recent. The
/// file itself is not touched.
pub(in crate::gui::editor) fn forget_recent_native_file(
    ui: &MainWindow,
    native_path_display: &str,
) {
    let Some(persister) = SettingsPersister::installed_for_this_thread() else {
        warn!(
            "No settings persister is installed; not removing {native_path_display} from the recent files"
        );
        return;
    };
    persister.update(|file| {
        file.settings.forget_recent_native_file(native_path_display);
    });
    show_recent_native_files(ui, &persister);
}

/// Puts the persister's recent design files on screen (File > Open Recent and the start card).
fn show_recent_native_files(ui: &MainWindow, persister: &SettingsPersister) {
    crate::gui::recent_designs::push(ui, &persister.snapshot().settings.recent_native_files);
}

#[cfg(test)]
mod ending_tests;
#[cfg(test)]
mod owner_tests;
#[cfg(test)]
mod recovery_tests;

#[cfg(test)]
mod tests {
    use super::{
        AUTOSAVE_INTERVAL, AUTOSAVE_RETRY, AutosaveTimers, TickStep, arm_retry,
        begin_revision_question, end_revision_question, look_again_after, snapshot_again,
        tick_step,
    };
    use crate::gui::{background::Lost, editor::state::EditorState};
    use pleochroma_cut_ui_units::{on_ui_thread, pump};
    use std::{cell::Cell, rc::Rc, time::Duration};

    #[test]
    fn a_tick_cleans_up_writes_or_does_nothing() {
        let mut state = EditorState::fresh();
        state.has_design = false;
        assert_eq!(tick_step(true, &state), TickStep::Nothing);
        assert_eq!(tick_step(false, &state), TickStep::Nothing);
        state.has_design = true;
        assert_eq!(tick_step(true, &state), TickStep::Clean);
        assert_eq!(tick_step(false, &state), TickStep::Later);
        state.mark_metadata_edited();
        assert_eq!(tick_step(true, &state), TickStep::Write);
        assert_eq!(tick_step(false, &state), TickStep::Later);
        state.has_design = false;
        assert_eq!(tick_step(true, &state), TickStep::Nothing, "the design was closed");
    }

    #[test]
    fn one_question_for_the_materials_revision_is_out_at_a_time() {
        assert!(begin_revision_question());
        assert!(!begin_revision_question(), "one is on its way");
        end_revision_question();
        assert!(begin_revision_question());
        end_revision_question();
    }

    #[test]
    fn only_a_vanished_snapshot_of_the_open_design_is_taken_again() {
        assert!(snapshot_again(&Ok(true), true));
        assert!(!snapshot_again(&Ok(true), false));
        assert!(!snapshot_again(&Ok(false), true));
        assert!(!snapshot_again(&Err(Lost::Closed), true));
        assert!(!snapshot_again(&Err(Lost::NotStarted("x".into())), true));
    }

    #[test]
    fn an_unfinished_edit_postpones_the_autosave_by_seconds() {
        for step in [TickStep::Nothing, TickStep::Clean, TickStep::Write] {
            assert_eq!(look_again_after(step), None, "{step:?}");
        }
        assert_eq!(
            look_again_after(TickStep::Later),
            Some(Duration::from_secs(5))
        );
        assert!(AUTOSAVE_RETRY * 10 < AUTOSAVE_INTERVAL);
    }

    #[test]
    fn the_retry_timer_runs_once_and_stops_with_a_tick_that_got_through() {
        on_ui_thread(|| {
            let timers = AutosaveTimers {
                tick: slint::Timer::default(),
                retry: slint::Timer::default(),
            };
            let runs = Rc::new(Cell::new(0_u32));
            let tick = || {
                let runs = Rc::clone(&runs);
                move || runs.set(runs.get() + 1)
            };
            let wait = Some(Duration::from_secs(5));
            arm_retry(&timers, wait, tick());
            pump(4_999);
            assert_eq!(runs.get(), 0);
            pump(1);
            assert_eq!(runs.get(), 1);
            pump(10_000);
            assert_eq!(runs.get(), 1);
            arm_retry(&timers, wait, tick());
            arm_retry(&timers, None, tick());
            pump(10_000);
            assert_eq!(runs.get(), 1);
            assert!(!timers.tick.running());
        });
    }
}

#[cfg(test)]
mod snapshot_error_toast_tests {
    use super::{announce_once, clear_announced};

    /// A snapshot error shows once per distinct message, not on every dirty tick; a changed
    /// color (another message) shows again, and so does the same error after a successful
    /// tick or save cleared it.
    #[test]
    fn a_snapshot_error_is_announced_once_per_distinct_message() {
        let mut last = None;
        assert!(
            announce_once(&mut last, "color A cannot be saved"),
            "the first tick"
        );
        assert!(
            !announce_once(&mut last, "color A cannot be saved"),
            "the next tick"
        );
        assert!(
            !announce_once(&mut last, "color A cannot be saved"),
            "and the one after"
        );
        assert!(
            announce_once(&mut last, "color B cannot be saved"),
            "a changed color"
        );
        clear_announced(&mut last);
        assert!(
            announce_once(&mut last, "color B cannot be saved"),
            "after a success the same error is news again"
        );
    }
}
