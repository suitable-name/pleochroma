//! The life of a one-time code a dialog shows: made, counted down, copied, used, ended, cancelled.
//!
//! The three dialogs that show such a code (Add a render computer, the Settings access code and
//! the pairing dialog) differ in what they draw, not in what happens to the code, so what
//! happens is written once, here, and each dialog keeps only its own screen:
//!
//! - [`LiveCode`] holds the code on screen: its id, the coordinator that made it (the cancel goes
//!   there, also after a switch), the link in a wiping string, the countdown, whether this window
//!   put the link on the clipboard, and the coordinator's events.
//! - [`LiveCode::look`] is the one look at the code a tick takes: used (and from where), ended
//!   (expired, cancelled, or lost with lost events) or still running with so much time left. The
//!   decision itself is the pure [`verdict`].
//! - [`LiveCode::expire`], [`LiveCode::cancel`] and [`LiveCode::release_claimed`] are the three
//!   ways a code leaves the screen; each clears the clipboard if (and only if) this window put
//!   the link there, and only a cancel tells the coordinator.
//! - [`clipboard_line`] is the sentence about the clipboard the screen shows.
//!
//! A link or code is never logged and has no `Debug` here; the link is wiped when dropped.

use crate::{
    blocks::thread_start::spawn_named,
    control::backend::{CoordinatorBackend, CoordinatorEvent, EventReceiver, IssuedToken, TokenId},
    gui::{
        app::{AppWindow, ShellState},
        util::clipboard_thread,
    },
};
use slint::ComponentHandle;
use std::{
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};
use zeroize::{Zeroize, Zeroizing};

/// The longest lifetime a dialog counts down from: a small multiple of the coordinator's own
/// code lifetime, so a faulty reply cannot make the countdown overflow.
pub const MAX_CODE_LIFETIME: Duration = Duration::from_secs(4 * crate::enroll::TOKEN_TTL_SECS);

/// How long a dialog counts down from for a code the coordinator says lives `expires_in_secs`
/// more seconds: that time, at most [`MAX_CODE_LIFETIME`].
#[must_use]
pub fn code_lifetime(expires_in_secs: u64) -> Duration {
    Duration::from_secs(expires_in_secs).min(MAX_CODE_LIFETIME)
}

/// The moment `lifetime` after `now`; `now` itself when that moment cannot be represented.
#[must_use]
pub fn deadline(now: Instant, lifetime: Duration) -> Instant {
    now.checked_add(lifetime).unwrap_or(now)
}

/// The sentence about the clipboard under the countdown.
///
/// While the code runs it promises the clearing; once it ran out it says only what is true: the
/// clipboard was cleared if this window had put the link there, and nothing was copied
/// otherwise.
#[must_use]
pub const fn clipboard_line(ended: bool, had_copy: bool) -> &'static str {
    match (ended, had_copy) {
        (false, _) => "The clipboard is cleared when the code expires.",
        (true, true) => "The clipboard was cleared.",
        (true, false) => "Nothing was copied.",
    }
}

/// The time a code has left, counted from the moment it was shown.
#[derive(Clone, Copy)]
pub struct Countdown {
    expires: Instant,
    total: Duration,
}

impl Countdown {
    /// A countdown of `remaining` from now (at least one second long, so a fraction exists).
    #[must_use]
    pub fn new(remaining: Duration) -> Self {
        Self {
            expires: deadline(Instant::now(), remaining),
            total: remaining.max(Duration::from_secs(1)),
        }
    }

    /// The time that is left.
    #[must_use]
    pub fn left(&self) -> Duration {
        self.expires.saturating_duration_since(Instant::now())
    }

    /// `left` as a share of the whole time, 1 at the start and 0 at the end.
    #[must_use]
    pub fn fraction(&self, left: Duration) -> f32 {
        (left.as_secs_f32() / self.total.as_secs_f32()).clamp(0.0, 1.0)
    }
}

/// The use of a code: who used it and from where.
#[derive(Debug, PartialEq, Eq)]
pub struct Claim {
    /// The address the computer connected from.
    pub address: String,
    /// The certificate fingerprint of the computer, as the coordinator reports it (hex).
    pub fingerprint: String,
}

