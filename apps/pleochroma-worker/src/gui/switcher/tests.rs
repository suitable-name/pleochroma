//! Coordinator switching, saved entries and status rows.

use super::*;
use crate::{
    control::backend::Capabilities,
    test_support::gui::{FakeBackend, RecordingBackend},
};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    mpsc,
};

#[test]
fn the_access_levels_have_plain_names() {
    assert_eq!(access_label(AccessRole::Admin), "Full administration");
    assert_eq!(access_label(AccessRole::Monitor), "Monitor only");
}

/// Pairing again with the coordinator that is shown must not be a no-op, so
/// the running backend kept its old access level. A paired id is always opened anew.
#[test]
fn pairing_again_reopens_the_coordinator_that_is_shown() {
    // Picking the shown row does nothing; a coordinator that is not shown is switched to.
    assert!(!needs_switch(Some("garage"), "garage", false));
    assert!(needs_switch(Some("garage"), "studio", false));
    assert!(needs_switch(None, "garage", false));
    // A coordinator that was just paired is reopened even when it is the one shown.
    assert!(needs_switch(Some("garage"), "garage", true));
    assert!(needs_switch(None, "garage", true));
}

/// A delivery for a switcher without a window: the answer is applied at once on the helper
/// thread, and `answered` gets a message after each one (also for a dropped answer).
fn inline_delivery() -> (Deliver, mpsc::Receiver<()>) {
    let (tx, answered) = mpsc::channel();
    let tx = Mutex::new(tx);
    let deliver: Deliver = Box::new(move |_, apply| {
        apply(None);
        let _ = lock(&tx).send(());
    });
    (deliver, answered)
}

/// Waits for the next answer of [`inline_delivery`].
fn answered(receiver: &mpsc::Receiver<()>) {
    receiver
        .recv_timeout(Duration::from_secs(10))
        .expect("the helper thread answered");
}

/// A switcher without a window over one saved coordinator whose entry the test can change:
/// every backend it opens is a fake that grants what the entry's role grants, and every
/// opening is counted. The receiver gets a message whenever an answer was applied.
fn switcher_over_one_saved(
    saved_list: &Arc<Mutex<Vec<remotes::RemoteEntry>>>,
    opened: &Arc<AtomicUsize>,
) -> (Switcher, ActiveBackend, mpsc::Receiver<()>) {
    let local = LocalBackend::new();
    let active = ActiveBackend::new(local.clone());
    let list = Arc::clone(saved_list);
    let (entries, counter) = (Arc::clone(saved_list), Arc::clone(opened));
    let (deliver, done) = inline_delivery();
    let sources = Sources {
        saved: Box::new(move || lock(&list).clone()),
        open: Box::new(move |id| {
            counter.fetch_add(1, Ordering::SeqCst);
            let role = lock(&entries)
                .iter()
                .find(|entry| entry.id == *id)
                .map_or(AccessRole::Monitor, |entry| entry.role);
            let caps = if role == AccessRole::Admin {
                Capabilities::admin()
            } else {
                Capabilities::monitor()
            };
            Arc::new(FakeBackend::with_capabilities(
                CoordinatorState::Running,
                caps,
            ))
        }),
        deliver,
    };
    let switcher = Switcher::new_with(slint::Weak::default(), &active, &local, sources);
    (switcher, active, done)
}

/// Pairing again with the coordinator that is shown opens its backend
/// anew, so the access level of the new pairing takes effect; picking the shown row again
/// opens nothing. Fails when `show_paired` goes back to the early return for the shown
/// coordinator: the backend stays the first one and keeps the Monitor access.
#[test]
fn pairing_again_opens_a_new_backend_with_the_new_access_level() {
    let _hook = lock(&crate::admin::restart::TEST_LOCK);
    let saved_list = Arc::new(Mutex::new(vec![saved_as("garage", AccessRole::Monitor)]));
    let opened = Arc::new(AtomicUsize::new(0));
    let (switcher, active, done) = switcher_over_one_saved(&saved_list, &opened);

    switcher.select_remote("garage");
    answered(&done);
    let first = active.get();
    assert_eq!(first.capabilities().role, AccessRole::Monitor);
    assert_eq!(opened.load(Ordering::SeqCst), 1);

    switcher.select_remote("garage");
    assert_eq!(
        opened.load(Ordering::SeqCst),
        1,
        "picking the shown row opens nothing"
    );

    lock(&saved_list)[0].role = AccessRole::Admin;
    switcher.show_paired("garage");
    answered(&done);
    let second = active.get();
    assert!(
        !Arc::ptr_eq(&first, &second),
        "the running backend was kept"
    );
    assert_eq!(second.capabilities().role, AccessRole::Admin);
    assert_eq!(opened.load(Ordering::SeqCst), 2);
}

