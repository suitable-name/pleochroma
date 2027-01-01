//! The one clipboard holder of the window.
//!
//! Every page that copies something kept its own `Option<arboard::Clipboard>` and its own
//! open-on-first-use code. [`ClipboardHolder`] is that, once: it opens the system clipboard
//! on first use, copies plain text or a secret (kept out of the platform's history),
//! remembers the secret it copied, and clears the clipboard again only while it still holds
//! that secret.
//!
//! [`ClipboardHolder`] keeps the copied secret in [`WipedText`]. When
//! [`ClipboardHolder::clear_secret`] compares it with the current clipboard text,
//! the text read back for comparison is also held in [`WipedText`]. Each buffer
//! is wiped on drop, even if the texts differ or clearing the clipboard fails.

use std::{fmt, ops::Deref};
use zeroize::Zeroize;

/// Puts `text` on the clipboard and keeps it out of the platform's clipboard history.
///
/// Windows: the `ExcludeClipboardContentFromMonitorProcessing` format (history, cloud
/// clipboard and monitors all skip it). macOS and Linux: the platform's history-exclusion
/// hint.
///
/// # Errors
///
/// The clipboard's own error when the text could not be set.
pub fn copy_secret(clipboard: &mut arboard::Clipboard, text: &str) -> Result<(), arboard::Error> {
    let set = clipboard.set();
    #[cfg(windows)]
    let set = {
        use arboard::SetExtWindows as _;
        set.exclude_from_monitoring()
    };
    #[cfg(target_os = "macos")]
    let set = {
        use arboard::SetExtApple as _;
        set.exclude_from_history()
    };
    #[cfg(all(
        unix,
        not(any(target_os = "macos", target_os = "android", target_os = "emscripten"))
    ))]
    let set = {
        use arboard::SetExtLinux as _;
        set.exclude_from_history()
    };
    set.text(text.to_owned())
}

/// Why a copy or paste did not happen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClipboardError {
    /// The system clipboard could not be opened.
    Unavailable,
    /// The clipboard was open but refused (the detail is the platform's).
    Failed(String),
}

impl fmt::Display for ClipboardError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable => f.write_str("The clipboard is not available."),
            Self::Failed(_) => f.write_str("The clipboard did not take the text."),
        }
    }
}

impl std::error::Error for ClipboardError {}

/// What [`ClipboardHolder`] needs of a clipboard; the system one is `arboard::Clipboard`.
/// A seam so the holder's rules are testable without a display.
pub trait ClipboardPort {
    /// Sets plain text.
    ///
    /// # Errors
    ///
    /// The platform's reason.
    fn set_text(&mut self, text: &str) -> Result<(), String>;
    /// Sets text the platform keeps out of its history.
    ///
    /// # Errors
    ///
    /// The platform's reason.
    fn set_secret(&mut self, text: &str) -> Result<(), String>;
    /// The text on the clipboard, in a buffer that is wiped when it drops.
    ///
    /// # Errors
    ///
    /// The platform's reason, also when the clipboard holds no text.
    fn text(&mut self) -> Result<WipedText, String>;
    /// Empties the clipboard.
    ///
    /// # Errors
    ///
    /// The platform's reason.
    fn clear(&mut self) -> Result<(), String>;
}

impl ClipboardPort for arboard::Clipboard {
    fn set_text(&mut self, text: &str) -> Result<(), String> {
        Self::set_text(self, text.to_owned()).map_err(|e| e.to_string())
    }

    fn set_secret(&mut self, text: &str) -> Result<(), String> {
        copy_secret(self, text).map_err(|e| e.to_string())
    }

    fn text(&mut self) -> Result<WipedText, String> {
        self.get_text()
            .map(WipedText::new)
            .map_err(|e| e.to_string())
    }

    fn clear(&mut self) -> Result<(), String> {
        Self::clear(self).map_err(|e| e.to_string())
    }
}

/// Text wiped from memory when dropped.
///
/// Both the retained secret and each clipboard read use this wrapper.
pub struct WipedText(String);

impl WipedText {
    /// Takes over `text`; it is wiped when this value drops.
    #[must_use]
    pub const fn new(text: String) -> Self {
        Self(text)
    }

    /// The text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Deref for WipedText {
    type Target = str;

    fn deref(&self) -> &str {
        &self.0
    }
}

impl Drop for WipedText {
    fn drop(&mut self) {
        #[cfg(test)]
        let before = self.0.clone();
        self.0.zeroize();
        #[cfg(test)]
        wipe_seam::record(before, self.0.clone());
    }
}

/// Test seam: what each dropped [`WipedText`] held before and after its drop wiped it. A dropped
/// value cannot be looked at again, so the drop itself reports here.
#[cfg(test)]
mod wipe_seam {
    use std::cell::RefCell;

    thread_local! {
        static DROPS: RefCell<Vec<(String, String)>> = const { RefCell::new(Vec::new()) };
    }

    pub(super) fn record(before: String, after: String) {
        DROPS.with(|drops| drops.borrow_mut().push((before, after)));
    }

