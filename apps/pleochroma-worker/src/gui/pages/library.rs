//! The Library page.
//!
//! Shows the design library the coordinator serves (path, number of designs, read-only) from the
//! coordinator status once a second, or, in library-less mode, says in plain words that rendering
//! still works. "Choose a library…" and "Rendering only" write the `library` setting through
//! [`crate::settings::update`] and suggest a restart, because the coordinator opens its library at
//! start. Whether that notice shows is the comparison the Settings page makes (the saved library
//! against what the running coordinator was started with), whenever it reports its start values.

use crate::{
    blocks::thread_start::spawn_named,
    control::{
        backend::{Capabilities, CoordinatorStatus},
        status::StartValues,
    },
    gui::{
        app::{ActiveBackend, AppWindow, LibraryState, ShellState},
        pages::{
            self,
            picker::{self, Kind, Request},
        },
        util::{
            text::group_digits,
            timer,
            work::{could_not_start, off_ui_thread},
        },
    },
    settings::CoordinatorSettings,
};
use pleochroma_vault::db::sqlite::{Database, LibraryTooNew};
use slint::{ComponentHandle, SharedString};
use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
};

/// The library setting saved but not yet in use. Paths stay paths: the text on the page is
/// made from them for display only.
#[derive(Clone, Debug)]
enum Pending {
    /// Nothing waits for a restart.
    Nothing,
    /// "No library": rendering only.
    NoLibrary,
    /// A chosen library file.
    Library(PathBuf),
}

thread_local! {
    /// The library setting saved but not yet in use.
    static PENDING: RefCell<Pending> = const { RefCell::new(Pending::Nothing) };
    /// The saved and running paths a background look at "are these the same file" is about,
    /// so one pair is looked at once, not every refresh.
    static COMPARING: RefCell<Option<(PathBuf, PathBuf)>> = const { RefCell::new(None) };
    /// The saved and running paths that look found to be the same file.
    static SAME_FILE: RefCell<Option<(PathBuf, PathBuf)>> = const { RefCell::new(None) };
}

/// What waits for a restart by the comparison the Settings page makes: the library the saved
/// settings name against the one the running coordinator was `started` with.
fn waiting_library(started: &StartValues, saved: &CoordinatorSettings) -> Pending {
    let data_dir = crate::gui::local::folder()
        .map_or_else(PathBuf::new, |folder| folder.data_dir().to_path_buf());
    let differs = StartValues::of_settings(saved, &data_dir)
        .is_some_and(|wanted| wanted.differences(started).contains(&"Library file"));
    if !differs {
        return Pending::Nothing;
    }
    saved
        .library
        .clone()
        .map_or(Pending::NoLibrary, Pending::Library)
}

/// Why this window may not change the library setting now, or `None` when it may. The setting
/// is a local one: a remote coordinator's window and a role without the right are refused,
/// whatever the buttons of the page say at that moment.
fn change_denied(caps: Capabilities) -> Option<String> {
    if caps.is_local() && caps.change_network() {
        return None;
    }
    let reason = caps.denied_reason();
    Some(if reason.is_empty() {
        "The library can only be changed on the coordinator's own computer.".to_owned()
    } else {
        reason.to_owned()
    })
}

/// Shows why the setting cannot be changed and returns true when it cannot (checked in the
/// callback itself, against the coordinator that is shown now).
fn refuse_change(window: &AppWindow, backend: &ActiveBackend) -> bool {
    let Some(reason) = change_denied(backend.get().capabilities()) else {
        return false;
    };
    window.global::<LibraryState>().set_error(reason.into());
    true
}

/// Connects the Library page of `window` to `backend`.
///
/// Shows the current library at once, refreshes it every second, and wires Choose a library,
/// Rendering only, Open folder and Restart now.
pub fn wire(window: &AppWindow, backend: &ActiveBackend) {
    wire_with(window, backend, Arc::new(store_library));
}

/// What "Rendering only" and a picked library run on a helper thread: it stores the `library`
/// setting (`None` for rendering only).
pub type LibrarySaver = Arc<dyn Fn(Option<PathBuf>) -> Result<(), String> + Send + Sync>;

