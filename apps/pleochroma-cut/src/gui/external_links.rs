//! Opening the user manual (in the in-app help window), the manual's folder, catalogue
//! links and the editor's last-saved folder through the platform's own file/URL opener.
//!
//! Every launch goes through [`open_external_url`] or [`open_folder`], which hand
//! the target to the opener as ONE argument of a directly spawned program -- never
//! through `cmd.exe` or any other shell, where `&`, `|`, `^` and `%` in a link would be
//! read as shell syntax. A folder is looked for and opened on a worker, so a share that is
//! gone never holds a window.

use crate::gui::messages::MessageKind;
use crate::{
    EditorModel, ExportModel, MainWindow,
    gui::{
        background::{Asked, Lost, Question, run_in_background},
        exports_folder::exports_beside_start,
        show_toast,
        thread_start::start_thread,
    },
};
use slint::ComponentHandle;
use std::{
    ffi::OsStr,
    io,
    path::{Path, PathBuf},
    process::Command,
};
use tracing::{info, warn};

/// The manual in this crate's checkout, used by developer runs and the desktop harness.
const CHECKOUT_MANUAL: Option<&str> = if cfg!(any(test, debug_assertions, feature = "ui-harness")) {
    Some(concat!(env!("CARGO_MANIFEST_DIR"), "/docs/manual/README.md"))
} else {
    None
};

/// Candidate `docs/manual/README.md` locations for [`locate_user_manual`], relative to
/// a base directory (the running executable's own directory in production; see that
/// function for how each candidate is built from it).
///
/// Order matters: earlier candidates are preferred, and the first one that exists on
/// disk wins. The first three match how the manual is actually laid out relative to
/// the installed/built binary (bundled alongside it, one level up, or in the `cargo
/// build` target-directory layout). `checkout`, if there is one, comes last: it is for
/// running straight out of a `cargo run` checkout, where none of those layouts apply.
pub(super) fn user_manual_candidates(exe_dir: &Path, checkout: Option<&str>) -> Vec<PathBuf> {
    let mut candidates = vec![
        exe_dir.join("docs/manual/README.md"),
        exe_dir.join("../docs/manual/README.md"),
        // `cargo build` layout: `<target>/<profile>/<exe>` -> the crate root is two
        // directories up from the executable's directory.
        exe_dir.join("../../apps/pleochroma-cut/docs/manual/README.md"),
    ];
    candidates.extend(checkout.map(PathBuf::from));
    candidates
}

/// Resolves the bundled user manual's path at runtime: tries each of
/// [`user_manual_candidates`], relative to the running executable's own directory, in
/// order, and returns the first one that exists on disk. `None` if none of them do
/// (e.g. a build that never bundled the manual at all).
///
/// The path is resolved at runtime; only [`CHECKOUT_MANUAL`] is fixed at compile time, and a
/// shipped build has none.
fn locate_user_manual() -> Option<std::path::PathBuf> {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(std::path::Path::to_path_buf))?;
    user_manual_candidates(&exe_dir, CHECKOUT_MANUAL)
        .into_iter()
        .find(|candidate| candidate.is_file())
}

/// The folder with the manual's plain `.md` files, when the program is installed next to
/// them (see [`locate_user_manual`] for the search order). The manual itself is built into
/// the program (`gui::help`), so a missing folder costs nothing but the help window's
/// "Open manual folder" button, which is for reading the files in an editor.
pub(super) fn locate_manual_folder() -> Option<PathBuf> {
    locate_user_manual().and_then(|readme| readme.parent().map(Path::to_path_buf))
}

/// Help menu: opens the in-app help window at the manual's contents (`gui::help`). The
/// manual is compiled into the program, so this works in an installed build whether or
/// not the plain files are there; if the window cannot be created, an error toast says so.
pub(super) fn setup_user_manual_callback(ui: &MainWindow) {
    let ui_weak = ui.as_weak();
    ui.on_open_user_manual(move || {
        let Some(ui) = ui_weak.upgrade() else {
            return;
        };
        if let Err(message) = super::help::open_topic(&ui, super::help::topics::CONTENTS) {
            warn!("{message}");
            show_toast(&ui, &message, MessageKind::Error);
        }
    });
}

