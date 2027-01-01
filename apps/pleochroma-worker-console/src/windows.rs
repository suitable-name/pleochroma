//! The Windows system calls of the launcher, through the typed `windows-sys` bindings: the
//! console handler that keeps the launcher alive through Ctrl-C, and the job object that ends
//! the child with the launcher.

use super::{JOB_KILL_ON_CLOSE, JobLauncher, NESTED_GUARD};
use std::{
    ffi::{OsString, c_void},
    io,
    os::windows::io::AsRawHandle,
    path::Path,
    process::{Child, Command},
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, HANDLE},
    System::{
        Console::SetConsoleCtrlHandler,
        JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
            SetInformationJobObject,
        },
    },
};

/// The launcher's own copy of the limit flag (the tests run on every platform) is the system's.
const _: () = assert!(JOB_KILL_ON_CLOSE == JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE);

/// Answers Ctrl-C (0) and Ctrl-Break (1) with "handled"; close, logoff and shutdown
/// events keep their default.
unsafe extern "system" fn handler(event: u32) -> i32 {
    i32::from(event <= 1)
}

/// Keeps this launcher alive through Ctrl-C and Ctrl-Break (the child gets them from the
/// shared console and decides what to do).
///
/// Installs [`handler`] for this process. Unlike "ignore Ctrl-C", a registered handler is not
/// inherited, so the child keeps its own Ctrl-C behavior.
pub fn keep_alive_on_ctrl_c() {
    // SAFETY: `handler` is a valid `HandlerRoutine` for the life of the process and does
    // nothing but compare an integer.
    if unsafe { SetConsoleCtrlHandler(Some(handler), 1) } == 0 {
        eprintln!(
            "warning: could not keep this launcher alive through Ctrl-C ({}); a Ctrl-C ends it \
             before the program has stopped",
            io::Error::last_os_error()
        );
    }
}

/// A job object handle, closed on drop.
pub struct JobHandle(HANDLE);

impl Drop for JobHandle {
    fn drop(&mut self) {
        // SAFETY: the handle came from `CreateJobObjectW`, is owned by this value alone and
        // is closed exactly once, here. A failed close leaves nothing to do but end.
        unsafe {
            CloseHandle(self.0);
        }
    }
}

/// Starts `target` with `args` and the nested-launcher guard, in a job of its own.
pub struct SystemLauncher<'a> {
    pub target: &'a Path,
    pub args: &'a [OsString],
}

impl JobLauncher for SystemLauncher<'_> {
    type Job = JobHandle;
    type Child = Child;

    fn create_job(&self, limit_flags: u32) -> io::Result<JobHandle> {
        // SAFETY: both arguments may be null (no security attributes, no name); the call
        // returns a new handle or null.
        let handle = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        let job = JobHandle(handle);
        // SAFETY: the structure is plain data of integers; all zero is a valid value of it.
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
        limits.BasicLimitInformation.LimitFlags = limit_flags;
        let size = u32::try_from(size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>())
            .map_err(|_| io::Error::other("the job limit structure is too large"))?;
        // SAFETY: `job.0` is a valid job handle; `limits` is a live, correctly laid out
        // `JOBOBJECT_EXTENDED_LIMIT_INFORMATION` of `size` bytes for the whole call.
        let set = unsafe {
            SetInformationJobObject(
                job.0,
                JobObjectExtendedLimitInformation,
                std::ptr::from_ref(&limits).cast::<c_void>(),
                size,
            )
        };
        if set == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(job)
    }

    fn spawn(&self) -> io::Result<Child> {
        Command::new(self.target)
            .args(self.args)
            .env(NESTED_GUARD, "1")
            .spawn()
    }

    fn assign(&self, job: &JobHandle, child: &Child) -> io::Result<()> {
        // SAFETY: both handles are valid for the call: the job is owned by `job`, the
        // process handle by `child`, which outlives the call.
        let assigned = unsafe { AssignProcessToJobObject(job.0, child.as_raw_handle()) };
        if assigned == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    fn wait(&self, child: &mut Child) -> io::Result<i32> {
        // A child ended by a signal-like fault has no code on some systems: report failure.
        child.wait().map(|status| status.code().unwrap_or(1))
    }
}
