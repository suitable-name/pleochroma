//! Start at login: off by default, and when on it starts the coordinator in the
//! tray only (`<program> --minimized`), so no window opens at login.
//!
//! The entry belongs to the current user and runs only while that user is logged in:
//!
//! - Windows: the value `PleochromaCoordinator` under
//!   `HKEY_CURRENT_USER\Software\Microsoft\Windows\CurrentVersion\Run`, read and written through
//!   the registry API (see `run_key`).
//! - macOS: the launch agent `~/Library/LaunchAgents/com.pleochroma.coordinator.plist`. It is
//!   read at the next login, so nothing is loaded now.
//! - Linux and other desktops: the XDG autostart file
//!   `$XDG_CONFIG_HOME/autostart/pleochroma-coordinator.desktop` (`~/.config/autostart`).
//!
//! The functions that build the command line and the file texts are pure, so they are tested on
//! every platform.

use std::{
    path::{Path, PathBuf},
    sync::OnceLock,
};

#[cfg(windows)]
use super::run_key;
#[cfg(any(unix, test))]
use crate::blocks::atomic_write::write_atomic;

/// The flag the login entry passes: start in the tray, no window.
pub const MINIMIZED_FLAG: &str = "--minimized";

/// The flag that names the settings file, passed when this run was started with one.
const CONFIG_FLAG: &str = "--config";

/// The settings file this run was started with (`--config <file>`), so the login entry starts
/// the program with the same one. Set once by [`set_config`].
static CONFIG: OnceLock<PathBuf> = OnceLock::new();

/// The program path of this run, found once. See [`program_path_from`].
static PROGRAM: OnceLock<Result<PathBuf, String>> = OnceLock::new();

/// Remembers the `--config` file and the program path of this run.
///
/// The file is kept absolute, so the login entry works from any folder; both are taken before
/// an update can replace the program. Called once at start-up; `None` leaves the entry without `--config`.
pub fn set_config(config: Option<&Path>) {
    let _ = program();
    if let Some(file) = config {
        let full = std::path::absolute(file).unwrap_or_else(|_| file.to_path_buf());
        let _ = CONFIG.set(full);
    }
}

/// The program path the login entry starts, resolved the first time it is asked for (at start,
/// by [`set_config`]) and then kept.
fn program() -> Result<&'static Path, &'static str> {
    PROGRAM
        .get_or_init(|| {
            program_path_from(
                std::env::var_os("APPIMAGE"),
                std::env::current_exe().map_err(|e| e.to_string()),
            )
        })
        .as_ref()
        .map(PathBuf::as_path)
        .map_err(String::as_str)
}

/// The path without the ` (deleted)` mark the system appends to the path of a running program
/// whose file was replaced or removed (Linux, `/proc/self/exe`).
fn without_deleted_mark(path: PathBuf) -> PathBuf {
    let stripped = path
        .to_str()
        .and_then(|text| text.strip_suffix(" (deleted)"))
        .map(PathBuf::from);
    stripped.unwrap_or(path)
}

/// The program path a login entry must start.
///
/// An `AppImage` runs from a folder it mounts anew at every start, so its own path (`current`)
/// never lasts: the `APPIMAGE` variable names the file the user keeps, and that is the path.
/// Otherwise it is the path of the running program, without the ` (deleted)` mark a package
/// update leaves on it while the old program still runs. `current` is the result of
/// `std::env::current_exe`, its error already as text.
///
/// # Errors
///
/// A message in plain words when no path is known.
pub fn program_path_from(
    appimage: Option<std::ffi::OsString>,
    current: Result<PathBuf, String>,
) -> Result<PathBuf, String> {
    if let Some(file) = appimage.filter(|file| !file.is_empty()) {
        return Ok(PathBuf::from(file));
    }
    current
        .map(without_deleted_mark)
        .map_err(|e| format!("could not find this program's own path: {e}"))
}

/// The remembered `--config` file, if the run has one.
fn config() -> Option<&'static Path> {
    CONFIG.get().map(PathBuf::as_path)
}

/// The launch agent's label and file stem.
const AGENT_LABEL: &str = "com.pleochroma.coordinator";

/// The XDG autostart file's name.
#[cfg(any(all(unix, not(target_os = "macos")), test))]
const DESKTOP_FILE: &str = "pleochroma-coordinator.desktop";

/// Makes the program start at login, in the tray.
///
/// # Errors
///
/// A message in plain words when the program's own path is unknown or the entry cannot be
/// written.
pub fn enable() -> Result<(), String> {
    let exe = program().map_err(str::to_owned)?;
    enable_for(exe, config())
}