/// Opens `url` in the default browser.
///
/// Only `http://` and `https://` links are accepted (see [`validated_url`]): a
/// catalogue link is data that can come from a remote library, so it must never reach
/// the opener as a local path, a `file:` URL or anything else the shell would execute.
///
/// # Errors
///
/// A ready-to-toast message when the link is refused or the opener cannot be started.
pub(super) fn open_external_url(url: &str) -> Result<(), String> {
    let launch_url = validated_url(url).inspect_err(|_| {
        warn!("Refused to open the link {url:?}");
    })?;
    info!("Opening URL: {launch_url}");
    launch(OsStr::new(&launch_url)).map_err(|e| format!("Could not open {launch_url}: {e}"))
}

/// Opens an existing file or folder with the platform's default handler. Only for
/// paths this application itself produced (the bundled manual, the folder a design was
/// saved into), never for text that came from a catalogue or a remote worker -- those
/// go through [`open_external_url`].
///
/// # Errors
///
/// A ready-to-toast message when `path` does not exist or the opener cannot be
/// started.
fn open_local_path(path: &Path) -> Result<(), String> {
    let path = validated_local_path(path)?;
    launch(path.as_os_str()).map_err(|e| format!("Could not open {}: {e}", path.display()))
}

/// Why nothing was opened, and how it is told.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct NotOpened {
    /// The sentence for the cutter.
    pub text: String,
    /// An error, or a plain word that there is nothing to open.
    pub kind: MessageKind,
}

impl NotOpened {
    /// Writes an error to the log.
    pub(super) fn log(&self) {
        if self.kind == MessageKind::Error {
            warn!("{}", self.text);
        }
    }
}

impl From<String> for NotOpened {
    fn from(text: String) -> Self {
        Self {
            text,
            kind: MessageKind::Error,
        }
    }
}

/// Finds a folder with `find` and opens it, both on a worker: a share that is gone must not
/// hold the window.
///
/// A newer question of the place makes `asked` unwanted, and then nothing is opened. `done`
/// runs on the window thread, also when the worker could not be started.
pub(super) fn open_folder<W: ComponentHandle + 'static>(
    window: &W,
    asked: Asked,
    find: impl FnOnce() -> Result<PathBuf, NotOpened> + Send + 'static,
    done: impl FnOnce(&W, Result<(), NotOpened>) + 'static,
) {
    let work = move || find_and_open(&asked, find, open_local_path);
    #[cfg(feature = "ui-harness")]
    let work = crate::harness_support::captures::worker(work);
    run_in_background(
        "open-folder",
        window,
        work,
        move |window, answer| done(window, told(answer)),
    );
}

/// The work of [`open_folder`], with the opener handed in.
fn find_and_open(
    asked: &Asked,
    find: impl FnOnce() -> Result<PathBuf, NotOpened>,
    open: impl FnOnce(&Path) -> Result<(), String>,
) -> Result<(), NotOpened> {
    #[cfg(feature = "ui-harness")]
    crate::harness_support::wait_folder_gate();
    let path = find()?;
    if !asked.still_wanted() {
        return Ok(());
    }
    open(&path).map_err(NotOpened::from)
}

/// The answer of the worker, a lost one included, as what `done` is told.
fn told(answer: Result<Result<(), NotOpened>, Lost>) -> Result<(), NotOpened> {
    answer.unwrap_or_else(|lost| {
        Err(NotOpened::from(
            lost.sentence("The folder could not be opened"),
        ))
    })
}

/// Shows in the main window why nothing was opened.
fn show_problem(ui: &MainWindow, answer: Result<(), NotOpened>) {
    if let Err(problem) = answer {
        problem.log();
        show_toast(ui, &problem.text, problem.kind);
    }
}

