//! Setting the system clipboard: on Windows through the system's own Unicode clipboard, elsewhere
//! through the platform's clipboard program.

#[cfg(any(not(windows), test))]
use crate::gui::child_process::console_command;
use std::io;
#[cfg(any(not(windows), test))]
use std::{
    io::Write as _,
    process::{Command, Stdio},
};
#[cfg(any(not(windows), test))]
use tracing::warn;
#[cfg(windows)]
use windows_sys::Win32::{
    Foundation::{GlobalFree, HGLOBAL},
    System::{
        DataExchange::{
            CloseClipboard, EmptyClipboard, OpenClipboard as open_clipboard, SetClipboardData,
        },
        Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock},
        Ole::CF_UNICODETEXT,
    },
};

/// Why the clipboard was not set.
#[derive(Debug)]
pub(super) enum ClipboardError {
    /// This system has no program that sets the clipboard.
    #[cfg(any(not(windows), test))]
    NoTool,
    /// Setting the clipboard was tried and failed; the text says how.
    Failed(String),
}

/// A clipboard program: its fixed arguments and environment. The text goes to its stdin.
#[cfg(any(not(windows), test))]
struct Tool {
    program: &'static str,
    args: &'static [&'static str],
    env: &'static [(&'static str, &'static str)],
}

/// `pbcopy` decodes its input by the locale, and a program started from the Finder has none.
#[cfg(any(target_os = "macos", test))]
const PBCOPY: Tool = Tool {
    program: "pbcopy",
    args: &[],
    env: &[("LC_CTYPE", "UTF-8")],
};

/// The platform's clipboard programs in the order they are tried.
#[cfg(target_os = "macos")]
const CLIPBOARD_TOOLS: &[Tool] = &[PBCOPY];
/// The platform's clipboard programs in the order they are tried. Both pass the bytes on as
/// UTF-8.
#[cfg(not(any(windows, target_os = "macos")))]
const CLIPBOARD_TOOLS: &[Tool] = &[
    Tool {
        program: "xclip",
        args: &["-selection", "clipboard"],
        env: &[],
    },
    Tool {
        program: "wl-copy",
        args: &[],
        env: &[],
    },
];

/// Builds the command for one [`Tool`].
#[cfg(any(not(windows), test))]
fn clipboard_command(tool: &Tool) -> Command {
    let mut command = console_command(tool.program);
    command.args(tool.args).envs(tool.env.iter().copied());
    command
}

/// Runs `command` with `text` on its stdin and waits for it to exit.
///
/// The clipboard tools (`xclip`, `wl-copy`, `pbcopy`) read stdin until EOF and only then exit.
/// `Child::wait` closes the child's stdin itself only while the pipe is still stored in
/// `child.stdin`; taking it out to write moves ownership here, so the handle is dropped
/// explicitly before waiting. Leaving it open makes `wait` block forever.
///
/// The child's stdout and stderr are discarded so a chatty tool can never stall on a full pipe.
///
/// # Errors
///
/// The spawn or write failure, or an error naming the exit status when the child exits
/// unsuccessfully.
#[cfg(any(not(windows), test))]
fn pipe_text_to(mut command: Command, text: &str) -> io::Result<()> {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let written = child.stdin.take().map_or_else(
        || Err(io::Error::other("the child process has no stdin pipe")),
        |mut stdin| {
            let result = stdin.write_all(text.as_bytes());
            // Closing the pipe is what tells the tool the text is complete.
            drop(stdin);
            result
        },
    );
    let status = child.wait()?;
    written?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!("exited with {status}")))
    }
}

/// Pipes `text` into the first of `tools` that takes it.
#[cfg(any(not(windows), test))]
fn set_through(tools: &[Tool], text: &str) -> Result<(), ClipboardError> {
    let mut failure = None;
    for tool in tools {
        match pipe_text_to(clipboard_command(tool), text) {
            Ok(()) => return Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => {
                let program = tool.program;
                warn!("Clipboard tool `{program}` failed: {error}");
                failure = Some(ClipboardError::Failed(format!("{program}: {error}")));
            }
        }
    }
    Err(failure.unwrap_or(ClipboardError::NoTool))
}