/// The real saver: validate, write, rename and announce through [`crate::settings::update`].
fn store_library(choice: Option<PathBuf>) -> Result<(), String> {
    crate::settings::update(move |settings| settings.library = choice)
}

/// [`wire`] with the saver given, so a window check can hold the write and see that the buttons
/// return before it is done (and press them without writing the settings file).
pub fn wire_with(window: &AppWindow, backend: &ActiveBackend, saver: LibrarySaver) {
    let state = window.global::<LibraryState>();

    state.on_choose_library({
        let weak = window.as_weak();
        let backend = backend.clone();
        let saver = Arc::clone(&saver);
        move || {
            if weak
                .upgrade()
                .is_none_or(|window| refuse_change(&window, &backend))
            {
                return;
            }
            let request = Request::new(Kind::OpenFile, "Choose your design library")
                .filter("Design library", &["sqlite", "db"]);
            let active = backend.clone();
            let saver = Arc::clone(&saver);
            let started = picker::pick(&weak, &request, move |window, path| {
                // The owner may have switched coordinator while the dialog was open.
                if !refuse_change(window, &active) {
                    check_then_save(window, &active, path, &saver);
                }
            });
            if let (Err(reason), Some(window)) = (started, weak.upgrade()) {
                window.global::<LibraryState>().set_error(reason.into());
            }
        }
    });
    state.on_clear_library({
        let weak = window.as_weak();
        let backend = backend.clone();
        move || {
            if let Some(window) = weak.upgrade()
                && !refuse_change(&window, &backend)
            {
                // A pick whose check still runs is older than this: it saves nothing.
                let _ = backend.writes().library_choice().take();
                save_library(&window, &backend, None, &saver);
            }
        }
    });
    state.on_open_folder({
        let weak = window.as_weak();
        let backend = backend.clone();
        move || {
            // The library file is on the coordinator's own computer: a remote one is not
            // opened here.
            let remote = weak
                .upgrade()
                .is_none_or(|window| window.global::<ShellState>().get_remote());
            if remote {
                return;
            }
            let status = backend.get().status();
            if let Some(folder) = status
                .library
                .path
                .as_deref()
                .and_then(|path| Path::new(path).parent())
            {
                crate::gui::util::open_folder(folder);
            }
        }
    });
    state.on_restart_now({
        let weak = window.as_weak();
        let backend = backend.clone();
        move || restart_now(&weak, &backend)
    });

    refresh(window, backend, &backend.get().status());
    // The one status feed hands the page a snapshot, and only while the page is shown.
    let weak = window.as_weak();
    let backend = backend.clone();
    timer::register_page(
        pages::LIBRARY,
        Rc::new(move |status: &CoordinatorStatus| {
            if let Some(window) = weak.upgrade() {
                refresh(&window, &backend, status);
            }
        }),
    );
}

/// What the owner is told about a file that is no design library.
const NOT_A_LIBRARY: &str =
    "That file is not a design library that can be opened. Pick another one.";

/// Opens the file at `path` as the coordinator would and counts its designs.
///
/// The open is read-only, with the schema check. Only a file that passes can be saved as the library: one that does not
/// would make the coordinator run without a library after the restart.
///
/// # Errors
///
/// The reason in plain words: not a file, not a library, damaged, or written by a newer
/// version of the program.
pub fn check_library_file(path: &Path) -> Result<u64, String> {
    if !path.is_file() {
        return Err("That file cannot be opened. Pick another one.".to_owned());
    }
    let text = path
        .to_str()
        .ok_or_else(|| "That path cannot be used: it is not valid text.".to_owned())?;
    let database = Database::open_read_only(text).map_err(|error| {
        error.downcast_ref::<LibraryTooNew>().map_or_else(
            || NOT_A_LIBRARY.to_owned(),
            |too_new| format!("That library cannot be used: {too_new}"),
        )
    })?;
    crate::control::library_count::count_of(&database).ok_or_else(|| NOT_A_LIBRARY.to_owned())
}

