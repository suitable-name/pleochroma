//! "Add a coordinator": the dialog that pairs this computer with another coordinator.
//!
//! The Slint side (`ui/add_coordinator.slint`, `AddCoordinatorDialog` and the `AddState` global)
//! only draws. This file checks what is typed, reads the clipboard for the Paste buttons, and
//! pairs on a helper thread: [`remotes::add_from_link`] for a pairing link, or
//! [`remotes::add_from_code`] for a code and an address. A new coordinator is shown at once
//! through the [`Switcher`].
//!
//! The link and the code are secrets. They are held in wiping strings, never logged, never put
//! in a window title, and removed from any error text before it is shown. The pasted link is
//! kept in a wiping string of the dialog itself (`Ctx::link`, one per window, never shared);
//! once it parses, the link field shows only its masked form (the code replaced by dots) and
//! Connect uses the kept link. The Show button next to the field shows the whole link and Hide
//! masks it again. Typing in the field replaces the kept link. The dialog empties the fields,
//! and hides the link again, when it closes and after a successful pairing.
//!
//! A clipboard read answers later. Its answer, text or failure, is taken in only when the
//! dialog is still the one that asked: open, not pairing, on the tab of the field, and with no
//! newer input for that field (closing, opening, a tab change, typing in it, another Paste or
//! Connect each drop the outstanding answer).

use crate::{
    blocks::thread_start::spawn_named,
    gui::{
        app::{AddState, AppWindow, RunHereState, SwitcherState, WizardState},
        switcher::{Switcher, access_label},
        util::{
            clipboard::{ClipboardError, WipedText},
            clipboard_thread, lock, mask_link,
            work::could_not_start,
        },
    },
    settings::remotes,
};
use pleochroma_net::{messages::PeerRole, pairing::PairingLink};
use slint::{ComponentHandle, SharedString, Timer, TimerMode};
use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak as RcWeak},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    time::Duration,
};
use zeroize::Zeroizing;

/// How often the dialog looks for the answer of its helper thread.
const TICK: Duration = Duration::from_millis(200);

/// The repeating timer that looks for the answer of the pairing thread. The window's is a
/// [`Timer`]; a test counts the starts and stops of its own.
trait AnswerTimer {
    /// Starts calling `tick` every [`TICK`].
    fn begin(&self, tick: Box<dyn FnMut()>);
    /// Stops the calls.
    fn end(&self);
}

impl AnswerTimer for Timer {
    fn begin(&self, tick: Box<dyn FnMut()>) {
        self.start(TimerMode::Repeated, TICK, tick);
    }

    fn end(&self) {
        self.stop();
    }
}

/// The answer of the pairing thread.
enum Msg {
    /// The coordinator is saved under this id, or the reason it could not be.
    Paired(Result<String, String>),
}

/// Sends the answer of the pairing thread when it is dropped, so the dialog is never left busy:
/// a thread that panics before it answers sends a plain-words failure.
struct Reply {
    tx: Sender<Msg>,
    answer: Option<Result<String, String>>,
}

impl Reply {
    const fn new(tx: Sender<Msg>) -> Self {
        Self { tx, answer: None }
    }

    fn set(&mut self, answer: Result<String, String>) {
        self.answer = Some(answer);
    }
}

impl Drop for Reply {
    fn drop(&mut self) {
        let answer = self
            .answer
            .take()
            .unwrap_or_else(|| Err("The connection stopped unexpectedly. Try again.".to_owned()));
        let _ = self.tx.send(Msg::Paired(answer));
    }
}

/// What the link field shows for `link`: the masked form when it parses, otherwise the text as
/// typed.
fn shown_link(link: &str) -> String {
    if PairingLink::parse(link).is_ok() {
        mask_link(link)
    } else {
        link.to_owned()
    }
}

/// What the link field shows for `link`: the whole link while it is `revealed`, otherwise
/// [`shown_link`].
fn displayed_link(link: &str, revealed: bool) -> String {
    if revealed {
        link.to_owned()
    } else {
        shown_link(link)
    }
}