/// Removes the login entry. Succeeds when there is none.
///
/// # Errors
///
/// A message in plain words when the entry exists and cannot be removed.
pub fn disable() -> Result<(), String> {
    disable_entry()
}

/// Whether the login entry exists now.
#[must_use]
pub fn is_enabled() -> bool {
    entry_exists()
}

/// Whether the login entry exists and starts this very program (the path of this executable, and
/// this run's `--config` file) the way a new entry would.
///
/// False when there is none, or when it is stale (the program was moved or updated to another
/// folder).
#[must_use]
pub fn is_current() -> bool {
    program().is_ok_and(|exe| entry_is_current(exe, config()))
}

/// Makes the login entry match the "start at login" setting.
///
/// An entry that points at another program path or settings file (the program was moved or
/// updated) is written again; one that is current is left alone.
///
/// # Errors
///
/// The errors of [`enable`] and [`disable`].
pub fn sync(wanted: bool) -> Result<(), String> {
    sync_with(wanted, is_current, enable, disable)
}

/// [`sync`] with the three steps given. Switched off there is no look first: the removal
/// succeeds when there is no entry and reports a registry or file that could not be reached,
/// which a look would hide.
fn sync_with(
    wanted: bool,
    current: impl FnOnce() -> bool,
    write: impl FnOnce() -> Result<(), String>,
    remove: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    if !wanted {
        remove()
    } else if current() {
        Ok(())
    } else {
        write()
    }
}

/// The command a login entry runs: the program's full path in quotes, then `--config <file>`
/// when there is one, then `--minimized`.
#[must_use]
pub fn command_line(exe: &Path, config: Option<&Path>) -> String {
    config.map_or_else(
        || format!("\"{}\" {MINIMIZED_FLAG}", exe.display()),
        |file| {
            format!(
                "\"{}\" {CONFIG_FLAG} \"{}\" {MINIMIZED_FLAG}",
                exe.display(),
                file.display()
            )
        },
    )
}

/// The text of the macOS launch agent that starts `exe` at login with `--minimized` (and the
/// settings file `config`, when given).
#[must_use]
pub fn launch_agent_plist(exe: &Path, config: Option<&Path>) -> String {
    let program = xml_escape(&exe.display().to_string());
    let config_args = config.map_or_else(String::new, |file| {
        format!(
            "\t\t<string>{CONFIG_FLAG}</string>\n\t\t<string>{}</string>\n",
            xml_escape(&file.display().to_string())
        )
    });
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n\
         <dict>\n\
         \t<key>Label</key>\n\
         \t<string>{AGENT_LABEL}</string>\n\
         \t<key>ProgramArguments</key>\n\
         \t<array>\n\
         \t\t<string>{program}</string>\n\
         {config_args}\
         \t\t<string>{MINIMIZED_FLAG}</string>\n\
         \t</array>\n\
         \t<key>RunAtLoad</key>\n\
         \t<true/>\n\
         </dict>\n\
         </plist>\n"
    )
}

/// The text of the XDG autostart file that starts `exe` at login with `--minimized` (and the
/// settings file `config`, when given).
#[must_use]
pub fn desktop_entry(exe: &Path, config: Option<&Path>) -> String {
    let config_args = config.map_or_else(String::new, |file| {
        format!(
            " {CONFIG_FLAG} {}",
            desktop_exec_arg(&file.display().to_string())
        )
    });
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=Pleochroma Coordinator\n\
         Comment=Starts the Pleochroma coordinator in the tray at login\n\
         Exec={}{config_args} {MINIMIZED_FLAG}\n\
         Terminal=false\n\
         X-GNOME-Autostart-enabled=true\n",
        desktop_exec_arg(&exe.display().to_string())
    )
}

/// One program path as the `Exec` key of a desktop entry wants it: quoted when it has a
/// space or a reserved character, with the reserved characters escaped (the `Exec` value is
/// escaped twice, so a backslash is written four times) and `%` doubled.
fn desktop_exec_arg(path: &str) -> String {
    let reserved = |c: char| " \t\n\"'\\><~|&;$*?#()`".contains(c);
    let text = path.replace('%', "%%");
    if !text.chars().any(reserved) {
        return text;
    }
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\\\\\"),
            '"' | '`' | '$' => {
                out.push_str("\\\\");
                out.push(c);
            }
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

/// Escapes the five characters XML text cannot hold as they are.
fn xml_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            other => out.push(other),
        }
    }
    out
}