/// What one look at the code on screen found.
#[derive(Debug, PartialEq, Eq)]
pub enum Look {
    /// A computer used the code.
    Claimed(Claim),
    /// The code is over: expired, cancelled, run out, or gone from the coordinator's list.
    Ended,
    /// The code still waits, with this much time left.
    Running(Duration),
}

/// What the events, the clock and the coordinator's code list say about the code `id`.
///
/// The inputs are `events`, the loss of events (`lagged`), the coordinator's list of waiting
/// codes and the clock. A use of the code wins over its end; after lost events a code
/// the coordinator no longer lists is over (`pending` is asked only then).
pub fn verdict(
    id: TokenId,
    events: impl IntoIterator<Item = CoordinatorEvent>,
    lagged: bool,
    pending: impl FnOnce() -> Vec<TokenId>,
    left: Duration,
) -> Look {
    let mut ended = false;
    for event in events {
        match event {
            // The id decides; the role needs no check of its own, a code is issued for one.
            CoordinatorEvent::TokenClaimed {
                id: Some(used),
                peer,
                fingerprint,
                ..
            } if used == id => {
                return Look::Claimed(Claim {
                    address: peer.ip().to_string(),
                    fingerprint,
                });
            }
            CoordinatorEvent::TokenExpired { id: gone }
            | CoordinatorEvent::TokenCancelled { id: gone }
                if gone == id =>
            {
                ended = true;
            }
            _ => {}
        }
    }
    if ended || left.is_zero() || (lagged && !pending().contains(&id)) {
        Look::Ended
    } else {
        Look::Running(left)
    }
}

/// Cancels code `id` on `backend` from a thread named `thread`; the caller does not wait.
///
/// A cancel nobody started (a late answer, a code that ran out, a failed QR) and a cancel at quit
/// only log when it fails: the code runs out by itself.
pub fn cancel_in_background(backend: &Arc<dyn CoordinatorBackend>, id: TokenId, thread: &str) {
    cancel_reporting(backend, id, thread, |_| {});
}

/// [`cancel_in_background`] for a cancel the user started (closing or leaving a code dialog).
///
/// When the coordinator refuses, `report` gets the sentence ([`cancel_failure_text`]) from the
/// helper thread, to hand it to the window.
pub fn cancel_reporting(
    backend: &Arc<dyn CoordinatorBackend>,
    id: TokenId,
    thread: &str,
    report: impl FnOnce(String) + Send + 'static,
) {
    let backend = Arc::clone(backend);
    let started = spawn_named(thread, move || {
        if let Err(sentence) = backend.cancel_token(id) {
            tracing::warn!(
                "a one-time code could not be cancelled, it runs out by itself: {sentence}"
            );
            report(cancel_failure_text(&sentence));
        }
    });
    if let Err(error) = started {
        tracing::warn!("a one-time code could not be cancelled, it runs out by itself: {error}");
    }
}

/// What a dialog says when the coordinator could not cancel a code the user ended.
///
/// The code is still valid until it runs out, then the coordinator's own sentence.
#[must_use]
pub fn cancel_failure_text(sentence: &str) -> String {
    let lead = "The code could not be cancelled, so it stays valid until it runs out.";
    match sentence.trim() {
        "" => lead.to_owned(),
        reason => format!("{lead} {reason}"),
    }
}

/// A `report` for [`cancel_reporting`] that shows the sentence through `show`.
///
/// It runs on the window's event loop. `show` decides where it goes: the dialog's status line while the dialog is open,
/// else the window's banner ([`show_in_banner`]).
pub fn report_in_window(
    window: slint::Weak<AppWindow>,
    show: fn(&AppWindow, &str),
) -> impl FnOnce(String) + Send + 'static {
    move |text| {
        let _ = window.upgrade_in_event_loop(move |window| show(&window, &text));
    }
}

/// Shows `text` as a problem in the window's banner: the place for a sentence whose dialog is
/// already gone.
pub fn show_in_banner(window: &AppWindow, text: &str) {
    let shell = window.global::<ShellState>();
    shell.set_banner_text(text.into());
    shell.set_banner_tone(2);
}

/// What empties the clipboard at quit and says whether it was done in time.
type ClearAtQuit = Box<dyn Fn(Duration) -> bool + Send>;

