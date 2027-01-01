//! Tests of the pairing dialog's driver: its texts and the rules about whom an answer is for.
//! The driver is built without a window (`slint::Weak::default()`), so the tests look at what
//! it remembers and at the commands the fake coordinators received.

use super::{helpers::*, *};
use crate::{
    control::backend::{CoordinatorEvent, CoordinatorState},
    gui::util::code_life::{Claim, MAX_CODE_LIFETIME, code_lifetime, deadline},
    test_support::{WAIT, gui::FakeBackend, server::wait_for},
};
use std::time::Instant;

const LINK: &str = "pleochroma://pair?v=1&r=viewer&n=Phone+1&a=192.168.178.20:7878&a=10.0.0.5:7878&e=7879&t=GW1-SECRETSECRET";

fn fake() -> Arc<FakeBackend> {
    Arc::new(FakeBackend::new(CoordinatorState::Running))
}

/// The line under the countdown names the code's own lifetime, not a typed-in "3
/// minutes". Fails when it says 3 minutes for a coordinator whose codes live another time, or
/// when the plural is wrong.
#[test]
fn the_validity_line_names_the_lifetime_of_the_code() {
    assert_eq!(
        validity_text(Duration::from_secs(180)),
        "Code valid for 3 minutes \u{b7} works once."
    );
    assert_eq!(
        validity_text(Duration::from_secs(600)),
        "Code valid for 10 minutes \u{b7} works once."
    );
    assert_eq!(
        validity_text(Duration::from_secs(45)),
        "Code valid for 1 minute \u{b7} works once."
    );
    assert_eq!(
        validity_text(Duration::from_secs(181)),
        "Code valid for 4 minutes \u{b7} works once."
    );
}

/// The shown coordinator switched to `shown`.
fn driver(shown: &Arc<FakeBackend>) -> (Rc<Ctx>, ActiveBackend) {
    let active = ActiveBackend::new(Arc::clone(shown) as Arc<dyn CoordinatorBackend>);
    (Ctx::new(slint::Weak::default(), &active), active)
}

fn token(id: u64) -> IssuedToken {
    IssuedToken {
        id: TokenId(id),
        token: "test-token".to_owned(),
        link: LINK.to_owned(),
        name: "Phone 1".to_owned(),
        expires_in_secs: 180,
    }
}

fn made(id: u64) -> Made {
    Made {
        issued: token(id),
        chips: Vec::new(),
    }
}

/// A live code `id` of `backend`, as the dialog keeps it (it follows the backend's events from
/// now on).
fn live_on(backend: &Arc<FakeBackend>, id: u64) -> LiveCode {
    LiveCode::new(
        Arc::clone(backend) as Arc<dyn CoordinatorBackend>,
        token(id),
    )
    .0
}

/// The event of code `id` being used by a viewer at 10.0.0.2.
fn claim_of(id: u64) -> CoordinatorEvent {
    CoordinatorEvent::TokenClaimed {
        id: Some(TokenId(id)),
        role: PeerRole::Viewer,
        fingerprint: "cd".repeat(32),
        peer: "10.0.0.2:5000".parse().unwrap(),
    }
}

fn cancelled(backend: &FakeBackend, id: u64) -> bool {
    backend.calls().contains(&format!("cancel_token:{id}"))
}

#[test]
fn the_addresses_of_a_link_lose_their_ports() {
    assert_eq!(link_ips(LINK), vec!["192.168.178.20", "10.0.0.5"]);
    assert_eq!(link_ips("pleochroma://pair?v=1"), [] as [String; 0]);
}

#[test]
fn a_new_device_gets_the_lowest_name_nobody_has() {
    assert_eq!(free_name("Phone", &[]), "Phone 1");
    // Removing "Phone 1" leaves a gap that the next phone fills; computers count apart.
    assert_eq!(free_name("Phone", &["Phone 2", "Computer 1"]), "Phone 1");
    assert_eq!(free_name("Computer", &["Phone 1", "Phone 2"]), "Computer 1");
    assert_eq!(free_name("Phone", &["phone 1 ", "Phone 2"]), "Phone 3");
}