/// The user's home folder.
#[cfg(unix)]
fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// Where the macOS launch agent file goes.
#[cfg(target_os = "macos")]
fn launch_agent_path() -> Option<PathBuf> {
    Some(
        home_dir()?
            .join("Library")
            .join("LaunchAgents")
            .join(format!("{AGENT_LABEL}.plist")),
    )
}

/// Where the XDG autostart file goes.
#[cfg(all(unix, not(target_os = "macos")))]
fn desktop_entry_path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| home_dir().map(|home| home.join(".config")))?;
    Some(base.join("autostart").join(DESKTOP_FILE))
}

/// Writes `text` to `path` all or nothing, creating the folder first: a crash or a full disk
/// leaves the old entry (or none), never half of one.
#[cfg(any(unix, test))]
fn write_entry(path: &Path, text: &str) -> Result<(), String> {
    write_atomic(path, text.as_bytes())
        .map_err(|e| format!("could not write {}: {e}", path.display()))
}

/// Whether the entry file at `path` holds exactly `text`.
#[cfg(any(unix, test))]
fn file_holds(path: &Path, text: &str) -> bool {
    std::fs::read_to_string(path).is_ok_and(|have| have == text)
}

/// Removes a file; a file that is already gone is success.
#[cfg(any(unix, test))]
fn remove_entry(path: &Path) -> Result<(), String> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("could not remove {}: {e}", path.display())),
    }
}

#[cfg(windows)]
fn enable_for(exe: &Path, config: Option<&Path>) -> Result<(), String> {
    run_key::write_result(run_key::write(&command_line(exe, config)))
}

/// Removes the value. One call to the registry, no look first: a value that is not there is
/// success, and a registry that cannot be reached is an error, never taken for "absent".
#[cfg(windows)]
fn disable_entry() -> Result<(), String> {
    run_key::removal_result(run_key::delete())
}

#[cfg(windows)]
fn entry_exists() -> bool {
    matches!(run_key::read(), Ok(Some(_)))
}

#[cfg(windows)]
fn entry_is_current(exe: &Path, config: Option<&Path>) -> bool {
    run_key::read()
        .is_ok_and(|value| run_key::is_current_value(value.as_deref(), &command_line(exe, config)))
}

#[cfg(target_os = "macos")]
fn enable_for(exe: &Path, config: Option<&Path>) -> Result<(), String> {
    let path = launch_agent_path().ok_or("could not find the home folder")?;
    write_entry(&path, &launch_agent_plist(exe, config))
}

#[cfg(target_os = "macos")]
fn entry_is_current(exe: &Path, config: Option<&Path>) -> bool {
    launch_agent_path().is_some_and(|path| file_holds(&path, &launch_agent_plist(exe, config)))
}

#[cfg(target_os = "macos")]
fn disable_entry() -> Result<(), String> {
    launch_agent_path().map_or(Ok(()), |path| remove_entry(&path))
}

#[cfg(target_os = "macos")]
fn entry_exists() -> bool {
    launch_agent_path().is_some_and(|path| path.exists())
}

#[cfg(all(unix, not(target_os = "macos")))]
fn enable_for(exe: &Path, config: Option<&Path>) -> Result<(), String> {
    let path = desktop_entry_path().ok_or("could not find the configuration folder")?;
    write_entry(&path, &desktop_entry(exe, config))
}

#[cfg(all(unix, not(target_os = "macos")))]
fn entry_is_current(exe: &Path, config: Option<&Path>) -> bool {
    desktop_entry_path().is_some_and(|path| file_holds(&path, &desktop_entry(exe, config)))
}

#[cfg(all(unix, not(target_os = "macos")))]
fn disable_entry() -> Result<(), String> {
    desktop_entry_path().map_or(Ok(()), |path| remove_entry(&path))
}

#[cfg(all(unix, not(target_os = "macos")))]
fn entry_exists() -> bool {
    desktop_entry_path().is_some_and(|path| path.exists())
}

#[cfg(not(any(windows, unix)))]
fn enable_for(_exe: &Path, _config: Option<&Path>) -> Result<(), String> {
    Err("starting at login is not available on this system".to_owned())
}

#[cfg(not(any(windows, unix)))]
const fn entry_is_current(_exe: &Path, _config: Option<&Path>) -> bool {
    false
}

#[cfg(not(any(windows, unix)))]
const fn disable_entry() -> Result<(), String> {
    Ok(())
}

