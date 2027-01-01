//! `pleochroma-worker-console`: the console twin of `pleochroma-worker`.
//!
//! A Windows-subsystem program has no console, so a terminal returns its prompt at once and
//! it loses stdout and its exit code. This tiny launcher is built as a console program. It
//! finds the sibling program (see [`target_stem`]: the same name, `.exe`), runs it with the
//! same arguments and standard streams, waits for it and returns its exit code. Packaging
//! renames this binary to the worker's name with `.com` (`pleochroma-worker.com`, or
//! `pleochroma-worker-windows-scalar-gpu.com` beside `pleochroma-worker-windows-scalar-gpu.exe`),
//! so that `cmd` and PowerShell (which try `.COM` before `.EXE`) start it when someone types
//! the program's name.
//!
//! The arguments pass through unchanged; this launcher never adds `--headless`. A line with
//! a command (or `--headless`, `--help`, `--version`) is waited for. A bare line (nothing
//! or only `--minimized`, `--config <file>`, `--no-update-check`, `--radv-workaround <v>`)
//! asks for the window: the program is started detached, so the prompt returns, and this
//! launcher exits with 0. The exception is a sibling built for the console: beside a build
//! without `gui` (`cargo build --no-default-features` builds both programs) the program has no
//! window and prints its root help page for a bare line, so that line is waited for like any
//! other and the page reaches the terminal. Which of the two the sibling is comes from the
//! subsystem field of its `PE` header.
//!
//! Ctrl-C reaches the child because the child attaches itself to this console. The child is a
//! Windows-subsystem program, which Windows does not attach to the console of its parent, and
//! console control events go only to attached processes; so a headless run of the program calls
//! `AttachConsole(ATTACH_PARENT_PROCESS)` before it installs its own Ctrl-C handler
//! (`pleochroma_worker::cli::run_after_attach`). This launcher answers Ctrl-C and Ctrl-Break
//! itself with "handled", so it stays alive until the child has stopped and then returns the
//! child's exit code.
//!
//! The child never outlives this launcher: it is started in a job object with
//! `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`, so when the launcher ends for any reason (the console
//! window is closed, the launcher is killed) Windows ends the child with it. When the job
//! object cannot be created or the child cannot be put in it, the launcher still runs the
//! child, prints a warning on standard error, and the child can then outlive the launcher as it
//! did before. The child is put in the job just after it starts, so a grandchild it starts in
//! that first instant is not covered.
//!
//! The launcher never starts itself. It compares files, not spellings (`pw.EXE` and `pw.exe` are
//! one file on Windows), and it sets `PLEOCHROMA_CONSOLE_TWIN` on the program it starts: a
//! launcher that finds the variable already set stops with an error.
//!
//! On other platforms the launcher replaces itself with the sibling program (`exec`), a plain
//! pass-through. It is its own package, so that the workspace lints, clippy and the tests run
//! over it like over every other program.
//!
//! The decision "bare line or command" repeats `pleochroma_worker::cli::requests_window`
//! on purpose: this launcher must not link the whole worker crate. Keep the two in step.

#[cfg(windows)]
mod windows;

use std::{
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
    process::{Command, exit},
};

/// File name of the program this launcher starts when its own name gives none, without the
/// platform suffix.
const TARGET_NAME: &str = "pleochroma-worker";

/// The file name, without the platform suffix, of the program a launcher called `own_stem`
/// starts: its own name with the first `-console` taken out. So `pleochroma-worker.com`
/// starts `pleochroma-worker.exe`, a download renamed to
/// `pleochroma-worker-windows-scalar-gpu.com` starts `pleochroma-worker-windows-scalar-gpu.exe`,
/// and the build outputs `pleochroma-worker-console` and `pleochroma-worker-console-win-…` start
/// `pleochroma-worker` and `pleochroma-worker-win-…`.
fn target_stem(own_stem: &str) -> String {
    own_stem.replacen("-console", "", 1)
}

/// The environment variable this launcher sets on the program it starts. A launcher that finds
/// it set was started by another launcher: it refuses to go on, so two copies that name each
/// other end with an error instead of an endless chain of processes.
const NESTED_GUARD: &str = "PLEOCHROMA_CONSOLE_TWIN";

/// The error of a launcher that was started by a launcher, or `Ok` when `guard` (the value of
/// [`NESTED_GUARD`]) is not set.
fn check_not_nested(guard: Option<&OsStr>) -> std::io::Result<()> {
    if guard.is_some() {
        return Err(std::io::Error::other(
            "this launcher was started by another launcher; it would only start itself again",
        ));
    }
    Ok(())
}