/// Accepts `url` only if it is an `http://` or `https://` address with something after
/// the scheme and no control characters, and returns the text to hand to the opener:
/// the same URL with spaces and double quotes percent-encoded, so the single argument
/// never contains a character the opener's own command-line parsing could treat as
/// quoting. A `&` (or any other URL character) is legal and stays untouched, because
/// the URL is never parsed by a shell.
///
/// # Errors
///
/// A ready-to-toast message naming why the link was refused.
fn validated_url(url: &str) -> Result<String, String> {
    let url = url.trim();
    if url.chars().any(char::is_control) {
        return Err("Refused to open a link that contains control characters.".to_owned());
    }
    let is_web_link = url.split_once("://").is_some_and(|(scheme, rest)| {
        (scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https"))
            && !rest.is_empty()
    });
    if !is_web_link {
        return Err("Refused to open a link that is not an http or https address.".to_owned());
    }
    Ok(url.replace(' ', "%20").replace('"', "%22"))
}

/// Accepts `path` only if it exists, and returns it made absolute so a relative name
/// can never be read as an option by the opener.
///
/// # Errors
///
/// A ready-to-toast message when `path` does not exist.
fn validated_local_path(path: &Path) -> Result<PathBuf, String> {
    if !path.exists() {
        return Err(format!("{} does not exist.", path.display()));
    }
    Ok(std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf()))
}

/// The opener command for `target`, which is passed as a single argument:
/// `rundll32 url.dll,FileProtocolHandler` on Windows (the shell's own "open" verb, with
/// no `cmd.exe` in between), `open` on macOS and `xdg-open` elsewhere.
fn opener_command(target: &OsStr) -> Command {
    opener_command_of(std::env::consts::OS, target)
}

/// [`opener_command`] of the system `os` (as [`std::env::consts::OS`] names it).
fn opener_command_of(os: &str, target: &OsStr) -> Command {
    let (program, before): (&str, &[&str]) = match os {
        "windows" => ("rundll32", &["url.dll,FileProtocolHandler"]),
        "macos" => ("open", &[]),
        _ => ("xdg-open", &[]),
    };
    let mut command = Command::new(program);
    command.args(before).arg(target);
    command
}

/// Starts the opener for `target` and returns without waiting for it to finish.
///
/// Only a failure to start the opener is reported: there is no portable way to tell
/// "no handler registered" from "the handler launched and exited", and every caller has
/// already put the target on screen, so the cutter is never left with nothing.
fn launch(target: &OsStr) -> io::Result<()> {
    // UI harness builds never start the OS opener: the target is captured instead.
    #[cfg(feature = "ui-harness")]
    if crate::harness_support::capture_opened(&target.to_string_lossy()) {
        return Ok(());
    }
    // Reaps the opener when it exits, so it never lingers as a zombie process on Unix. The
    // reaper starts first: when it cannot, nothing is opened and the caller says why.
    let (opener, reaped) = std::sync::mpsc::channel::<std::process::Child>();
    start_thread("opener-reap", move || {
        if let Ok(mut child) = reaped.recv() {
            let _ = child.wait();
        }
    })?;
    let child = opener_command(target).spawn()?;
    // The reaper is waiting for exactly this child.
    let _ = opener.send(child);
    Ok(())
}

/// Reveals the folder of the last file the editor saved.
///
/// It opens the folder, not the file: opening the file would start whatever program is
/// registered for it. The path is recorded by `gui::editor::native_io::record_last_saved_path`.
/// Until the first save of the session this is a no-op, and so is the strip segment that calls
/// it.
pub(super) fn setup_reveal_last_saved_callback(ui: &MainWindow) {
    let ui_weak = ui.as_weak();
    let question = Question::default();
    ui.global::<EditorModel>()
        .on_reveal_last_saved_path(move || {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            let saved = ui.global::<EditorModel>().get_last_saved_path();
            if saved.is_empty() {
                return;
            }
            let path = PathBuf::from(saved.as_str());
            open_folder(
                &ui,
                question.ask(),
                move || Ok(path.parent().unwrap_or(&path).to_path_buf()),
                show_problem,
            );
        });
    setup_open_exports_folder_callback(ui);
}

/// The first folder that exists among the export folder the still-export dialog uses (`chosen`,
/// empty until one is picked), the folder of the last export of a design, the folder of the last
/// save, and `beside_start`.
fn exports_folder_target(
    chosen: &str,
    last_export: &str,
    last_saved: &str,
    beside_start: PathBuf,
) -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if !chosen.is_empty() {
        candidates.push(PathBuf::from(chosen));
    }
    let written = [last_export, last_saved];
    candidates.extend(written.iter().filter(|file| !file.is_empty()).map(|file| {
        let path = PathBuf::from(file);
        path.parent()
            .map_or_else(|| path.clone(), Path::to_path_buf)
    }));
    candidates.push(beside_start);
    candidates.into_iter().find(|folder| folder.is_dir())
}