/// The saved coordinators are read on a helper thread: while that read is held, the call
/// that asked for new rows has returned, and the read ran on another thread than the
/// caller's. Fails when `refresh_rows` reads the list itself.
#[test]
fn the_rows_are_built_on_a_helper_thread() {
    let (entered_tx, entered) = mpsc::channel();
    let (release, release_rx) = mpsc::channel::<()>();
    let (entered_tx, release_rx) = (Mutex::new(entered_tx), Mutex::new(release_rx));
    let local = LocalBackend::new();
    let active = ActiveBackend::new(local.clone());
    let sources = Sources {
        saved: Box::new(move || {
            let _ = lock(&entered_tx).send(std::thread::current().id());
            let _ = lock(&release_rx).recv_timeout(Duration::from_secs(10));
            Vec::new()
        }),
        open: Box::new(|_| Arc::new(FakeBackend::new(CoordinatorState::Running))),
        deliver: Box::new(via_event_loop),
    };
    let switcher = Switcher::new_with(slint::Weak::default(), &active, &local, sources);
    switcher.refresh_rows();
    let read_on = entered
        .recv_timeout(Duration::from_secs(10))
        .expect("the list was read");
    assert_ne!(read_on, std::thread::current().id());
    let _ = release.send(());
}

/// The probe that `SwitcherState` `on_opened` starts reads the saved
/// list on its own thread: `probe` has returned while the read is held, and the read ran on
/// another thread than the caller's. Fails when `probe` reads the list itself.
#[test]
fn the_probe_reads_the_saved_list_on_a_helper_thread() {
    let (entered_tx, entered) = mpsc::channel();
    let (release, release_rx) = mpsc::channel::<()>();
    let (entered_tx, release_rx) = (Mutex::new(entered_tx), Mutex::new(release_rx));
    let local = LocalBackend::new();
    let active = ActiveBackend::new(local.clone());
    let sources = Sources {
        saved: Box::new(move || {
            let _ = lock(&entered_tx).send(std::thread::current().id());
            let _ = lock(&release_rx).recv_timeout(Duration::from_secs(10));
            Vec::new()
        }),
        open: Box::new(|_| Arc::new(FakeBackend::new(CoordinatorState::Running))),
        deliver: Box::new(via_event_loop),
    };
    let switcher = Switcher::new_with(slint::Weak::default(), &active, &local, sources);
    // Returns while the read is still held: the caller's thread never waits for the file.
    switcher.probe();
    let read_on = entered
        .recv_timeout(Duration::from_secs(10))
        .expect("the list was read");
    assert_ne!(read_on, std::thread::current().id());
    let _ = release.send(());
}

/// A window platform without a screen or an event loop.
struct Headless;

impl slint::platform::Platform for Headless {
    fn create_window_adapter(
        &self,
    ) -> Result<std::rc::Rc<dyn slint::platform::WindowAdapter>, slint::PlatformError> {
        Ok(
            slint::platform::software_renderer::MinimalSoftwareWindow::new(
                slint::platform::software_renderer::RepaintBufferType::NewBuffer,
            ),
        )
    }
}

/// How long a test waits before it calls a helper thread stuck. It never satisfies a test.
const WATCHDOG: Duration = Duration::from_secs(10);

/// One held read of the saved list: the name of its thread and what lets it go on.
type HeldSavedRead = (Option<String>, mpsc::Sender<()>);

