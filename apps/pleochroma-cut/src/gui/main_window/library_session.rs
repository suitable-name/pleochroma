//! Defers every library callback until durable storage opens or temporary use is approved.
//!
//! The first opening runs on a worker too. The start waits for it for a moment, so that a quick
//! library is there in the first frame.

use crate::{
    LibrarySessionModel, MainWindow,
    publish::{
        StagedFile, check_folder, folder_synced, move_new, stage_beside, stage_folder_in,
    },
};
use pleochroma_vault::db::sqlite::{Database, LibraryTooNew, register_sql_functions};
use rusqlite::{Connection, OpenFlags};
use slint::{CloseRequestResponse, ComponentHandle as _};
use std::{
    cell::{Cell, RefCell},
    fs, io,
    path::{Path, PathBuf},
    rc::Rc,
    sync::mpsc,
    time::Duration,
};

use crate::gui::{
    background::{Lost, Reply, guarded, run_in_background},
    pickers::{self, PickerFilter, PickerKind, PickerRequest},
    radv_workaround,
    thread_start::start_thread,
};
use crate::settings::store::LIBRARY_PATH_ENV;

/// How much the probe writes beside the library to see that it has room to grow.
const PROBE_BYTES: usize = 1 << 20;

/// How long the start waits for the first opening before it shows the window.
const START_WAIT: Duration = Duration::from_millis(500);

type InstallLibrary = Box<dyn FnOnce(&MainWindow, Database)>;

struct Waiting {
    original: PathBuf,
    install: RefCell<Option<InstallLibrary>>,
    /// The answer of the first opening, until somebody has read it.
    opening: RefCell<Option<mpsc::Receiver<anyhow::Result<Database>>>>,
    /// Whether the actions of a blocked start are wired.
    wired: Cell<bool>,
    /// Whether the window was closed while the library was not open.
    closed: Cell<bool>,
}

impl Waiting {
    fn new(original: PathBuf, install: impl FnOnce(&MainWindow, Database) + 'static) -> Rc<Self> {
        Rc::new(Self {
            original,
            install: RefCell::new(Some(Box::new(install))),
            opening: RefCell::new(None),
            wired: Cell::new(false),
            closed: Cell::new(false),
        })
    }

    fn install(&self, ui: &MainWindow, db: Database) {
        let install = self.install.borrow_mut().take();
        if let Some(install) = install {
            install(ui, db);
            ui.global::<LibrarySessionModel>().set_blocked(false);
        }
    }

    fn is_pending(&self) -> bool {
        self.install.borrow().is_some()
    }
}

pub(super) fn start(ui: &MainWindow, install: impl FnOnce(&MainWindow, Database) + 'static) {
    let waiting = Waiting::new(crate::settings::store::default_library_path(), install);
    let (sender, receiver) = mpsc::channel();
    *waiting.opening.borrow_mut() = Some(receiver);
    let look = Rc::clone(&waiting);
    let reply = Reply::expect(ui, move |ui, _| late_look(ui, &look));
    let path = waiting.original.clone();
    let started = start_thread("library-open", move || {
        #[cfg(feature = "ui-harness")]
        crate::harness_support::LIBRARY_OPENINGS.wait();
        // A panic sends nothing, so the window finds the channel closed.
        if let Ok(answer) = guarded("Opening the library", || open_original(&path)) {
            // Nobody takes it once the window is closed: the library is closed here then.
            let _ = sender.send(answer);
        }
        drop(sender);
        reply.send(());
    });
    match started {
        Ok(_) => first_look(ui, &waiting, start_wait()),
        Err(error) => land_start(ui, &waiting, Err(Lost::NotStarted(error.to_string()))),
    }
}

#[cfg(not(feature = "ui-harness"))]
const fn start_wait() -> Duration {
    START_WAIT
}

/// A harness that holds no opening waits for its library, however slow the machine is.
#[cfg(feature = "ui-harness")]
fn start_wait() -> Duration {
    if crate::harness_support::LIBRARY_OPENINGS.is_closed() {
        START_WAIT
    } else {
        Duration::from_secs(60)
    }
}