/// Checks the picked file on a helper thread and saves it as the library only when it passes.
///
/// Otherwise nothing is saved and the page says why. A newer choice made while the check runs
/// wins: this one then does nothing.
///
/// What "Choose a library" does with the file the picker returned; public so a window check
/// can hand it a file without a system dialog.
pub fn check_then_save(
    window: &AppWindow,
    active: &ActiveBackend,
    path: PathBuf,
    saver: &LibrarySaver,
) {
    let weak = window.as_weak();
    let for_thread = weak.clone();
    let active = active.clone();
    let saver = Arc::clone(saver);
    let choice = active.writes().library_choice().take();
    let started = spawn_named("library-check", move || {
        let result = check_library_file(&path);
        let _ = for_thread.upgrade_in_event_loop(move |window| {
            if !active.writes().library_choice().is_latest(choice) {
                return;
            }
            match result {
                Ok(_) => save_library(&window, &active, Some(path), &saver),
                Err(reason) => window.global::<LibraryState>().set_error(reason.into()),
            }
        });
    });
    if let (Err(e), Some(window)) = (started, weak.upgrade()) {
        window
            .global::<LibraryState>()
            .set_error(format!("Could not start the work: {e}").into());
    }
}

/// "Restart now": the shown coordinator restarts on a helper thread (a remote one can take
/// seconds to answer), and the notice goes away when it accepted.
fn restart_now(weak: &slint::Weak<AppWindow>, backend: &ActiveBackend) {
    let shown = backend.get();
    let for_thread = weak.clone();
    let spawned = spawn_named("library-restart", move || {
        let result = shown.restart();
        let _ = for_thread.upgrade_in_event_loop(move |window| {
            let state = window.global::<LibraryState>();
            match result {
                Ok(()) => {
                    PENDING.with(|slot| *slot.borrow_mut() = Pending::Nothing);
                    state.set_restart_pending(false);
                    state.set_error(SharedString::new());
                }
                Err(reason) => state.set_error(reason.into()),
            }
        });
    });
    if let (Err(e), Some(window)) = (spawned, weak.upgrade()) {
        window
            .global::<LibraryState>()
            .set_error(format!("Could not start the work: {e}").into());
    }
}

/// Saves the library choice (`None` for rendering only) and shows the restart notice.
///
/// The write (validate, file, rename, announce) runs on the window's write queue of this
/// computer; the path is kept as a path from the picker to the setting, never through text.
fn save_library(
    window: &AppWindow,
    backend: &ActiveBackend,
    choice: Option<PathBuf>,
    saver: &LibrarySaver,
) {
    let stored = choice.clone();
    let active = backend.clone();
    let saver = Arc::clone(saver);
    let started = backend.writes().local().run(
        &window.as_weak(),
        move || saver(stored),
        move |window, result| finish_save(window, &active, choice, result),
    );
    if let Err(error) = started {
        window
            .global::<LibraryState>()
            .set_error(could_not_start(&error).into());
    }
}

/// Shows what the save did: the restart notice on success, the reason otherwise.
fn finish_save(
    window: &AppWindow,
    backend: &ActiveBackend,
    choice: Option<PathBuf>,
    result: Result<(), String>,
) {
    let state = window.global::<LibraryState>();
    match result {
        Ok(()) => {
            PENDING.with(|slot| {
                *slot.borrow_mut() = choice.map_or(Pending::NoLibrary, Pending::Library);
            });
            state.set_error(SharedString::new());
            // The feed takes the new snapshot off the UI thread; without one (a test window)
            // the page reads it itself.
            if !timer::refresh_now() {
                refresh(window, backend, &backend.get().status());
            }
        }
        Err(reason) => state.set_error(reason.into()),
    }
}