/// True when `field` is what the dialog itself put into the link field for the kept link (the
/// masked form, or the text as typed), so the user has not typed since.
fn field_shows_kept_link(field: &str, kept: &str) -> bool {
    let field = field.trim();
    field == kept || field == shown_link(kept)
}

/// Takes in a pasted or typed pairing link: keeps it, checks it, and shows the masked form in
/// the link field once it parses (the whole link while the person has chosen Show). The paste
/// button and typing in the field both come here.
fn take_link(window: &AppWindow, link: &Kept, text: &str) {
    let text = Zeroizing::new(text.trim().to_owned());
    link.set(&text);
    let state = window.global::<AddState>();
    if PairingLink::parse(&text).is_err() {
        // Text that is no link has nothing to hide.
        state.set_link_revealed(false);
    }
    state.set_link(displayed_link(&text, state.get_link_revealed()).into());
    check(window, &text);
}

/// The Show / Hide button of the link field: shows the kept link in full, or masks it again.
/// Does nothing while the kept text is no link.
fn toggle_reveal(window: &AppWindow, link: &Kept) {
    let state = window.global::<AddState>();
    let kept = link.get();
    let revealed = !state.get_link_revealed() && PairingLink::parse(&kept).is_ok();
    state.set_link_revealed(revealed);
    state.set_link(displayed_link(&kept, revealed).into());
}

/// True while another whole-window overlay is open.
///
/// Those are the first-run wizard, "Add a coordinator", the forget confirmation and "Run a
/// coordinator here". The pairing dialog does not open then: two overlays never stack.
#[must_use]
pub fn other_overlay_open(window: &AppWindow) -> bool {
    window.global::<AddState>().get_open()
        || window.global::<WizardState>().get_open()
        || window.global::<SwitcherState>().get_forget_open()
        || window.global::<RunHereState>().get_open()
}

/// A secret text of one dialog (the pairing link, or the code field as last seen), in a wiping
/// string. The handle is cheap to clone and may move to the paste callback; a dialog never
/// shares it with another dialog.
#[derive(Clone, Default)]
struct Kept(Arc<Mutex<Zeroizing<String>>>);

impl Kept {
    /// A copy of the kept link.
    fn get(&self) -> Zeroizing<String> {
        Zeroizing::new(lock(&self.0).as_str().to_owned())
    }

    /// Keeps `text` (the old text is wiped).
    fn set(&self, text: &Zeroizing<String>) {
        lock(&self.0).clone_from(text);
    }

    /// Forgets the kept text.
    fn forget(&self) {
        *lock(&self.0) = Zeroizing::new(String::new());
    }
}

/// A field a Paste button fills.
#[derive(Clone, Copy)]
enum Field {
    Link,
    Code,
}

impl Field {
    /// The field of `AddState.paste(which)`: 0 the link field, 1 the code field.
    const fn of_button(which: i32) -> Self {
        if which == 0 { Self::Link } else { Self::Code }
    }

    /// The tab (`AddState.mode`) that shows the field.
    const fn mode(self) -> i32 {
        match self {
            Self::Link => 0,
            Self::Code => 1,
        }
    }
}

/// Counts, for each field, the inputs that replace what an outstanding clipboard read was
/// asked for. Only the UI thread reads and writes the counts; they are atomic because the
/// paste callback travels through the clipboard thread.
#[derive(Default)]
struct Revisions {
    link: AtomicU64,
    code: AtomicU64,
}

impl Revisions {
    const fn of(&self, field: Field) -> &AtomicU64 {
        match field {
            Field::Link => &self.link,
            Field::Code => &self.code,
        }
    }

    /// Drops the outstanding reads of `field` and returns the revision of the newest input.
    fn supersede(&self, field: Field) -> u64 {
        self.of(field).fetch_add(1, Ordering::Relaxed) + 1
    }

    /// Drops the outstanding reads of both fields: the dialog they were asked in is gone.
    fn supersede_all(&self) {
        self.supersede(Field::Link);
        self.supersede(Field::Code);
    }

    fn is_current(&self, field: Field, revision: u64) -> bool {
        self.of(field).load(Ordering::Relaxed) == revision
    }
}

