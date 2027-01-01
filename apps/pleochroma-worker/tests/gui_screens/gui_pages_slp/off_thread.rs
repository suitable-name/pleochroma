//! The work a handler or a page timer starts runs on a helper thread, not on the UI
//! thread. Each check holds the work shut behind a gate: the handler has returned while the work
//! is inside it (the page stays usable), the work runs on another thread than the test's, and
//! its answer arrives through the event loop once the gate opens.

use crate::gui_parts::{expect, until, window};
use pleochroma_net::{messages::PeerRole, pairing::PairingLink};
use pleochroma_worker::{
    blocks::thread_start::spawn_named,
    control::backend::CoordinatorState,
    gui::{
        add_coordinator,
        app::{ActiveBackend, AddState, AppWindow, LibraryState, LogState, WizardState},
        local::LocalBackend,
        pages::{self, library, log, wizard},
        switcher,
        util::{clipboard::ClipboardError, clipboard_thread, timer},
    },
    test_support::gui::FakeBackend,
};
use slint::{ComponentHandle, SharedString};
use std::{
    cell::Cell,
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread::{self, ThreadId},
    time::Duration,
};
use uiprobe::prelude::*;

/// The inside of a held job: it reports the thread it runs on, then waits to be released.
pub(super) struct Gate {
    entered: Mutex<mpsc::Sender<ThreadId>>,
    release: Mutex<mpsc::Receiver<()>>,
}

impl Gate {
    /// Called by the job: says where it runs and waits (up to ten seconds) for the test.
    pub(super) fn pass(&self) {
        let _ = pleochroma_worker::blocks::lock::lock(&self.entered).send(thread::current().id());
        let _ = pleochroma_worker::blocks::lock::lock(&self.release)
            .recv_timeout(Duration::from_secs(10));
    }
}

/// The test's end of a [`Gate`].
pub(super) struct Held {
    entered: mpsc::Receiver<ThreadId>,
    release: mpsc::Sender<()>,
}

impl Held {
    /// Pumps the window until the held job is inside the gate and returns the thread it runs on.
    pub(super) fn started(&self) -> Result<ThreadId, Finding> {
        let found = Cell::new(None);
        until("the held work starts", || {
            if let Ok(id) = self.entered.try_recv() {
                found.set(Some(id));
            }
            found.get().is_some()
        })?;
        found
            .get()
            .ok_or_else(|| Finding::simple("pages", "the held work never started"))
    }

    /// Lets the held job go on.
    pub(super) fn open(&self) {
        let _ = self.release.send(());
    }
}

/// A closed gate, for the job, and the test's end of it.
pub(super) fn gate() -> (Arc<Gate>, Held) {
    let (entered_tx, entered) = mpsc::channel();
    let (release, release_rx) = mpsc::channel();
    let gate = Arc::new(Gate {
        entered: Mutex::new(entered_tx),
        release: Mutex::new(release_rx),
    });
    (gate, Held { entered, release })
}

/// The harness itself: what a helper thread queues for the UI thread (the way every helper
/// thread of the window answers) runs on the test's thread within a few pumps. Both forms are
/// checked: `invoke_from_event_loop` (the status feed) and `upgrade_in_event_loop` (every
/// `off_ui_thread` job), and a closure the test's own thread queues.
pub(super) fn the_event_loop_runs_what_a_helper_thread_queues() -> Result<(), Finding> {
    queued_closures_run(&window(0)?)
}

/// Queues three closures for `window`'s thread, two from a helper thread and one from the
/// test's own, and checks that all three run within a few pumps.
fn queued_closures_run(window: &AppWindow) -> Result<(), Finding> {
    let plain = Arc::new(AtomicBool::new(false));
    let upgraded = Arc::new(AtomicBool::new(false));
    let own = Arc::new(AtomicBool::new(false));
    let (queued_tx, queued) = mpsc::channel::<(String, String)>();
    let weak = window.as_weak();
    let (for_plain, for_upgraded) = (Arc::clone(&plain), Arc::clone(&upgraded));
    spawn_named("harness-queue-probe", move || {
        let first = slint::invoke_from_event_loop(move || for_plain.store(true, Ordering::SeqCst));
        let second =
            weak.upgrade_in_event_loop(move |_| for_upgraded.store(true, Ordering::SeqCst));
        let _ = queued_tx.send((format!("{first:?}"), format!("{second:?}")));
    })
    .map_err(|error| {
        Finding::simple("pages", format!("the probe thread did not start: {error}"))
    })?;
    let for_own = Arc::clone(&own);
    let from_test = slint::invoke_from_event_loop(move || for_own.store(true, Ordering::SeqCst));
    let (first, second) = queued
        .recv_timeout(Duration::from_secs(10))
        .map_err(|_| Finding::simple("pages", "the probe thread never queued anything"))?;
    let all_ran = || {
        plain.load(Ordering::SeqCst)
            && upgraded.load(Ordering::SeqCst)
            && own.load(Ordering::SeqCst)
    };
    if until("the queued closures run", all_ran).is_err() {
        return Err(Finding::simple(
            "pages",
            format!(
                "queued from a helper thread: invoke {first} (ran {}), upgrade {second} (ran {}); \
                 queued from the test's thread: {from_test:?} (ran {})",
                plain.load(Ordering::SeqCst),
                upgraded.load(Ordering::SeqCst),
                own.load(Ordering::SeqCst),
            ),
        ));
    }
    Ok(())
}

