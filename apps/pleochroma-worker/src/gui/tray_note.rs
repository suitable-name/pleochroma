//! The note the first close shows before the window goes to the tray.
//!
//! The note takes the banner for a few seconds and then hides the window. It gives the banner
//! back as it was (a "could not start" message is not lost), and the pending hide is void when
//! the window is closed again or shown again in between.

use crate::gui::{
    app::{AppWindow, ShellState},
    util::timer,
};
use slint::{ComponentHandle, Timer};
use std::{cell::RefCell, time::Duration};

/// What the first close says before the window goes to the tray.
pub const TRAY_NOTE: &str =
    "Pleochroma Coordinator is still running in the tray. Choose Quit in the tray menu to stop it.";

/// How long the first close keeps the window up so the note can be read.
pub const TRAY_NOTE_TIME: Duration = Duration::from_secs(4);

/// The banner the note replaced: its text and tone.
type Banner = (String, i32);

/// The pending hide: which one is current and the banner to give back.
#[derive(Debug, Default)]
pub struct NoteState {
    /// The number of the last hide that was begun.
    last_ticket: u64,
    /// The current pending hide, with the banner it replaced.
    pending: Option<(u64, Banner)>,
}

impl NoteState {
    /// A hide begins: the note replaces `previous`. Any hide before it is void.
    pub fn begin(&mut self, previous: Banner) -> u64 {
        self.last_ticket += 1;
        self.pending = Some((self.last_ticket, previous));
        self.last_ticket
    }

    /// The timer of hide `ticket` fired. The banner to give back, when that hide is still the
    /// pending one; `None` when it was ended or replaced since.
    pub fn fire(&mut self, ticket: u64) -> Option<Banner> {
        if self.pending.as_ref().is_some_and(|(t, _)| *t == ticket) {
            self.pending.take().map(|(_, previous)| previous)
        } else {
            None
        }
    }

    /// The window was closed or shown again: the pending hide, if any, is void. The banner to
    /// give back.
    pub fn end(&mut self) -> Option<Banner> {
        self.pending.take().map(|(_, previous)| previous)
    }
}

/// The banner to put up when the note ends, given what shows now: the one the note replaced,
/// unless something else has replaced the note meanwhile.
#[must_use]
pub fn banner_to_restore(showing: &str, previous: Banner) -> Option<Banner> {
    (showing == TRAY_NOTE).then_some(previous)
}

thread_local! {
    /// The window lives on the UI thread, and so does its note.
    static NOTE: RefCell<NoteState> = RefCell::new(NoteState::default());
}

/// Puts the banner back when it still shows the note.
fn give_back(window: &AppWindow, previous: Banner) {
    let shell = window.global::<ShellState>();
    if let Some((text, tone)) = banner_to_restore(shell.get_banner_text().as_str(), previous) {
        shell.set_banner_text(text.into());
        shell.set_banner_tone(tone);
    }
}

/// Shows the note and hides the window after [`TRAY_NOTE_TIME`], unless the window is closed or
/// shown again before.
pub fn show(window: &AppWindow) {
    let shell = window.global::<ShellState>();
    let previous = (shell.get_banner_text().to_string(), shell.get_banner_tone());
    shell.set_banner_text(TRAY_NOTE.into());
    shell.set_banner_tone(0);
    let ticket = NOTE.with(|note| note.borrow_mut().begin(previous));
    let weak = window.as_weak();
    Timer::single_shot(TRAY_NOTE_TIME, move || {
        let Some(previous) = NOTE.with(|note| note.borrow_mut().fire(ticket)) else {
            return;
        };
        if let Some(window) = weak.upgrade() {
            give_back(&window, previous);
            let _ = window.hide();
            timer::pause();
        }
    });
}

/// The window is closed again or shown again: the pending hide is void and the banner comes
/// back. Does nothing when no note is pending.
pub fn end(window: &AppWindow) {
    if let Some(previous) = NOTE.with(|note| note.borrow_mut().end()) {
        give_back(window, previous);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn banner(text: &str) -> Banner {
        (text.to_owned(), 2)
    }

    /// The note gives the banner it replaced back, and only while it still shows.
    #[test]
    fn the_note_gives_the_banner_it_replaced_back() {
        let was = banner("The coordinator could not start: port in use");
        assert_eq!(banner_to_restore(TRAY_NOTE, was.clone()), Some(was.clone()));
        assert_eq!(
            banner_to_restore("Managing Garage remotely", was),
            None,
            "a banner that replaced the note stays"
        );
    }

    /// The hide of a window that was shown or closed again in between is void.
    #[test]
    fn a_hide_that_was_ended_does_not_fire() {
        let mut note = NoteState::default();
        let ticket = note.begin(banner("a"));
        assert_eq!(note.end(), Some(banner("a")));
        assert_eq!(note.fire(ticket), None);
    }

    /// An older hide never fires for a newer note, and the current one fires once.
    #[test]
    fn only_the_current_hide_fires_and_only_once() {
        let mut note = NoteState::default();
        let first = note.begin(banner("a"));
        let second = note.begin(banner("b"));
        assert_eq!(note.fire(first), None);
        assert_eq!(note.fire(second), Some(banner("b")));
        assert_eq!(note.fire(second), None);
        assert_eq!(note.end(), None);
    }
}