/// The code a dialog shows.
pub struct LiveCode {
    id: TokenId,
    /// The coordinator that made it: the cancel goes there, whatever is shown later.
    backend: Arc<dyn CoordinatorBackend>,
    /// The pairing link, a secret; wiped when dropped.
    link: Zeroizing<String>,
    countdown: Countdown,
    /// True when this window put the link on the clipboard.
    copied: bool,
    /// Empties the clipboard at the end of the program.
    clear_at_quit: ClearAtQuit,
    /// The coordinator's events, to see when the code is used or ends.
    events: EventReceiver,
}

impl LiveCode {
    /// Takes the code `issued` by `backend`: the link goes into a wiping string, the code is wiped
    /// at once, and the coordinator's events are followed from now on. Also returns the name the
    /// coordinator gave (it numbers a name that is in use).
    pub fn new(backend: Arc<dyn CoordinatorBackend>, mut issued: IssuedToken) -> (Self, String) {
        // The reply carries the lifetime that is left, counted by the coordinator when it
        // answered, so no clock of this computer is compared with the coordinator's.
        let remaining = code_lifetime(issued.expires_in_secs);
        let id = issued.id;
        let name = std::mem::take(&mut issued.name);
        let (mut token, link) = issued.take_secrets();
        token.zeroize();
        let events = backend.events();
        let live = Self {
            id,
            backend,
            link: Zeroizing::new(link),
            countdown: Countdown::new(remaining),
            copied: false,
            clear_at_quit: Box::new(clipboard_thread::clear_secret_and_wait),
            events,
        };
        (live, name)
    }

    /// The code's name for the coordinator.
    #[must_use]
    pub const fn id(&self) -> TokenId {
        self.id
    }

    /// The link; only to draw it masked or as a picture.
    #[must_use]
    pub fn link(&self) -> &str {
        &self.link
    }

    /// The link to copy, or `None` when it is gone (the code ran out).
    #[must_use]
    pub fn copy_source(&self) -> Option<Zeroizing<String>> {
        (!self.link.is_empty()).then(|| self.link.clone())
    }

    /// The countdown, to draw it.
    #[must_use]
    pub const fn countdown(&self) -> Countdown {
        self.countdown
    }

    /// Records whether this window put the link on the clipboard. Set before the copy happens,
    /// so a close in between still clears the clipboard.
    pub const fn mark_copied(&mut self, copied: bool) {
        self.copied = copied;
    }

    /// True when this window put the link on the clipboard and has not taken it back.
    #[must_use]
    pub const fn copied(&self) -> bool {
        self.copied
    }

    /// The events since the last call, and whether some were lost. For a dialog that decides
    /// with [`verdict`] itself because it must not read the status on the UI thread (the pairing
    /// dialog asks the list on a helper thread).
    #[must_use]
    pub fn take_events(&self) -> (Vec<CoordinatorEvent>, bool) {
        let events: Vec<CoordinatorEvent> = self.events.try_iter().collect();
        (events, self.events.take_lagged().is_some())
    }

    /// One look at the code: its events since the last look, the coordinator's list after lost
    /// events, and the clock.
    #[must_use]
    pub fn look(&self) -> Look {
        let (events, lagged) = self.take_events();
        verdict(
            self.id,
            events,
            lagged,
            || {
                self.backend
                    .status()
                    .pending_tokens
                    .iter()
                    .map(|token| token.id)
                    .collect()
            },
            self.countdown.left(),
        )
    }

    /// Empties the clipboard if it still holds the link this window copied.
    pub fn clear_clipboard(&mut self) {
        if std::mem::take(&mut self.copied) {
            clipboard_thread::clear_secret();
        }
    }

    /// [`Self::clear_clipboard`] for the end of the program: waits up to `wait` until the
    /// clipboard thread has emptied the clipboard. Whether a copy of this window was taken back
    /// in time (`false` when this window copied nothing).
    pub fn clear_clipboard_and_wait(&mut self, wait: Duration) -> bool {
        std::mem::take(&mut self.copied) && (self.clear_at_quit)(wait)
    }