/// Waits `wait` for the first opening; without an answer the window comes up with the banner.
fn first_look(ui: &MainWindow, waiting: &Rc<Waiting>, wait: Duration) {
    // The borrow ends here: `land_start` writes the same cell.
    let answer = waiting
        .opening
        .borrow()
        .as_ref()
        .map(|receiver| receiver.recv_timeout(wait));
    match answer {
        Some(Ok(answer)) => land_start(ui, waiting, Ok(answer)),
        Some(Err(mpsc::RecvTimeoutError::Disconnected)) => {
            land_start(ui, waiting, Err(Lost::Panicked));
        }
        Some(Err(mpsc::RecvTimeoutError::Timeout)) => show_opening(ui, waiting),
        None => {}
    }
}

/// The worker said that it is done; nothing to do when the first look had the answer.
fn late_look(ui: &MainWindow, waiting: &Rc<Waiting>) {
    let receiver = waiting.opening.borrow_mut().take();
    let Some(receiver) = receiver else {
        #[cfg(feature = "ui-harness")]
        if waiting.closed.get() {
            crate::harness_support::note_ignored_library_opening();
        }
        return;
    };
    let answer = receiver.try_recv().map_err(|_| Lost::Panicked);
    land_start(ui, waiting, answer);
}

/// The answer of the first opening.
fn land_start(
    ui: &MainWindow,
    waiting: &Rc<Waiting>,
    answer: Result<anyhow::Result<Database>, Lost>,
) {
    *waiting.opening.borrow_mut() = None;
    if !waiting.is_pending() {
        // The cutter works in the temporary library.
        return land_late(ui, &waiting.original, answer);
    }
    let model = ui.global::<LibrarySessionModel>();
    model.set_checking(false);
    match answer {
        Ok(Ok(db)) => {
            waiting.install(ui, db);
            model.set_visible(false);
        }
        Ok(Err(error)) => {
            show_blocked(ui, waiting, &failure_message(&waiting.original, &error));
        }
        Err(lost) => {
            let message = lost.sentence("The design library could not be opened");
            show_blocked(ui, waiting, &message);
        }
    }
}

/// The banner of a first opening that takes longer than the start waits.
fn show_opening(ui: &MainWindow, waiting: &Rc<Waiting>) {
    let message = format!(
        "Opening the design library at {}...",
        waiting.original.display()
    );
    ui.global::<LibrarySessionModel>().set_checking(true);
    show_blocked(ui, waiting, &message);
}

fn show_blocked(ui: &MainWindow, waiting: &Rc<Waiting>, message: &str) {
    let model = ui.global::<LibrarySessionModel>();
    model.set_message(message.into());
    model.set_blocked(true);
    model.set_visible(true);
    wire_waiting(ui, waiting);
}

/// Wires the close request and the banner's buttons of a blocked start, once.
fn wire_waiting(ui: &MainWindow, waiting: &Rc<Waiting>) {
    if waiting.wired.replace(true) {
        return;
    }
    let close = Rc::clone(waiting);
    ui.window()
        .on_close_requested(move || close_blocked_start(&close));
    setup_waiting_actions(ui, Rc::clone(waiting));
}

/// The main window is closed while its library is not open. The help window, the only other
/// window that can be there, goes with it, and no answer is taken any more.
fn close_blocked_start(waiting: &Waiting) -> CloseRequestResponse {
    radv_workaround::note_close_request();
    *waiting.opening.borrow_mut() = None;
    waiting.closed.set(true);
    crate::gui::help::close_help_window();
    CloseRequestResponse::HideWindow
}

fn setup_waiting_actions(ui: &MainWindow, waiting: Rc<Waiting>) {
    let model = ui.global::<LibrarySessionModel>();
    let weak = ui.as_weak();
    let retry = Rc::clone(&waiting);
    model.on_retry(move || {
        let Some(ui) = weak.upgrade().filter(|_| retry.is_pending()) else {
            return;
        };
        if !begin_check(&ui.global::<LibrarySessionModel>()) {
            return;
        }
        let path = retry.original.clone();
        let waiting = Rc::clone(&retry);
        run_in_background(
            "library-session-retry",
            &ui,
            move || open_original(&path),
            move |ui, answer| land_retry(ui, &waiting, answer),
        );
    });

    let weak = ui.as_weak();
    model.on_acknowledge(move || {
        let Some(ui) = weak.upgrade().filter(|_| waiting.is_pending()) else {
            return;
        };
        let model = ui.global::<LibrarySessionModel>();
        if model.get_preparing() {
            return;
        }
        model.set_preparing(true);
        report(&model, true, "");
        let waiting = Rc::clone(&waiting);
        run_in_background(
            "library-session-temporary",
            &ui,
            TemporaryVault::open,
            move |ui, answer| land_temporary(ui, &waiting, answer),
        );
    });
}