#[test]
fn the_default_name_reads_the_device_list_and_the_shown_name_is_the_answers() {
    let shown = fake();
    // A phone and a computer on the list, "Phone 1" gone: the next phone is "Phone 1".
    let mut status = shown.status();
    for (name, n) in [("Phone 2", 1_u8), ("Computer 1", 2)] {
        status
            .devices
            .push(pleochroma_net::admin::status::DeviceStatus::new(
                name,
                format!("{n:02x}").repeat(32),
                PeerRole::Viewer,
            ));
    }
    shown.set_status(status);
    assert_eq!(default_name(shown.as_ref(), 0), "Phone 1");
    assert_eq!(default_name(shown.as_ref(), 1), "Computer 2");
}

/// The one end `verdict` does not decide: only a coordinator that is no longer running counts, a
/// running one and other events do not. (The expiry, cancel and list rules the old
/// `end_of_code` and `code_is_gone` tests held are now `code_life`'s tests of `verdict`.)
#[test]
fn only_a_coordinator_that_is_no_longer_running_stops_the_dialog() {
    let stopped = CoordinatorEvent::StateChanged(CoordinatorState::Stopped);
    let running = CoordinatorEvent::StateChanged(CoordinatorState::Running);
    let expired = CoordinatorEvent::TokenExpired { id: TokenId(7) };
    assert_eq!(
        stopped_by(&[expired.clone(), stopped]),
        Some(CoordinatorState::Stopped)
    );
    assert_eq!(stopped_by(&[running, expired]), None);
    assert_eq!(stopped_by(&[]), None);
}

/// The dialog reads its code's fate through `verdict`: the claim of ANOTHER code of the same
/// role (a viewer) is not its claim and does not end it; its own claim is, with the device's
/// fingerprint and address; the expiry of another code does not end it, its own does. The
/// old dialog took any viewer claim as its own. Fails if the id is not compared.
#[test]
fn a_claim_of_another_code_does_not_end_the_dialog() {
    let a = fake();
    let (ctx, _active) = driver(&a);
    ctx.state.borrow_mut().live = Some(live_on(&a, 7));

    a.push_event(&claim_of(8));
    a.push_event(&CoordinatorEvent::TokenExpired { id: TokenId(9) });
    let reading = ctx.read_events().expect("a code is live");
    assert!(
        matches!(reading.look, Look::Running(_)),
        "another code's claim or expiry ended the dialog: {:?}",
        reading.look
    );
    assert_eq!(reading.stopped, None);

    a.push_event(&claim_of(7));
    let reading = ctx.read_events().expect("a code is live");
    assert_eq!(
        reading.look,
        Look::Claimed(Claim {
            address: "10.0.0.2".to_owned(),
            fingerprint: "cd".repeat(32),
        })
    );

    a.push_event(&CoordinatorEvent::TokenCancelled { id: TokenId(7) });
    let reading = ctx.read_events().expect("a code is live");
    assert_eq!(reading.look, Look::Ended, "its own cancel ends it");
}

/// Lost events are reported (the list is then asked on a helper thread), a stopped coordinator
/// is reported next to the fate, and with no live code there is nothing to read.
#[test]
fn lost_events_and_a_stopped_coordinator_are_reported_with_the_fate() {
    let a = fake();
    let (ctx, _active) = driver(&a);
    assert!(ctx.read_events().is_none(), "no live code");
    ctx.state.borrow_mut().live = Some(live_on(&a, 7));
    a.push_lagged(3);
    a.push_event(&CoordinatorEvent::StateChanged(CoordinatorState::Stopped));
    let reading = ctx.read_events().expect("a code is live");
    assert!(reading.lagged);
    assert_eq!(reading.stopped, Some(CoordinatorState::Stopped));
    assert!(matches!(reading.look, Look::Running(_)));
}

/// One adapter of this computer, as the scan reports it.
fn wifi() -> LanAddress {
    LanAddress {
        addr: "192.168.178.20".parse().expect("an address"),
        interface: "Wi-Fi".to_owned(),
        default_route: true,
        virtual_adapter: false,
    }
}