/// A saved list whose next `holds` reads report themselves and wait to be released; later
/// reads answer at once. `gave_up` is set when the watchdog ended a wait.
fn gated_list(
    list: &Arc<Mutex<Vec<remotes::RemoteEntry>>>,
    holds: &Arc<AtomicUsize>,
    gave_up: &Arc<AtomicUsize>,
) -> (SavedSource, mpsc::Receiver<HeldSavedRead>) {
    let (entered_tx, entered) = mpsc::channel();
    let entered_tx = Mutex::new(entered_tx);
    let (list, holds, gave_up) = (Arc::clone(list), Arc::clone(holds), Arc::clone(gave_up));
    let read: SavedSource = Box::new(move || {
        let held = holds
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |left| {
                left.checked_sub(1)
            })
            .is_ok();
        if held {
            let (release, released) = mpsc::channel();
            let thread = std::thread::current().name().map(str::to_owned);
            let _ = lock(&entered_tx).send((thread, release));
            if released.recv_timeout(WATCHDOG).is_err() {
                gave_up.fetch_add(1, Ordering::SeqCst);
            }
        }
        lock(&list).clone()
    });
    (read, entered)
}

/// The id and tag of every saved row the window shows.
fn saved_rows(window: &AppWindow) -> Vec<(String, String)> {
    use slint::Model;
    window
        .global::<SwitcherState>()
        .get_rows()
        .iter()
        .skip(1)
        .map(|row| (row.id.to_string(), row.tag.to_string()))
        .collect()
}

/// Opening the switcher returns while the reads of both the
/// row refresh and the probe are held on their own threads, and their answers then show the
/// new list with who answers. Fails when the `opened` handler reads the saved list itself
/// (the read is on the window's thread and only the watchdog ends it), or leaves out the
/// refresh or the probe.
#[test]
fn the_opened_callback_returns_while_both_of_its_reads_are_held() {
    let _hook = lock(&crate::admin::restart::TEST_LOCK);
    slint::platform::set_platform(Box::new(Headless)).expect("a headless platform");
    let window = AppWindow::new().expect("a headless window");
    let local = LocalBackend::new();
    let active = ActiveBackend::new(local.clone());

    let list = Arc::new(Mutex::new(vec![saved("old")]));
    let holds = Arc::new(AtomicUsize::new(1));
    let gave_up = Arc::new(AtomicUsize::new(0));
    let (read, entered) = gated_list(&list, &holds, &gave_up);
    let (answer_tx, answers) = mpsc::channel::<Apply>();
    let answer_tx = Mutex::new(answer_tx);
    let sources = Sources {
        saved: read,
        open: Box::new(|_| Arc::new(FakeBackend::new(CoordinatorState::Running))),
        deliver: Box::new(move |_, apply| {
            let _ = lock(&answer_tx).send(apply);
        }),
    };
    let _switcher = wire_with(&window, &active, &local, sources);
    let answer = || {
        answers
            .recv_timeout(WATCHDOG)
            .expect("a helper thread answered")(Some(&window));
    };

    // The list read at start-up is drained first.
    let (_, release) = entered.recv_timeout(WATCHDOG).expect("the first read");
    release.send(()).expect("the first read waits");
    answer();
    let old = [("old".to_owned(), "Checking\u{2026}".to_owned())];
    assert_eq!(saved_rows(&window), old);

    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a local port");
    let mut up = saved("up");
    up.addresses = vec![listener.local_addr().expect("its address").to_string()];
    let mut down = saved("down");
    down.addresses = vec!["not an address".to_owned()];
    *lock(&list) = vec![up, down];
    holds.store(2, Ordering::SeqCst);

    window.global::<SwitcherState>().invoke_opened();

    let first = entered.recv_timeout(WATCHDOG).expect("a read is held");
    let second = entered.recv_timeout(WATCHDOG).expect("two reads are held");
    let mut threads = [first.0, second.0];
    threads.sort();
    assert_eq!(
        threads,
        [
            Some("remote-probe".to_owned()),
            Some("switcher-rows".to_owned())
        ]
    );
    assert_eq!(
        gave_up.load(Ordering::SeqCst),
        0,
        "the handler waited for a read"
    );
    // Both reads are outstanding: nothing has been answered and the old list still shows.
    assert!(answers.try_recv().is_err());
    assert_eq!(saved_rows(&window), old);

    first.1.send(()).expect("the first read waits");
    second.1.send(()).expect("the second read waits");
    answer();
    answer();
    assert_eq!(
        saved_rows(&window),
        [
            ("up".to_owned(), "Online".to_owned()),
            ("down".to_owned(), "Offline".to_owned())
        ]
    );
    assert_eq!(gave_up.load(Ordering::SeqCst), 0);
}