/// What a Paste button hands to the answer of its clipboard read.
struct PasteRequest {
    field: Field,
    revision: u64,
    revisions: Arc<Revisions>,
    link: Kept,
    seen_code: Kept,
}

impl PasteRequest {
    /// True while the dialog on screen still waits for this read.
    fn is_wanted(&self, state: &AddState<'_>) -> bool {
        self.revisions.is_current(self.field, self.revision)
            && state.get_open()
            && !state.get_busy()
            && state.get_mode() == self.field.mode()
    }

    /// Takes in the answer of the read, or drops it when the dialog no longer waits for it.
    fn deliver(&self, window: &AppWindow, result: Result<WipedText, ClipboardError>) {
        let state = window.global::<AddState>();
        if !self.is_wanted(&state) {
            return;
        }
        let Ok(text) = result else {
            state.set_error("The clipboard is not available or holds no text.".into());
            return;
        };
        let text = text.trim();
        state.set_error(SharedString::new());
        match self.field {
            Field::Link => {
                // A pasted link starts masked, whatever the last one was.
                state.set_link_revealed(false);
                take_link(window, &self.link, text);
            }
            Field::Code => {
                self.seen_code.set(&Zeroizing::new(text.to_owned()));
                state.set_code(text.into());
                check(window, &self.link.get());
            }
        }
    }
}

/// What the dialog remembers between ticks.
struct Ctx {
    window: slint::Weak<AppWindow>,
    /// Where a new coordinator is shown; none for a dialog drawn without a shell (the window
    /// checks).
    switcher: Option<Switcher>,
    /// The pairing link the user pasted or typed. The link field shows its masked form once it
    /// parses; Connect pairs with this. Each dialog keeps its own.
    link: Kept,
    /// What outdates the outstanding clipboard reads.
    revisions: Arc<Revisions>,
    /// The code field as last seen, so that an edit of it is told from an edit elsewhere.
    seen_code: Kept,
    /// The tab as last seen.
    seen_mode: Cell<i32>,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    /// The link or code the running attempt used, to scrub it from an error text.
    secrets: RefCell<Vec<Zeroizing<String>>>,
    timer: Box<dyn AnswerTimer>,
    /// True from the moment the pairing thread started until its answer is taken in by
    /// [`Self::tick`]. Kept here and not read from the window, so a tick still settles the
    /// timer of an attempt whose window is gone.
    running: Cell<bool>,
}

/// Connects the dialog. It opens through [`open`] (the switcher's "Add a coordinator…") and
/// selects a new coordinator through `switcher`.
pub fn wire(window: &AppWindow, switcher: &Switcher) {
    connect_dialog(window, Some(switcher.clone()));
}

/// Connects the dialog of a window that has no switcher (the window checks): the fields, the
/// Show button and the pasted link work, and a pairing is saved but not shown.
pub fn attach(window: &AppWindow) {
    connect_dialog(window, None);
}

fn connect_dialog(window: &AppWindow, switcher: Option<Switcher>) {
    let ctx = Rc::new(Ctx::new(window.as_weak(), switcher));
    let state = window.global::<AddState>();
    state.set_open(false);
    state.on_close_requested({
        let ctx = Rc::clone(&ctx);
        move || ctx.close()
    });
    state.on_edited({
        let ctx = Rc::clone(&ctx);
        move || ctx.edited()
    });
    state.on_paste({
        let ctx = Rc::clone(&ctx);
        move |which| ctx.paste(which)
    });
    state.on_reveal_toggled({
        let ctx = Rc::clone(&ctx);
        move || {
            if let Some(window) = ctx.window.upgrade() {
                toggle_reveal(&window, &ctx.link);
            }
        }
    });
    state.on_forget_link({
        let ctx = Rc::clone(&ctx);
        move || ctx.forget_inputs()
    });
    state.on_connect({
        let ctx = Rc::clone(&ctx);
        move || {
            ctx.connect();
            arm(&ctx);
        }
    });
}

