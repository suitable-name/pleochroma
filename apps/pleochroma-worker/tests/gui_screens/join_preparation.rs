//! Window checks of a join being prepared on the Help another coordinator page: the newest
//! choice wins over it, the choices queued before it count, and quitting waits for a claim.
//! They run in the `gui_screens` harness (`cargo test -p pleochroma-worker --test gui_screens
//! -- join_`).

use super::{
    settings_writes::{Store, fake, hold, save},
    gui_parts::{ANSWER_WAIT, Check, expect, until, window},
};
use pleochroma_net::{
    enroll::{ClaimAnyOutcome, ClaimedBundle},
    messages::PeerRole,
};
use pleochroma_worker::{
    blocks::{lock::lock, thread_start::spawn_named},
    cli::JoinArgs,
    gui::{
        app::{
            ActiveBackend, AppWindow, ShellState, WorkerModeState, session_end, switch_to_here_with,
        },
        local::LocalBackend,
        pages::worker_mode::{self, Claimer, FolderCheck, JoinStarter, RunningJoin},
    },
    join::{JoinPhase, JoinStatus},
    pki,
    settings::RunMode,
    test_support::TempDir,
};
use slint::ComponentHandle;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};
use uiprobe::prelude::*;
use zeroize::Zeroizing;

/// Every check, in the order it runs.
pub const CHECKS: [Check; 7] = [
    (
        "join_the_newest_choice_wins_over_a_join_being_prepared",
        newest_choice_wins,
    ),
    (
        "join_run_here_keeps_a_redeemed_claim_and_joins_nothing",
        run_here_keeps_the_claim,
    ),
    (
        "join_a_slot_change_queued_before_start_reaches_the_join",
        queued_slots_reach_the_join,
    ),
    (
        "join_quit_saves_a_claim_answered_after_it_began",
        quit_saves_a_late_claim,
    ),
    (
        "join_quit_does_not_wait_past_the_bound_for_a_silent_claim",
        quit_gives_up_on_a_silent_claim,
    ),
    (
        "join_connect_again_joins_the_claim_that_is_still_out",
        connect_again_joins_the_claim,
    ),
    (
        "join_another_link_is_claimed_beside_a_cancelled_one",
        another_link_is_claimed,
    ),
];

/// Puts the real joins back when it drops.
struct Joins;

impl Drop for Joins {
    fn drop(&mut self) {
        worker_mode::use_real_joins();
    }
}

/// A join that never ends.
struct Silent;

impl RunningJoin for Silent {
    fn status(&self) -> JoinStatus {
        JoinStatus {
            phase: JoinPhase::Joined,
            error: String::new(),
            slots: Vec::new(),
            joined_address: String::new(),
            joined_for: None,
            adapter: String::new(),
        }
    }

    fn stop(&self) {}

    fn is_finished(&self) -> bool {
        false
    }
}

/// Counts the joins and keeps the slots of the last one.
fn count_joins() -> (Joins, Rc<Cell<u32>>, Rc<RefCell<usize>>) {
    let (joins, slots) = (Rc::new(Cell::new(0)), Rc::new(RefCell::new(0)));
    let (counted, kept) = (Rc::clone(&joins), Rc::clone(&slots));
    let starter: JoinStarter = Box::new(move |args: &JoinArgs| -> Box<dyn RunningJoin> {
        counted.set(counted.get() + 1);
        *kept.borrow_mut() = args.slots;
        Box::new(Silent)
    });
    worker_mode::use_starter(starter);
    (Joins, joins, slots)
}

/// Counts the actual helper threads used by the injected folder check and claimer.
#[derive(Default)]
struct JoinWorkers {
    started: AtomicUsize,
    exited: AtomicUsize,
}

struct WorkerExit(Arc<JoinWorkers>);

thread_local! {
    static WORKER_EXIT: RefCell<Option<WorkerExit>> = const { RefCell::new(None) };
}

impl Drop for WorkerExit {
    fn drop(&mut self) {
        self.0.exited.fetch_add(1, Ordering::SeqCst);
    }
}