/// A switcher without a window whose saved list is read through `read` (which a test can
/// hold), over a backend opener that counts its openings.
fn switcher_with_slow_list(
    read: SavedSource,
    opened: &Arc<AtomicUsize>,
) -> (Switcher, mpsc::Receiver<()>) {
    let local = LocalBackend::new();
    let active = ActiveBackend::new(local.clone());
    let counter = Arc::clone(opened);
    let (deliver, done) = inline_delivery();
    let sources = Sources {
        saved: read,
        open: Box::new(move |_| {
            counter.fetch_add(1, Ordering::SeqCst);
            Arc::new(FakeBackend::new(CoordinatorState::Running))
        }),
        deliver,
    };
    let switcher = Switcher::new_with(slint::Weak::default(), &active, &local, sources);
    (switcher, done)
}

/// A saved list that reports the thread that reads it and then waits to be released.
fn held_list() -> (
    SavedSource,
    mpsc::Receiver<std::thread::ThreadId>,
    mpsc::Sender<()>,
) {
    let (entered_tx, entered) = mpsc::channel();
    let (release, release_rx) = mpsc::channel::<()>();
    let (entered_tx, release_rx) = (Mutex::new(entered_tx), Mutex::new(release_rx));
    let read: SavedSource = Box::new(move || {
        let _ = lock(&entered_tx).send(std::thread::current().id());
        let _ = lock(&release_rx).recv_timeout(Duration::from_secs(10));
        vec![saved("garage")]
    });
    (read, entered, release)
}

/// Picking a saved coordinator returns at once: the saved list is read (and its backend
/// opened) on a helper thread, and only the answer is applied. Fails when `show_remote`
/// reads the list itself: the pick would not return while the read is held, and the read
/// would run on the caller's thread.
#[test]
fn showing_a_saved_coordinator_reads_the_list_on_a_helper_thread() {
    let _hook = lock(&crate::admin::restart::TEST_LOCK);
    let opened = Arc::new(AtomicUsize::new(0));
    let (read, entered, release) = held_list();
    let (switcher, done) = switcher_with_slow_list(read, &opened);
    switcher.select_remote("garage");
    let read_on = entered
        .recv_timeout(Duration::from_secs(10))
        .expect("the list was read");
    assert_ne!(read_on, std::thread::current().id());
    assert!(
        lock(&switcher.shared.active).is_none(),
        "the coordinator was shown before its list answered"
    );
    let _ = release.send(());
    answered(&done);
    assert_eq!(
        lock(&switcher.shared.active).as_deref(),
        Some("garage"),
        "the answer was not applied"
    );
    assert_eq!(opened.load(Ordering::SeqCst), 1);
}

/// A choice made while another is still being read wins: "This computer" picked meanwhile
/// drops the late answer, and nothing is opened for it. Fails without the epoch guard.
#[test]
fn a_newer_choice_drops_the_answer_that_arrives_late() {
    let _hook = lock(&crate::admin::restart::TEST_LOCK);
    let opened = Arc::new(AtomicUsize::new(0));
    let (read, entered, release) = held_list();
    let (switcher, done) = switcher_with_slow_list(read, &opened);
    switcher.select_remote("garage");
    entered
        .recv_timeout(Duration::from_secs(10))
        .expect("the list was read");
    switcher.select_local();
    let _ = release.send(());
    answered(&done);
    assert!(
        lock(&switcher.shared.active).is_none(),
        "a late answer replaced the newer choice"
    );
    assert_eq!(
        opened.load(Ordering::SeqCst),
        0,
        "a stale choice was opened"
    );
}

