//! What the pairing dialog decides, as a pure state machine: [`step`] takes the state and one
//! event and returns the new state and the actions to carry out. It touches no window, thread,
//! clock or coordinator; the driver in `pair.rs` turns what happened into events and runs the
//! actions. So the rules (which code is current, when a code is cancelled, when the dialog
//! refreshes, pauses or gives up) are tested without a window.
//!
//! The driver tells the machine two facts it cannot know itself: whether an answer came from the
//! coordinator that is shown now (`current_backend`) and whether the window has the focus.

use crate::control::backend::TokenId;

/// How many times in a row a code is replaced without a click before the dialog pauses.
pub const MAX_AUTO_REFRESHES: u32 = 5;

/// Where the dialog is in its life.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// A code is being made.
    Making,
    /// A code is on screen and waiting for the device.
    Waiting,
    /// A device claimed the code.
    Paired,
    /// The code ran out while the window was in the background.
    Expired,
    /// Five automatic refreshes passed; a click shows a new code.
    Paused,
    /// No code could be made, or the coordinator stopped.
    Problem,
}

/// What the machine remembers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct State {
    pub open: bool,
    /// 0 phone, 1 another computer.
    pub mode: i32,
    /// The number of the newest code request; an older answer is cancelled on arrival.
    pub generation: u64,
    /// Automatic refreshes since the last click.
    pub refreshes: u32,
    /// The code on show, if any.
    pub live: Option<TokenId>,
    pub stage: Stage,
}

impl State {
    /// A closed dialog.
    #[must_use]
    pub const fn closed() -> Self {
        Self {
            open: false,
            mode: 0,
            generation: 0,
            refreshes: 0,
            live: None,
            stage: Stage::Making,
        }
    }
}

/// Something that happened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// The dialog opens on a tab (0 phone, 1 another computer).
    Open { mode: i32 },
    /// The dialog closes.
    Close,
    /// The program quits.
    Quit,
    /// The owner picked a tab.
    SwitchMode(i32),
    /// A click on "Show a new code" or "Try again".
    NewCode,
    /// The answer to request `generation`: `code` is the id made, `None` when it failed.
    Issued {
        generation: u64,
        current_backend: bool,
        code: Option<TokenId>,
    },
    /// The code that was just made could not be drawn.
    ShowFailed,
    /// The code `id` is over: the coordinator said it ran out or was cancelled, its time ran
    /// out, or after lost events the coordinator no longer lists it (all decided by
    /// `code_life::verdict`).
    CodeEnded { id: TokenId, focused: bool },
    /// The coordinator is no longer running.
    CoordinatorStopped,
    /// A device claimed the live code.
    Claimed,
    /// The clock ticked; `ran_out` is true when the live code has no time left (or is gone).
    Tick { ran_out: bool, focused: bool },
}

/// What the driver does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// Cancel the code that was live, where it was issued, and clear the clipboard. Nobody
    /// asked for this cancel (the code ended or failed by itself): a refusal is only logged.
    ReleaseCode,
    /// [`Action::ReleaseCode`] for a cancel the user started (opening, closing, another tab,
    /// "Show a new code"): a refusal is told to the dialog in a sentence.
    CancelCode,
    /// Ask the coordinator for a code for request `generation`; show "Making a code".
    RequestCode { generation: u64 },
    /// Show the code that just arrived.
    ShowCode,
    /// Show why no code could be made.
    ShowProblem,
    /// Cancel the code that just arrived: nobody wants it.
    CancelLate,
    /// Empty the clipboard if it still holds the link.
    ClearClipboard,
    /// Show the paired screen.
    ShowPaired,
    /// Show "Code expired".
    ShowExpired,
    /// Show "Code paused".
    ShowPaused,
    /// Hide the dialog.
    CloseDialog,
    /// Cancel the live code and wait a moment for it to be sent, then clear the clipboard.
    ReleaseAtQuit,
}

