//! Attaching a headless run of the Windows-subsystem program to the console of its parent.
//!
//! A Windows-subsystem program (the default Windows build, `windows_subsystem = "windows"`) is
//! not attached to the console of the process that started it. Console control events (Ctrl-C,
//! Ctrl-Break, closing the window) go only to the processes attached to a console, so a headless
//! `serve` or `join` started through the console twin (`pleochroma-worker.com`) never got Ctrl-C:
//! the twin answered it as handled and the program kept running.
//!
//! The fix is one call before any Ctrl-C handler is installed: `AttachConsole` with
//! `ATTACH_PARENT_PROCESS`. [`run_after_attach`] is that order as code: it attaches, then runs
//! the body that installs the handlers. A window run does not attach (a window has no use for a
//! console, and a console window flashing up behind it would be wrong).
//!
//! Attaching only makes the control events arrive. The standard handles of the process are the
//! ones the twin passed on at start; this module does not change them.
//!
//! Which results are a problem:
//! - attached: the normal case, nothing to say;
//! - already attached (`ERROR_ACCESS_DENIED`: a console-subsystem build, or a program that
//!   already has a console): the goal is met, not an error;
//! - no console to attach to (the parent has none: a double-click, a service, a detached
//!   start): nothing to do, not an error;
//! - any other failure: the run goes on without Ctrl-C from the terminal and a warning says so.
//!
//! The decisions are pure and take the console through [`ParentConsole`], so the tests run on
//! every platform. The one call that touches Windows is in [`SystemConsole`].

/// `ERROR_ACCESS_DENIED`: `AttachConsole` refuses because the process already has a console.
const ERROR_ACCESS_DENIED: u32 = 5;
/// `ERROR_INVALID_HANDLE`: the parent process has no console.
const ERROR_INVALID_HANDLE: u32 = 6;
/// `ERROR_GEN_FAILURE`: the parent process has no console (the other way Windows says it).
const ERROR_GEN_FAILURE: u32 = 31;
/// `ERROR_INVALID_PARAMETER`: the parent process no longer exists.
const ERROR_INVALID_PARAMETER: u32 = 87;

/// What one attempt to attach to the console of the parent did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttachOutcome {
    /// The process is now attached to the console of its parent.
    Attached,
    /// This platform or build has no console to attach to (not Windows, or a build that keeps
    /// its own console).
    NotApplicable,
    /// The system refused with this error code.
    Refused(u32),
}

/// The console of the parent process, as far as this module needs it.
pub trait ParentConsole {
    /// Attaches this process to the console of its parent.
    fn attach_to_parent(&self) -> AttachOutcome;
}

/// What the start-up did about the console, for the log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConsoleStep {
    /// A window run: nothing was attached.
    Skipped,
    /// There is no console to attach to on this platform or build.
    NotApplicable,
    /// Attached to the console of the parent: Ctrl-C and Ctrl-Break now reach this process.
    Attached,
    /// Already attached to a console: nothing to do.
    AlreadyAttached,
    /// The parent has no console (started by a double-click, a service or detached): nothing
    /// to attach to, and no terminal to press Ctrl-C in.
    NoParentConsole,
    /// The system refused for another reason (the error code).
    Failed(u32),
}

impl ConsoleStep {
    /// The warning for a step that really failed; `None` for every step that is fine, the
    /// already-attached and no-parent-console cases included.
    #[must_use]
    pub fn warning(&self) -> Option<String> {
        match self {
            Self::Failed(code) => Some(format!(
                "could not attach to the console of the parent (error {code}); Ctrl-C in the \
                 terminal may not reach this program -- stop it with kill or the task manager"
            )),
            _ => None,
        }
    }
}

/// Reads the system's answer of one attach attempt.
#[must_use]
pub const fn step_for(outcome: AttachOutcome) -> ConsoleStep {
    match outcome {
        AttachOutcome::Attached => ConsoleStep::Attached,
        AttachOutcome::NotApplicable => ConsoleStep::NotApplicable,
        AttachOutcome::Refused(ERROR_ACCESS_DENIED) => ConsoleStep::AlreadyAttached,
        AttachOutcome::Refused(
            ERROR_INVALID_HANDLE | ERROR_GEN_FAILURE | ERROR_INVALID_PARAMETER,
        ) => ConsoleStep::NoParentConsole,
        AttachOutcome::Refused(code) => ConsoleStep::Failed(code),
    }
}

/// Runs `body` after the console step of this run.
///
/// A headless run (`window` false) attaches to the console of its parent first, a window run does not attach at all. `body` is where the
/// Ctrl-C handlers get installed, so they never exist before the attach.
///
/// The step is passed to `body` so the caller can log it once its log is up.
pub fn run_after_attach<R>(
    window: bool,
    console: &dyn ParentConsole,
    body: impl FnOnce(ConsoleStep) -> R,
) -> R {
    let step = if window {
        ConsoleStep::Skipped
    } else {
        step_for(console.attach_to_parent())
    };
    body(step)
}