/// The chips name an adapter only for this computer's own coordinator; the scan does not even
/// run for another computer's (whose addresses may equal one of this computer's).
#[test]
fn the_chips_carry_no_adapter_names_of_another_computer() {
    let scans = std::cell::Cell::new(0);
    let scan = || {
        scans.set(scans.get() + 1);
        vec![wifi()]
    };
    assert_eq!(
        link_addresses_with(LINK, false, scan),
        vec!["192.168.178.20", "10.0.0.5"]
    );
    assert_eq!(
        scans.get(),
        0,
        "another computer's coordinator scanned this one"
    );
    assert_eq!(
        link_addresses_with(LINK, true, scan),
        vec!["192.168.178.20 \u{b7} Wi-Fi", "10.0.0.5"]
    );
    assert_eq!(scans.get(), 1);
}

/// A missing network explains a refused code only for this computer's own coordinator.
#[test]
fn only_a_local_coordinator_is_blamed_on_this_computers_network() {
    let scans = std::cell::Cell::new(0);
    let none = || {
        scans.set(scans.get() + 1);
        Vec::new()
    };
    assert!(!no_network(false, none), "a remote coordinator's network");
    assert_eq!(scans.get(), 0, "this computer was scanned for a remote one");
    assert!(no_network(true, none));
    assert!(!no_network(true, || vec![wifi()]));
}

#[test]
fn a_certificate_shows_its_first_and_last_four_characters() {
    let hex = "3b9e0000000000000000000000000000000000000000000000000000000000004a21";
    assert_eq!(certificate_text(hex), "3B9E…4A21");
    assert_eq!(certificate_text("abc"), "abc");
}

#[test]
fn the_problem_text_prefers_the_state_then_the_network_then_the_error() {
    assert!(problem_text(&CoordinatorState::Starting, false, "x").contains("starting"));
    assert!(problem_text(&CoordinatorState::Stopped, false, "x").contains("not running"));
    assert!(problem_text(&CoordinatorState::Running, true, "x").contains("no network"));
    assert_eq!(
        problem_text(&CoordinatorState::Running, false, " Pairing is off. "),
        "Pairing is off."
    );
    assert_eq!(
        problem_text(&CoordinatorState::Running, false, ""),
        "Something went wrong. Try again."
    );
}

// The countdown starts from the lifetime the coordinator says is left, never
// from a comparison of two clocks, and a huge value cannot overflow the deadline.
#[test]
fn the_countdown_uses_the_lifetime_left_and_never_overflows() {
    assert_eq!(code_lifetime(180), Duration::from_secs(180));
    assert_eq!(code_lifetime(0), Duration::ZERO);
    assert_eq!(code_lifetime(u64::MAX), MAX_CODE_LIFETIME);
    let now = Instant::now();
    assert_eq!(
        deadline(now, code_lifetime(u64::MAX)),
        now + MAX_CODE_LIFETIME
    );
    assert_eq!(deadline(now, Duration::MAX), now);
}

// A code that arrives after the owner switched coordinator is cancelled on the
// coordinator that made it, not on the one that is shown now.
#[test]
fn a_late_code_is_cancelled_on_the_coordinator_that_made_it() {
    let (a, b) = (fake(), fake());
    let (ctx, active) = driver(&a);
    // The owner switched to B before A's answer arrived.
    active.set(Arc::clone(&b) as Arc<dyn CoordinatorBackend>);
    ctx.on_issued(None, 1, Arc::clone(&a) as _, Ok(made(7)));
    assert!(
        wait_for(WAIT, || cancelled(&a, 7)),
        "the code was not cancelled on the coordinator that made it"
    );
    assert!(b.calls().is_empty(), "B got a cancel for A's code");
}

// The same when the dialog is still open on the request's generation, because the
// answer belongs to a coordinator that is no longer shown.
#[test]
fn a_code_of_a_coordinator_that_is_no_longer_shown_is_not_shown() {
    let (a, b) = (fake(), fake());
    let (ctx, active) = driver(&a);
    {
        let mut s = ctx.state.borrow_mut();
        s.machine.open = true;
        s.machine.generation = 1;
    }
    active.set(Arc::clone(&b) as Arc<dyn CoordinatorBackend>);
    ctx.on_issued(None, 1, Arc::clone(&a) as _, Ok(made(3)));
    assert!(wait_for(WAIT, || cancelled(&a, 3)));
    assert!(ctx.state.borrow().live.is_none());
    assert_eq!(b.calls(), Vec::<String>::new());
}