/// Reads the status and permissions and updates the page state.
fn refresh(window: &AppWindow, backend: &ActiveBackend, status: &CoordinatorStatus) {
    let backend = backend.get();
    let caps = backend.capabilities();
    let library = &status.library;

    let state = window.global::<LibraryState>();
    state.set_loaded(true);
    state.set_running(status.state.is_running());
    state.set_has_library(!library.is_none());
    state.set_path(library.path.clone().unwrap_or_default().into());
    state.set_designs_text(designs_text(library.path.is_some(), library.designs).into());
    state.set_problem(library.problem.clone().unwrap_or_default().into());
    let word = if library.designs == Some(1) {
        "design"
    } else {
        "designs"
    };
    state.set_designs_word(word.into());
    state.set_read_only(library.read_only);
    // The library setting is a local one: only the coordinator's own computer may change it.
    state.set_can_change(caps.change_network());
    state.set_can_restart(caps.restart());
    state.set_denied_reason(if caps.change_network() {
        SharedString::new()
    } else {
        caps.denied_reason().into()
    });

    // The notice stays until the running library matches what was saved. A saved change belongs
    // to this computer's coordinator, so a remote one never shows it.
    let remote = window.global::<ShellState>().get_remote();
    let pending = PENDING.with(|slot| {
        if remote {
            return Pending::Nothing;
        }
        let mut slot = slot.borrow_mut();
        let running = library.path.as_deref().map(Path::new);
        let settled = match &*slot {
            Pending::Nothing => false,
            Pending::NoLibrary => running.is_none(),
            Pending::Library(target) => running == Some(target.as_path()),
        };
        if settled {
            *slot = Pending::Nothing;
        }
        slot.clone()
    });
    // With start values the comparison decides, so this notice and the Settings strip agree.
    let pending = match backend.start_values() {
        Some(started) if !remote => waiting_library(&started, &crate::settings::current()),
        _ => pending,
    };
    let same_file = matches!(
        (&pending, library.path.as_deref()),
        (Pending::Library(target), Some(running))
            if SAME_FILE.with(|slot| {
                slot.borrow()
                    .as_ref()
                    .is_some_and(|(saved, run)| saved == target && run == Path::new(running))
            })
    );
    let pending = if same_file { Pending::Nothing } else { pending };
    state.set_restart_pending(!matches!(pending, Pending::Nothing));
    match &pending {
        Pending::Nothing => {}
        Pending::NoLibrary => state.set_pending_text("no library, rendering only".into()),
        Pending::Library(target) => {
            state.set_pending_text(target.to_string_lossy().into_owned().into());
            // The same file under another spelling is looked at off the UI thread.
            if let Some(running) = library.path.as_deref() {
                compare_in_background(window, target, Path::new(running));
            }
        }
    }
}

/// Looks, on a helper thread and once for each pair, whether the saved library and the running
/// one are the same file under two spellings; when they are, the restart notice goes away.
fn compare_in_background(window: &AppWindow, saved: &Path, running: &Path) {
    let pair = (saved.to_path_buf(), running.to_path_buf());
    if COMPARING.with(|slot| slot.borrow().as_ref() == Some(&pair)) {
        return;
    }
    COMPARING.with(|slot| *slot.borrow_mut() = Some(pair.clone()));
    let (saved, running) = pair.clone();
    let _ = off_ui_thread(
        &window.as_weak(),
        "library-compare",
        move || same_library(Some(&saved), Some(&running)),
        |window, same| {
            if same {
                SAME_FILE.with(|slot| *slot.borrow_mut() = Some(pair));
                PENDING.with(|slot| *slot.borrow_mut() = Pending::Nothing);
                window.global::<LibraryState>().set_restart_pending(false);
            }
        },
    );
}

/// Whether the saved choice and the running library are the same file (or both none). Reads
/// the file system (canonical paths), so it never runs on the UI thread.
fn same_library(saved: Option<&Path>, running: Option<&Path>) -> bool {
    match (saved, running) {
        (None, None) => true,
        (Some(saved), Some(running)) => {
            saved == running
                || matches!(
                    (std::fs::canonicalize(saved), std::fs::canonicalize(running)),
                    (Ok(a), Ok(b)) if a == b
                )
        }
        _ => false,
    }
}