    /// Replaces what empties the clipboard at quit, to see that the quit path asks for it.
    #[cfg(test)]
    pub(crate) fn set_clear_at_quit(&mut self, clear: ClearAtQuit) {
        self.clear_at_quit = clear;
    }

    /// The code ran out: the clipboard is cleared, the link is wiped (nothing to copy any more).
    /// Returns whether a copy was taken back, for [`clipboard_line`].
    pub fn expire(&mut self) -> bool {
        let had_copy = self.copied;
        self.clear_clipboard();
        self.link = Zeroizing::new(String::new());
        had_copy
    }

    /// The coordinator and id to cancel, after clearing the clipboard; the code is gone.
    #[must_use]
    pub fn cancel_target(mut self) -> (Arc<dyn CoordinatorBackend>, TokenId) {
        self.clear_clipboard();
        (self.backend, self.id)
    }

    /// Cancels the code on the coordinator that made it (without waiting) and clears the
    /// clipboard. A failure is only logged: use this for a cancel nobody asked for.
    pub fn cancel(self, thread: &str) {
        let (backend, id) = self.cancel_target();
        cancel_in_background(&backend, id, thread);
    }

    /// [`Self::cancel`] for a cancel the user started: a failure is handed to `report` (see
    /// [`cancel_reporting`]).
    pub fn cancel_reporting(self, thread: &str, report: impl FnOnce(String) + Send + 'static) {
        let (backend, id) = self.cancel_target();
        cancel_reporting(&backend, id, thread, report);
    }

    /// [`Self::cancel`] for the end of the program: clears the clipboard and cancels the code,
    /// waiting up to `wait` for each, because nothing of this process runs afterwards. A cancel
    /// that is not confirmed in time is logged: the code then runs out by itself.
    pub fn cancel_before_quit(mut self, wait: Duration) {
        self.clear_clipboard_and_wait(wait);
        let (backend, id) = self.cancel_target();
        let (done, finished) = mpsc::channel();
        let started = spawn_named("code-cancel-at-quit", move || {
            let _ = done.send(backend.cancel_token(id));
        });
        if started.is_err() || finished.recv_timeout(wait) != Ok(Ok(())) {
            tracing::warn!("a one-time code could not be cancelled at quit, it runs out by itself");
        }
    }

    /// The code was used: it needs no cancelling, only the clipboard is cleared.
    pub fn release_claimed(mut self) {
        self.clear_clipboard();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        control::backend::{CoordinatorState, PeerRole},
        test_support::gui::FakeBackend,
    };

    fn claimed(code: Option<u64>) -> CoordinatorEvent {
        CoordinatorEvent::TokenClaimed {
            id: code.map(TokenId),
            role: PeerRole::Worker,
            fingerprint: "ab".repeat(32),
            peer: "10.0.0.9:4000".parse().unwrap(),
        }
    }

    /// The claim `claimed` makes.
    fn claim() -> Claim {
        Claim {
            address: "10.0.0.9".to_owned(),
            fingerprint: "ab".repeat(32),
        }
    }

    const MINUTE: Duration = Duration::from_secs(60);

    /// A use of the live code is a claim from its address; another code's use, a use of a code
    /// this API did not issue and a use that comes after the code ended are decided as written.
    /// Fails if the id is not compared or the address is not the peer's.
    #[test]
    fn only_the_use_of_the_live_code_is_a_claim() {
        let id = TokenId(7);
        let run = |events| verdict(id, events, false, Vec::new, MINUTE);
        assert_eq!(run(vec![claimed(Some(7))]), Look::Claimed(claim()));
        assert_eq!(run(vec![claimed(Some(8))]), Look::Running(MINUTE));
        assert_eq!(run(vec![claimed(None)]), Look::Running(MINUTE));
        assert_eq!(
            run(vec![
                CoordinatorEvent::TokenExpired { id },
                claimed(Some(7))
            ]),
            Look::Claimed(claim()),
            "a use wins over an end"
        );
    }