/// Writes the result line of the banner: its text and whether it reports a success.
fn report(model: &LibrarySessionModel<'_>, ok: bool, text: &str) {
    model.set_result_ok(ok);
    model.set_result(text.into());
}

/// Starts a try of the original library unless one is running or an export is.
fn begin_check(model: &LibrarySessionModel<'_>) -> bool {
    if model.get_checking() || model.get_busy() {
        return false;
    }
    model.set_checking(true);
    model.set_original_result("".into());
    model.set_restart_available(false);
    true
}

/// The answer of a try that was asked while the start was blocked.
fn land_retry(ui: &MainWindow, waiting: &Waiting, answer: Result<anyhow::Result<Database>, Lost>) {
    // The event loop still runs what was queued before the window closed.
    if waiting.closed.get() {
        return;
    }
    if !waiting.is_pending() {
        // The temporary library was chosen meanwhile; the button waits for the last word.
        return land_late(ui, &waiting.original, answer);
    }
    let model = ui.global::<LibrarySessionModel>();
    model.set_checking(false);
    match answer {
        Ok(Ok(db)) => {
            waiting.install(ui, db);
            model.set_visible(false);
        }
        Ok(Err(error)) => {
            model.set_message(failure_message(&waiting.original, &error).into());
            model
                .set_original_result("Tried again. The library still cannot be opened.".into());
        }
        Err(lost) => {
            model.set_original_result(lost.sentence("The library could not be tried").into());
        }
    }
}

/// An answer about the original library that found the temporary one open: the open session
/// stays as it is and the banner says whether the original can be used after a restart.
fn land_late(ui: &MainWindow, original: &Path, answer: Result<anyhow::Result<Database>, Lost>) {
    match answer {
        Ok(Ok(db)) => start_probe(ui, original, Some(db)),
        Ok(Err(error)) => land_probe(ui, original, Ok(Err(error))),
        Err(lost) => land_probe(ui, original, Err(lost)),
    }
}

/// Tries the original library on a worker, after closing `opened`.
fn start_probe(ui: &MainWindow, original: &Path, opened: Option<Database>) {
    let path = original.to_path_buf();
    let shown = original.to_path_buf();
    run_in_background(
        "library-session-probe",
        ui,
        move || prove(&path, opened),
        move |ui, answer| land_probe(ui, &shown, answer),
    );
}

/// Closing a library writes to its drive, so the worker does it.
fn prove(original: &Path, opened: Option<Database>) -> anyhow::Result<()> {
    drop(opened);
    probe_original(original)
}

fn land_probe(ui: &MainWindow, original: &Path, answer: Result<anyhow::Result<()>, Lost>) {
    let model = ui.global::<LibrarySessionModel>();
    model.set_checking(false);
    let (available, text) = match answer {
        Ok(Ok(())) => (
            true,
            "The original library can be opened for writing again. Export your temporary work, \
             then restart to use it."
                .to_owned(),
        ),
        Ok(Err(error)) => (false, failure_message(original, &error)),
        Err(lost) => (
            false,
            lost.sentence("The original library could not be tried"),
        ),
    };
    model.set_restart_available(available);
    model.set_original_result(text.into());
}

fn land_temporary(
    ui: &MainWindow,
    waiting: &Rc<Waiting>,
    answer: Result<anyhow::Result<(Database, TemporaryVault)>, Lost>,
) {
    if waiting.closed.get() {
        return;
    }
    let model = ui.global::<LibrarySessionModel>();
    model.set_preparing(false);
    match answer {
        // The original came first and is installed; no work was begun in this one.
        Ok(Ok(unused)) if !waiting.is_pending() => discard(unused),
        Ok(Ok((db, vault))) => {
            model.set_temporary(true);
            model.set_message("Temporary library. Export a copy to keep your library work.".into());
            report(&model, true, "");
            setup_export(ui, Rc::new(vault));
            setup_restart(ui, waiting.original.clone());
            waiting.install(ui, db);
        }
        Ok(Err(error)) => {
            let text = format!("Could not open a temporary library. {error}");
            report(&model, false, &text);
        }
        Err(lost) => {
            let text = lost.sentence("The temporary library could not be opened");
            report(&model, false, &text);
        }
    }
}