/// Whether `a` and `b` are the same file. The file system decides, not the spelling: paths are
/// compared after `canonicalize`, which names a file by the case it is stored with, so `pw.EXE`
/// and `pw.exe` are one file on a case-insensitive file system. A path that does not exist (it
/// cannot be this program) is compared as written.
fn same_file(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

/// Chooses the program for a launcher at `me` whose file stem is `own_stem`: the file of
/// [`target_stem`] plus `suffix` in `folder` when it exists and is not this launcher, otherwise
/// the plain [`TARGET_NAME`]. `is_file` and `same` are the file-system questions, passed in so
/// the choice is a pure decision.
fn pick_target(
    me: &Path,
    own_stem: &str,
    suffix: &str,
    is_file: &dyn Fn(&Path) -> bool,
    same: &dyn Fn(&Path, &Path) -> bool,
) -> std::io::Result<PathBuf> {
    let folder = me.parent().ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "this program has no folder to look in",
        )
    })?;
    let named = folder.join(format!("{}{suffix}", target_stem(own_stem)));
    if !same(&named, me) && is_file(&named) {
        return Ok(named);
    }
    let plain = folder.join(format!("{TARGET_NAME}{suffix}"));
    if same(&plain, me) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "this launcher carries the program's own name",
        ));
    }
    Ok(plain)
}

/// [`pick_target`] with the real file system behind its two questions.
fn target_on_disk(me: &Path, own_stem: &str, suffix: &str) -> std::io::Result<PathBuf> {
    pick_target(me, own_stem, suffix, &|path| path.is_file(), &same_file)
}

/// The path of the program next to this one: same folder, [`target_stem`] of this launcher's
/// name plus the platform's executable suffix (`.exe` on Windows). When no such file exists,
/// the plain [`TARGET_NAME`] is tried. The launcher never starts itself: "is this me" is decided
/// by file identity ([`same_file`]), and [`NESTED_GUARD`] stops a second level.
fn sibling() -> std::io::Result<PathBuf> {
    check_not_nested(std::env::var_os(NESTED_GUARD).as_deref())?;
    let me = std::env::current_exe()?;
    let own_stem = me
        .file_stem()
        .and_then(OsStr::to_str)
        .unwrap_or(TARGET_NAME);
    target_on_disk(&me, own_stem, std::env::consts::EXE_SUFFIX)
}

/// Whether `args` ask for the window rather than a command. A non-text argument counts as
/// a command.
#[cfg(any(windows, test))]
fn requests_window(args: &[OsString]) -> bool {
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let Some(arg) = arg.to_str() else {
            return false;
        };
        match arg {
            "--headless" | "-h" | "--help" | "-V" | "--version" | "--config=" => {
                return false;
            }
            "--minimized" | "--no-update-check" => {}
            // These two take a value: skip it. Without one the program refuses the line with
            // its own message and exit status 2, so this is a command to wait for, not a window.
            "--config" => match args.next().and_then(|value| value.to_str()) {
                Some(value) if !value.starts_with('-') => {}
                _ => return false,
            },
            "--radv-workaround" => {
                if args.next().is_none() {
                    return false;
                }
            }
            other if other.starts_with("--config=") || other.starts_with("--radv-workaround=") => {}
            _ => return false,
        }
    }
    true
}

/// `IMAGE_SUBSYSTEM_WINDOWS_CUI`: what the header of a Windows console program says.
#[cfg(any(windows, test))]
const CONSOLE_SUBSYSTEM: u16 = 3;

/// How much of the sibling is read to find its subsystem: the headers stand at the start.
#[cfg(any(windows, test))]
const HEAD_BYTES: u64 = 4096;

/// The `N` bytes of `head` from `at`, if it holds them.
#[cfg(any(windows, test))]
fn bytes_at<const N: usize>(head: &[u8], at: usize) -> Option<[u8; N]> {
    head.get(at..)?.first_chunk::<N>().copied()
}

/// Whether `head`, the start of an executable, is that of a Windows console program.
///
/// The offset of the `PE` header stands at `0x3C`; the subsystem field is 92 bytes into that
/// header. Anything that is not a readable `PE` header is not a console program.
#[cfg(any(windows, test))]
fn is_console_program(head: &[u8]) -> bool {
    let subsystem = || -> Option<u16> {
        let header = usize::try_from(u32::from_le_bytes(bytes_at(head, 0x3C)?)).ok()?;
        let is_pe = bytes_at(head, 0) == Some(*b"MZ") && bytes_at(head, header) == Some(*b"PE\0\0");
        is_pe.then_some(())?;
        Some(u16::from_le_bytes(bytes_at(head, header.checked_add(92)?)?))
    };
    subsystem() == Some(CONSOLE_SUBSYSTEM)
}