    /// Every drop seen on this thread since the last call, oldest first.
    pub(super) fn take() -> Vec<(String, String)> {
        DROPS.with(|drops| std::mem::take(&mut *drops.borrow_mut()))
    }
}

/// A clipboard opened on first use, and the secret last copied through it.
///
/// The program keeps one, on the clipboard thread. A failed open is retried on the next use.
pub struct ClipboardHolder<P: ClipboardPort = arboard::Clipboard> {
    /// The open clipboard, once opened.
    port: Option<P>,
    /// How to open it.
    open: fn() -> Option<P>,
    /// The secret last copied, kept only to recognize it on the clipboard for clearing.
    /// Wiped when forgotten, replaced or dropped.
    secret: Option<WipedText>,
}

impl<P: ClipboardPort> ClipboardHolder<P> {
    /// A holder that opens its clipboard with `open`.
    #[must_use]
    pub const fn with_opener(open: fn() -> Option<P>) -> Self {
        Self {
            port: None,
            open,
            secret: None,
        }
    }

    /// The open clipboard, opening it when it is not yet.
    fn port(&mut self) -> Result<&mut P, ClipboardError> {
        if self.port.is_none() {
            self.port = (self.open)();
        }
        self.port.as_mut().ok_or(ClipboardError::Unavailable)
    }

    /// Copies plain text.
    ///
    /// # Errors
    ///
    /// [`ClipboardError::Unavailable`] when the clipboard cannot be opened,
    /// [`ClipboardError::Failed`] when it refuses the text.
    pub fn copy_text(&mut self, text: &str) -> Result<(), ClipboardError> {
        self.port()?.set_text(text).map_err(ClipboardError::Failed)
    }

    /// Copies a secret (a pairing link) outside the platform's history and remembers it for
    /// [`Self::clear_secret`].
    ///
    /// # Errors
    ///
    /// As [`Self::copy_text`]. A failed copy forgets nothing: an earlier secret stays known.
    pub fn copy_secret(&mut self, text: &str) -> Result<(), ClipboardError> {
        self.port()?
            .set_secret(text)
            .map_err(ClipboardError::Failed)?;
        // The earlier secret is wiped as it is replaced.
        self.secret = Some(WipedText::new(text.to_owned()));
        Ok(())
    }

    /// The text on the clipboard, wiped when it drops.
    ///
    /// # Errors
    ///
    /// [`ClipboardError::Unavailable`] or [`ClipboardError::Failed`] (also when there is no
    /// text on it).
    pub fn read_text(&mut self) -> Result<WipedText, ClipboardError> {
        self.port()?.text().map_err(ClipboardError::Failed)
    }

    /// Whether a secret copied through this holder is still waiting to be cleared.
    #[must_use]
    pub const fn has_secret(&self) -> bool {
        self.secret.is_some()
    }

    /// Forgets the copied secret and empties the clipboard, but only if it still holds that
    /// secret (the user may have copied something else since). Returns whether it cleared.
    pub fn clear_secret(&mut self) -> bool {
        let Some(secret) = self.secret.take() else {
            return false;
        };
        // The secret is wiped when it drops at the end of this call.
        self.port.as_mut().is_some_and(|port| {
            // The text read back is a copy of the secret: it is wiped when it drops.
            let holds = port
                .text()
                .is_ok_and(|text| text.as_str() == secret.as_str());
            holds && port.clear().is_ok()
        })
    }