/// Puts `text` on the system clipboard. Blocks for some milliseconds: call it on a worker.
#[cfg(not(windows))]
pub(super) fn set_text(text: &str) -> Result<(), ClipboardError> {
    set_through(CLIPBOARD_TOOLS, text)
}

/// Puts `text` on the system clipboard. Blocks for some milliseconds: call it on a worker.
#[cfg(windows)]
pub(super) fn set_text(text: &str) -> Result<(), ClipboardError> {
    set_unicode_text(text).map_err(|error| ClipboardError::Failed(error.to_string()))
}

/// `text` as the Windows clipboard wants it: UTF-16, lines ended by CR LF, one final zero.
#[cfg(any(windows, test))]
fn clipboard_units(text: &str) -> Vec<u16> {
    let lines = text
        .replace('\0', "")
        .replace("\r\n", "\n")
        .replace('\n', "\r\n");
    lines.encode_utf16().chain([0]).collect()
}

/// Runs `attempt` until it works, at most `attempts` times (and at least once), with `wait`
/// between two attempts. Returns the last answer.
#[cfg(any(windows, test))]
fn try_for<T>(
    attempts: u32,
    mut wait: impl FnMut(),
    mut attempt: impl FnMut() -> io::Result<T>,
) -> io::Result<T> {
    let mut last = attempt();
    for _ in 1..attempts {
        if last.is_ok() {
            break;
        }
        wait();
        last = attempt();
    }
    last
}

/// A movable block of global memory that is freed unless the system takes it over.
#[cfg(windows)]
struct GlobalBlock(HGLOBAL);

#[cfg(windows)]
impl GlobalBlock {
    fn allocate(bytes: usize) -> io::Result<Self> {
        // SAFETY: the call takes no pointer.
        let handle = unsafe { GlobalAlloc(GMEM_MOVEABLE, bytes) };
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(handle))
    }

    /// A block that holds `units`.
    fn holding(units: &[u16]) -> io::Result<Self> {
        let block = Self::allocate(std::mem::size_of_val(units))?;
        // SAFETY: the handle is the live movable block of this value.
        let locked = unsafe { GlobalLock(block.0) };
        if locked.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the locked block has room for `units.len()` values of `u16`, is aligned for
        // them and does not overlap `units`.
        unsafe {
            std::ptr::copy_nonoverlapping(units.as_ptr(), locked.cast::<u16>(), units.len());
        }
        // SAFETY: the block was locked above.
        unsafe { GlobalUnlock(block.0) };
        Ok(block)
    }

    /// Gives the handle away: whoever takes it frees it.
    fn release(self) -> HGLOBAL {
        let handle = self.0;
        std::mem::forget(self);
        handle
    }
}

#[cfg(windows)]
impl Drop for GlobalBlock {
    fn drop(&mut self) {
        // SAFETY: the handle is still owned by this value.
        unsafe { GlobalFree(self.0) };
    }
}

/// The clipboard, opened by this thread until the value is dropped.
#[cfg(windows)]
struct OpenClipboard;

#[cfg(windows)]
impl OpenClipboard {
    /// Opens the clipboard without an owner window. Another program may hold it for a moment,
    /// so a few attempts are made.
    fn open() -> io::Result<Self> {
        try_for(
            10,
            || std::thread::sleep(std::time::Duration::from_millis(20)),
            || {
                // SAFETY: a null owner window is allowed.
                if unsafe { open_clipboard(std::ptr::null_mut()) } == 0 {
                    Err(io::Error::last_os_error())
                } else {
                    Ok(Self)
                }
            },
        )
    }
}

#[cfg(windows)]
impl Drop for OpenClipboard {
    fn drop(&mut self) {
        // SAFETY: this value exists only while the clipboard is open.
        unsafe { CloseClipboard() };
    }
}