/// The finish button of the wizard returns at once ("Starting" is shown); the write runs on a
/// helper thread, and the wizard closes when it answers.
pub(super) fn wizard_write_runs_off_the_ui_thread() -> Result<(), Finding> {
    let (gate, held) = gate();
    let window = window(0)?;
    wizard::wire_with(
        &window,
        Arc::new(move |_| {
            gate.pass();
            Ok(())
        }),
    );
    let state = window.global::<WizardState>();
    state.set_mode(1);
    state.set_open(true);
    pump(100);
    state.invoke_finished();
    expect(
        state.get_working() && state.get_open(),
        "the finish button did not return before the write was done",
    )?;
    expect(
        held.started()? != thread::current().id(),
        "the wizard wrote its setup on the UI thread",
    )?;
    expect(
        state.get_working(),
        "the wizard stopped waiting for the held write",
    )?;
    held.open();
    until("the wizard closes when the write answers", || {
        !state.get_working() && !state.get_open()
    })
}

/// The finish handler itself starts what follows the write: the hook set with
/// `wizard::set_written_hook` runs once, on the UI thread, after the write answered and with the
/// page closed, with no tick of the shell involved.
pub(super) fn wizard_finish_runs_the_written_hook() -> Result<(), Finding> {
    let window = window(0)?;
    wizard::wire_with(&window, Arc::new(|_| Ok(())));
    let ran = Rc::new(Cell::new(0_u32));
    let closed_when_run = Rc::new(Cell::new(false));
    let weak = window.as_weak();
    wizard::set_written_hook({
        let (ran, closed) = (Rc::clone(&ran), Rc::clone(&closed_when_run));
        move || {
            ran.set(ran.get() + 1);
            closed.set(
                weak.upgrade()
                    .is_some_and(|w| !w.global::<WizardState>().get_open()),
            );
        }
    });
    let state = window.global::<WizardState>();
    state.set_mode(1);
    state.set_open(true);
    pump(100);
    expect(
        ran.get() == 0,
        "the hook ran before the wizard was finished",
    )?;
    state.invoke_finished();
    until("the finished wizard runs the hook", || ran.get() == 1)?;
    pump(300);
    expect(ran.get() == 1, "the hook did not run exactly once")?;
    expect(
        closed_when_run.get(),
        "the hook ran before the wizard page was closed",
    )
}

/// Puts the system clipboard's reader back when the check ends, also when it fails.
struct ReaderGuard;

impl Drop for ReaderGuard {
    fn drop(&mut self) {
        clipboard_thread::set_reader(None);
    }
}

/// The Paste button of "Add a coordinator" returns at once; the clipboard is read on its own
/// thread, and the text lands in the field when the read answers.
pub(super) fn add_coordinator_paste_runs_off_the_ui_thread() -> Result<(), Finding> {
    let (gate, held) = gate();
    let window = window(0)?;
    let local = LocalBackend::new();
    let active = ActiveBackend::new(local.clone());
    let switcher = switcher::wire(&window, &active, &local);
    add_coordinator::wire(&window, &switcher);
    let _restore = ReaderGuard;
    clipboard_thread::set_reader(Some(Arc::new(move || {
        gate.pass();
        Ok("  a link typed on the other computer  ".to_owned())
    })));
    add_coordinator::open(&window);
    let state = window.global::<AddState>();
    state.invoke_paste(0);
    expect(
        held.started()? != thread::current().id(),
        "the clipboard was read on the UI thread",
    )?;
    expect(
        state.get_link().is_empty(),
        "the pasted text was shown before the read was done",
    )?;
    held.open();
    until("the pasted text lands in the field", || {
        state.get_link().as_str() == "a link typed on the other computer"
    })
}