/// Closes a temporary library nobody will use and removes its folder.
fn discard(unused: (Database, TemporaryVault)) {
    // A refused thread drops the pair here, the database before its folder.
    if let Err(error) = start_thread("library-session-discard", move || drop(unused)) {
        tracing::warn!("The unused temporary library was removed on the window thread: {error}");
    }
}

fn failure_message(path: &Path, error: &anyhow::Error) -> String {
    error.downcast_ref::<LibraryTooNew>().map_or_else(
        || {
            format!(
                "Could not open the design library at {}. {error}",
                path.display()
            )
        },
        |newer| format!("{newer} ({})", path.display()),
    )
}

pub(super) fn open_original(path: &Path) -> anyhow::Result<Database> {
    if path.as_os_str() == ":memory:" {
        return Database::new(Some(":memory:"));
    }
    let absolute = std::path::absolute(path)?;
    let filename = sqlite_path(&absolute, &original_path_advice())?;
    if let Some(parent) = absolute.parent() {
        fs::create_dir_all(parent)?;
    }
    Database::new(Some(filename))
}

/// `path` as the text `SQLite` takes; `advice` says what the cutter can do where it is none.
fn sqlite_path<'a>(path: &'a Path, advice: &str) -> anyhow::Result<&'a str> {
    path.to_str().ok_or_else(|| {
        anyhow::anyhow!(
            "The path {} holds characters the library cannot use. {advice}",
            path.display()
        )
    })
}

/// The advice for a path of the original library, which the window has no way to choose.
fn original_path_advice() -> String {
    format!("Set {LIBRARY_PATH_ENV} to another file, or start the program from another folder.")
}

struct TemporaryVault {
    directory: tempfile::TempDir,
}

impl TemporaryVault {
    /// The database comes first: it closes before its folder is removed.
    fn open() -> anyhow::Result<(Database, Self)> {
        let directory = tempfile::Builder::new()
            .prefix("pleochroma-library-")
            .tempdir()?;
        let vault = Self { directory };
        let path = vault.path();
        let filename = sqlite_path(&path, "The folder for temporary files has such a name.")?;
        let db = Database::new(Some(filename))?;
        Ok((db, vault))
    }

    fn path(&self) -> PathBuf {
        self.directory.path().join("vault.sqlite")
    }
}

fn setup_export(ui: &MainWindow, vault: Rc<TemporaryVault>) {
    let weak = ui.as_weak();
    ui.global::<LibrarySessionModel>().on_export_copy(move || {
        let Some(ui) = weak.upgrade() else { return };
        let model = ui.global::<LibrarySessionModel>();
        if model.get_busy() {
            return;
        }
        model.set_busy(true);
        let source = vault.path();
        pickers::pick(
            &ui,
            PickerRequest {
                kind: PickerKind::SaveFile,
                title: Some("Export Temporary Library".into()),
                filters: vec![PickerFilter::single("sqlite")],
                default_file_name: Some("pleochroma-library-recovery.sqlite".into()),
                start_at: None,
            },
            move |ui, target| {
                let Some(target) = target else {
                    ui.global::<LibrarySessionModel>().set_busy(false);
                    return;
                };
                start_export(ui, source, target);
            },
        );
    });
}

fn start_export(ui: &MainWindow, source: PathBuf, target: PathBuf) {
    let shown = target.clone();
    run_in_background(
        "library-session-export",
        ui,
        move || export_snapshot(&source, &target),
        move |ui, answer| {
            let model = ui.global::<LibrarySessionModel>();
            model.set_busy(false);
            match answer {
                Ok(Ok(())) => report(&model, true, &export_text(&shown, Ok(Ok(())))),
                failed => report(&model, false, &export_text(&shown, failed)),
            }
        },
    );
}

fn export_text(target: &Path, answer: Result<anyhow::Result<()>, Lost>) -> String {
    match answer {
        Ok(Ok(())) => format!("Exported a library copy to {}.", target.display()),
        Ok(Err(error)) => format!("Could not export the temporary library. {error}"),
        Err(lost) => lost.sentence("Could not export the temporary library"),
    }
}

fn open_reader(path: &Path) -> anyhow::Result<Connection> {
    let connection = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    connection.busy_timeout(Duration::from_secs(3))?;
    // Copying the library builds its indexes again, which call these functions.
    register_sql_functions(&connection)?;
    Ok(connection)
}