/// Starts looking for the answer of the pairing thread, only while an attempt is running: an
/// idle dialog costs no timer wake-ups.
fn arm(ctx: &Rc<Ctx>) {
    let me: RcWeak<Ctx> = Rc::downgrade(ctx);
    start_watch(
        ctx.timer.as_ref(),
        ctx.is_busy(),
        Box::new(move || {
            if let Some(ctx) = me.upgrade() {
                ctx.tick();
            }
        }),
    );
}

/// Starts `timer` when a pairing attempt runs (`busy`); an attempt that did not begin starts
/// nothing.
fn start_watch(timer: &dyn AnswerTimer, busy: bool, tick: Box<dyn FnMut()>) {
    if busy {
        timer.begin(tick);
    }
}

/// Stops `timer` once no attempt runs (`busy` is false), which is what the first tick after the
/// answer does.
fn settle_watch(timer: &dyn AnswerTimer, busy: bool) {
    if !busy {
        timer.end();
    }
}

/// Opens the dialog on the pairing-link tab with empty fields.
pub fn open(window: &AppWindow) {
    let state = window.global::<AddState>();
    state.set_mode(0);
    clear_fields(&state);
    state.set_error(SharedString::new());
    state.set_busy(false);
    check(window, "");
    state.set_open(true);
}

/// Empties the three fields, forgets the kept link and drops the outstanding clipboard reads
/// (the dialog of this window does both, on the callback) and hides the link again.
fn clear_fields(state: &AddState<'_>) {
    state.invoke_forget_link();
    state.set_link_revealed(false);
    state.set_link(SharedString::new());
    state.set_address(SharedString::new());
    state.set_code(SharedString::new());
}

impl Ctx {
    fn new(window: slint::Weak<AppWindow>, switcher: Option<Switcher>) -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            window,
            switcher,
            link: Kept::default(),
            revisions: Arc::default(),
            seen_code: Kept::default(),
            seen_mode: Cell::new(0),
            tx,
            rx,
            secrets: RefCell::new(Vec::new()),
            timer: Box::new(Timer::default()),
            running: Cell::new(false),
        }
    }

    fn close(&self) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let state = window.global::<AddState>();
        if state.get_busy() {
            return;
        }
        clear_fields(&state);
        state.set_error(SharedString::new());
        state.set_open(false);
    }

    /// A field or the tab changed: checks what is typed and drops the clipboard reads the change
    /// replaces.
    fn edited(&self) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let state = window.global::<AddState>();
        // Typing again leaves the last problem behind.
        state.set_error(SharedString::new());
        let mode = state.get_mode();
        if self.seen_mode.replace(mode) != mode {
            self.revisions.supersede_all();
        }
        let code = Zeroizing::new(state.get_code().as_str().to_owned());
        if *self.seen_code.get() != *code {
            self.seen_code.set(&code);
            self.revisions.supersede(Field::Code);
        }
        let field = state.get_link();
        // In link mode the text the user typed replaces the kept link; the masked form the
        // dialog put there itself (a tab switch also lands here) does not.
        if mode == 0 && !field_shows_kept_link(&field, &self.link.get()) {
            self.revisions.supersede(Field::Link);
            take_link(&window, &self.link, &field);
        } else {
            check(&window, &self.link.get());
        }
    }

    /// The dialog opens or empties its fields: forgets what it kept of them and drops the
    /// outstanding clipboard reads.
    fn forget_inputs(&self) {
        self.revisions.supersede_all();
        self.link.forget();
        self.seen_code.forget();
        if let Some(window) = self.window.upgrade() {
            self.seen_mode.set(window.global::<AddState>().get_mode());
        }
    }

    /// The Paste buttons: 0 the link field, 1 the code field. The clipboard is read on its own
    /// thread; this handler returns first and the answer is taken in when it arrives, if the
    /// dialog still waits for it.
    fn paste(&self, which: i32) {
        let field = Field::of_button(which);
        let request = PasteRequest {
            field,
            revision: self.revisions.supersede(field),
            revisions: Arc::clone(&self.revisions),
            link: self.link.clone(),
            seen_code: self.seen_code.clone(),
        };
        let started = clipboard_thread::read_text(&self.window, move |window, result| {
            request.deliver(window, result);
        });
        if let (Err(e), Some(window)) = (started, self.window.upgrade()) {
            window
                .global::<AddState>()
                .set_error(could_not_start(&e).into());
        }
    }

    /// "Connect": pairs on a helper thread.
    fn connect(&self) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let state = window.global::<AddState>();
        if state.get_busy() || !state.get_can_connect() {
            return;
        }
        let link_mode = state.get_mode() == 0;
        let link = self.link.get();
        let code = Zeroizing::new(state.get_code().trim().to_owned());
        let address = state.get_address().trim().to_owned();
        *self.secrets.borrow_mut() = secrets_of(&link, &code);
        // The attempt uses what is in the fields now; a paste asked before it must not change them.
        self.revisions.supersede_all();
        state.set_busy(true);
        state.set_error(SharedString::new());
        state.set_status_text("Connecting…".into());
        state.set_status_level(1);

        let tx = self.tx.clone();
        let spawned = spawn_named("add-coordinator", move || {
            // Answers from its drop, so even a panic below leaves the dialog usable.
            let mut reply = Reply::new(tx);
            let result = if link_mode {
                remotes::add_from_link(&link)
            } else {
                remotes::add_from_code(&code, &address)
            };
            reply.set(result.map(|id| id.0));
        });
        if let Err(e) = begin_attempt(&self.running, spawned) {
            state.set_busy(false);
            state.set_error(format!("Could not start the connection: {e}").into());
        }
    }

    /// Takes in the answer of the pairing thread.
    fn tick(&self) {
        while let Ok(Msg::Paired(result)) = self.rx.try_recv() {
            self.running.set(false);
            let Some(window) = self.window.upgrade() else {
                continue;
            };
            let state = window.global::<AddState>();
            state.set_busy(false);
            match result {
                Ok(id) => {
                    self.secrets.borrow_mut().clear();
                    clear_fields(&state);
                    state.set_error(SharedString::new());
                    state.set_open(false);
                    // Pairing again with the coordinator that is shown (a code for full
                    // administration after monitor access) opens its backend anew.
                    if let Some(switcher) = &self.switcher {
                        switcher.show_paired(&id);
                    }
                }
                Err(reason) => {
                    let shown = self.scrub(&reason);
                    state.set_error(shown.into());
                }
            }
        }
        settle_watch(self.timer.as_ref(), self.is_busy());
    }

    /// True while a pairing attempt runs (its answer is not taken in yet).
    const fn is_busy(&self) -> bool {
        self.running.get()
    }

    /// The error in plain words, with any text of the link or the code taken out.
    fn scrub(&self, reason: &str) -> String {
        scrub_text(reason, &self.secrets.borrow())
    }
}