// An answer about another device, or from another coordinator, is dropped.
#[test]
fn an_answer_for_another_device_or_coordinator_is_dropped() {
    let (a, other) = (fake(), fake());
    let (ctx, _active) = driver(&a);
    let device = "ab".repeat(32);
    ctx.state.borrow_mut().fingerprint = Some(device.clone());
    let a_dyn: Arc<dyn CoordinatorBackend> = Arc::clone(&a) as _;
    let other_dyn: Arc<dyn CoordinatorBackend> = Arc::clone(&other) as _;

    ctx.on_revoked(None, &"cd".repeat(32), &a_dyn, Ok(()));
    assert!(
        !ctx.state.borrow().removed,
        "another device's answer was applied"
    );
    ctx.on_revoked(None, &device, &other_dyn, Ok(()));
    assert!(
        !ctx.state.borrow().removed,
        "another coordinator's answer was applied"
    );
    ctx.on_revoked(None, &device, &a_dyn, Ok(()));
    assert!(ctx.state.borrow().removed);
}

// A late answer to a rename (an error for the device before, or from the coordinator
// shown before) puts no notice under the dialog; the answer for the shown device does.
#[test]
fn a_late_rename_answer_leaves_the_notice_empty() {
    let (a, other) = (fake(), fake());
    let (ctx, _active) = driver(&a);
    let device = "ab".repeat(32);
    ctx.state.borrow_mut().fingerprint = Some(device.clone());
    let a_dyn: Arc<dyn CoordinatorBackend> = Arc::clone(&a) as _;
    let other_dyn: Arc<dyn CoordinatorBackend> = Arc::clone(&other) as _;
    let refused = || Err("The name was refused.".to_owned());

    assert_eq!(
        ctx.rename_notice(&"cd".repeat(32), &a_dyn, refused()),
        None,
        "another device's answer was shown"
    );
    assert_eq!(
        ctx.rename_notice(&device, &other_dyn, refused()),
        None,
        "another coordinator's answer was shown"
    );
    assert_eq!(ctx.rename_notice(&device, &a_dyn, Ok(())), None);
    assert_eq!(
        ctx.rename_notice(&device, &a_dyn, refused()).as_deref(),
        Some("The name was refused.")
    );
}

// After "Connect another" the device shown is a new one, so the late answer for the
// old device cannot mark it removed.
#[test]
fn a_late_removal_does_not_mark_the_next_device_removed() {
    let a = fake();
    let (ctx, _active) = driver(&a);
    let (old, new) = ("ab".repeat(32), "ef".repeat(32));
    ctx.state.borrow_mut().fingerprint = Some(new);
    let a_dyn: Arc<dyn CoordinatorBackend> = Arc::clone(&a) as _;
    ctx.on_revoked(None, &old, &a_dyn, Ok(()));
    assert!(!ctx.state.borrow().removed);
}

// A double click sends one removal, and its answer ends the wait.
#[test]
fn a_second_click_on_remove_waits_for_the_first_answer() {
    let a = fake();
    let (ctx, _active) = driver(&a);
    let device = "ab".repeat(32);
    ctx.state.borrow_mut().fingerprint = Some(device.clone());
    ctx.remove_device();
    ctx.remove_device();
    assert!(ctx.state.borrow().removing);
    assert!(
        wait_for(WAIT, || {
            ctx.drain_messages();
            ctx.state.borrow().removed
        }),
        "the answer of the removal never arrived"
    );
    assert_eq!(a.calls(), vec![format!("revoke:{device}")]);
    assert!(!ctx.state.borrow().removing);
}

