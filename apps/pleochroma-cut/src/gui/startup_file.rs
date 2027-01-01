//! A design named on the command line: `pleochroma-cut <path>` opens that file once the window is
//! up.
//!
//! On Windows and Linux an "open with" or a double-click does this too: the shell starts the
//! program with the file as its argument. macOS sends a message instead, which `macos_open`
//! receives and hands to [`hand_over`].
//!
//! `main` hands the arguments to [`path_from_args`] and the result to
//! [`request_open_at_startup`]. The editor's startup sequence collects it with
//! [`take_requested_open`] and opens it through the File > Open Recent path, so `.psdd`,
//! `.asc` and `.gem`/`.gcs` files all work. On Windows and Linux a second launch does not forward
//! its file to a running instance; each launch opens its own window.

use std::{ffi::OsString, path::PathBuf, rc::Rc, sync::Mutex, time::Duration};

use crate::gui::window_local::window_local;

/// The file the command line asked to open, until the editor takes it.
static REQUESTED: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Who opens a file that the system hands over while the program runs.
#[derive(Default)]
struct Opener(Option<Rc<dyn Fn(PathBuf, usize)>>);

window_local! {
    /// Set by [`set_opener`] once the editor is ready.
    static OPENER: Opener, holds: |opener| opener.0.is_some();
}

/// What became of the files the system handed over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handed {
    /// The editor is not ready: the first file is kept for the start.
    Kept,
    /// The first file goes to the opener in the next turn of the event loop.
    Opening,
}

/// Takes the files the system hands over (macOS: Finder and the Dock).
///
/// Before the editor is ready the first one is kept for the start, and a later one replaces it.
/// Afterwards it goes to the opener, never inside this call, because the system calls from a
/// callback of its own. `None`: the list was empty. Main thread only.
#[must_use]
pub fn hand_over(paths: Vec<PathBuf>) -> Option<Handed> {
    let others = paths.len().checked_sub(1)?;
    let path = paths.into_iter().next()?;
    let Some(open) = OPENER.with(|opener| opener.0.clone()) else {
        request_open_at_startup(path);
        return Some(Handed::Kept);
    };
    slint::Timer::single_shot(Duration::ZERO, move || open(path, others));
    Some(Handed::Opening)
}

/// The editor is ready: from now on `open` gets the first handed file and the number of the
/// others.
pub(crate) fn set_opener(open: impl Fn(PathBuf, usize) + 'static) {
    OPENER.set(Opener(Some(Rc::new(open))));
}

pub(super) fn option_end(args: &[OsString]) -> usize {
    args.iter()
        .position(|arg| arg == "--")
        .unwrap_or(args.len())
}

/// Whether the command line enables file logging.
#[must_use]
pub fn has_log_flag(args: &[OsString]) -> bool {
    args[..option_end(args)].iter().any(|arg| arg == "--log")
}

/// The file to open from a program's arguments (without the program name): the first
/// argument that is not a flag.
///
/// Flags (`--log`, or anything else starting with `-`) are skipped; after a bare `--`
/// the next argument is a file even if it starts with `-`. `None` when no file was
/// named.
#[must_use]
pub fn path_from_args(args: impl IntoIterator<Item = OsString>) -> Option<PathBuf> {
    let mut only_files = false;
    for arg in args {
        if arg.is_empty() {
            continue;
        }
        if !only_files {
            if arg == "--" {
                only_files = true;
                continue;
            }
            if arg.as_encoded_bytes().starts_with(b"-") {
                continue;
            }
        }
        return Some(PathBuf::from(arg));
    }
    None
}

/// Asks the editor to open `path` once it has started.
///
/// The path is made absolute first (the recent-files list must not hold a path relative
/// to a working directory that is gone next launch). Meant to be called once, before
/// the window is built.
pub fn request_open_at_startup(path: PathBuf) {
    let path = std::path::absolute(&path).unwrap_or(path);
    *REQUESTED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(path);
}