/// Marks an attempt as running when its thread `spawned`; a refused thread leaves the dialog
/// idle and hands the error back (no attempt, so no answer timer).
fn begin_attempt<T, E>(running: &Cell<bool>, spawned: Result<T, E>) -> Result<(), E> {
    spawned.map(|_| running.set(true))
}

/// Everything an attempt must keep off the screen: the link, its token on its own, the code.
fn secrets_of(link: &Zeroizing<String>, code: &Zeroizing<String>) -> Vec<Zeroizing<String>> {
    let mut secrets = vec![link.clone(), code.clone()];
    if let Ok(parsed) = PairingLink::parse(link) {
        secrets.push(parsed.token);
    }
    secrets
}

/// `reason` in plain words, with any text of `secrets` taken out. The whole link goes first, so
/// the token on its own is only left to remove when an error quotes just that.
fn scrub_text(reason: &str, secrets: &[Zeroizing<String>]) -> String {
    let mut text = reason.trim().to_owned();
    for secret in secrets {
        if !secret.is_empty() {
            text = text.replace(secret.as_str(), "…");
        }
    }
    if text.is_empty() {
        "The coordinator could not be paired. Check the code and the address, then try again."
            .to_owned()
    } else {
        text
    }
}

/// Checks what is typed in the current tab and sets the footer line, the "this link contains"
/// card and whether Connect is possible.
fn check(window: &AppWindow, link: &str) {
    let state = window.global::<AddState>();
    let outcome = if state.get_mode() == 0 {
        check_link(link)
    } else {
        check_manual(state.get_address().as_str(), state.get_code().as_str())
    };
    state.set_link_ok(outcome.card.is_some());
    if let Some(card) = outcome.card {
        state.set_link_name(card.name.into());
        state.set_link_place(card.place.into());
        state.set_link_access(card.access.into());
        state.set_link_expires(expires_text().into());
    }
    state.set_status_text(outcome.text.into());
    state.set_status_level(outcome.level);
    state.set_can_connect(outcome.ok);
}