/// Made-up codes for the pairing links and code fields of the paste checks.
const OLD_CODE: &str = "GW1-OLDFIXTURE0000000";
const NEW_CODE: &str = "GW1-NEWFIXTURE1111111";

/// A pairing link that carries the made-up `code`.
fn fixture_link(code: &str) -> Result<String, Finding> {
    let address: std::net::SocketAddr = "192.168.178.41:7878"
        .parse()
        .map_err(|_| Finding::simple("pages", "the fixture address does not parse"))?;
    PairingLink::new(
        PeerRole::Admin,
        "Fixture coordinator",
        vec![address],
        7879,
        code,
    )
    .build()
    .map_err(|_| Finding::simple("pages", "the fixture link does not build"))
}

/// A newly opened "Add a coordinator" dialog on tab `mode`.
fn dialog(mode: i32) -> Result<AppWindow, Finding> {
    let window = window(0)?;
    add_coordinator::attach(&window);
    add_coordinator::open(&window);
    if mode != 0 {
        pick_tab(&window, mode);
    }
    pump(100);
    Ok(window)
}

/// Picks a tab the way the segments of the dialog do.
fn pick_tab(window: &AppWindow, mode: i32) {
    let state = window.global::<AddState>();
    state.set_mode(mode);
    state.invoke_edited();
}

/// Puts `text` into the link field the way typing does.
fn type_link(window: &AppWindow, text: &str) {
    let state = window.global::<AddState>();
    state.set_link(text.into());
    state.invoke_edited();
}

/// Puts `text` into the code field the way typing does.
fn type_code(window: &AppWindow, text: &str) {
    let state = window.global::<AddState>();
    state.set_code(text.into());
    state.invoke_edited();
}

/// Makes the next paste wait in a gate and then read `answer`.
fn hold_next_read(answer: Result<String, ClipboardError>) -> Held {
    let (gate, held) = gate();
    clipboard_thread::set_reader(Some(Arc::new(move || {
        gate.pass();
        answer.clone()
    })));
    held
}

/// Returns once the answer of every read asked before this call has run on the UI thread: one
/// more read takes the same clipboard thread and event loop, which both keep their order.
fn replies_delivered(window: &AppWindow) -> Result<(), Finding> {
    clipboard_thread::set_reader(Some(Arc::new(|| Ok(String::new()))));
    let delivered = Arc::new(AtomicBool::new(false));
    let for_reply = Arc::clone(&delivered);
    clipboard_thread::read_text(&window.as_weak(), move |_, _| {
        for_reply.store(true, Ordering::SeqCst);
    })
    .map_err(|error| Finding::simple("pages", format!("the clipboard thread: {error}")))?;
    until("the answers of the clipboard arrive", || {
        delivered.load(Ordering::SeqCst)
    })
}

/// The link the dialog keeps, as Show puts it into the field; the field is masked again after.
fn kept_link(window: &AppWindow) -> SharedString {
    let state = window.global::<AddState>();
    let was_revealed = state.get_link_revealed();
    if !was_revealed {
        state.invoke_reveal_toggled();
    }
    let kept = state.get_link();
    if !was_revealed && state.get_link_revealed() {
        state.invoke_reveal_toggled();
    }
    kept
}

/// Everything a late answer could change. Holds secrets: compared, never printed.
#[derive(PartialEq, Eq)]
struct Shown {
    texts: [SharedString; 6],
    revealed: bool,
    can_connect: bool,
}

fn shown(window: &AppWindow) -> Shown {
    let state = window.global::<AddState>();
    let kept = kept_link(window);
    Shown {
        texts: [
            state.get_link(),
            kept,
            state.get_code(),
            state.get_address(),
            state.get_error(),
            state.get_status_text(),
        ],
        revealed: state.get_link_revealed(),
        can_connect: state.get_can_connect(),
    }
}

/// Asks for a paste into the field of tab `mode`, runs `outdate` while the read is held, lets the
/// read answer `answer` and checks that the dialog shows exactly what it showed before.
fn stale_reply_changes_nothing(
    what: &str,
    mode: i32,
    answer: Result<String, ClipboardError>,
    outdate: impl FnOnce(&AppWindow) -> Result<(), Finding>,
) -> Result<(), Finding> {
    let window = dialog(mode)?;
    let held = hold_next_read(answer);
    window.global::<AddState>().invoke_paste(mode);
    held.started()?;
    outdate(&window)?;
    let before = shown(&window);
    held.open();
    replies_delivered(&window)?;
    expect(
        shown(&window) == before,
        &format!("a late clipboard answer changed the dialog: {what}"),
    )
}