/// A plain pick of the shown coordinator drops the open that
/// pairing it again started, so the pick opens it anew itself: the new access level is not
/// lost. Once the new backend is installed a pick opens nothing. Fails when the pick only
/// outdates the pending open: the Monitor backend stays.
#[test]
fn picking_the_shown_coordinator_keeps_the_reopen_of_a_new_pairing() {
    let _hook = lock(&crate::admin::restart::TEST_LOCK);
    let saved_list = Arc::new(Mutex::new(vec![saved_as("garage", AccessRole::Monitor)]));
    let local = LocalBackend::new();
    let active = ActiveBackend::new(local.clone());
    let list = Arc::clone(&saved_list);
    let entries = Arc::clone(&saved_list);
    let (held_tx, held) = mpsc::channel::<Apply>();
    let held_tx = Mutex::new(held_tx);
    let sources = Sources {
        saved: Box::new(move || lock(&list).clone()),
        open: Box::new(move |_| {
            let caps = if lock(&entries)[0].role == AccessRole::Admin {
                Capabilities::admin()
            } else {
                Capabilities::monitor()
            };
            Arc::new(FakeBackend::with_capabilities(
                CoordinatorState::Running,
                caps,
            ))
        }),
        deliver: Box::new(move |_, apply| {
            let _ = lock(&held_tx).send(apply);
        }),
    };
    let switcher = Switcher::new_with(slint::Weak::default(), &active, &local, sources);
    let next = || {
        held.recv_timeout(Duration::from_secs(10))
            .expect("the helper thread answered")
    };

    switcher.select_remote("garage");
    next()(None);
    lock(&saved_list)[0].role = AccessRole::Admin;
    switcher.show_paired("garage");
    let paired = next();
    switcher.select_remote("garage");
    paired(None);
    next()(None);
    let shown = active.get();
    assert_eq!(shown.capabilities().role, AccessRole::Admin);

    switcher.select_remote("garage");
    assert!(
        Arc::ptr_eq(&shown, &active.get()),
        "a plain pick replaced the backend"
    );
    assert!(lock(&switcher.shared.outdated).is_none());
}

/// The answers of a probe that a newer probe overtook are dropped,
/// so an old "offline" never replaces a newer "online". Fails when every probe writes what it
/// found.
#[test]
fn an_overtaken_probe_does_not_change_who_is_online() {
    let local = LocalBackend::new();
    let active = ActiveBackend::new(local.clone());
    let switcher = Switcher::new_with(slint::Weak::default(), &active, &local, Sources::program());
    let older = switcher.shared.probe_epoch.fetch_add(1, Ordering::SeqCst) + 1;
    let newer = switcher.shared.probe_epoch.fetch_add(1, Ordering::SeqCst) + 1;
    let answer = |up| vec![("garage".to_owned(), up)];
    assert!(record_probe(&switcher.shared, newer, answer(true)));
    assert!(!record_probe(&switcher.shared, older, answer(false)));
    assert_eq!(lock(&switcher.shared.online).get("garage"), Some(&true));
}

/// A coordinator whose access could not be deleted is not shown as forgotten: the
/// person gets the reason as an error banner. Fails when the failure is only logged.
#[test]
fn a_failed_forget_is_shown_as_an_error_banner() {
    assert_eq!(forget_banner(&Ok(())), None);
    let reason = "The access for this coordinator could not be deleted (in use).";
    assert_eq!(
        forget_banner(&Err(reason.to_owned())),
        Some((reason.to_owned(), 2))
    );
}

#[test]
fn the_first_host_loses_its_port() {
    assert_eq!(
        first_host(&["192.168.178.40:7878".to_owned()]),
        "192.168.178.40"
    );
    assert_eq!(first_host(&[]), "unknown address");
}