/// The first [`HEAD_BYTES`] of `path`; empty when they cannot be read, and then the start of
/// the program reports why.
#[cfg(any(windows, test))]
fn head_of(path: &Path) -> Vec<u8> {
    use std::io::Read as _;

    let mut head = Vec::new();
    if let Ok(file) = std::fs::File::open(path)
        && file.take(HEAD_BYTES).read_to_end(&mut head).is_err()
    {
        head.clear();
    }
    head
}

/// Whether the program is started detached: a line that asks for the window, and a sibling that
/// has one. A console program prints a page for such a line, which has to reach the terminal.
#[cfg(any(windows, test))]
fn starts_detached(args: &[OsString], sibling_head: &[u8]) -> bool {
    requests_window(args) && !is_console_program(sibling_head)
}

/// `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`: when the last handle of the job closes, Windows ends
/// every process in it. On Windows a compile-time check holds it equal to the system's value.
#[cfg(any(windows, test))]
const JOB_KILL_ON_CLOSE: u32 = 0x0000_2000;

/// What [`run_child_in_job`] needs from the system, so the order and the failure rules are a
/// pure decision the tests can run on any platform.
#[cfg(any(windows, test))]
trait JobLauncher {
    /// The job object (closed when dropped).
    type Job;
    /// The started program.
    type Child;
    /// Creates a job object with the limit flags `limit_flags`.
    fn create_job(&self, limit_flags: u32) -> std::io::Result<Self::Job>;
    /// Starts the program.
    fn spawn(&self) -> std::io::Result<Self::Child>;
    /// Puts the started program in the job.
    fn assign(&self, job: &Self::Job, child: &Self::Child) -> std::io::Result<()>;
    /// Waits for the program and returns its exit code (`1` when it has none).
    fn wait(&self, child: &mut Self::Child) -> std::io::Result<i32>;
}

/// Runs the program in a kill-on-close job object and returns its exit code.
///
/// The order is: create the job (asking for [`JOB_KILL_ON_CLOSE`]), start the program, put it in
/// the job, wait. The job stays open until the wait is over, so it can only close early when this
/// launcher dies, and then it takes the program with it.
///
/// A job that cannot be created, or a program that cannot be put in it, is a warning through
/// `warn`, not an error: the program still runs, as it did before there were jobs. Only a
/// program that cannot be started or waited for is an error.
#[cfg(any(windows, test))]
fn run_child_in_job<L: JobLauncher>(
    launcher: &L,
    warn: &mut dyn FnMut(&str),
) -> std::io::Result<i32> {
    let job = match launcher.create_job(JOB_KILL_ON_CLOSE) {
        Ok(job) => Some(job),
        Err(e) => {
            warn(&format!(
                "could not create a job object ({e}); the program runs without one and can \
                 outlive this launcher"
            ));
            None
        }
    };
    let mut child = launcher.spawn()?;
    if let Some(job) = &job
        && let Err(e) = launcher.assign(job, &child)
    {
        warn(&format!(
            "could not put the program in the job object ({e}); it can outlive this launcher"
        ));
    }
    let code = launcher.wait(&mut child);
    drop(job);
    code
}

#[cfg(windows)]
fn run(target: &Path, args: &[OsString]) -> ! {
    use std::{os::windows::process::CommandExt, process::Stdio};
    // `DETACHED_PROCESS`: the program does not share this console.
    use ::windows_sys::Win32::System::Threading::DETACHED_PROCESS;

    if starts_detached(args, &head_of(target)) {
        let started = Command::new(target)
            .args(args)
            .env(NESTED_GUARD, "1")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(DETACHED_PROCESS)
            .spawn();
        match started {
            Ok(_) => exit(0),
            Err(e) => fail(target, &e),
        }
    }
    windows::keep_alive_on_ctrl_c();
    let launcher = windows::SystemLauncher { target, args };
    match run_child_in_job(&launcher, &mut |text| eprintln!("warning: {text}")) {
        Ok(code) => exit(code),
        Err(e) => fail(target, &e),
    }
}

#[cfg(not(windows))]
fn run(target: &Path, args: &[OsString]) -> ! {
    use std::os::unix::process::CommandExt;

    // `exec` only returns on failure.
    let e = Command::new(target)
        .args(args)
        .env(NESTED_GUARD, "1")
        .exec();
    fail(target, &e)
}

/// Prints why the program could not be started and exits with 1.
fn fail(target: &Path, error: &std::io::Error) -> ! {
    eprintln!("error: cannot start {}: {error}", target.display());
    exit(1)
}

fn main() {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    match sibling() {
        Ok(target) => run(&target, &args),
        Err(e) => {
            eprintln!("error: cannot find pleochroma-worker next to this program: {e}");
            exit(1)
        }
    }
}

#[cfg(test)]
mod tests;
