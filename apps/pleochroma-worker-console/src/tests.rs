//! The decisions of the console launcher: the job's order and failure rules, the choice of the
//! program, the nested-launcher guard and the "window or command" line. Every test runs on
//! every platform; none starts a program.

#[cfg(unix)]
use super::target_on_disk;
use super::{
    JOB_KILL_ON_CLOSE, JobLauncher, check_not_nested, head_of, is_console_program, pick_target,
    requests_window, run_child_in_job, same_file, starts_detached, target_stem,
};
use std::{
    cell::RefCell,
    ffi::{OsStr, OsString},
    io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU32, Ordering},
};

/// A folder of its own under the system's temporary folder, removed when it is dropped.
struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let path = std::env::temp_dir().join(format!(
            "pleochroma-console-{label}-{}-{}",
            std::process::id(),
            COUNT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&path).expect("the test folder can be made");
        Self(path)
    }

    fn join(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A launcher that records every call and fails where it is told to.
struct FakeLauncher {
    log: RefCell<Vec<String>>,
    fail_create: bool,
    fail_assign: bool,
    fail_spawn: bool,
}

impl FakeLauncher {
    fn new() -> Self {
        Self {
            log: RefCell::new(Vec::new()),
            fail_create: false,
            fail_assign: false,
            fail_spawn: false,
        }
    }

    fn note(&self, entry: impl Into<String>) {
        self.log.borrow_mut().push(entry.into());
    }
}

impl JobLauncher for FakeLauncher {
    type Job = ();
    type Child = ();

    fn create_job(&self, limit_flags: u32) -> io::Result<()> {
        self.note(format!("create {limit_flags:#x}"));
        if self.fail_create {
            return Err(io::Error::other("no job"));
        }
        Ok(())
    }

    fn spawn(&self) -> io::Result<()> {
        self.note("spawn");
        if self.fail_spawn {
            return Err(io::Error::other("no program"));
        }
        Ok(())
    }

    fn assign(&self, (): &(), (): &()) -> io::Result<()> {
        self.note("assign");
        if self.fail_assign {
            return Err(io::Error::other("refused"));
        }
        Ok(())
    }

    fn wait(&self, (): &mut ()) -> io::Result<i32> {
        self.note("wait");
        Ok(7)
    }
}

/// The child can never outlive the twin. The twin asks for a job object whose limit is
/// kill-on-close (the Windows value `0x2000`), starts the child, puts it in the job, and only
/// then waits for it.
#[test]
fn the_child_is_started_in_a_kill_on_close_job_before_the_twin_waits() {
    assert_eq!(JOB_KILL_ON_CLOSE, 0x2000);
    let launcher = FakeLauncher::new();
    let mut warnings = Vec::new();
    let code = run_child_in_job(&launcher, &mut |text| warnings.push(text.to_owned()));
    assert_eq!(code.unwrap(), 7, "the child's exit code comes back");
    assert_eq!(
        *launcher.log.borrow(),
        ["create 0x2000", "spawn", "assign", "wait"]
    );
    assert!(warnings.is_empty(), "{warnings:?}");
}

/// A job object that cannot be created does not stop the command. The child
/// still runs, the exit code comes back, and one warning says it can outlive the twin.
#[test]
fn a_failed_job_creation_still_runs_the_child_and_warns() {
    let launcher = FakeLauncher {
        fail_create: true,
        ..FakeLauncher::new()
    };
    let mut warnings = Vec::new();
    let code = run_child_in_job(&launcher, &mut |text| warnings.push(text.to_owned()));
    assert_eq!(code.unwrap(), 7);
    assert_eq!(*launcher.log.borrow(), ["create 0x2000", "spawn", "wait"]);
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains("outlive"), "{warnings:?}");
}

/// A child that cannot be put in the job is also a warning, not a failure.
#[test]
fn a_failed_assignment_still_waits_for_the_child_and_warns() {
    let launcher = FakeLauncher {
        fail_assign: true,
        ..FakeLauncher::new()
    };
    let mut warnings = Vec::new();
    let code = run_child_in_job(&launcher, &mut |text| warnings.push(text.to_owned()));
    assert_eq!(code.unwrap(), 7);
    assert_eq!(
        *launcher.log.borrow(),
        ["create 0x2000", "spawn", "assign", "wait"]
    );
    assert_eq!(warnings.len(), 1, "{warnings:?}");
}