/// VACUUM reads a SQLite snapshot, including pages still in the WAL. Sibling staging
/// keeps incomplete output private. The complete copy is put in place in one step without
/// replacing a file, also on a drive without hard links.
fn export_snapshot(source: &Path, target: &Path) -> anyhow::Result<()> {
    let target_dir = fs::canonicalize(parent_or_cwd(target))?;
    let private_dir = fs::canonicalize(parent_or_cwd(source))?;
    if target_dir.starts_with(private_dir) {
        anyhow::bail!("Choose a destination outside the temporary library folder.");
    }
    let name = target
        .file_name()
        .ok_or_else(|| anyhow::anyhow!("Choose a file name for the library copy."))?;
    let target = target_dir.join(name);
    check_export_destination(&target)?;
    let stage = stage_folder_in(&target_dir)?;
    let snapshot = stage.path().join("library.sqlite");
    let staged = sqlite_path(&snapshot, "Choose another folder.")?;
    open_reader(source)?.execute("VACUUM main INTO ?1", [staged])?;
    check_export_destination(&target)?;
    fs::OpenOptions::new()
        .write(true)
        .open(&snapshot)?
        .sync_all()?;
    move_new(&snapshot, &target)?;
    let _synced = folder_synced(&target_dir);
    Ok(())
}

fn parent_or_cwd(path: &Path) -> &Path {
    path.parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
}

fn check_export_destination(target: &Path) -> anyhow::Result<()> {
    for suffix in ["", "-wal", "-shm", "-journal"] {
        let mut candidate = target.as_os_str().to_owned();
        candidate.push(suffix);
        match fs::symlink_metadata(&candidate) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
            Err(error) => return Err(error.into()),
            Ok(_) => anyhow::bail!(
                "A file already exists at {}. Choose a new name.",
                Path::new(&candidate).display()
            ),
        }
    }
    Ok(())
}

fn setup_restart(ui: &MainWindow, original: PathBuf) {
    let model = ui.global::<LibrarySessionModel>();
    let weak = ui.as_weak();
    model.on_retry(move || {
        let Some(ui) = weak.upgrade() else { return };
        if begin_check(&ui.global::<LibrarySessionModel>()) {
            start_probe(&ui, &original, None);
        }
    });
    let weak = ui.as_weak();
    model.on_restart(move || {
        let Some(ui) = weak.upgrade() else { return };
        if ui.global::<LibrarySessionModel>().get_restart_available() {
            radv_workaround::request_restart(&ui);
        }
    });
}

fn probe_original(path: &Path) -> anyhow::Result<()> {
    let filename = sqlite_path(path, &original_path_advice())?;
    match fs::symlink_metadata(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return probe_new_library(path);
        }
        Err(error) => return Err(error.into()),
        Ok(_) => (),
    }
    room_beside(path)?;
    Database::check_can_open(filename)
}

fn probe_new_library(path: &Path) -> anyhow::Result<()> {
    check_folder(parent_or_cwd(path))?;
    room_beside(path)
}

/// Whether the drive of the library has rights and room for its journal: one MiB is written
/// into a stage file beside it, synced and removed.
fn room_beside(path: &Path) -> anyhow::Result<()> {
    room_beside_with(path, |stage, bytes| {
        stage.write_all(bytes)?;
        stage.finish()
    })
}

fn room_beside_with(
    path: &Path,
    write: impl FnOnce(&mut StagedFile, &[u8]) -> io::Result<()>,
) -> anyhow::Result<()> {
    let name = path
        .file_name()
        .ok_or_else(|| anyhow::anyhow!("The path names no file. {}", original_path_advice()))?;
    // A folder that does not exist yet is not created: the one above it is tried.
    let found = parent_or_cwd(path)
        .ancestors()
        .map(|folder| {
            if folder.as_os_str().is_empty() {
                Path::new(".")
            } else {
                folder
            }
        })
        .find(|folder| folder.is_dir())
        .unwrap_or_else(|| Path::new("."));
    let mut stage = stage_beside(&found.join(name)).map_err(room_error)?;
    let probe = vec![0xA5_u8; PROBE_BYTES];
    write(&mut stage, &probe).map_err(room_error)
}

fn room_error(error: io::Error) -> anyhow::Error {
    let problem = room_problem(&error);
    anyhow::Error::new(error).context(problem)
}

fn room_problem(error: &io::Error) -> String {
    match error.kind() {
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => {
            "There is no room for the library to grow.".to_owned()
        }
        _ => format!("No file can be written beside the library: {error}."),
    }
}

#[cfg(test)]
mod tests;