impl JoinWorkers {
    fn entered(workers: &Arc<Self>) {
        workers.started.fetch_add(1, Ordering::SeqCst);
        // Thread exit follows the actual worker's enqueue of its result or write.
        WORKER_EXIT.with(|slot| *slot.borrow_mut() = Some(WorkerExit(Arc::clone(workers))));
    }

    fn counts(&self) -> (usize, usize) {
        (self.started.load(Ordering::SeqCst), self.exited.load(Ordering::SeqCst))
    }
}

/// Keeps one backend and its queues alive until the Help window has finished.
struct HelpPage {
    window: AppWindow,
    active: ActiveBackend,
    presses: Rc<Cell<u32>>,
    workers: Arc<JoinWorkers>,
}

impl HelpPage {
    fn new() -> Result<Self, Finding> {
        let (_, active) = fake();
        let window = window(7)?;
        worker_mode::wire(&window, &active);
        let workers = Arc::new(JoinWorkers::default());
        let tracked = Arc::clone(&workers);
        worker_mode::use_folder_check(Arc::new(move |_| {
            JoinWorkers::entered(&tracked);
            None
        }));
        let presses = Rc::new(Cell::new(0));
        let counted = Rc::clone(&presses);
        let shell = window.global::<ShellState>();
        shell.set_running(false);
        shell.set_busy(false);
        shell.on_stop_start(move || counted.set(counted.get() + 1));
        Ok(Self { window, active, presses, workers })
    }

    fn wait(&self, what: &str, condition: impl FnMut() -> bool) -> Result<(), Finding> {
        until(what, condition).map_err(|_| {
            let state = self.window.global::<WorkerModeState>();
            let shell = self.window.global::<ShellState>();
            Finding::simple(
                "join",
                format!(
                    concat!(
                        "never happened: {}; preparing={}, busy={}, phase={}, status={:?}, page error={:?}, ",
                        "coordinator running={}, coordinator busy={}, banner={:?}, presses={}, helper starts/exits={:?}"
                    ),
                    what, state.get_preparing(), state.get_busy(), state.get_phase(),
                    state.get_status_text(), state.get_page_error(), shell.get_running(),
                    shell.get_busy(), shell.get_banner_text(), self.presses.get(), self.workers.counts(),
                ),
            )
        })
    }

    fn drain_ui(&self) -> Result<(), Finding> {
        let (mark, marked) = mpsc::channel();
        slint::invoke_from_event_loop(move || { let _ = mark.send(()); })
            .map_err(|e| Finding::simple("join", format!("the window marker could not be queued: {e}")))?;
        self.wait("the window delivers its queued answers", || marked.try_recv().is_ok())
    }

    fn drain_writes(&self) -> Result<(), Finding> {
        let (mark, marked) = mpsc::channel();
        self.active.writes().local().run(&self.window.as_weak(), || (), move |_, ()| {
            let _ = mark.send(());
        }).map_err(|e| Finding::simple("join", format!("the write marker could not be queued: {e}")))?;
        self.wait("the local writes and their window answers finish", || marked.try_recv().is_ok())
    }

    fn finish_helpers(&self) -> Result<(), Finding> {
        self.wait("the join helpers finish posting their answers", || {
            let (started, exited) = self.workers.counts();
            started == exited
        })?;
        self.drain_ui()
    }

    /// Lets outstanding work run with claims still open, then drains the last answers.
    fn finish_claims(&self) -> Result<(), Finding> {
        self.finish_helpers()?;
        self.drain_writes()?;
        expect(self.active.writes().claims().close(), "a claim is still in flight")?;
        self.finish_helpers()?;
        self.drain_writes()?;
        self.finish_helpers()?;
        self.drain_writes()
    }

    fn wait_for_join(&self, joins: &Cell<u32>) -> Result<(), Finding> {
        self.wait("the join starts", || joins.get() > 0)
    }
}