/// What the card shows for the number of designs: nothing without a library, the count with
/// thousands separators, or "Not counted" when the coordinator could not read it. The text
/// never promises a result that is not coming ("Counting…" as a final state).
fn designs_text(has_library: bool, designs: Option<u64>) -> String {
    match (has_library, designs) {
        (false, _) => String::new(),
        (true, Some(count)) => group_digits(count),
        (true, None) => "Not counted".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{TempDir, server::empty_library};

    // The count the status carries is shown as a number; an unknown count is not
    // "Counting…" for ever.
    #[test]
    fn the_design_count_is_shown_and_never_counts_for_ever() {
        assert_eq!(designs_text(true, Some(4812)), "4,812");
        assert_eq!(designs_text(true, Some(0)), "0");
        assert_eq!(designs_text(true, None), "Not counted");
        assert!(!designs_text(true, None).contains('\u{2026}'));
        assert_eq!(designs_text(false, Some(5)), "");
    }

    // A real (empty) library passes the check; its count comes with it.
    #[test]
    fn a_design_library_passes_the_check() {
        let dir = TempDir::new("library-check-ok");
        let library = empty_library(&dir, "library.sqlite");
        assert_eq!(check_library_file(&library), Ok(0));
    }

    // A file that is no library is refused with a reason before anything is saved.
    #[test]
    fn a_file_that_is_no_library_is_refused_with_a_reason() {
        let dir = TempDir::new("library-check-bad");
        let text = dir.join("notes.db");
        std::fs::write(&text, "this is not a database").expect("write the file");
        let reason = check_library_file(&text).expect_err("not a library");
        assert_eq!(reason, NOT_A_LIBRARY);
        let missing = check_library_file(&dir.join("missing.sqlite")).expect_err("missing");
        assert!(missing.contains("cannot be opened"), "{missing}");
    }

    #[test]
    fn the_saved_choice_matches_the_running_library() {
        let (a, b) = (Path::new("a.sqlite"), Path::new("no-such-b.sqlite"));
        assert!(same_library(None, None));
        assert!(same_library(Some(a), Some(a)));
        assert!(!same_library(Some(a), None));
        assert!(!same_library(None, Some(a)));
        assert!(!same_library(Some(Path::new("no-such-a.sqlite")), Some(b)));
    }

    // The same file under two spellings is the same library (the canonical-path
    // branch); two different files are not.
    #[test]
    fn the_same_file_under_two_spellings_is_the_same_library() {
        let dir = TempDir::new("library-same-file");
        let file = dir.join("library.sqlite");
        std::fs::write(&file, "x").expect("write the file");
        let other = dir.join("other.sqlite");
        std::fs::write(&other, "y").expect("write the file");
        let detour = dir.join("sub").join("..").join("library.sqlite");
        std::fs::create_dir(dir.join("sub")).expect("make the folder");
        assert_ne!(file, detour, "the two spellings differ as text");
        assert!(same_library(Some(&file), Some(&detour)));
        assert!(!same_library(Some(&file), Some(&other)));
    }

    // The setting may only be changed from this computer's own coordinator and with the
    // right; a remote window or a monitor is refused with a reason, whatever the buttons say.
    #[test]
    fn the_library_cannot_be_changed_without_the_right_or_from_a_remote_window() {
        assert_eq!(change_denied(Capabilities::local()), None);
        let remote = change_denied(Capabilities::admin()).expect("a remote admin is refused");
        assert_ne!(remote, "");
        assert!(change_denied(Capabilities::monitor()).is_some());
    }

    // A path that is not valid text is refused, never changed into another file's name.
    #[cfg(unix)]
    #[test]
    fn a_path_that_is_not_text_is_refused_and_not_changed() {
        use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
        let dir = TempDir::new("library-not-text");
        let file = dir.join(OsStr::from_bytes(b"lib\xff.sqlite"));
        std::fs::write(&file, "x").expect("write the file");
        let reason = check_library_file(&file).expect_err("not text");
        assert!(reason.contains("not valid text"), "{reason}");
    }
}