    /// The code ends when its own expiry or cancel is announced, when the clock reaches zero, and
    /// after lost events when the coordinator no longer lists it; another code's end, and a code
    /// the coordinator still lists, do not end it. Fails if any of the four is dropped, or if the
    /// list is asked without lost events.
    #[test]
    fn a_code_ends_by_event_by_clock_or_by_the_list_after_lost_events() {
        let id = TokenId(7);
        let ended = |events, lagged, pending: Vec<TokenId>, left| {
            verdict(id, events, lagged, move || pending, left) == Look::Ended
        };
        let expired = |n| CoordinatorEvent::TokenExpired { id: TokenId(n) };
        assert!(ended(vec![expired(7)], false, vec![], MINUTE));
        assert!(ended(
            vec![CoordinatorEvent::TokenCancelled { id }],
            false,
            vec![],
            MINUTE
        ));
        assert!(!ended(vec![expired(8)], false, vec![], MINUTE));
        assert!(ended(vec![], false, vec![], Duration::ZERO));
        assert!(
            ended(vec![], true, vec![TokenId(1)], MINUTE),
            "lost, and not listed"
        );
        assert!(
            !ended(vec![], true, vec![id], MINUTE),
            "lost, but still listed"
        );
        // Without lost events the list is not asked at all.
        let look = verdict(id, vec![], false, || panic!("asked the list"), MINUTE);
        assert_eq!(look, Look::Running(MINUTE));
    }

    /// The sentence about the clipboard is a promise while the code runs, and afterwards says
    /// "cleared" only when a copy was taken back. Fails if an unused clipboard is
    /// reported as cleared.
    #[test]
    fn the_clipboard_sentence_is_true_for_every_case() {
        assert_eq!(
            clipboard_line(false, false),
            "The clipboard is cleared when the code expires."
        );
        assert_eq!(clipboard_line(false, true), clipboard_line(false, false));
        assert_eq!(clipboard_line(true, true), "The clipboard was cleared.");
        assert_eq!(clipboard_line(true, false), "Nothing was copied.");
    }

    /// A lifetime the coordinator reports cannot overflow the deadline, and the fraction is a
    /// share of the whole time. Fails if the cap or the clamp goes.
    #[test]
    fn the_countdown_is_bounded_and_its_fraction_runs_from_one_to_zero() {
        assert_eq!(code_lifetime(180), Duration::from_secs(180));
        assert_eq!(code_lifetime(u64::MAX), MAX_CODE_LIFETIME);
        let count = Countdown::new(MINUTE);
        assert!((count.fraction(MINUTE) - 1.0).abs() < 1e-6);
        assert!(count.fraction(Duration::ZERO).abs() < 1e-6);
        assert!((count.fraction(MINUTE * 3) - 1.0).abs() < 1e-6, "clamped");
        assert!(Countdown::new(Duration::ZERO).left() <= Duration::from_secs(1));
    }

    /// A code issued by a backend, followed by its events.
    fn live_on(fake: &Arc<FakeBackend>) -> (LiveCode, String) {
        let backend: Arc<dyn CoordinatorBackend> = fake.clone();
        let issued = backend
            .issue_token(PeerRole::Worker, "Box")
            .expect("issued");
        LiveCode::new(backend, issued)
    }

    /// The life cycle through a backend: the name is the one the coordinator gave, a claim event
    /// shows as a claim and the code is released without a cancel; a second code expires (its
    /// link is wiped) and is then cancelled exactly once on the coordinator that made it.
    /// Fails if a used code is cancelled, an expired code keeps its link, or the cancel names
    /// another coordinator or id.
    #[test]
    fn the_life_cycle_used_then_expired_then_cancelled() {
        let fake = Arc::new(FakeBackend::new(CoordinatorState::Running));
        fake.number_issued_names(Some(2));
        let (used, name) = live_on(&fake);
        assert_eq!(name, "Box 2");
        assert_eq!(used.link(), "test-link");
        assert!(used.copy_source().is_some());
        fake.push_event(&claimed(Some(1)));
        assert_eq!(used.look(), Look::Claimed(claim()));
        // Events are taken once; the fake's code lives 0 seconds, so the second look is its end.
        assert_eq!(used.look(), Look::Ended);
        used.release_claimed();
        assert!(
            !fake.calls().iter().any(|c| c.starts_with("cancel_token")),
            "a used code was cancelled: {:?}",
            fake.calls()
        );

        let (mut ending, _) = live_on(&fake);
        assert!(!ending.expire(), "nothing was copied");
        assert_eq!(ending.link(), "");
        assert!(
            ending.copy_source().is_none(),
            "an expired code offers nothing to copy"
        );
        let (backend, id) = ending.cancel_target();
        assert_eq!(id, TokenId(1));
        backend.cancel_token(id).unwrap();
        let cancels = fake
            .calls()
            .iter()
            .filter(|c| c.starts_with("cancel_token:1"))
            .count();
        assert_eq!(cancels, 1);
    }