// Quitting cancels the live code on the coordinator that issued it, and waits until
// the cancel has been sent.
#[test]
fn quitting_cancels_the_live_code_where_it_was_issued() {
    let (a, b) = (fake(), fake());
    let (ctx, active) = driver(&a);
    ctx.state.borrow_mut().live = Some(live_on(&a, 9));
    active.set(Arc::clone(&b) as Arc<dyn CoordinatorBackend>);
    ctx.shutdown();
    assert!(
        cancelled(&a, 9),
        "the cancel had not been sent when shutdown returned"
    );
    assert_eq!(b.calls(), Vec::<String>::new());
    assert!(ctx.state.borrow().live.is_none());
    assert!(!ctx.state.borrow().machine.open);
}

/// Quitting empties the clipboard of a copied link. Fails when the quit path of the
/// dialog cancels the code and leaves the link on the clipboard.
#[test]
fn quitting_clears_a_copied_link() {
    let a = fake();
    let (ctx, _active) = driver(&a);
    let asked = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let seen = Arc::clone(&asked);
    let mut live = live_on(&a, 9);
    live.mark_copied(true);
    live.set_clear_at_quit(Box::new(move |_| {
        seen.store(true, std::sync::atomic::Ordering::SeqCst);
        true
    }));
    ctx.state.borrow_mut().live = Some(live);
    ctx.shutdown();
    assert!(
        asked.load(std::sync::atomic::Ordering::SeqCst),
        "the copied link was left on the clipboard"
    );
}

// Asking for a code returns before the coordinator's status is read. The status is held
// shut until the test opens it, so a handler that read it on the calling thread would hang
// here (and fail the ten-second wait of the fake).
#[test]
fn asking_for_a_code_returns_before_the_status_is_read() {
    let a = fake();
    let gate = a.hold_status();
    let (ctx, _active) = driver(&a);
    ctx.start_request(0, 1, false);
    assert!(
        ctx.rx.try_recv().is_err(),
        "nothing can have been answered while the status is held"
    );
    gate.release();
    let answer = ctx.rx.recv_timeout(WAIT).expect("the answer arrives");
    assert!(matches!(answer, Msg::Issued { generation: 1, .. }));
    assert!(
        a.calls()
            .iter()
            .any(|c| c.starts_with("issue_token:Viewer:Phone 1")),
        "the default name was worked out on the helper thread"
    );
}

// The coordinator's name and the pending codes are read on helper threads too.
#[test]
fn the_name_and_the_pending_codes_come_back_as_messages() {
    let a = fake();
    let gate = a.hold_status();
    let (ctx, _active) = driver(&a);
    ctx.ask_name();
    ctx.ask_pending();
    assert!(ctx.rx.try_recv().is_err());
    gate.release();
    let mut named = false;
    let mut pending = false;
    for _ in 0..2 {
        match ctx.rx.recv_timeout(WAIT).expect("an answer arrives") {
            Msg::Named { name, .. } => named = name == "Test",
            Msg::Pending {
                pending: Some(ids), ..
            } => pending = ids.is_empty(),
            _ => {}
        }
    }
    assert!(named && pending);
}

// A failed code names the coordinator's state, worked out on the helper thread.
#[test]
fn a_refused_code_carries_the_state_for_the_problem_text() {
    let a = fake();
    a.refuse_with(Some("Pairing is off."));
    // This computer has no adapter at all.
    let made = make_code_with(a.as_ref(), 0, false, Vec::new);
    let Err(failed) = made else {
        panic!("the coordinator refused the code");
    };
    assert_eq!(failed.error, "Pairing is off.");
    assert!(failed.state.is_running());
    assert!(
        !failed.no_network,
        "a remote coordinator's network is not checked"
    );
    let Err(local) = make_code_with(a.as_ref(), 0, true, Vec::new) else {
        panic!("the coordinator refused the code");
    };
    assert!(local.no_network, "this computer has no network");
}

#[test]
fn the_cancel_at_quit_reports_whether_it_was_sent() {
    let a = fake();
    let backend: Arc<dyn CoordinatorBackend> = Arc::clone(&a) as _;
    assert!(cancel_and_wait(&backend, TokenId(4), WAIT));
    assert!(cancelled(&a, 4));
}