/// Controls: an answer the dialog still waits for is taken in, a link masked. Fails when
/// every answer is dropped.
pub(super) fn a_current_reply_is_taken_in() -> Result<(), Finding> {
    let _restore = ReaderGuard;
    let link = fixture_link(NEW_CODE)?;
    let window = dialog(0)?;
    let state = window.global::<AddState>();
    type_link(&window, &fixture_link(OLD_CODE)?);
    state.invoke_reveal_toggled();
    let held = hold_next_read(Ok(link.clone()));
    state.invoke_paste(0);
    held.started()?;
    held.open();
    replies_delivered(&window)?;
    expect(
        !state.get_link_revealed() && !state.get_link().contains("GW1-"),
        "a pasted link did not start masked",
    )?;
    expect(
        state.get_can_connect() && kept_link(&window).as_str() == link,
        "a current paste did not fill the link field",
    )?;

    let window = dialog(1)?;
    let state = window.global::<AddState>();
    let held = hold_next_read(Ok(NEW_CODE.to_owned()));
    state.invoke_paste(1);
    held.started()?;
    state.set_address("192.168.178.41:7878".into());
    state.invoke_edited();
    held.open();
    replies_delivered(&window)?;
    expect(
        state.get_code().as_str() == NEW_CODE && state.get_can_connect(),
        "a code paste was dropped after an edit of the address",
    )?;

    let window = dialog(0)?;
    let held = hold_next_read(Err(ClipboardError::Unavailable));
    window.global::<AddState>().invoke_paste(0);
    held.started()?;
    held.open();
    replies_delivered(&window)?;
    expect(
        !window.global::<AddState>().get_error().is_empty(),
        "a current clipboard failure was not shown",
    )
}

/// Closing, reopening and typing in the same field each outdate a read, for its text and
/// for its failure. Fails when a late answer is applied to whatever the dialog shows by then.
pub(super) fn a_reply_to_an_outdated_dialog_is_dropped() -> Result<(), Finding> {
    let _restore = ReaderGuard;
    let old = fixture_link(OLD_CODE)?;
    let new = fixture_link(NEW_CODE)?;
    let text = || Ok(old.clone());
    let failure = || Err(ClipboardError::Unavailable);
    let close = |window: &AppWindow| -> Result<(), Finding> {
        window.global::<AddState>().invoke_close_requested();
        Ok(())
    };
    let reopen = |window: &AppWindow| -> Result<(), Finding> {
        window.global::<AddState>().invoke_close_requested();
        add_coordinator::open(window);
        Ok(())
    };
    let reopen_and_type = |window: &AppWindow| -> Result<(), Finding> {
        reopen(window)?;
        type_link(window, &new);
        Ok(())
    };
    let type_over = |window: &AppWindow| -> Result<(), Finding> {
        type_link(window, &new);
        window
            .global::<AddState>()
            .set_error("A newer problem.".into());
        Ok(())
    };
    let type_and_undo = |window: &AppWindow| -> Result<(), Finding> {
        type_link(window, "x");
        type_link(window, "");
        Ok(())
    };
    stale_reply_changes_nothing("closed", 0, text(), close)?;
    stale_reply_changes_nothing("closed, failure", 0, failure(), close)?;
    stale_reply_changes_nothing("reopened", 0, text(), reopen)?;
    stale_reply_changes_nothing("reopened and typed", 0, text(), reopen_and_type)?;
    stale_reply_changes_nothing("reopened, failure", 0, failure(), reopen)?;
    stale_reply_changes_nothing("typed over", 0, text(), type_over)?;
    stale_reply_changes_nothing("typed over, failure", 0, failure(), type_over)?;
    stale_reply_changes_nothing("an edit undone", 0, text(), type_and_undo)?;

    let code = || Ok(OLD_CODE.to_owned());
    stale_reply_changes_nothing("code, reopened", 1, code(), |window| {
        reopen(window)?;
        pick_tab(window, 1);
        Ok(())
    })?;
    stale_reply_changes_nothing("code, typed over", 1, code(), |window| {
        type_code(window, NEW_CODE);
        Ok(())
    })?;
    stale_reply_changes_nothing("code, an edit undone", 1, code(), |window| {
        type_code(window, "x");
        type_code(window, "");
        Ok(())
    })?;
    stale_reply_changes_nothing("code, failure after typing", 1, failure(), |window| {
        type_code(window, NEW_CODE);
        Ok(())
    })
}