impl Drop for HelpPage {
    fn drop(&mut self) {
        // Locals holding a simulated answer are dropped first, including on an early failure.
        // Invalidate queued replies before closing writes on this fixture's settings store.
        self.window.global::<WorkerModeState>().invoke_cancel_preparation();
        worker_mode::shutdown();
        let _ = self.active.writes().claims().close();
        self.active.writes().close_local();
        self.active.writes().close_remote();
        let _ = self.finish_helpers();
        let _ = self.window.hide();
    }
}

/// Saves a coordinator to rejoin.
fn save_connection() -> Result<(), Finding> {
    save(|s| {
        s.run = RunMode::Here;
        s.worker_coordinator = vec!["127.0.0.1:1".to_owned()];
    })
}

/// A folder check that says it was asked and then waits to be let go.
fn held_check(workers: Arc<JoinWorkers>) -> (FolderCheck, mpsc::Receiver<()>, mpsc::Sender<()>) {
    let (entered, seen) = mpsc::channel();
    let (release, gate) = mpsc::channel::<()>();
    let (entered, gate) = (Mutex::new(entered), Mutex::new(gate));
    let check: FolderCheck = Arc::new(move |_| {
        JoinWorkers::entered(&workers);
        let _ = lock(&entered).send(());
        let _ = lock(&gate).recv_timeout(Duration::from_secs(10));
        None
    });
    (check, seen, release)
}

/// Where a preparation is held.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    FolderCheck,
    Save,
    Coordinator,
}

/// Brings a preparation to `step` and returns what lets it go on.
fn prepare_until(step: Step, page: &HelpPage) -> Result<Vec<mpsc::Sender<()>>, Finding> {
    let state = page.window.global::<WorkerModeState>();
    let shell = page.window.global::<ShellState>();
    let held = match step {
        Step::FolderCheck | Step::Save => {
            let (check, entered, release) = held_check(Arc::clone(&page.workers));
            worker_mode::use_folder_check(check);
            state.invoke_start_saved();
            page.wait("the folder is looked at", || entered.try_recv().is_ok())?;
            if step == Step::Save {
                let queue = hold(page.active.writes().local())?;
                release.send(()).map_err(|e| Finding::simple("join", e.to_string()))?;
                // Its UI answer queues the save behind the held write.
                page.finish_helpers()?;
                vec![queue]
            } else {
                vec![release]
            }
        }
        Step::Coordinator => {
            shell.set_running(true);
            state.invoke_start_saved();
            page.wait("the coordinator is told to stop", || page.presses.get() == 1)?;
            Vec::new()
        }
    };
    expect(state.get_preparing(), "the preparation is not shown")?;
    Ok(held)
}

/// One preparation held at `step`, then Stop or Run here: run is here, one start, no join.
fn give_up(step: Step, run_here: bool) -> Result<(), Finding> {
    let what = format!("{} at {step:?}", if run_here { "Run here" } else { "Stop" });
    let store = Store::new("t7d-give-up");
    save_connection()?;
    let (_joins, joins, _) = count_joins();
    let page = HelpPage::new()?;
    let held = prepare_until(step, &page)?;
    expect(joins.get() == 0, &format!("{what}: joined while held"))?;
    let state = page.window.global::<WorkerModeState>();
    let shell = page.window.global::<ShellState>();
    let pressed_before = page.presses.get();
    let starts = Arc::new(AtomicUsize::new(0));
    if run_here {
        let counted = Arc::clone(&starts);
        switch_to_here_with(&page.window, page.active.writes().local(), move || {
            counted.fetch_add(1, Ordering::SeqCst);
        });
    } else {
        state.invoke_stop();
    }
    expect(!state.get_busy(), &format!("{what}: the page is not free"))?;
    for release in held {
        release.send(()).map_err(|e| Finding::simple("join", e.to_string()))?;
    }
    page.finish_helpers()?;
    page.drain_writes()?;
    // The coordinator that was told to stop has stopped now.
    shell.set_running(false);
    shell.set_busy(false);
    let total = || starts.load(Ordering::SeqCst)
        + usize::try_from(page.presses.get() - pressed_before).unwrap_or(0);
    page.wait(&format!("{what}: the coordinator starts"), || total() > 0)?;
    page.finish_helpers()?;
    page.drain_writes()?;
    pump(500);
    expect(total() == 1, &format!("{what}: {} starts", total()))?;
    expect(joins.get() == 0, &format!("{what}: a join started"))?;
    expect(store.on_disk().run == RunMode::Here, &format!("{what}: run is not here"))
}