/// The folder "Open Exports Folder" opens, or why there is none.
fn first_exports_folder(
    chosen: &str,
    last_export: &str,
    last_saved: &str,
    beside_start: PathBuf,
) -> Result<PathBuf, NotOpened> {
    exports_folder_target(chosen, last_export, last_saved, beside_start).ok_or_else(|| NotOpened {
        text: "There is no exports folder yet. Export something first.".to_owned(),
        kind: MessageKind::Info,
    })
}

/// Files page: "Open Exports Folder". See [`exports_folder_target`]; says so when there is none yet.
fn setup_open_exports_folder_callback(ui: &MainWindow) {
    let ui_weak = ui.as_weak();
    let question = Question::default();
    ui.global::<ExportModel>()
        .on_open_exports_folder(move |chosen| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            let chosen = chosen.to_string();
            let last_export = ui.global::<ExportModel>().get_last_export_path().to_string();
            let last_saved = ui.global::<EditorModel>().get_last_saved_path().to_string();
            let beside_start = exports_beside_start();
            open_folder(
                &ui,
                question.ask(),
                move || first_exports_folder(&chosen, &last_export, &last_saved, beside_start),
                show_problem,
            );
        });
}

#[cfg(test)]
mod folder_tests;

#[cfg(test)]
mod tests {
    use super::{
        exports_folder_target, locate_manual_folder, opener_command_of, user_manual_candidates,
        validated_local_path, validated_url,
    };
    use std::{ffi::OsStr, fs, path::Path};

    #[test]
    fn the_exports_folder_prefers_the_last_export() {
        let root = tempfile::tempdir().expect("folder");
        let [chosen, exported, saved] =
            ["chosen", "exported", "saved"].map(|name| root.path().join(name));
        for folder in [&chosen, &exported, &saved] {
            fs::create_dir(folder).expect("folder");
        }
        let text = |path: &Path| path.to_string_lossy().into_owned();
        let chosen_text = text(&chosen);
        let export_file = text(&exported.join("ring.asc"));
        let save_file = text(&saved.join("ring.psdd"));
        let gone = text(&root.path().join("gone"));
        let gone_file = text(&root.path().join("gone").join("ring.asc"));
        for (chosen_in, export_in, expected) in [
            (chosen_text.as_str(), export_file.as_str(), &chosen),
            ("", export_file.as_str(), &exported),
            ("", "", &saved),
            (gone.as_str(), export_file.as_str(), &exported),
            ("", gone_file.as_str(), &saved),
        ] {
            assert_eq!(
                exports_folder_target(
                    chosen_in,
                    export_in,
                    &save_file,
                    root.path().join("beside")
                )
                .as_ref(),
                Some(expected),
                "{chosen_in:?} {export_in:?}"
            );
        }
    }

    /// An opener whose reaper the system refuses is not started, and the caller is told why.
    /// The harness captures targets instead of opening them, so this is a test of the plain
    /// build.
    #[cfg(not(feature = "ui-harness"))]
    #[test]
    fn a_refused_reaper_opens_nothing_and_says_why() {
        let fault = crate::harness_support::refuse_next_thread("opener-reap");
        let error = super::launch(OsStr::new("pleochroma-test-nothing-to-open"))
            .expect_err("the reaper was refused");
        assert!(error.to_string().contains("refused"), "{error}");
        assert!(fault.reached());
    }

    /// From a checkout the manual's folder is always found (the last candidate is the
    /// source tree), and it is the folder that holds the contents page.
    #[test]
    fn the_manual_folder_is_found_in_a_checkout() {
        let folder = locate_manual_folder().expect("the checkout's manual folder");
        assert!(folder.join("README.md").is_file());
    }

