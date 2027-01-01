//! What the page sends out: downloads, new tabs and the clipboard, all recorded.

use std::cell::RefCell;

use super::ready;
use crate::platform::Reply;

/// One downloaded file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Download {
    /// The suggested file name.
    pub name: String,
    /// The MIME type.
    pub mime: String,
    /// The file.
    pub bytes: Vec<u8>,
}

/// Everything sent out of the browser's pages so far.
#[derive(Debug, Clone, Default)]
pub struct Sent {
    /// The downloads, oldest first.
    pub downloads: Vec<Download>,
    /// The addresses opened in a new tab.
    pub tabs: Vec<String>,
    /// What the clipboard holds.
    pub clipboard: Option<String>,
    /// How many downloads are still taken and why the one after them fails, set by a test.
    pub refuse_download: Option<(usize, String)>,
    /// Why the next new tab is refused, set by a test.
    pub refuse_tab: Option<String>,
}

thread_local! {
    static SENT: RefCell<Sent> = RefCell::default();
}

/// Downloads `bytes` as the file `name`.
///
/// # Errors
///
/// Natively only the reason given to [`refuse_download`].
pub fn download(name: &str, mime: &str, bytes: &[u8]) -> Result<(), String> {
    SENT.with_borrow_mut(|sent| {
        match sent.refuse_download.take() {
            Some((0, reason)) => return Err(reason),
            Some((taken, reason)) => sent.refuse_download = Some((taken - 1, reason)),
            None => {}
        }
        sent.downloads.push(Download {
            name: name.to_owned(),
            mime: mime.to_owned(),
            bytes: bytes.to_vec(),
        });
        Ok(())
    })
}

/// The browser takes `taken` more downloads and refuses the one after them, for `reason`.
pub fn refuse_download(taken: usize, reason: &str) {
    SENT.with_borrow_mut(|sent| sent.refuse_download = Some((taken, reason.to_owned())));
}

/// Opens `url` in a new tab.
///
/// # Errors
///
/// Natively only the reason given to [`refuse_tab`].
pub fn open_tab(url: &str) -> Result<(), String> {
    if let Some(reason) = SENT.with_borrow_mut(|sent| sent.refuse_tab.take()) {
        return Err(reason);
    }
    SENT.with_borrow_mut(|sent| sent.tabs.push(url.to_owned()));
    Ok(())
}

/// The browser refuses the next new tab, for `reason`.
pub fn refuse_tab(reason: &str) {
    SENT.with_borrow_mut(|sent| sent.refuse_tab = Some(reason.to_owned()));
}

/// Puts `text` on the clipboard, within the call as a browser requires.
pub fn copy_text(text: &str) -> Reply<()> {
    SENT.with_borrow_mut(|sent| sent.clipboard = Some(text.to_owned()));
    ready(Ok(()))
}

/// Everything sent out so far.
#[must_use]
pub fn sent() -> Sent {
    SENT.with_borrow(Clone::clone)
}

pub(super) fn install(sent: Sent) {
    SENT.set(sent);
}

pub(super) fn take() -> Sent {
    SENT.take()
}