/// The real console of this process: on a Windows build with a window, `AttachConsole`; on
/// every other platform or build there is nothing to attach to.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemConsole;

#[cfg(all(windows, feature = "gui"))]
mod system {
    use super::{AttachOutcome, ParentConsole, SystemConsole};
    // `ATTACH_PARENT_PROCESS`: the process id `(DWORD)-1` names the parent.
    use windows_sys::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};

    impl ParentConsole for SystemConsole {
        fn attach_to_parent(&self) -> AttachOutcome {
            // SAFETY: `AttachConsole` takes a process id by value and no pointer; the special
            // id `ATTACH_PARENT_PROCESS` is documented for it. It has no precondition and
            // fails harmlessly when the process already has a console.
            let attached = unsafe { AttachConsole(ATTACH_PARENT_PROCESS) } != 0;
            if attached {
                return AttachOutcome::Attached;
            }
            let code = std::io::Error::last_os_error().raw_os_error();
            AttachOutcome::Refused(code.and_then(|c| u32::try_from(c).ok()).unwrap_or(0))
        }
    }
}

#[cfg(not(all(windows, feature = "gui")))]
impl ParentConsole for SystemConsole {
    fn attach_to_parent(&self) -> AttachOutcome {
        AttachOutcome::NotApplicable
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    /// A console that records every call into a shared log, and answers what it was told.
    struct FakeConsole<'a> {
        log: &'a RefCell<Vec<&'static str>>,
        answer: AttachOutcome,
    }

    impl ParentConsole for FakeConsole<'_> {
        fn attach_to_parent(&self) -> AttachOutcome {
            self.log.borrow_mut().push("attach");
            self.answer
        }
    }

    /// The attach comes before the Ctrl-C handler is installed. The body stands for the
    /// code that installs the handler; it must see the attach already done.
    #[test]
    fn a_headless_run_attaches_to_the_parent_console_before_the_handler_is_installed() {
        let log = RefCell::new(Vec::new());
        let console = FakeConsole {
            log: &log,
            answer: AttachOutcome::Attached,
        };
        let step = run_after_attach(false, &console, |step| {
            log.borrow_mut().push("install handler");
            step
        });
        assert_eq!(*log.borrow(), ["attach", "install handler"]);
        assert_eq!(step, ConsoleStep::Attached);
    }

    /// A window has no use for a console: it never attaches, and its body still runs.
    #[test]
    fn a_window_run_does_not_attach_to_the_console() {
        let log = RefCell::new(Vec::new());
        let console = FakeConsole {
            log: &log,
            answer: AttachOutcome::Attached,
        };
        let step = run_after_attach(true, &console, |step| {
            log.borrow_mut().push("body");
            step
        });
        assert_eq!(*log.borrow(), ["body"]);
        assert_eq!(step, ConsoleStep::Skipped);
    }

    /// `AttachConsole` on a process that already has a console fails with "access
    /// denied". The goal is met; the run goes on and nothing is warned.
    #[test]
    fn an_attach_that_fails_because_the_console_is_already_attached_is_not_an_error() {
        let log = RefCell::new(Vec::new());
        let console = FakeConsole {
            log: &log,
            answer: AttachOutcome::Refused(ERROR_ACCESS_DENIED),
        };
        let ran = run_after_attach(false, &console, |step| {
            assert_eq!(step, ConsoleStep::AlreadyAttached);
            assert_eq!(step.warning(), None);
            true
        });
        assert!(ran, "the body runs after a refused attach");
    }

    /// A parent without a console (double-click, service) is nothing to warn about either; any
    /// other refusal is a warning that names the error code.
    #[test]
    fn only_an_unexpected_refusal_is_warned_about() {
        for code in [
            ERROR_INVALID_HANDLE,
            ERROR_GEN_FAILURE,
            ERROR_INVALID_PARAMETER,
        ] {
            let step = step_for(AttachOutcome::Refused(code));
            assert_eq!(step, ConsoleStep::NoParentConsole, "error {code}");
            assert_eq!(step.warning(), None, "error {code}");
        }
        assert_eq!(step_for(AttachOutcome::NotApplicable).warning(), None);
        assert_eq!(step_for(AttachOutcome::Attached).warning(), None);
        let step = step_for(AttachOutcome::Refused(1234));
        assert_eq!(step, ConsoleStep::Failed(1234));
        let warning = step.warning().expect("a failed attach is warned about");
        assert!(warning.contains("1234"), "{warning}");
    }

    /// On this platform the system console has nothing to attach to unless it is a Windows
    /// build with a window: the answer is never a refusal that would warn.
    #[test]
    #[cfg(not(windows))]
    fn the_system_console_off_windows_has_nothing_to_attach() {
        assert_eq!(
            SystemConsole.attach_to_parent(),
            AttachOutcome::NotApplicable
        );
    }
}