/// The twin's docs say what a bare line assumes about the sibling, and that the
/// child is held by a kill-on-close job and attaches to the console itself.
#[test]
fn the_module_docs_state_what_the_twin_assumes_and_how_the_child_is_held() {
    let source = include_str!("main.rs");
    assert!(source.contains("beside a build\n//! without `gui`"));
    assert!(source.contains("AttachConsole(ATTACH_PARENT_PROCESS)"));
    assert!(source.contains("JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE"));
    // Split, so this test's own text does not contain the old claim it looks for.
    let old_claim = concat!("Ctrl-C reaches the child ", "through the shared console.");
    assert!(!source.contains(old_claim), "the old claim is gone");
}

/// A program that cannot be started is the one real error: no assign, no wait.
#[test]
fn a_program_that_cannot_start_is_an_error_without_assign_or_wait() {
    let launcher = FakeLauncher {
        fail_spawn: true,
        ..FakeLauncher::new()
    };
    let result = run_child_in_job(&launcher, &mut |_| {});
    assert!(result.is_err());
    assert_eq!(*launcher.log.borrow(), ["create 0x2000", "spawn"]);
}

/// A file system that ignores case, as NTFS does by default.
fn same_ignoring_case(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}

/// The twin copied to a name without `-console` and started with another case
/// (`pw.EXE` for `pw.exe`) must not choose itself. By file identity `named` is the launcher,
/// so the plain program name is the target.
#[test]
fn a_launcher_started_in_another_case_does_not_choose_itself() {
    let me = Path::new("C:/tools/pw.EXE");
    let chosen = pick_target(me, "pw", ".exe", &|_| true, &same_ignoring_case).unwrap();
    assert_eq!(chosen, PathBuf::from("C:/tools/pleochroma-worker.exe"));
    assert!(!same_ignoring_case(&chosen, me));
}

/// With the sibling present and different, it is the target; the plain name is the fallback
/// and a launcher that carries that name itself is refused.
#[test]
fn the_sibling_is_chosen_unless_it_is_the_launcher() {
    let me = Path::new("C:/tools/pleochroma-worker-console.exe");
    let same = |a: &Path, b: &Path| a == b;
    let chosen = pick_target(me, "pleochroma-worker-console", ".exe", &|_| true, &same).unwrap();
    assert_eq!(chosen, PathBuf::from("C:/tools/pleochroma-worker.exe"));

    let itself = Path::new("C:/tools/pleochroma-worker.exe");
    let err = pick_target(itself, "pleochroma-worker", ".exe", &|_| true, &same).unwrap_err();
    assert!(err.to_string().contains("own name"), "{err}");

    // No file of the launcher's own name: the plain program name, found or not.
    let renamed = Path::new("C:/tools/pw.com");
    let chosen = pick_target(renamed, "pw", ".exe", &|_| false, &same).unwrap();
    assert_eq!(chosen, PathBuf::from("C:/tools/pleochroma-worker.exe"));
}

/// A launcher started by a launcher stops; the first one is not stopped.
#[test]
fn a_launcher_started_by_a_launcher_stops_with_an_error() {
    assert!(check_not_nested(None).is_ok());
    let err = check_not_nested(Some(OsStr::new("1"))).unwrap_err();
    assert!(err.to_string().contains("another launcher"), "{err}");
}

/// File identity, not spelling: a path with a detour through `.` is the same file,
/// another file is not, and a path that does not exist is only itself.
#[test]
fn same_file_compares_files_not_spellings() {
    let dir = TempDir::new("same-file");
    let one = dir.join("one.exe");
    let two = dir.join("two.exe");
    std::fs::write(&one, b"1").unwrap();
    std::fs::write(&two, b"2").unwrap();

    assert!(same_file(&one, &one));
    assert!(same_file(&one, &dir.0.join(".").join("one.exe")));
    assert!(!same_file(&one, &two));
    assert!(!same_file(&one, &dir.join("missing.exe")));
    assert!(same_file(
        &dir.join("missing.exe"),
        &dir.join("missing.exe")
    ));
}

/// On a case-insensitive file system the name as the shell typed it is the file.
#[cfg(windows)]
#[test]
fn same_file_ignores_the_case_of_a_name_on_windows() {
    let dir = TempDir::new("same-file-case");
    let lower = dir.join("pw.exe");
    std::fs::write(&lower, b"1").unwrap();
    assert!(same_file(&lower, &dir.join("PW.EXE")));
}

