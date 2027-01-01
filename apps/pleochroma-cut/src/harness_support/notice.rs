//! Reads message boards for the runner while it holds the app during a video scenario.
//!
//! The registered slot holds a weak handle of the active main window. The runner can
//! read a notice without borrowing the app. Dropping the registration forgets the window.

use crate::{MainWindow, harness_privacy};
use slint::ComponentHandle;
use std::{cell::RefCell, rc::Rc};

/// Where the runner takes the notice reader and clearer (`uiprobe`'s scenario context).
pub trait NoticeHooks {
    /// Registers the reader of the notice showing in `window`: `(kind, message)`.
    fn on_error_notice(
        &mut self,
        window: &str,
        notice: impl FnMut() -> Option<(String, String)> + 'static,
    );

    /// Registers how to hide the notice.
    fn clear_notice_with(&mut self, clear: impl FnMut() + 'static);
}

impl NoticeHooks for uiprobe::Ctx<'_> {
    fn on_error_notice(
        &mut self,
        window: &str,
        notice: impl FnMut() -> Option<(String, String)> + 'static,
    ) {
        Self::on_error_notice(self, window, notice);
    }

    fn clear_notice_with(&mut self, clear: impl FnMut() + 'static) {
        Self::clear_notice_with(self, clear);
    }
}

/// The window session whose notices the scenario reads.
#[derive(Clone, Default)]
pub struct NoticeSlot {
    window: Rc<RefCell<Option<slint::Weak<MainWindow>>>>,
    private_words: Rc<[String]>,
}

impl NoticeSlot {
    /// Makes `ui` the window the readers look at (called after every launch). A toast that is
    /// showing already (a startup diagnostic) is read like any later one.
    pub fn publish(&self, ui: &MainWindow) {
        *self.window.borrow_mut() = Some(ui.as_weak());
    }

    /// Reads the newest warning or error across windows, then the main window's latest message.
    /// A message that holds private text is replaced by the privacy finding.
    #[must_use]
    pub fn read(&self) -> Option<(String, String)> {
        let ui = self.window.try_borrow().ok()?.as_ref()?.upgrade()?;
        let (kind, text) = super::message_seams::read_notice(&ui)?;
        Some((kind, harness_privacy::safe_text(&self.private_words, &text, "a toast")))
    }

    /// Dismisses the notice the reader would return.
    pub fn clear(&self) {
        let ui = self.window.try_borrow().ok()
            .and_then(|slot| slot.as_ref().and_then(slint::Weak::upgrade));
        if let Some(ui) = ui {
            super::message_seams::clear_notice(&ui);
        }
    }

    fn forget(&self) {
        if let Ok(mut slot) = self.window.try_borrow_mut() {
            *slot = None;
        }
    }
}

/// Keeps the registered readers connected to the window; dropping it disconnects them.
pub struct NoticeRegistration {
    slot: NoticeSlot,
}

impl NoticeRegistration {
    /// The slot the film publishes its window to.
    #[must_use]
    pub const fn slot(&self) -> &NoticeSlot {
        &self.slot
    }
}

impl Drop for NoticeRegistration {
    fn drop(&mut self) {
        self.slot.forget();
    }
}

/// Registers the `MainWindow` notice reader and clearer of one scenario with `hooks`.
pub fn register(hooks: &mut impl NoticeHooks, private_words: &[String]) -> NoticeRegistration {
    let slot = NoticeSlot {
        window: Rc::default(),
        private_words: private_words.into(),
    };
    let reader = slot.clone();
    hooks.on_error_notice("MainWindow", move || reader.read());
    let clearer = slot.clone();
    hooks.clear_notice_with(move || clearer.clear());
    NoticeRegistration { slot }
}