/// Takes the file [`request_open_at_startup`] recorded, if any.
pub(crate) fn take_requested_open() -> Option<PathBuf> {
    REQUESTED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take()
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_cut_ui_units::{on_ui_thread, pump};
    use std::{cell::RefCell, sync::PoisonError};

    /// Held by the tests that use the one slot of the requested file.
    static REQUEST_SLOT: Mutex<()> = Mutex::new(());

    fn args(list: &[&str]) -> Vec<OsString> {
        list.iter().map(OsString::from).collect()
    }

    #[test]
    fn log_and_file_flags_respect_the_option_boundary() {
        assert!(has_log_flag(&args(&["--log", "--", "--restarted-from=7"])));
        let arguments = args(&["--", "--log"]);
        assert!(!has_log_flag(&arguments));
        assert_eq!(path_from_args(arguments), Some(PathBuf::from("--log")));
        assert_eq!(
            path_from_args(args(&["--", "--restarted-from=7"])),
            Some(PathBuf::from("--restarted-from=7"))
        );
    }

    #[cfg(unix)]
    #[test]
    fn preserves_non_unicode_file_names() {
        use std::os::unix::ffi::OsStringExt as _;
        let path = OsString::from_vec(b"private-\xff.psdd".to_vec());
        let arguments = [OsString::from("--log"), path.clone()];
        assert!(has_log_flag(&arguments));
        assert_eq!(path_from_args(arguments), Some(PathBuf::from(path)));
    }

    #[test]
    fn only_the_log_flag_asks_for_a_log_file() {
        for (list, expected) in [
            (&["--log"][..], true),
            (&[], false),
            (&["round.psdd"], false),
            (&["--logs"], false),
        ] {
            assert_eq!(has_log_flag(&args(list)), expected, "{list:?}");
        }
    }

    #[test]
    fn no_arguments_name_no_file() {
        assert_eq!(path_from_args(args(&[])), None);
        assert_eq!(path_from_args(args(&["--log"])), None);
    }

    #[test]
    fn the_first_argument_that_is_not_a_flag_is_the_file() {
        assert_eq!(
            path_from_args(args(&["design.psdd"])),
            Some(PathBuf::from("design.psdd"))
        );
        assert_eq!(
            path_from_args(args(&["--log", "C:\\designs\\round.psdd", "other.asc"])),
            Some(PathBuf::from("C:\\designs\\round.psdd"))
        );
        assert_eq!(
            path_from_args(args(&["old.asc", "--log"])),
            Some(PathBuf::from("old.asc"))
        );
    }

    #[test]
    fn a_path_with_spaces_stays_one_argument() {
        assert_eq!(
            path_from_args(args(&["my designs/round brilliant.psdd"])),
            Some(PathBuf::from("my designs/round brilliant.psdd"))
        );
        assert_eq!(
            path_from_args(args(&["/Users/a/My Designs/ring.psdd"])),
            Some(PathBuf::from("/Users/a/My Designs/ring.psdd"))
        );
    }

    #[test]
    fn after_a_double_dash_a_leading_dash_is_part_of_the_file_name() {
        assert_eq!(
            path_from_args(args(&["--", "-odd.psdd"])),
            Some(PathBuf::from("-odd.psdd"))
        );
        assert_eq!(path_from_args(args(&["--"])), None);
    }

    #[test]
    fn empty_arguments_are_ignored() {
        assert_eq!(
            path_from_args(args(&["", "a.psdd"])),
            Some(PathBuf::from("a.psdd"))
        );
    }

    #[test]
    fn a_requested_file_is_taken_exactly_once() {
        let slot = REQUEST_SLOT.lock().unwrap_or_else(PoisonError::into_inner);
        request_open_at_startup(PathBuf::from("take_once_test.psdd"));
        let taken = take_requested_open().expect("a request was recorded");
        assert!(taken.is_absolute());
        assert!(taken.ends_with("take_once_test.psdd"));
        assert_eq!(take_requested_open(), None);
        drop(slot);
    }

    #[test]
    fn a_file_that_comes_before_the_editor_is_kept_and_a_later_one_is_opened() {
        on_ui_thread(|| {
            let slot = REQUEST_SLOT.lock().unwrap_or_else(PoisonError::into_inner);
            let paths = |list: &[&str]| -> Vec<PathBuf> { list.iter().map(PathBuf::from).collect() };
            let kept = |name: &str| std::path::absolute(name).expect("an absolute path");

            assert_eq!(hand_over(Vec::new()), None);
            assert_eq!(hand_over(paths(&["/a.psdd", "/b.psdd"])), Some(Handed::Kept));
            assert_eq!(hand_over(paths(&["/c.psdd"])), Some(Handed::Kept));
            assert_eq!(take_requested_open(), Some(kept("/c.psdd")));

            let sink = Rc::new(RefCell::new(Vec::new()));
            let opened = Rc::clone(&sink);
            set_opener(move |path, others| opened.borrow_mut().push((path, others)));
            let mut expected = vec![(PathBuf::from("/d.psdd"), 0)];
            assert_eq!(hand_over(paths(&["/d.psdd"])), Some(Handed::Opening));
            assert_eq!(*sink.borrow(), [] as [(PathBuf, usize); 0]);
            pump(0);
            assert_eq!(*sink.borrow(), expected);

            assert_eq!(
                hand_over(paths(&["/x.psdd", "/y.psdd", "/z.psdd"])),
                Some(Handed::Opening)
            );
            pump(0);
            expected.push((PathBuf::from("/x.psdd"), 2));
            assert_eq!(*sink.borrow(), expected);
            assert_eq!(take_requested_open(), None);

            crate::gui::window_local::release_all();
            assert_eq!(hand_over(paths(&["/e.psdd"])), Some(Handed::Kept));
            pump(0);
            assert_eq!(*sink.borrow(), expected);
            assert_eq!(take_requested_open(), Some(kept("/e.psdd")));
            drop(slot);
            crate::gui::window_local::release_all();
        });
    }
}