    /// A cancel that could not be made says why, in a sentence, instead of vanishing.
    #[test]
    fn a_cancel_that_cannot_be_made_returns_its_sentence() {
        let fake = Arc::new(FakeBackend::new(CoordinatorState::Running));
        fake.fail_cancel_with(Some("The coordinator is not running."));
        let (live, _) = live_on(&fake);
        let (backend, id) = live.cancel_target();
        assert_eq!(
            backend.cancel_token(id),
            Err("The coordinator is not running.".to_owned())
        );
        fake.fail_cancel_with(None);
        assert_eq!(backend.cancel_token(id), Ok(()));
    }

    /// A cancel the user started reports the coordinator's sentence back (the window
    /// shows it in the dialog's status line); a cancel that works reports nothing; the plain
    /// background cancel (late answers, quit) never reports and only logs.
    #[test]
    fn a_user_cancel_that_fails_reports_the_sentence_and_one_that_works_stays_silent() {
        use std::sync::{Mutex, mpsc};
        let fake = Arc::new(FakeBackend::new(CoordinatorState::Running));
        fake.fail_cancel_with(Some("The coordinator is not running."));
        let (live, _) = live_on(&fake);
        let (tx, rx) = mpsc::channel();
        let tx = Mutex::new(tx);
        live.cancel_reporting("test-cancel-report", move |text| {
            let _ = tx.lock().unwrap().send(text);
        });
        let text = rx
            .recv_timeout(Duration::from_secs(10))
            .expect("the sentence is reported");
        assert!(text.contains("The coordinator is not running."), "{text}");
        assert!(text.contains("until it runs out"), "{text}");
        assert_eq!(
            text,
            cancel_failure_text("The coordinator is not running."),
            "the dialog shows the shared wording"
        );

        fake.fail_cancel_with(None);
        let (live, _) = live_on(&fake);
        let (tx, rx) = mpsc::channel::<String>();
        let tx = Mutex::new(tx);
        live.cancel_reporting("test-cancel-quiet", move |text| {
            let _ = tx.lock().unwrap().send(text);
        });
        // The helper thread ends without having reported: its sender is dropped with it.
        assert!(rx.recv_timeout(Duration::from_secs(10)).is_err());
        assert_eq!(cancel_failure_text(" "), cancel_failure_text(""));
    }

    /// The end of the program clears a copy and waits for it, and a window that copied nothing
    /// has nothing to wait for. Fails if the flag is kept after the clear (a second clear would
    /// touch a clipboard that holds something else) or if a window with no copy reports one.
    #[test]
    fn the_clear_at_quit_takes_the_copy_flag_and_reports_a_copy_only_when_there_was_one() {
        let fake = Arc::new(FakeBackend::new(CoordinatorState::Running));
        let (mut live, _) = live_on(&fake);
        assert!(
            !live.clear_clipboard_and_wait(MINUTE),
            "a window that copied nothing reported a copy"
        );
        live.mark_copied(true);
        assert!(
            live.clear_clipboard_and_wait(MINUTE),
            "the clear at quit did not finish"
        );
        assert!(!live.copied(), "the flag stayed set after the clear");
    }

    /// The copy flag is set before the copy, kept by `expire` for the sentence, and cleared by
    /// the expiry. Fails if `expire` does not report the copy or leaves the flag set.
    #[test]
    fn expiry_reports_a_copy_and_forgets_it() {
        let fake = Arc::new(FakeBackend::new(CoordinatorState::Running));
        let (mut live, _) = live_on(&fake);
        assert!(!live.copied());
        live.mark_copied(true);
        assert!(live.copied());
        assert!(live.expire(), "the copy was not reported");
        assert!(
            !live.copied(),
            "the flag stayed set after the clipboard was cleared"
        );
    }
}