    /// The length of the secret kept, 0 when none (for tests of the wipe).
    #[cfg(test)]
    fn kept_len(&self) -> usize {
        self.secret.as_ref().map_or(0, |s| s.0.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    thread_local! {
        /// The fake clipboard's content, and the number of opens.
        static CONTENT: RefCell<Option<String>> = const { RefCell::new(None) };
        static OPENS: RefCell<u32> = const { RefCell::new(0) };
        static OPEN_OK: RefCell<bool> = const { RefCell::new(true) };
        static SECRET_FLAGS: RefCell<u32> = const { RefCell::new(0) };
    }

    struct Fake;

    impl ClipboardPort for Fake {
        fn set_text(&mut self, text: &str) -> Result<(), String> {
            CONTENT.with(|c| *c.borrow_mut() = Some(text.to_owned()));
            Ok(())
        }
        fn set_secret(&mut self, text: &str) -> Result<(), String> {
            SECRET_FLAGS.with(|n| *n.borrow_mut() += 1);
            self.set_text(text)
        }
        fn text(&mut self) -> Result<WipedText, String> {
            CONTENT
                .with(|c| c.borrow().clone())
                .map(WipedText::new)
                .ok_or_else(|| "empty".to_owned())
        }
        fn clear(&mut self) -> Result<(), String> {
            CONTENT.with(|c| *c.borrow_mut() = None);
            Ok(())
        }
    }

    fn open_fake() -> Option<Fake> {
        OPENS.with(|n| *n.borrow_mut() += 1);
        OPEN_OK.with(|ok| *ok.borrow()).then_some(Fake)
    }

    fn reset(open_ok: bool) {
        CONTENT.with(|c| *c.borrow_mut() = None);
        OPENS.with(|n| *n.borrow_mut() = 0);
        SECRET_FLAGS.with(|n| *n.borrow_mut() = 0);
        OPEN_OK.with(|ok| *ok.borrow_mut() = open_ok);
    }

    fn opens() -> u32 {
        OPENS.with(|n| *n.borrow())
    }

    #[test]
    fn the_clipboard_opens_once_on_first_use() {
        reset(true);
        let mut holder = ClipboardHolder::with_opener(open_fake);
        assert_eq!(opens(), 0);
        holder.copy_text("a").unwrap();
        holder.copy_text("b").unwrap();
        assert_eq!(opens(), 1);
        assert_eq!(holder.read_text().unwrap().as_str(), "b");
    }

    #[test]
    fn an_unavailable_clipboard_is_reported_and_retried() {
        reset(false);
        let mut holder = ClipboardHolder::with_opener(open_fake);
        assert_eq!(holder.copy_text("a"), Err(ClipboardError::Unavailable));
        assert_eq!(holder.copy_secret("a"), Err(ClipboardError::Unavailable));
        assert_eq!(opens(), 2);
        assert!(!holder.has_secret());
        OPEN_OK.with(|ok| *ok.borrow_mut() = true);
        assert!(holder.copy_text("a").is_ok());
    }

    #[test]
    fn a_secret_goes_through_the_history_exclusion() {
        reset(true);
        let mut holder = ClipboardHolder::with_opener(open_fake);
        holder.copy_secret("link").unwrap();
        assert_eq!(SECRET_FLAGS.with(|n| *n.borrow()), 1);
        holder.copy_text("plain").unwrap();
        assert_eq!(SECRET_FLAGS.with(|n| *n.borrow()), 1);
    }

    #[test]
    fn the_secret_is_cleared_while_it_is_still_on_the_clipboard() {
        reset(true);
        let mut holder = ClipboardHolder::with_opener(open_fake);
        holder.copy_secret("link").unwrap();
        assert!(holder.has_secret());
        assert!(holder.clear_secret());
        assert_eq!(CONTENT.with(|c| c.borrow().clone()), None);
        assert!(!holder.has_secret());
    }

    #[test]
    fn something_the_user_copied_since_is_left_alone() {
        reset(true);
        let mut holder = ClipboardHolder::with_opener(open_fake);
        holder.copy_secret("link").unwrap();
        CONTENT.with(|c| *c.borrow_mut() = Some("shopping list".to_owned()));
        assert!(!holder.clear_secret());
        assert_eq!(
            CONTENT.with(|c| c.borrow().clone()).as_deref(),
            Some("shopping list")
        );
        assert!(!holder.has_secret());
        assert!(!holder.clear_secret());
    }

    #[test]
    fn the_kept_secret_is_wiped_when_cleared_replaced_or_dropped() {
        // The drop of the held value reports through the seam what it held and what was left.
        let wiped = |secret: &str| (secret.to_owned(), String::new());
        reset(true);
        let _ = wipe_seam::take();
        let mut holder = ClipboardHolder::with_opener(open_fake);
        holder.copy_secret("link-one").unwrap();
        assert_eq!(holder.kept_len(), 8);
        assert!(
            wipe_seam::take().is_empty(),
            "a kept secret was dropped early"
        );
        // A second copy replaces the kept value: the first is wiped as it goes.
        holder.copy_secret("link-two").unwrap();
        assert_eq!(
            wipe_seam::take(),
            [wiped("link-one")],
            "the replaced secret"
        );
        // The clear empties the clipboard only because it still holds that secret, and wipes it:
        // the kept value and the text it read back to compare.
        assert!(holder.clear_secret());
        assert_eq!(
            wipe_seam::take(),
            [wiped("link-two"), wiped("link-two")],
            "the cleared secret and its readback"
        );
        assert_eq!(holder.kept_len(), 0);
        assert!(!holder.has_secret());
        // A secret still kept when the holder goes away is wiped with it.
        holder.copy_secret("link-three").unwrap();
        drop(holder);
        assert_eq!(
            wipe_seam::take(),
            [wiped("link-three")],
            "the dropped holder"
        );
    }

    #[test]
    fn a_text_read_back_from_the_clipboard_is_wiped_when_it_drops() {
        reset(true);
        let _ = wipe_seam::take();
        let mut holder = ClipboardHolder::with_opener(open_fake);
        holder.copy_text("read-me").unwrap();
        let read = holder.read_text().unwrap();
        assert_eq!(read.as_str(), "read-me");
        assert!(wipe_seam::take().is_empty(), "the readback was wiped early");
        drop(read);
        assert_eq!(
            wipe_seam::take(),
            [("read-me".to_owned(), String::new())],
            "the readback"
        );
    }

    #[test]
    fn errors_read_in_plain_words() {
        assert_eq!(
            ClipboardError::Unavailable.to_string(),
            "The clipboard is not available."
        );
        assert!(
            !ClipboardError::Failed("secret detail".to_owned())
                .to_string()
                .contains("secret detail")
        );
    }
}