/// Stop and Run here give up a join whatever step of its preparation it is at. Fails when a
/// late answer goes on with the join or the coordinator is started twice or not at all.
fn newest_choice_wins() -> Result<(), Finding> {
    for step in [Step::FolderCheck, Step::Save, Step::Coordinator] {
        for run_here in [true, false] {
            give_up(step, run_here)?;
        }
    }
    Ok(())
}

/// A claimer that says it was asked, waits to be let go and then answers with a real
/// certificate made in `dir`.
fn held_claim(
    dir: &TempDir,
    workers: Arc<JoinWorkers>,
) -> Result<(Claimer, mpsc::Receiver<()>, mpsc::Sender<()>), Finding> {
    let fail = |e: String| Finding::simple("claim", e);
    let (pki_dir, out) = (dir.join("pki"), dir.join("issued"));
    pki::init(&pki_dir).map_err(|e| fail(e.to_string()))?;
    pki::issue_client_with_role(&pki_dir, "render-1", &out, PeerRole::Worker)
        .map_err(|e| fail(e.to_string()))?;
    let read =
        |name: &str| std::fs::read_to_string(out.join(name)).map_err(|e| fail(e.to_string()));
    let pem = [read("ca.pem")?, read("client.pem")?, read("client.key")?];
    let (entered, seen) = mpsc::channel();
    let (release, gate) = mpsc::channel::<()>();
    let (entered, gate) = (Mutex::new(entered), Mutex::new(gate));
    let claimer: Claimer = Arc::new(move |_, addrs| {
        JoinWorkers::entered(&workers);
        let _ = lock(&entered).send(());
        lock(&gate)
            .recv_timeout(Duration::from_secs(30))
            .map_err(|_| "no answer".to_owned())?;
        let [ca_pem, client_cert_pem, key] = pem.clone();
        Ok(ClaimAnyOutcome {
            bundle: ClaimedBundle {
                ca_pem,
                client_cert_pem,
                client_key_pem: Zeroizing::new(key),
            },
            addr: addrs[0],
        })
    });
    Ok((claimer, seen, release))
}

/// Pastes a worker link and presses Connect, and waits until the code is being redeemed.
fn connect(page: &HelpPage, entered: &mpsc::Receiver<()>) -> Result<(), Finding> {
    paste_and_connect(&page.window, "Studio coordinator", "GW1-abcDEF0123456789")?;
    page.wait("the code is being redeemed", || entered.try_recv().is_ok())
}

/// Pastes a worker link of the coordinator `name` with the code `token` and presses Connect.
fn paste_and_connect(window: &AppWindow, name: &str, token: &str) -> Result<(), Finding> {
    let link = pleochroma_net::pairing::PairingLink::new(
        PeerRole::Worker,
        name,
        vec!["127.0.0.1:1".parse().expect("an address")],
        7879,
        token,
    )
    .build()
    .map_err(|e| Finding::simple("claim", e.to_string()))?;
    let state = window.global::<WorkerModeState>();
    state.set_link_text(link.as_str().into());
    state.invoke_link_edited(link.as_str().into());
    state.invoke_connect();
    Ok(())
}

