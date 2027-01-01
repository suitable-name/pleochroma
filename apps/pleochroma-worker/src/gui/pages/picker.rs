//! Native file pickers that never block the UI thread.
//!
//! A picker dialog waits for the user, so it is an `rfd::AsyncFileDialog` future driven by
//! the UI thread's own event loop (`slint::spawn_local`): no thread, no blocking wait. The
//! dialog is a child of the window (`set_parent`), so it opens in front of it, and only one
//! dialog is open at a time. This is the only place in the coordinator window that builds an
//! `rfd` dialog.

use crate::gui::app::AppWindow;
use slint::ComponentHandle;
use std::{
    future::Future,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

/// Which dialog to show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Choose one existing file.
    OpenFile,
    /// Choose where to save a file.
    SaveFile,
    /// Choose a folder.
    Folder,
}

/// What one dialog shows, as plain data.
#[derive(Debug, Clone, Copy)]
pub struct Request<'a> {
    /// Which dialog.
    pub kind: Kind,
    /// The dialog's title.
    pub title: &'a str,
    /// The file filter: its label and the extensions (without the dot).
    pub filter: Option<(&'a str, &'a [&'a str])>,
    /// The file name a save dialog suggests.
    pub file_name: Option<&'a str>,
    /// The folder the dialog starts in, when it exists.
    pub start_in: Option<&'a Path>,
}

impl<'a> Request<'a> {
    /// A dialog of `kind` with `title` and nothing else.
    #[must_use]
    pub const fn new(kind: Kind, title: &'a str) -> Self {
        Self {
            kind,
            title,
            filter: None,
            file_name: None,
            start_in: None,
        }
    }

    /// The same dialog with a file filter.
    #[must_use]
    pub const fn filter(mut self, label: &'a str, extensions: &'a [&'a str]) -> Self {
        self.filter = Some((label, extensions));
        self
    }

    /// The same dialog with a suggested file name.
    #[must_use]
    pub const fn file_name(mut self, name: &'a str) -> Self {
        self.file_name = Some(name);
        self
    }

    /// The same dialog starting in `dir`.
    #[must_use]
    pub const fn start_in(mut self, dir: &'a Path) -> Self {
        self.start_in = Some(dir);
        self
    }
}

/// Shows the dialog (a child of the window) and, when a path was chosen, calls `done` with the
/// window and the path on the UI thread.
///
/// # Errors
///
/// A message in plain words when another dialog is open, the window is closed or the dialog
/// could not be started.
pub fn pick<F>(weak: &slint::Weak<AppWindow>, request: &Request<'_>, done: F) -> Result<(), String>
where
    F: FnOnce(&AppWindow, PathBuf) + 'static,
{
    pick_or_else(weak, request, done, |_| {})
}

/// Like [`pick`], and when the dialog was closed without a choice `cancelled` runs with the
/// window on the UI thread (to take back what the page showed while it was open).
///
/// # Errors
///
/// A message in plain words when another dialog is open, the window is closed or the dialog
/// could not be started.
pub fn pick_or_else<F, C>(
    weak: &slint::Weak<AppWindow>,
    request: &Request<'_>,
    done: F,
    cancelled: C,
) -> Result<(), String>
where
    F: FnOnce(&AppWindow, PathBuf) + 'static,
    C: FnOnce(&AppWindow) + 'static,
{
    let kind = request.kind;
    let title = request.title.to_owned();
    let filter = request.filter.map(|(label, extensions)| {
        (
            label.to_owned(),
            extensions
                .iter()
                .map(|extension| (*extension).to_owned())
                .collect::<Vec<_>>(),
        )
    });
    let file_name = request.file_name.map(str::to_owned);
    // A folder that is not there is the dialog's business: no probe of it on the UI thread.
    let start_in = request.start_in.map(Path::to_path_buf);
    let window = weak
        .upgrade()
        .ok_or_else(|| "The window is closed.".to_owned())?;
    // A second click while a dialog is open would open a second one, perhaps behind the window.
    let slot = DialogSlot::take_from(&OPEN)
        .ok_or_else(|| "A file dialog is already open. Finish it first.".to_owned())?;
    let mut dialog = rfd::AsyncFileDialog::new().set_title(title);
    if let Some((label, extensions)) = filter {
        dialog = dialog.add_filter(label, extensions.as_slice());
    }
    if let Some(name) = file_name {
        dialog = dialog.set_file_name(name);
    }
    if let Some(dir) = start_in {
        dialog = dialog.set_directory(dir);
    }
    // The dialog belongs to the window: it opens in front of it and not behind it.
    dialog = dialog.set_parent(&window.window().window_handle());
    let chosen = async move {
        let handle = match kind {
            Kind::OpenFile => dialog.pick_file().await,
            Kind::SaveFile => dialog.save_file().await,
            Kind::Folder => dialog.pick_folder().await,
        };
        handle.map(|handle| handle.path().to_path_buf())
    };
    let weak = weak.clone();
    spawn_dialog(slot, chosen, move |path| {
        // A closed window has nobody to tell.
        if let Some(window) = weak.upgrade() {
            match path {
                Some(path) => done(&window, path),
                None => cancelled(&window),
            }
        }
    })
}

/// Drives `chosen` on the UI thread's event loop (no thread, no blocking wait) and then calls
/// `finish` with what was chosen. The slot is held until `chosen` has ended.
fn spawn_dialog(
    slot: DialogSlot,
    chosen: impl Future<Output = Option<PathBuf>> + 'static,
    finish: impl FnOnce(Option<PathBuf>) + 'static,
) -> Result<(), String> {
    slint::spawn_local(async move {
        let path = hold_while(slot, chosen).await;
        finish(path);
    })
    .map(|_| ())
    .map_err(|e| format!("The file dialog could not open: {e}"))
}

/// Awaits `chosen` with `slot` held; the slot is free again when this returns.
async fn hold_while(
    slot: DialogSlot,
    chosen: impl Future<Output = Option<PathBuf>>,
) -> Option<PathBuf> {
    let path = chosen.await;
    drop(slot);
    path
}

/// Whether a dialog of the window is open now.
static OPEN: AtomicBool = AtomicBool::new(false);

/// The right to show a dialog; one holder at a time, released when it drops (also when the
/// dialog could not be started and the future that held it was dropped unrun).
struct DialogSlot(&'static AtomicBool);

impl DialogSlot {
    /// Takes the slot of `flag`, or `None` while another holder has it.
    fn take_from(flag: &'static AtomicBool) -> Option<Self> {
        flag.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .ok()
            .map(|_| Self(flag))
    }
}

impl Drop for DialogSlot {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        pin::Pin,
        task::{Context, Poll, Waker},
    };

    // A second dialog cannot open while the first is; the slot comes back when its
    // holder is done.
    #[test]
    fn only_one_dialog_is_open_at_a_time() {
        static FLAG: AtomicBool = AtomicBool::new(false);
        let first = DialogSlot::take_from(&FLAG).expect("the first dialog may open");
        assert!(
            DialogSlot::take_from(&FLAG).is_none(),
            "the second must wait"
        );
        drop(first);
        assert!(
            DialogSlot::take_from(&FLAG).is_some(),
            "free again after the first"
        );
    }

    /// The file dialog is a child of the window and takes the one slot before it
    /// opens. A real dialog needs a desktop, so the two calls of `pick_or_else` are read from
    /// the source. Fails when either goes.
    #[test]
    fn the_file_dialog_is_a_child_of_the_window_and_single() {
        static FLAG: AtomicBool = AtomicBool::new(false);
        let source = include_str!("picker.rs");
        let production = source.split("mod tests").next().unwrap_or_default();
        assert!(production.contains("dialog.set_parent(&window.window().window_handle())"));
        assert!(production.contains("DialogSlot::take_from(&OPEN)"));
        let held = DialogSlot::take_from(&FLAG);
        assert!(held.is_some() && DialogSlot::take_from(&FLAG).is_none());
    }

    /// A fake dialog: pending until the flag is set, then "chooses" a path.
    struct FakeDialog(&'static AtomicBool);

    impl Future for FakeDialog {
        type Output = Option<PathBuf>;

        fn poll(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Self::Output> {
            if self.0.load(Ordering::SeqCst) {
                Poll::Ready(Some(PathBuf::from("chosen.sqlite")))
            } else {
                Poll::Pending
            }
        }
    }

    // The slot is held while the dialog future runs and free when it has ended; this
    // fails if `hold_while` frees the slot early or never.
    #[test]
    fn the_slot_is_held_while_the_dialog_runs_and_freed_when_it_ends() {
        static SLOT: AtomicBool = AtomicBool::new(false);
        static CHOSEN: AtomicBool = AtomicBool::new(false);
        let slot = DialogSlot::take_from(&SLOT).expect("free");
        let mut run = std::pin::pin!(hold_while(slot, FakeDialog(&CHOSEN)));
        let mut cx = Context::from_waker(Waker::noop());
        assert!(run.as_mut().poll(&mut cx).is_pending());
        assert!(DialogSlot::take_from(&SLOT).is_none(), "held while it runs");
        CHOSEN.store(true, Ordering::SeqCst);
        assert_eq!(
            run.as_mut().poll(&mut cx),
            Poll::Ready(Some(PathBuf::from("chosen.sqlite")))
        );
        assert!(DialogSlot::take_from(&SLOT).is_some(), "free when it ended");
    }
}