/// What the "expires" line of the card says. A link does not carry the time it was made, so the
/// time left is not known here: the line says how long a code lives from the moment it was made.
fn expires_text() -> String {
    format!(
        "Lasts {} min after it was made, one use",
        crate::enroll::TOKEN_TTL_SECS.div_ceil(60)
    )
}

/// What a checked link names.
#[derive(Debug, PartialEq, Eq)]
struct Card {
    name: String,
    place: String,
    access: String,
}

/// The result of checking the typed text.
#[derive(Debug, PartialEq, Eq)]
struct Outcome {
    /// Connect may be pressed.
    ok: bool,
    /// The footer line.
    text: String,
    /// 0 fine, 1 information, 2 problem.
    level: i32,
    /// What the link names (link tab only).
    card: Option<Card>,
}

impl Outcome {
    fn info(text: &str) -> Self {
        Self {
            ok: false,
            text: text.to_owned(),
            level: 1,
            card: None,
        }
    }

    const fn problem(text: String) -> Self {
        Self {
            ok: false,
            text,
            level: 2,
            card: None,
        }
    }
}

/// Reads a pasted pairing link without using it: the footer says whether it can be used.
fn check_link(text: &str) -> Outcome {
    let text = text.trim();
    if text.is_empty() {
        return Outcome::info("Paste the pairing link from the other coordinator.");
    }
    match PairingLink::parse(text) {
        Err(e) => Outcome::problem(e.to_string()),
        Ok(link) => match link.role {
            PeerRole::Monitor | PeerRole::Admin => {
                let access = if link.role == PeerRole::Admin {
                    access_label(crate::control::backend::AccessRole::Admin)
                } else {
                    access_label(crate::control::backend::AccessRole::Monitor)
                };
                let name = remotes::display_name(&link.name);
                let place = link
                    .addrs
                    .first()
                    .map_or_default(ToString::to_string);
                Outcome {
                    ok: true,
                    text: "Link looks valid".to_owned(),
                    level: 0,
                    card: Some(Card {
                        name,
                        place,
                        access: access.to_owned(),
                    }),
                }
            }
            PeerRole::Viewer | PeerRole::Worker => Outcome::problem(
                "This link is for a phone or a render computer. Make an access code on the other coordinator instead, with monitor only or full administration."
                    .to_owned(),
            ),
        },
    }
}

/// Checks a typed address and code.
fn check_manual(address: &str, code: &str) -> Outcome {
    let address = address.trim();
    let code = code.trim();
    if address.is_empty() && code.is_empty() {
        return Outcome::info("Type the address and the code from the other coordinator.");
    }
    if address.is_empty() {
        return Outcome::info("Type the address of the other coordinator.");
    }
    if !valid_address(address) {
        return Outcome::problem(
            "The address is written like 192.168.178.40:7878 (an IPv4 address, then the port)."
                .to_owned(),
        );
    }
    if code.is_empty() {
        return Outcome::info("Type or paste the code.");
    }
    if !code
        .get(..4)
        .is_some_and(|start| start.eq_ignore_ascii_case("GW1-"))
    {
        return Outcome {
            ok: true,
            text: "Codes start with GW1-. Check that you copied all of it.".to_owned(),
            level: 1,
            card: None,
        };
    }
    Outcome {
        ok: true,
        text: "Address and code look valid".to_owned(),
        level: 0,
        card: None,
    }
}

/// True for an address Connect will accept: the same rule [`remotes::add_from_code`] applies.
fn valid_address(text: &str) -> bool {
    remotes::parse_viewer_address(text).is_ok()
}

#[cfg(test)]
mod tests;