/// Stop and then Connect again with the same link while its claim is on the network: the code
/// is redeemed once and that claim's answer starts one join. Fails when the second Connect
/// claims again, or the cancelled claim's answer is not waited for.
fn connect_again_joins_the_claim() -> Result<(), Finding> {
    let store = Store::new("t7d-claim-joined");
    let folder = store.0.join("cert");
    save(move |s| s.worker_cert_dir = Some(folder))?;
    let (_joins, joins, _) = count_joins();
    let page = HelpPage::new()?;
    let (claimer, entered, release) = held_claim(&store.0, Arc::clone(&page.workers))?;
    worker_mode::use_claimer(claimer);
    connect(&page, &entered)?;
    let state = page.window.global::<WorkerModeState>();
    state.invoke_stop();
    expect(!state.get_busy(), "Stop did not free the page")?;
    state.invoke_connect();
    expect(state.get_preparing(), "the second Connect is not shown")?;
    page.drain_ui()?;
    expect(joins.get() == 0, "joined before the held claim answered")?;
    expect(entered.try_recv().is_err(), "the code was redeemed twice")?;
    release.send(()).map_err(|e| Finding::simple("join", e.to_string()))?;
    drop(release);
    page.wait_for_join(&joins)?;
    page.finish_claims()?;
    pump(500);
    expect(entered.try_recv().is_err(), "the code was redeemed again")?;
    expect(joins.get() == 1, &format!("expected one join, saw {}", joins.get()))?;
    expect(store.on_disk().run == RunMode::Worker, "the join is not remembered")
}

/// Connect with another link while a cancelled claim is on the network claims that link: two
/// codes are redeemed, one join starts and the later link stays saved. Fails when the second
/// link waits for the first one's claim.
fn another_link_is_claimed() -> Result<(), Finding> {
    let store = Store::new("t7d-claim-another");
    let folder = store.0.join("cert");
    save(move |s| s.worker_cert_dir = Some(folder))?;
    let (_joins, joins, _) = count_joins();
    let page = HelpPage::new()?;
    let (claimer, entered, release) = held_claim(&store.0, Arc::clone(&page.workers))?;
    worker_mode::use_claimer(claimer);
    connect(&page, &entered)?;
    let state = page.window.global::<WorkerModeState>();
    state.invoke_stop();
    paste_and_connect(&page.window, "Garage coordinator", "GW1-abcDEF0123456780")?;
    page.wait("the other code is being redeemed", || entered.try_recv().is_ok())?;
    expect(joins.get() == 0, "joined before the held claims answered")?;
    for _ in 0..2 {
        release.send(()).map_err(|e| Finding::simple("join", e.to_string()))?;
    }
    drop(release);
    page.wait_for_join(&joins)?;
    page.finish_claims()?;
    pump(500);
    expect(entered.try_recv().is_err(), "a third claim began")?;
    expect(joins.get() == 1, &format!("expected one join, saw {}", joins.get()))?;
    let name = store.on_disk().worker_coordinator_name;
    expect(name == "Garage coordinator", &format!("the last link was not saved: {name:?}"))
}

/// A claim answered after Run here is saved and joins nothing. Fails when the answer is
/// dropped or starts the join.
fn run_here_keeps_the_claim() -> Result<(), Finding> {
    let store = Store::new("t7d-claim-given-up");
    let folder = store.0.join("cert");
    let kept = folder.clone();
    save(move |s| s.worker_cert_dir = Some(kept))?;
    let (_joins, joins, _) = count_joins();
    let page = HelpPage::new()?;
    let (claimer, entered, release) = held_claim(&store.0, Arc::clone(&page.workers))?;
    worker_mode::use_claimer(claimer);
    connect(&page, &entered)?;
    let started = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&started);
    switch_to_here_with(&page.window, page.active.writes().local(), move || {
        counted.fetch_add(1, Ordering::SeqCst);
    });
    release.send(()).map_err(|e| Finding::simple("join", e.to_string()))?;
    drop(release);
    page.wait("the redeemed claim is saved", || {
        !store.on_disk().worker_coordinator.is_empty() && folder.join("client.pem").is_file()
    })?;
    page.wait("Run here starts the coordinator", || started.load(Ordering::SeqCst) > 0)?;
    page.finish_claims()?;
    pump(500);
    expect(joins.get() == 0, &format!("the given-up claim started {} joins", joins.get()))?;
    let starts = started.load(Ordering::SeqCst);
    let mode = store.on_disk().run;
    expect(starts == 1 && mode == RunMode::Here, &format!("Run here: {starts} starts, mode {mode:?}"))
}