#[cfg(not(any(windows, unix)))]
const fn entry_exists() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    #[test]
    fn command_line_quotes_the_program_and_adds_the_flag() {
        let exe = Path::new(r"C:\Program Files\Pleochroma\pleochroma-worker.exe");
        assert_eq!(
            command_line(exe, None),
            r#""C:\Program Files\Pleochroma\pleochroma-worker.exe" --minimized"#
        );
        assert_eq!(
            command_line(exe, Some(Path::new(r"D:\pw\coordinator.toml"))),
            r#""C:\Program Files\Pleochroma\pleochroma-worker.exe" --config "D:\pw\coordinator.toml" --minimized"#
        );
    }

    #[test]
    fn the_config_file_is_passed_on_to_every_entry_kind() {
        let exe = Path::new("/opt/pw/worker");
        let config = Some(Path::new("/srv/pw/coordinator.toml"));
        assert!(
            desktop_entry(exe, config)
                .contains("\nExec=/opt/pw/worker --config /srv/pw/coordinator.toml --minimized\n")
        );
        let plist = launch_agent_plist(exe, config);
        assert!(plist.contains(
            "<string>/opt/pw/worker</string>\n\t\t<string>--config</string>\n\t\t<string>/srv/pw/coordinator.toml</string>\n\t\t<string>--minimized</string>"
        ));
        assert!(!launch_agent_plist(exe, None).contains("--config"));
    }

    #[test]
    fn plist_runs_the_program_with_the_flag_at_load() {
        let text = launch_agent_plist(Path::new("/Applications/Pleochroma & Co/worker"), None);
        assert!(text.contains("<string>com.pleochroma.coordinator</string>"));
        assert!(text.contains("<string>/Applications/Pleochroma &amp; Co/worker</string>"));
        assert!(text.contains("<string>--minimized</string>"));
        assert!(text.contains("<key>RunAtLoad</key>\n\t<true/>"));
        assert!(text.starts_with("<?xml"));
        assert!(text.ends_with("</plist>\n"));
    }

    #[test]
    fn desktop_entry_has_the_exec_line_and_no_terminal() {
        let text = desktop_entry(Path::new("/opt/pleochroma/pleochroma-worker"), None);
        assert!(text.starts_with("[Desktop Entry]\n"));
        assert!(text.contains("\nExec=/opt/pleochroma/pleochroma-worker --minimized\n"));
        assert!(text.contains("\nTerminal=false\n"));
        assert!(text.contains("\nType=Application\n"));
    }

    #[test]
    fn desktop_exec_quotes_and_escapes_reserved_characters() {
        assert_eq!(desktop_exec_arg("/usr/bin/worker"), "/usr/bin/worker");
        assert_eq!(desktop_exec_arg("/home/a b/worker"), "\"/home/a b/worker\"");
        assert_eq!(desktop_exec_arg("/tmp/50%/w"), "/tmp/50%%/w");
        assert_eq!(desktop_exec_arg("/tmp/a\"b"), "\"/tmp/a\\\\\"b\"");
        assert_eq!(desktop_exec_arg("/tmp/a$b"), "\"/tmp/a\\\\$b\"");
    }

    #[test]
    fn a_replaced_program_still_writes_its_own_path_into_the_entry() {
        // After a package update `/proc/self/exe` reads `<path> (deleted)`.
        let current = Ok(PathBuf::from("/usr/bin/pleochroma-worker (deleted)"));
        let exe = program_path_from(None, current).unwrap();
        assert_eq!(exe, PathBuf::from("/usr/bin/pleochroma-worker"));
        let text = desktop_entry(&exe, None);
        assert!(
            text.contains("\nExec=/usr/bin/pleochroma-worker --minimized\n"),
            "{text}"
        );
        assert!(!text.contains("deleted"));
        let plist = launch_agent_plist(&exe, None);
        assert!(!plist.contains("deleted"));
    }

    /// At start an entry that names another program path is written again, a current one
    /// is left alone, and with the setting off the entry is removed without a look. Fails when
    /// the comparison is dropped or the window no longer asks for it at start.
    #[test]
    fn a_login_entry_naming_another_program_path_is_written_again() {
        let dir = TempDir::new("autostart-rewrite");
        let file = dir.join(DESKTOP_FILE);
        write_entry(&file, &desktop_entry(Path::new("/old/worker"), None)).unwrap();
        let wanted = desktop_entry(Path::new("/new/worker"), None);
        let written = std::cell::Cell::new(0);
        let start = || {
            sync_with(
                true,
                || file_holds(&file, &wanted),
                || {
                    written.set(written.get() + 1);
                    write_entry(&file, &wanted)
                },
                || panic!("the setting is on"),
            )
        };
        start().unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), wanted);
        start().unwrap();
        assert_eq!(written.get(), 1, "a current entry is left alone");
        sync_with(
            false,
            || panic!("no look before a removal"),
            || panic!("nothing is written"),
            || remove_entry(&file),
        )
        .unwrap();
        assert!(!file.exists());
        let window = include_str!("../gui/app.rs");
        assert!(window.contains("sync_autostart(backend.writes().local());"));
        // The queued job reads the setting when it runs, so an older choice is never written
        // back.
        assert!(window.contains("autostart::sync(window_settings().start_at_login)"));
    }

    /// The program path is taken when the run starts, before an update can replace the
    /// program, and never carries the mark of a deleted file.
    #[test]
    fn the_program_path_is_resolved_at_start_without_the_deleted_mark() {
        set_config(None);
        let kept = PROGRAM.get().expect("resolved at start").as_ref();
        assert!(
            !kept
                .expect("a path")
                .display()
                .to_string()
                .contains("(deleted)")
        );
        let current = Ok(PathBuf::from("/usr/bin/pleochroma-worker (deleted)"));
        assert_eq!(
            program_path_from(None, current),
            Ok(PathBuf::from("/usr/bin/pleochroma-worker"))
        );
    }

    #[test]
    fn an_app_image_is_started_through_the_file_the_user_keeps() {
        // The mounted copy changes at every start; the variable names the file that lasts.
        let mounted = Ok(PathBuf::from(
            "/tmp/.mount_pleoABC123/usr/bin/pleochroma-worker",
        ));
        let exe = program_path_from(Some("/home/a/Pleochroma.AppImage".into()), mounted).unwrap();
        assert_eq!(exe, PathBuf::from("/home/a/Pleochroma.AppImage"));
        let text = desktop_entry(&exe, None);
        assert!(
            text.contains("\nExec=/home/a/Pleochroma.AppImage --minimized\n"),
            "{text}"
        );
    }

    #[test]
    fn an_empty_app_image_variable_is_ignored_and_a_plain_path_is_kept() {
        let plain = Ok(PathBuf::from("/opt/pw/worker"));
        let exe = program_path_from(Some(std::ffi::OsString::new()), plain.clone()).unwrap();
        assert_eq!(exe, PathBuf::from("/opt/pw/worker"));
        assert_eq!(program_path_from(None, plain).unwrap(), exe);
        // A folder that merely contains the words keeps them.
        let odd = Ok(PathBuf::from("/opt/(deleted) files/worker"));
        assert_eq!(
            program_path_from(None, odd).unwrap(),
            PathBuf::from("/opt/(deleted) files/worker")
        );
    }

    #[test]
    fn an_unknown_program_path_is_an_error_in_plain_words() {
        let error = program_path_from(None, Err("no such thing".to_owned())).unwrap_err();
        assert!(
            error.contains("own path") && error.contains("no such thing"),
            "{error}"
        );
    }

    #[test]
    fn the_entry_files_have_their_own_names() {
        assert_eq!(DESKTOP_FILE, "pleochroma-coordinator.desktop");
        assert_eq!(AGENT_LABEL, "com.pleochroma.coordinator");
    }

    #[test]
    fn write_and_remove_round_trip_in_a_folder() {
        let dir = TempDir::new("autostart-round-trip");
        let file = dir.join("autostart").join(DESKTOP_FILE);
        write_entry(&file, "text").unwrap();
        assert!(file.exists());
        remove_entry(&file).unwrap();
        remove_entry(&file).unwrap();
        assert!(!file.exists());
    }

    #[test]
    fn write_entry_replaces_the_file_whole_and_leaves_no_temporary_file() {
        let dir = TempDir::new("autostart-atomic");
        let file = dir.join("autostart").join(DESKTOP_FILE);
        write_entry(&file, "first entry, the longer text").unwrap();
        write_entry(&file, "second").unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "second");
        let names: Vec<_> = std::fs::read_dir(file.parent().unwrap())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(names, [std::ffi::OsString::from(DESKTOP_FILE)]);
    }

    #[test]
    fn write_entry_names_the_file_when_it_cannot_write() {
        let dir = TempDir::new("autostart-blocked");
        // A file where the folder should be: the folder cannot be created.
        let blocker = dir.join("autostart");
        std::fs::write(&blocker, "x").unwrap();
        let error = write_entry(&blocker.join(DESKTOP_FILE), "text").unwrap_err();
        assert!(error.contains(DESKTOP_FILE), "{error}");
    }
}