#[cfg(windows)]
fn set_unicode_text(text: &str) -> io::Result<()> {
    let block = GlobalBlock::holding(&clipboard_units(text))?;
    let _open = OpenClipboard::open()?;
    // SAFETY: the clipboard is open.
    if unsafe { EmptyClipboard() } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the clipboard is open, and the block holds zero-terminated UTF-16.
    let taken = unsafe { SetClipboardData(u32::from(CF_UNICODETEXT), block.0) };
    if taken.is_null() {
        return Err(io::Error::last_os_error());
    }
    // The block belongs to the system now.
    block.release();
    Ok(())
}

#[cfg(test)]
mod tests {
    #[cfg(windows)]
    use super::GlobalBlock;
    use super::{
        ClipboardError, PBCOPY, Tool, clipboard_command, clipboard_units, pipe_text_to,
        set_through, try_for,
    };
    use std::{ffi::OsStr, io, process::Command, sync::mpsc, time::Duration};

    /// A program that reads stdin until EOF and then exits, as the clipboard tools do.
    #[cfg(windows)]
    const TAKES: Tool = Tool {
        program: "cmd",
        args: &["/C", "more"],
        env: &[],
    };
    #[cfg(not(windows))]
    const TAKES: Tool = Tool {
        program: "cat",
        args: &[],
        env: &[],
    };
    const MISSING: Tool = Tool {
        program: "pleochroma-no-such-clipboard-tool",
        args: &[],
        env: &[],
    };

    /// A tool that reads its input and then fails with `$code`.
    macro_rules! refuses {
        ($code:literal) => {
            Tool {
                program: if cfg!(windows) { "cmd" } else { "sh" },
                args: if cfg!(windows) {
                    &["/C", concat!("more >nul & exit ", $code)]
                } else {
                    &["-c", concat!("cat >/dev/null; exit ", $code)]
                },
                env: &[],
            }
        };
    }
    const REFUSES: Tool = refuses!("3");
    const REFUSES_4: Tool = refuses!("4");