/// The launcher starts the program of its own name: a release `.com` beside its `.exe`, a
/// renamed download beside its renamed program, and a build output without `-console`.
#[test]
fn the_launcher_starts_the_program_of_its_own_name() {
    assert_eq!(target_stem("pleochroma-worker"), "pleochroma-worker");
    assert_eq!(
        target_stem("pleochroma-worker-windows-scalar-gpu"),
        "pleochroma-worker-windows-scalar-gpu"
    );
    assert_eq!(
        target_stem("pleochroma-worker-console"),
        "pleochroma-worker"
    );
    assert_eq!(
        target_stem("pleochroma-worker-console-win-avx2-gpu"),
        "pleochroma-worker-win-avx2-gpu"
    );
}

fn args(items: &[&str]) -> Vec<OsString> {
    items.iter().map(OsString::from).collect()
}

#[test]
fn a_bare_line_asks_for_the_window() {
    assert!(requests_window(&[]));
    assert!(requests_window(&args(&["--minimized"])));
    assert!(requests_window(&args(&[
        "--config",
        "x.toml",
        "--minimized"
    ])));
    assert!(requests_window(&args(&["--config=x.toml"])));
    assert!(requests_window(&args(&["--no-update-check"])));
}

#[test]
fn a_command_or_help_is_waited_for() {
    assert!(!requests_window(&args(&["--headless", "serve"])));
    assert!(!requests_window(&args(&["serve"])));
    assert!(!requests_window(&args(&["--help"])));
    assert!(!requests_window(&args(&["--version"])));
    assert!(!requests_window(&args(&["--minimized", "cert", "init"])));
}

/// The start of an executable whose header names `subsystem`.
fn pe_head(subsystem: u16) -> Vec<u8> {
    let mut head = vec![0_u8; 0x200];
    head[..2].copy_from_slice(b"MZ");
    head[0x3C..0x40].copy_from_slice(&0x80_u32.to_le_bytes());
    head[0x80..0x84].copy_from_slice(b"PE\0\0");
    head[0x80 + 92..0x80 + 94].copy_from_slice(&subsystem.to_le_bytes());
    head
}

/// Beside a program built for the console (it has no window) a bare line is waited for,
/// so the page it prints is not lost; beside a program with a window it is started detached.
#[test]
fn a_bare_line_beside_a_console_program_is_waited_for() {
    assert!(!starts_detached(&[], &pe_head(3)));
    assert!(starts_detached(&[], &pe_head(2)));
    assert!(starts_detached(&[], b"not a program"));
    assert!(!starts_detached(&args(&["serve"]), &pe_head(2)));
}

/// The subsystem is read from the sibling on disk.
#[test]
fn the_head_of_the_program_on_disk_is_what_decides() {
    let dir = TempDir::new("subsystem");
    let path = dir.join("worker.exe");
    std::fs::write(&path, pe_head(3)).unwrap();
    assert!(is_console_program(&head_of(&path)));
    assert!(!is_console_program(&head_of(&dir.join("missing.exe"))));
}

/// With the real file system, a second name of this very file is not chosen, so the
/// launcher never starts itself; another file of its own name is.
#[cfg(unix)]
#[test]
fn a_second_name_of_the_launcher_is_never_chosen() {
    let dir = TempDir::new("second-name");
    let me = dir.join("pw.bin");
    std::fs::write(&me, b"launcher").unwrap();
    std::os::unix::fs::symlink(&me, dir.join("pw.exe")).unwrap();
    let chosen = target_on_disk(&me, "pw", ".exe").unwrap();
    assert_eq!(chosen, dir.join("pleochroma-worker.exe"));
    std::fs::write(dir.join("other.exe"), b"program").unwrap();
    let chosen = target_on_disk(&me, "other", ".exe").unwrap();
    assert_eq!(chosen, dir.join("other.exe"));
}

/// A `--config` without a value is an error the program reports itself (exit status 2).
#[test]
fn a_config_flag_without_a_value_is_waited_for() {
    assert!(!requests_window(&args(&["--config"])));
    assert!(!requests_window(&args(&["--config", "--minimized"])));
    assert!(!requests_window(&args(&["--config="])));
    assert!(!requests_window(&args(&["--minimized", "--config"])));
    assert!(!requests_window(&args(&["--radv-workaround"])));
}