/// A tab change (also there and back), a pairing under way and a pairing that has failed
/// each outdate a read. Fails when only the window's life is checked before an answer is applied.
pub(super) fn a_reply_outdated_by_a_tab_or_a_connection_is_dropped() -> Result<(), Finding> {
    let _restore = ReaderGuard;
    let old = fixture_link(OLD_CODE)?;
    stale_reply_changes_nothing("other tab", 0, Ok(old.clone()), |window| {
        pick_tab(window, 1);
        Ok(())
    })?;
    stale_reply_changes_nothing("tab changed and back", 0, Ok(old.clone()), |window| {
        pick_tab(window, 1);
        pick_tab(window, 0);
        Ok(())
    })?;
    stale_reply_changes_nothing("busy", 0, Ok(old), |window| {
        window.global::<AddState>().set_busy(true);
        Ok(())
    })?;

    // A code that is no code: the attempt fails before it reaches the network or the disk.
    let window = dialog(1)?;
    let state = window.global::<AddState>();
    state.set_address("127.0.0.1:7878".into());
    type_code(&window, "GW1-!");
    let held = hold_next_read(Ok(OLD_CODE.to_owned()));
    state.invoke_paste(1);
    held.started()?;
    state.invoke_connect();
    expect(state.get_busy(), "the pairing attempt did not start")?;
    until("the pairing attempt fails", || !state.get_busy())?;
    let before = shown(&window);
    held.open();
    replies_delivered(&window)?;
    expect(
        shown(&window) == before,
        "a paste asked before Connect changed the dialog",
    )
}

/// The first of two pastes answers while the second is held, and changes nothing. Fails
/// when a second Paste does not outdate the first.
pub(super) fn the_newer_of_two_pastes_wins() -> Result<(), Finding> {
    let _restore = ReaderGuard;
    let new = fixture_link(NEW_CODE)?;
    let window = dialog(0)?;
    let state = window.global::<AddState>();
    let first = hold_next_read(Ok(fixture_link(OLD_CODE)?));
    state.invoke_paste(0);
    first.started()?;
    let second = hold_next_read(Ok(new.clone()));
    state.invoke_paste(0);
    let before = shown(&window);
    first.open();
    // The second read starts after the first one has posted its answer; one more pump runs it.
    second.started()?;
    pump(10);
    expect(
        shown(&window) == before,
        "the answer of a superseded paste changed the dialog",
    )?;
    second.open();
    replies_delivered(&window)?;
    expect(
        kept_link(&window).as_str() == new,
        "the newer paste did not fill the link field",
    )
}

/// "Rendering only" on the Library page returns at once; the settings write runs on a helper
/// thread and its answer is shown when it arrives.
pub(super) fn library_write_runs_off_the_ui_thread() -> Result<(), Finding> {
    let (gate, held) = gate();
    let active = ActiveBackend::new(Arc::new(FakeBackend::new(CoordinatorState::Running)));
    let window = window(4)?;
    library::wire_with(
        &window,
        &active,
        Arc::new(move |choice| {
            gate.pass();
            assert!(choice.is_none(), "Rendering only stores no library");
            Err("The library setting could not be written.".to_owned())
        }),
    );
    let state = window.global::<LibraryState>();
    state.invoke_clear_library();
    expect(
        state.get_error().is_empty(),
        "the answer of the write was shown before the write was done",
    )?;
    expect(
        held.started()? != thread::current().id(),
        "the library setting was written on the UI thread",
    )?;
    held.open();
    until("the refusal of the write is shown", || {
        state.get_error().as_str() == "The library setting could not be written."
    })
}

/// The Log page reads the size of the log files on a helper thread: while that read is held the
/// page has ticked on, and the text appears when the read answers.
pub(super) fn log_disk_read_runs_off_the_ui_thread() -> Result<(), Finding> {
    let (gate, held) = gate();
    let active = ActiveBackend::new(Arc::new(FakeBackend::new(CoordinatorState::Running)));
    let window = window(6)?;
    log::wire_with(
        &window,
        &active,
        Arc::new(move |_remote| {
            gate.pass();
            "Read off the UI thread".to_owned()
        }),
    );
    pages::wire_page_source(&window);
    timer::start_feed(Duration::from_millis(200), &active);
    let state = window.global::<LogState>();
    pump(100);
    expect(
        held.started()? != thread::current().id(),
        "the size of the log files was read on the UI thread",
    )?;
    pump(300);
    expect(
        state.get_kept_text().as_str() != "Read off the UI thread",
        "the text of the held read appeared before the read was done",
    )?;
    held.open();
    until("the text of the read appears", || {
        state.get_kept_text().as_str() == "Read off the UI thread"
    })
}