/// A slot change still waiting in the queue counts for the join started right after it.
/// Fails when the join reads the settings before the queued writes.
fn queued_slots_reach_the_join() -> Result<(), Finding> {
    let store = Store::new("t7d-queued-slots");
    save_connection()?;
    save(|s| s.worker_slots = 2)?;
    let (_joins, joins, slots) = count_joins();
    let page = HelpPage::new()?;
    let state = page.window.global::<WorkerModeState>();
    let release = hold(page.active.writes().local())?;
    state.invoke_set_slots(5);
    state.invoke_start_saved();
    page.drain_ui()?;
    expect(
        state.get_preparing() && joins.get() == 0 && store.on_disk().worker_slots == 2,
        "the join did not wait for the queued choice",
    )?;
    release.send(()).map_err(|e| Finding::simple("join", e.to_string()))?;
    page.wait_for_join(&joins)?;
    page.finish_helpers()?;
    page.drain_writes()?;
    pump(500);
    expect(joins.get() == 1, &format!("expected one join, saw {}", joins.get()))?;
    let actual = *slots.borrow();
    expect(actual == 5, &format!("expected five slots at the join, saw {actual}"))
}

/// A claim answered after the quit has begun ends saved. Fails when the quit closes the
/// write queue without waiting for it.
fn quit_saves_a_late_claim() -> Result<(), Finding> {
    let store = Store::new("t7d-quit-claim");
    let folder = store.0.join("cert");
    let kept = folder.clone();
    save(move |s| s.worker_cert_dir = Some(kept))?;
    let page = HelpPage::new()?;
    let (claimer, entered, release) = held_claim(&store.0, Arc::clone(&page.workers))?;
    worker_mode::use_claimer(claimer);
    connect(&page, &entered)?;
    let claims = page.active.writes().claims().clone();
    let releaser = spawn_named("releaser", move || {
        let start = Instant::now();
        while !claims.is_closing() && start.elapsed() < ANSWER_WAIT {
            thread::yield_now();
        }
        claims.is_closing() && release.send(()).is_ok()
    }).map_err(|e| Finding::simple("join", format!("could not start the claim releaser: {e}")))?;
    session_end::shut_down(None, &LocalBackend::new(), page.active.writes());
    let saved = !store.on_disk().worker_coordinator.is_empty();
    let certificate = folder.join("client.pem").is_file();
    expect(releaser.join().unwrap_or(false), "the claim was not answered during quit")?;
    // The claim's report is taken by this page, before the next check starts.
    page.finish_helpers()?;
    expect(saved, "the connection of the redeemed code is lost")?;
    expect(certificate, "the certificate of the redeemed code is lost")
}

/// A claim that never answers does not hold the quit past its wait (shortened here).
fn quit_gives_up_on_a_silent_claim() -> Result<(), Finding> {
    let store = Store::new("t7d-quit-silent");
    let folder = store.0.join("cert");
    save(move |s| s.worker_cert_dir = Some(folder))?;
    let page = HelpPage::new()?;
    let (claimer, entered, release) = held_claim(&store.0, Arc::clone(&page.workers))?;
    worker_mode::use_claimer(claimer);
    connect(&page, &entered)?;
    let claims = page.active.writes().claims();
    claims.set_close_wait(Duration::from_millis(200));
    let began = Instant::now();
    session_end::shut_down(None, &LocalBackend::new(), page.active.writes());
    let took = began.elapsed();
    drop(release);
    page.finish_helpers()?;
    expect(claims.close(), "the cancelled claim was left running after the check")?;
    expect(
        took >= Duration::from_millis(200) && took < Duration::from_secs(10),
        &format!("the quit took {took:?} for a claim that never answers"),
    )
}