    /// Runs `pipe_text_to` on a helper thread so a regression shows up as a failed assertion
    /// after the timeout instead of hanging the test run.
    fn pipe_with_timeout(text: String) -> io::Result<()> {
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = sender.send(pipe_text_to(clipboard_command(&TAKES), &text));
        });
        receiver
            .recv_timeout(Duration::from_secs(5))
            .expect("pipe_text_to did not return: the child's stdin was never closed")
    }

    #[test]
    fn piping_to_a_read_until_eof_child_completes() {
        pipe_with_timeout("clipboard text\n".to_owned()).expect("the child must exit cleanly");
    }

    /// More than a pipe buffer's worth of text, so the write itself only finishes because the
    /// child drains its stdin while the parent is still writing.
    #[test]
    fn piping_more_than_a_pipe_buffer_completes() {
        pipe_with_timeout("clipboard text\n".repeat(8_000)).expect("the child must exit cleanly");
    }

    #[test]
    fn a_missing_program_is_an_error_not_a_hang() {
        let result = pipe_text_to(Command::new(MISSING.program), "text");
        assert!(result.is_err());
    }

    #[test]
    fn text_for_the_windows_clipboard_is_utf_16_with_cr_lf() {
        for (input, expected) in [
            ("• 41°\nÄ\r\nb\0", "• 41°\r\nÄ\r\nb"),
            ("", ""),
            ("\n\n", "\r\n\r\n"),
            ("a\rb", "a\rb"),
            ("\u{1F48E}", "\u{1F48E}"),
        ] {
            let units: Vec<u16> = expected.encode_utf16().chain([0]).collect();
            assert_eq!(clipboard_units(input), units, "{input:?}");
        }
        assert_eq!(clipboard_units("\u{1F48E}").len(), 3);
    }

    #[cfg(windows)]
    #[test]
    fn the_memory_block_holds_the_text_unchanged() {
        use windows_sys::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};

        let units = clipboard_units("• 41°");
        let block = GlobalBlock::holding(&units).expect("the block is built");
        // SAFETY: the handle is the live block.
        let locked = unsafe { GlobalLock(block.0) };
        assert!(!locked.is_null());
        // SAFETY: the block holds at least `units.len()` values.
        let held = unsafe { std::slice::from_raw_parts(locked.cast::<u16>(), units.len()) };
        assert_eq!(held, units.as_slice());
        // SAFETY: the block was locked above.
        unsafe { GlobalUnlock(block.0) };
        // SAFETY: the handle is the live block.
        let size = unsafe { GlobalSize(block.0) };
        assert!(size >= 2 * units.len());

        assert!(GlobalBlock::holding(&[]).is_err());
        assert!(GlobalBlock::allocate(usize::MAX).is_err());
    }

    /// The answer of `try_for` with the number of attempts and of waits.
    fn tried(
        attempts: u32,
        script: impl Fn(u32) -> io::Result<u32>,
    ) -> (Result<u32, String>, u32, u32) {
        let (mut calls, mut waits) = (0, 0);
        let answer = try_for(
            attempts,
            || waits += 1,
            || {
                calls += 1;
                script(calls)
            },
        );
        (answer.map_err(|error| error.to_string()), calls, waits)
    }

    #[test]
    fn an_attempt_is_repeated_until_it_works_or_the_tries_are_used_up() {
        let busy = |call: u32| Err(io::Error::other(format!("busy {call}")));
        assert_eq!(tried(3, |_| Ok(7)), (Ok(7), 1, 0));
        let third = |call: u32| if call < 3 { busy(call) } else { Ok(7) };
        assert_eq!(tried(3, third), (Ok(7), 3, 2));
        assert_eq!(tried(3, busy), (Err("busy 3".to_owned()), 3, 2));
        assert_eq!(tried(1, busy), (Err("busy 1".to_owned()), 1, 0));
        assert_eq!(tried(0, busy), (Err("busy 1".to_owned()), 1, 0));
    }

    /// What `set_through` answers: `None` for success, else the error.
    fn set(tools: &[Tool]) -> Option<ClipboardError> {
        set_through(tools, "text\n").err()
    }

    /// The text of a `Failed` answer.
    fn failure(tools: &[Tool]) -> String {
        match set(tools) {
            Some(ClipboardError::Failed(text)) => text,
            other => panic!("expected a failure, got {other:?}"),
        }
    }

    #[test]
    fn the_tools_are_tried_in_order_and_a_missing_one_is_no_failure() {
        assert!(matches!(set(&[]), Some(ClipboardError::NoTool)));
        assert!(matches!(set(&[MISSING, MISSING]), Some(ClipboardError::NoTool)));
        assert!(set(&[MISSING, TAKES]).is_none());
        assert!(set(&[REFUSES, TAKES]).is_none());
        let text = failure(&[REFUSES, MISSING]);
        let start = if cfg!(windows) { "cmd: exited with" } else { "sh: exited with" };
        assert!(text.starts_with(start) && text.ends_with('3'), "{text}");
        let text = failure(&[REFUSES, REFUSES_4]);
        assert!(text.ends_with('4'), "{text}");
    }

    #[test]
    fn a_tool_gets_its_arguments() {
        let tool = Tool {
            program: "prog",
            args: &["-a", "b"],
            env: &[],
        };
        let command = clipboard_command(&tool);
        assert_eq!(command.get_program(), "prog");
        let args: Vec<_> = command.get_args().collect();
        assert_eq!(args, [OsStr::new("-a"), OsStr::new("b")]);
    }

    #[test]
    fn pbcopy_reads_utf_8() {
        let command = clipboard_command(&PBCOPY);
        assert_eq!(command.get_program(), "pbcopy");
        let envs: Vec<_> = command.get_envs().collect();
        assert_eq!(envs, [(OsStr::new("LC_CTYPE"), Some(OsStr::new("UTF-8")))]);
        assert_eq!(clipboard_command(&TAKES).get_envs().count(), 0);
    }
}