/// A cancel the user started (`CancelCode`) that the coordinator refuses reaches the
/// dialog as a message with the sentence, which the driver shows in the dialog's status line;
/// a cancel nobody asked for (`ReleaseCode`) and a cancel that works send nothing.
#[test]
fn a_refused_cancel_the_user_started_reaches_the_dialog_with_its_sentence() {
    let a = fake();
    a.fail_cancel_with(Some("The coordinator is not running."));
    let (ctx, _active) = driver(&a);
    ctx.state.borrow_mut().live = Some(live_on(&a, 3));
    ctx.release_code(true);
    match ctx.rx.recv_timeout(WAIT) {
        Ok(Msg::CancelFailed { text }) => {
            assert_eq!(
                text,
                code_life::cancel_failure_text("The coordinator is not running.")
            );
        }
        _ => panic!("the refused cancel was not reported to the dialog"),
    }
    assert!(
        ctx.state.borrow().live.is_none(),
        "the code left the dialog"
    );

    // Nobody asked for this cancel: refused, it is only logged.
    ctx.state.borrow_mut().live = Some(live_on(&a, 4));
    ctx.release_code(false);
    assert!(wait_for(WAIT, || cancelled(&a, 4)));
    assert!(ctx.rx.recv_timeout(Duration::from_millis(200)).is_err());

    // A cancel that works says nothing either.
    a.fail_cancel_with(None);
    ctx.state.borrow_mut().live = Some(live_on(&a, 5));
    ctx.release_code(true);
    assert!(wait_for(WAIT, || cancelled(&a, 5)));
    assert!(ctx.rx.recv_timeout(Duration::from_millis(200)).is_err());
}

/// A link too long for a QR code is no code the dialog can show. The shared
/// `LiveCode` is consumed on that path: its code is cancelled on the coordinator that issued
/// it and the problem names the length; a link that fits is drawn and the live code comes back
/// to the dialog uncancelled.
#[test]
fn a_link_too_long_for_a_qr_code_cancels_its_code_and_is_dropped() {
    let a = fake();
    let backend: Arc<dyn CoordinatorBackend> = Arc::clone(&a) as _;
    let mut too_long = token(11);
    too_long.link = format!("pleochroma://pair?t={}", "A".repeat(8_000));
    let (live, _) = LiveCode::new(Arc::clone(&backend), too_long);
    match draw_qr(live) {
        Ok(_) => panic!("a link of 8000 characters was drawn"),
        Err(failed) => assert!(failed.error.contains("too long"), "{}", failed.error),
    }
    assert!(
        wait_for(WAIT, || cancelled(&a, 11)),
        "the code of the undrawable link was not cancelled where it was issued"
    );

    let (live, _) = LiveCode::new(backend, token(12));
    let (live, _image) = draw_qr(live).unwrap_or_else(|_| panic!("a normal link is drawn"));
    assert_eq!(live.id(), TokenId(12));
    assert!(!cancelled(&a, 12), "a drawn code was cancelled");
}

/// Whether the owner is here is the operating system window's answer, and a backend
/// without such a window counts as present. That answer decides the refresh: an expired code is
/// replaced by itself only for an active window and waits for the owner otherwise.
#[test]
fn an_expired_code_is_replaced_only_when_the_window_is_active() {
    assert!(active_from(Some(true)));
    assert!(!active_from(Some(false)));
    assert!(
        active_from(None),
        "a backend without a window counts as active"
    );

    let waiting = |active: bool| {
        let opened = step(State::closed(), Event::Open { mode: 0 }).0;
        let generation = opened.generation;
        let shown = step(
            opened,
            Event::Issued {
                generation,
                current_backend: true,
                code: Some(TokenId(7)),
            },
        )
        .0;
        step(
            shown,
            Event::Tick {
                ran_out: true,
                focused: active_from(Some(active)),
            },
        )
    };
    let (state, actions) = waiting(true);
    assert!(
        actions
            .iter()
            .any(|a| matches!(a, Action::RequestCode { .. })),
        "an active window did not get a new code"
    );
    assert_eq!(state.refreshes, 1);
    let (state, actions) = waiting(false);
    assert_eq!(state.stage, Stage::Expired);
    assert!(
        !actions
            .iter()
            .any(|a| matches!(a, Action::RequestCode { .. })),
        "an inactive window got a new code"
    );
}