/// Moves the machine by one event.
#[must_use]
pub fn step(mut s: State, event: Event) -> (State, Vec<Action>) {
    let mut out = Vec::new();
    match event {
        Event::Open { mode } => {
            out.push(Action::CancelCode);
            s.open = true;
            s.mode = mode.clamp(0, 1);
            s.refreshes = 0;
            request(&mut s, &mut out);
        }
        Event::Close => {
            out.push(Action::CancelCode);
            out.push(Action::CloseDialog);
            s.open = false;
            s.live = None;
            s.generation += 1;
        }
        Event::Quit => {
            out.push(Action::ReleaseAtQuit);
            s.open = false;
            s.live = None;
            s.generation += 1;
        }
        Event::SwitchMode(tab) if s.open && tab.clamp(0, 1) != s.mode => {
            out.push(Action::CancelCode);
            s.mode = tab.clamp(0, 1);
            s.refreshes = 0;
            request(&mut s, &mut out);
        }
        Event::NewCode if s.open => {
            out.push(Action::CancelCode);
            s.refreshes = 0;
            request(&mut s, &mut out);
        }
        Event::Issued {
            generation,
            current_backend,
            code,
        } => issued(&mut s, &mut out, generation, current_backend, code),
        Event::ShowFailed if s.open => {
            out.push(Action::ReleaseCode);
            out.push(Action::ShowProblem);
            s.live = None;
            s.stage = Stage::Problem;
        }
        Event::CodeEnded { id, focused } if s.open && s.live == Some(id) => {
            expire(&mut s, &mut out, focused);
        }
        Event::CoordinatorStopped if s.open && s.live.is_some() => {
            out.push(Action::ReleaseCode);
            out.push(Action::ShowProblem);
            s.live = None;
            s.stage = Stage::Problem;
        }
        Event::Claimed if s.open && s.live.is_some() => {
            out.push(Action::ClearClipboard);
            out.push(Action::ShowPaired);
            s.live = None;
            s.stage = Stage::Paired;
        }
        Event::Tick { ran_out, focused } if s.open => tick(&mut s, &mut out, ran_out, focused),
        _ => {}
    }
    (s, out)
}

/// A new request: the number moves on, so every older answer is stale.
fn request(s: &mut State, out: &mut Vec<Action>) {
    s.live = None;
    s.generation += 1;
    s.stage = Stage::Making;
    out.push(Action::RequestCode {
        generation: s.generation,
    });
}

fn issued(
    s: &mut State,
    out: &mut Vec<Action>,
    generation: u64,
    current_backend: bool,
    code: Option<TokenId>,
) {
    let current = s.open && s.generation == generation && current_backend;
    match (current, code) {
        (true, Some(id)) => {
            s.live = Some(id);
            s.stage = Stage::Waiting;
            out.push(Action::ShowCode);
        }
        (true, None) => {
            s.stage = Stage::Problem;
            out.push(Action::ShowProblem);
        }
        (false, Some(_)) => out.push(Action::CancelLate),
        (false, None) => {}
    }
}

/// The live code ended: replace it, pause, or wait for the owner to come back.
fn expire(s: &mut State, out: &mut Vec<Action>, focused: bool) {
    out.push(Action::ReleaseCode);
    s.live = None;
    if s.refreshes >= MAX_AUTO_REFRESHES {
        s.stage = Stage::Paused;
        out.push(Action::ShowPaused);
    } else if focused {
        auto_refresh(s, out);
    } else {
        s.stage = Stage::Expired;
        out.push(Action::ShowExpired);
    }
}

fn auto_refresh(s: &mut State, out: &mut Vec<Action>) {
    s.refreshes += 1;
    request(s, out);
}

fn tick(s: &mut State, out: &mut Vec<Action>, ran_out: bool, focused: bool) {
    match s.stage {
        Stage::Waiting if ran_out => expire(s, out, focused),
        Stage::Expired if focused && s.refreshes < MAX_AUTO_REFRESHES => auto_refresh(s, out),
        _ => {}
    }
}

#[cfg(test)]
mod tests;