/// No test assumes a port is free; a held listener answers, and text that is no
/// address, or no address at all, does not.
#[test]
fn only_an_address_that_accepts_a_connection_answers() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a local port");
    let live = listener.local_addr().expect("its address").to_string();
    assert!(answers(std::slice::from_ref(&live)));
    assert!(answers(&["not an address".to_owned(), live]));
    assert!(!answers(&["not an address".to_owned()]));
    assert!(!answers(&[]));
}

fn saved(id: &str) -> remotes::RemoteEntry {
    saved_as(id, AccessRole::Admin)
}

fn saved_as(id: &str, role: AccessRole) -> remotes::RemoteEntry {
    remotes::RemoteEntry {
        id: RemoteId(id.to_owned()),
        name: "Garage".to_owned(),
        addresses: vec!["192.168.178.40:7878".to_owned()],
        role,
        ca_fingerprint: "ab".repeat(32),
        last_seen: None,
    }
}

/// How many statuses `backend` was asked to build.
fn statuses(backend: &RecordingBackend) -> usize {
    backend
        .seen()
        .iter()
        .filter(|(method, _)| *method == "status")
        .count()
}

/// One rebuild of the rows builds one status per coordinator, not two (the status is
/// a full snapshot). With this computer shown, the one status feeds the row and the tag of
/// the shown coordinator; with a remote shown, each of the two is asked once.
#[test]
fn a_row_rebuild_builds_one_status_per_coordinator() {
    let local = RecordingBackend::new(CoordinatorState::Running);
    let rows = build_rows(&local, &local, None, &HashMap::new(), &[saved("garage")]);
    assert_eq!(rows.len(), 2, "this computer and the saved coordinator");
    assert_eq!(
        statuses(&local),
        1,
        "this computer's status was built more than once"
    );

    let (local, remote) = (
        RecordingBackend::new(CoordinatorState::Running),
        RecordingBackend::new(CoordinatorState::Running),
    );
    let rows = build_rows(
        &local,
        &remote,
        Some("garage"),
        &HashMap::new(),
        &[saved("garage")],
    );
    assert_eq!(
        rows[1].tag.as_str(),
        "Online",
        "the shown remote tells its own state"
    );
    assert_eq!(statuses(&local), 1);
    assert_eq!(
        statuses(&remote),
        1,
        "the shown remote's status was built more than once"
    );
}

/// Every helper thread of the switcher is started through `spawn_named`, which hands a
/// refusal back, and each refusal is logged; none of them is unwrapped into a panic.
#[test]
fn a_refused_helper_thread_of_the_switcher_is_logged_not_a_panic() {
    let code = include_str!("../switcher.rs")
        .split("#[cfg(test)]")
        .next()
        .unwrap_or_default();
    let starts = code.matches("spawn_named(\"").count();
    assert!(starts >= 4, "the switcher starts {starts} helper threads");
    assert_eq!(
        code.matches("\"could not start ").count(),
        starts,
        "a refused helper thread is not logged"
    );
    assert!(!code.contains(".expect("), "a refusal would panic");
    assert!(!code.contains("thread::spawn("), "a refusal would panic");
}

/// This computer's row uses the words of the status pill in every state.
#[test]
fn this_computers_row_agrees_with_the_status_pill() {
    for state in [
        CoordinatorState::Starting,
        CoordinatorState::Running,
        CoordinatorState::Stopping,
        CoordinatorState::Stopped,
        CoordinatorState::Error("port in use".to_owned()),
    ] {
        let (text, level, ..) = shell::pill(&state, false);
        assert_eq!(local_tag(&state), (text, level), "{state:?}");
        let local = RecordingBackend::new(state.clone());
        let rows = build_rows(&local, &local, None, &HashMap::new(), &[]);
        assert_eq!(rows[0].tag.as_str(), text, "the row of {state:?}");
    }
    assert_eq!(local_tag(&CoordinatorState::Stopping).0, "Stopping…");
    assert_ne!(
        local_tag(&CoordinatorState::Error(String::new())).0,
        "Stopped",
        "a failed start is not shown as an ordinary stop"
    );
}