    /// The candidate list is built from the given base directory and the checkout that is
    /// handed in -- no hidden dependence on the current working directory or environment.
    /// Also pins down the order (exe dir, one level up, two levels up under the
    /// `cargo build` layout, then the checkout), since
    /// [`locate_user_manual`](super::locate_user_manual) relies on earlier candidates being
    /// preferred.
    #[test]
    fn user_manual_candidates_are_relative_to_exe_dir_in_order() {
        let exe_dir = std::path::Path::new("/opt/pleochroma-cut/bin");
        let candidates = user_manual_candidates(exe_dir, None);
        assert_eq!(candidates.len(), 3);

        assert_eq!(
            candidates[0],
            std::path::Path::new("/opt/pleochroma-cut/bin/docs/manual/README.md")
        );
        assert_eq!(
            candidates[1],
            std::path::Path::new("/opt/pleochroma-cut/bin/../docs/manual/README.md")
        );
        assert_eq!(
            candidates[2],
            std::path::Path::new(
                "/opt/pleochroma-cut/bin/../../apps/pleochroma-cut/docs/manual/README.md"
            )
        );
        let handed = user_manual_candidates(exe_dir, Some("/src/docs/manual/README.md"));
        assert_eq!(handed[..3], candidates[..]);
        assert_eq!(handed[3..], [Path::new("/src/docs/manual/README.md")]);
        assert_eq!(
            super::CHECKOUT_MANUAL,
            Some(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/docs/manual/README.md"
            ))
        );
    }

    /// An `&` is ordinary URL syntax and must reach the opener untouched: the URL is never
    /// handed to a shell, so the character needs no escaping.
    #[test]
    fn an_http_url_with_shell_metacharacters_is_accepted_verbatim() {
        for url in [
            "http://example.com/?a=1&calc",
            "https://example.com/path?x=1&y=2|3^4%5",
            "https://example.com/?a&echo%20pwned>%TEMP%\\x",
        ] {
            assert_eq!(validated_url(url).as_deref(), Ok(url));
        }
    }

    #[test]
    fn the_scheme_check_ignores_case_and_surrounding_whitespace() {
        assert_eq!(
            validated_url("  HTTPS://Example.com/a \n").as_deref(),
            Ok("HTTPS://Example.com/a")
        );
    }

    /// Spaces and double quotes inside a link are percent-encoded so the single
    /// argument holds no character an opener's own command-line parsing could read as
    /// quoting.
    #[test]
    fn spaces_and_quotes_are_percent_encoded() {
        assert_eq!(
            validated_url("http://example.com/a b\"c").as_deref(),
            Ok("http://example.com/a%20b%22c")
        );
    }

    #[test]
    fn anything_but_an_http_or_https_url_is_refused() {
        for refused in [
            "",
            "   ",
            "http://",
            "https://",
            "example.com",
            "ftp://example.com/file",
            "file:///C:/Windows/System32/calc.exe",
            "javascript:alert(1)",
            "calc.exe",
            "C:\\Windows\\System32\\calc.exe",
            "\\\\server\\share\\tool.exe",
            "/usr/bin/xterm",
            "ms-settings:network",
        ] {
            assert!(
                validated_url(refused).is_err(),
                "{refused:?} must be refused"
            );
        }
    }

    #[test]
    fn a_url_with_control_characters_is_refused() {
        for refused in [
            "http://example.com/\nnext",
            "http://example.com/\r\ncalc",
            "http://example.com/\0",
            "http://example.com/\tx",
            "http://example.com/\u{1b}[0m",
        ] {
            assert!(
                validated_url(refused).is_err(),
                "{refused:?} must be refused"
            );
        }
    }

    /// The validated URL, `&` included, is the final single argument of a directly spawned
    /// opener, and no shell is involved.
    #[test]
    fn the_opener_receives_the_url_as_one_argument_and_no_shell_is_involved() {
        let url = validated_url("http://x/?a=1&calc|echo pwned>%TEMP%\\x").unwrap();
        let url = OsStr::new(&url);
        // The URL is the last argument and stands there whole, on every system.
        for (os, program, args) in [
            (
                "windows",
                "rundll32",
                vec![OsStr::new("url.dll,FileProtocolHandler"), url],
            ),
            ("macos", "open", vec![url]),
            ("linux", "xdg-open", vec![url]),
        ] {
            let command = opener_command_of(os, url);
            assert_eq!(command.get_program(), program, "{os}");
            assert_eq!(command.get_args().collect::<Vec<_>>(), args, "{os}");
        }
    }

    #[test]
    fn a_local_path_must_exist() {
        let here = Path::new(env!("CARGO_MANIFEST_DIR"));
        let accepted = validated_local_path(here).unwrap();
        assert!(accepted.is_absolute());
        assert!(validated_local_path(&here.join("no-such-file-for-the-opener")).is_err());
    }
}