/// A cancel the backend refused is not reported as sent.
#[test]
fn the_cancel_at_quit_is_not_sent_when_the_backend_says_it_failed() {
    let a = fake();
    a.fail_cancel_with(Some("The coordinator is not running."));
    let backend: Arc<dyn CoordinatorBackend> = Arc::clone(&a) as _;
    assert!(!cancel_and_wait(&backend, TokenId(5), WAIT));
}

/// A helper thread the system refuses does not leave the dialog on "Making a code": the failure
/// of that request is in the dialog's queue before the call returns (so the next tick shows it),
/// it names the request's generation and coordinator, its text says the work did not start, and
/// the coordinator was never asked.
#[test]
fn a_refused_helper_thread_answers_the_code_request_with_its_failure() {
    use crate::blocks::thread_start::RefusingThreads;
    let a = fake();
    let (ctx, _active) = driver(&a);
    let backend = ctx.backend.get();
    ctx.send_from_thread_with(
        &RefusingThreads::always(),
        "pair-issue-code",
        backend,
        |_| panic!("the job of a refused thread never runs"),
        |backend, error| Msg::Issued {
            generation: 3,
            backend,
            result: Err(Failed::text(error)),
        },
    );
    let Ok(Msg::Issued {
        generation: 3,
        backend,
        result: Err(failed),
    }) = ctx.rx.try_recv()
    else {
        panic!("the refusal is the answer of the request");
    };
    assert!(
        failed.error.starts_with("Could not start the work"),
        "{}",
        failed.error
    );
    assert!(
        Arc::ptr_eq(&backend, &ctx.backend.get()),
        "it names the coordinator asked"
    );
    assert!(
        a.calls().is_empty(),
        "the coordinator was not asked: {:?}",
        a.calls()
    );
    assert!(ctx.rx.try_recv().is_err(), "exactly one answer");
}

/// The same refusal for the quiet requests (the coordinator's name and the pending codes): the
/// answer is the empty one the dialog already handles, not silence.
#[test]
fn a_refused_helper_thread_answers_a_quiet_request_with_the_empty_answer() {
    use crate::blocks::thread_start::RefusingThreads;
    let a = fake();
    let (ctx, _active) = driver(&a);
    ctx.send_from_thread_with(
        &RefusingThreads::always(),
        "pair-pending-codes",
        ctx.backend.get(),
        |_| panic!("the job of a refused thread never runs"),
        |backend, _| Msg::Pending {
            backend,
            pending: None,
        },
    );
    assert!(matches!(
        ctx.rx.try_recv(),
        Ok(Msg::Pending { pending: None, .. })
    ));
}

/// The pairing dialog keeps no clipboard flag of its own. The copy flag is the live
/// code's, as in the two other code dialogs: the clear when the code is used (the machine's
/// `ClearClipboard`) and the end of the program take it from `LiveCode`. Fails when the dialog
/// clears a clipboard holder beside the code: the live code then still says it was copied.
#[test]
fn the_clipboard_flag_of_the_pairing_dialog_is_the_live_codes() {
    let a = fake();
    let (ctx, _active) = driver(&a);
    ctx.state.borrow_mut().live = Some(live_on(&a, 6));
    assert!(
        !ctx.state
            .borrow()
            .live
            .as_ref()
            .is_some_and(LiveCode::copied)
    );
    // `set_copied` reaches the dialog through the thread's active driver.
    ACTIVE.with(|slot| *slot.borrow_mut() = Some(Rc::downgrade(&ctx)));
    set_copied(true);
    assert!(
        ctx.state
            .borrow()
            .live
            .as_ref()
            .is_some_and(LiveCode::copied),
        "the copy was not recorded on the live code"
    );
    ctx.perform(None, &Action::ClearClipboard, &mut Run::default());
    assert!(
        !ctx.state
            .borrow()
            .live
            .as_ref()
            .is_some_and(LiveCode::copied),
        "the clear after a claim left the live code marked as copied"
    );
    set_copied(true);
    ctx.shutdown();
    assert!(
        ctx.state.borrow().live.is_none(),
        "the live code outlived the quit"
    );
    ACTIVE.with(|slot| *slot.borrow_mut() = None);
}
