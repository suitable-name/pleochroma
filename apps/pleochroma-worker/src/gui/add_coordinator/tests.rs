//! Coordinator links, pairing replies and dialog state.

use super::*;
use crate::{
    control::backend::{
        AccessRole, Capabilities, CoordinatorBackend, CoordinatorState, CoordinatorStatus,
    },
    gui::{
        app::{ActiveBackend, ShellState},
        local::LocalBackend,
        shell::{self, ShellEnv, ShellTracker},
        switcher::{self, Apply, Sources},
    },
    settings::remotes::{RemoteEntry, RemoteId},
    test_support::gui::FakeBackend,
};
use slint::platform::{
    Platform, WindowAdapter,
    software_renderer::{MinimalSoftwareWindow, RepaintBufferType},
};

const ADMIN_LINK: &str = "pleochroma://pair?v=1&r=admin&n=Garage+server&a=192.168.178.40:7878&e=7879&t=GW1-AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";

#[test]
fn an_empty_link_asks_for_one() {
    let outcome = check_link("  ");
    assert!(!outcome.ok);
    assert_eq!(outcome.level, 1);
}

#[test]
fn something_that_is_no_link_says_so() {
    let outcome = check_link("hello");
    assert!(!outcome.ok);
    assert_eq!(outcome.level, 2);
    assert!(outcome.text.contains("not a Pleochroma pairing link"));
}

#[test]
fn a_phone_link_is_turned_away() {
    let phone = ADMIN_LINK.replace("r=admin", "r=viewer");
    let link = PairingLink::parse(&phone).expect("a viewer link parses");
    assert_eq!(link.role, PeerRole::Viewer);
    let outcome = check_link(&phone);
    assert!(!outcome.ok);
    assert!(outcome.card.is_none());
    assert!(outcome.text.contains("phone or a render computer"));
}

#[test]
fn the_admin_link_is_accepted_with_a_card() {
    let link =
        PairingLink::parse(ADMIN_LINK).expect("the pairing link for full administration parses");
    assert_eq!(link.role, PeerRole::Admin);
    let outcome = check_link(ADMIN_LINK);
    assert!(outcome.ok);
    assert_eq!(outcome.level, 0);
    assert!(outcome.card.is_some());
}

#[test]
fn a_link_that_parses_is_shown_with_its_code_masked() {
    let shown = shown_link(ADMIN_LINK);
    assert!(!shown.contains("GW1-"), "the code is on screen: {shown}");
    assert!(shown.contains("192.168.178.40:7878"), "the address stays");
    assert_eq!(shown, mask_link(ADMIN_LINK));
}

#[test]
fn text_that_is_no_link_is_shown_as_typed() {
    assert_eq!(shown_link("pleochroma://pa"), "pleochroma://pa");
}

#[test]
fn the_masked_field_is_not_taken_for_typing() {
    let masked = shown_link(ADMIN_LINK);
    assert!(field_shows_kept_link(&masked, ADMIN_LINK));
    assert!(field_shows_kept_link(ADMIN_LINK, ADMIN_LINK));
    assert!(!field_shows_kept_link(&format!("{masked}x"), ADMIN_LINK));
    assert!(!field_shows_kept_link("", ADMIN_LINK));
}

#[test]
fn a_lowercase_code_prefix_is_accepted_without_a_copy() {
    let outcome = check_manual("192.168.1.2:7878", "gw1-abc");
    assert!(outcome.ok);
    assert_eq!(outcome.level, 0);
    assert_eq!(check_manual("192.168.1.2:7878", "GW").level, 1);
    assert_eq!(check_manual("192.168.1.2:7878", "ÄÄÄÄ").level, 1);
    // A case-changed copy of the code or link would stay in freed memory, unwiped.
    let source = include_str!("../add_coordinator.rs");
    for copying in [
        "to_ascii_uppercase",
        "to_ascii_lowercase",
        "to_uppercase",
        "to_lowercase",
    ] {
        assert!(
            !source.contains(copying),
            "add_coordinator.rs calls {copying}"
        );
    }
}

/// `connect` pairs with the link the dialog keeps, never with the text of the field, which
/// holds the masked form. Fails when `connect` reads `AddState.link`.
#[test]
fn connect_pairs_with_the_kept_link_not_the_field() {
    let source = include_str!("../add_coordinator.rs");
    let connect = source
        .split_once("fn connect(&self)")
        .and_then(|(_, rest)| rest.split_once("fn tick(&self)"))
        .map(|(body, _)| body)
        .expect("connect and tick are in add_coordinator.rs");
    assert!(connect.contains("let link = self.link.get();"));
    assert!(connect.contains("remotes::add_from_link(&link)"));
    assert!(!connect.contains("get_link()"), "connect reads the field");
}

#[test]
fn a_pairing_thread_that_panics_still_answers() {
    let (tx, rx) = mpsc::channel();
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _reply = Reply::new(tx);
        panic!("the pairing thread broke");
    }));
    assert!(outcome.is_err());
    let Ok(Msg::Paired(answer)) = rx.try_recv() else {
        panic!("no answer was sent");
    };
    assert!(
        answer
            .expect_err("a failure")
            .contains("stopped unexpectedly")
    );
}

#[test]
fn a_pairing_thread_that_finishes_sends_its_own_answer() {
    let (tx, rx) = mpsc::channel();
    let mut reply = Reply::new(tx);
    reply.set(Ok("garage".to_owned()));
    drop(reply);
    let Ok(Msg::Paired(answer)) = rx.try_recv() else {
        panic!("no answer was sent");
    };
    assert_eq!(answer, Ok("garage".to_owned()));
    assert!(rx.try_recv().is_err(), "exactly one answer");
}

#[test]
fn an_error_that_quotes_only_the_token_of_the_link_is_scrubbed() {
    let link = Zeroizing::new(ADMIN_LINK.to_owned());
    let secrets = secrets_of(&link, &Zeroizing::new(String::new()));
    let token = PairingLink::parse(ADMIN_LINK).expect("parses").token;
    let shown = scrub_text(&format!("refused {}", token.as_str()), &secrets);
    assert!(!shown.contains("GW1-"), "the token is on screen: {shown}");
    let whole = scrub_text(&format!("refused {ADMIN_LINK}"), &secrets);
    assert!(!whole.contains("GW1-"), "the link is on screen: {whole}");
}

/// A timer that counts its starts and stops.
#[derive(Default)]
struct CountingTimer {
    begun: std::cell::Cell<u32>,
    ended: std::cell::Cell<u32>,
}

impl AnswerTimer for Rc<CountingTimer> {
    fn begin(&self, _tick: Box<dyn FnMut()>) {
        self.begun.set(self.begun.get() + 1);
    }

    fn end(&self) {
        self.ended.set(self.ended.get() + 1);
    }
}

/// An idle dialog has no timer. Through the functions the dialog's connect and tick
/// run: nothing starts the timer until an attempt runs, a tick that still finds the attempt
/// running keeps it, and the first tick after the answer stops it. Fails if the timer is
/// started or kept without an attempt running.
#[test]
fn the_answer_timer_runs_only_while_an_attempt_runs() {
    let timer = Rc::new(CountingTimer::default());
    let ctx = Rc::new(Ctx {
        timer: Box::new(Rc::clone(&timer)),
        ..Ctx::new(slint::Weak::default(), None)
    });
    assert_eq!(
        (timer.begun.get(), timer.ended.get()),
        (0, 0),
        "opened idle"
    );

    // Connect was pressed but no attempt began (it was refused): no timer.
    arm(&ctx);
    assert_eq!(timer.begun.get(), 0);

    // An attempt began: the timer starts once.
    ctx.running.set(true);
    arm(&ctx);
    assert_eq!(timer.begun.get(), 1);

    // A tick while the attempt runs (no answer yet) leaves the timer going.
    ctx.tick();
    assert_eq!(timer.ended.get(), 0);

    // The first tick after the answer stops it.
    ctx.tx
        .send(Msg::Paired(Err("refused".to_owned())))
        .expect("the dialog listens");
    ctx.tick();
    assert!(!ctx.is_busy());
    assert_eq!(timer.ended.get(), 1);
}

/// `connect` marks the attempt as running when its thread starts, and the answer timer
/// then begins; a refused thread leaves it idle with the error handed back and no timer. The
/// spawn result is the seam (`begin_attempt` is what `connect` runs on it). Fails when `connect`
/// leaves `running` unset after a successful spawn (the timer never starts and the answer is
/// never taken in) or sets it after a refused one.
#[test]
fn a_started_attempt_runs_and_starts_the_answer_timer_and_a_refused_one_does_not() {
    let timer = Rc::new(CountingTimer::default());
    let ctx = Rc::new(Ctx {
        timer: Box::new(Rc::clone(&timer)),
        ..Ctx::new(slint::Weak::default(), None)
    });

    let refused: Result<(), &str> = Err("no thread");
    assert_eq!(begin_attempt(&ctx.running, refused), Err("no thread"));
    assert!(!ctx.is_busy());
    arm(&ctx);
    assert_eq!(timer.begun.get(), 0, "a refused thread starts no timer");

    let started: Result<u8, &str> = Ok(1);
    assert_eq!(begin_attempt(&ctx.running, started), Ok(()));
    assert!(ctx.is_busy());
    arm(&ctx);
    assert_eq!(timer.begun.get(), 1, "a started attempt starts the timer");
}

/// The Show button shows the whole link, Hide masks it again, and the dialog's own
/// files carry the button and its callback.
#[test]
fn the_link_field_can_be_shown_and_hidden() {
    assert_eq!(displayed_link(ADMIN_LINK, true), ADMIN_LINK);
    let hidden = displayed_link(ADMIN_LINK, false);
    assert!(!hidden.contains("GW1-"), "{hidden}");
    assert!(field_shows_kept_link(ADMIN_LINK, ADMIN_LINK));
    assert!(field_shows_kept_link(&hidden, ADMIN_LINK));
    let slint = include_str!("../../../ui/add_coordinator.slint");
    assert!(
        slint.contains("AddState.reveal-toggled();"),
        "no Show button"
    );
    assert!(
        slint.contains("AddState.link-revealed"),
        "no Show / Hide label"
    );
    let source = include_str!("../add_coordinator.rs");
    let wired = format!("state.{}", "on_reveal_toggled");
    assert!(source.contains(&wired), "the button is not wired");
}

/// The pasted link belongs to its dialog. Two dialogs never see each other's link,
/// forgetting empties only the one asked, and the code holds no thread-local store. Fails if
/// the link goes back to a thread-local (both dialogs would then share one link).
#[test]
fn each_dialog_keeps_its_own_pairing_link() {
    let first = Ctx::new(slint::Weak::default(), None);
    let second = Ctx::new(slint::Weak::default(), None);
    first.link.set(&Zeroizing::new(ADMIN_LINK.to_owned()));
    assert_eq!(first.link.get().as_str(), ADMIN_LINK);
    assert!(
        second.link.get().is_empty(),
        "the second dialog sees the link of the first"
    );
    second.link.set(&Zeroizing::new("other".to_owned()));
    first.link.forget();
    assert!(first.link.get().is_empty());
    assert_eq!(second.link.get().as_str(), "other");

    let source = include_str!("../add_coordinator.rs");
    let code = source.split("#[cfg(test)]").next().unwrap_or_default();
    let store = format!("{}!", "thread_local");
    assert!(!code.contains(&store), "the link is kept in a thread-local");
}

#[test]
fn an_empty_error_gets_a_plain_sentence() {
    assert!(scrub_text("  ", &[]).contains("could not be paired"));
}

#[test]
fn addresses_need_an_ipv4_host_and_a_real_port() {
    assert!(valid_address("192.168.178.40:7878"));
    assert!(valid_address("192.168.178.40"));
    assert!(!valid_address("192.168.178.40:0"));
    assert!(!valid_address("192.168.178.40:99999"));
    assert!(!valid_address("garage.local:7878"));
    assert!(!valid_address(""));
}

#[test]
fn the_dialog_and_the_pairing_code_agree_on_the_unspecified_address() {
    for text in ["0.0.0.0", "0.0.0.0:7878", "192.168.1.2:0", "::1"] {
        assert_eq!(
            valid_address(text),
            remotes::parse_viewer_address(text).is_ok(),
            "{text}"
        );
        assert!(!valid_address(text), "{text}");
        assert_eq!(check_manual(text, "GW1-X").level, 2, "{text}");
    }
}

#[test]
fn the_card_names_the_coordinator_as_it_will_be_saved() {
    let named = check_link(ADMIN_LINK).card.expect("a card");
    assert_eq!(named.name, "Garage server");
    assert_eq!(named.place, "192.168.178.40:7878");
    assert_eq!(
        named.access,
        access_label(crate::control::backend::AccessRole::Admin)
    );
}

/// The default name of a coordinator has one home, the saved entries' naming rule.
#[test]
fn the_default_coordinator_name_has_one_home() {
    let dialog = include_str!("../add_coordinator.rs")
        .split("#[cfg(test)]")
        .next()
        .unwrap_or_default();
    assert!(
        !dialog.contains("\"Coordinator\""),
        "the dialog names the default itself"
    );
    assert!(dialog.contains("remotes::display_name(&link.name)"));
    assert_eq!(remotes::display_name("  "), "Coordinator");
}

#[test]
fn the_expires_line_does_not_claim_the_time_left() {
    let text = expires_text();
    assert!(text.contains("after it was made"), "{text}");
    assert!(text.contains("one use"), "{text}");
}

#[test]
fn the_answer_is_scrubbed_of_the_link_the_attempt_used() {
    // `Ctx::scrub` hands its secrets to `scrub_text`; the two secrets of an attempt (link
    // and typed code) are both taken out.
    let secrets = secrets_of(
        &Zeroizing::new(ADMIN_LINK.to_owned()),
        &Zeroizing::new("GW1-SECRETCODE".to_owned()),
    );
    let shown = scrub_text(
        &format!("refused {ADMIN_LINK} and GW1-SECRETCODE"),
        &secrets,
    );
    assert!(!shown.contains("GW1-"), "{shown}");
    assert!(scrub_text("   ", &secrets).contains("could not be paired"));
}

#[test]
fn the_manual_tab_walks_the_user_through_the_fields() {
    assert_eq!(check_manual("", "").level, 1);
    assert!(!check_manual("", "GW1-X").ok);
    assert_eq!(check_manual("192.168.1.2:7878", "").level, 1);
    assert_eq!(check_manual("nonsense", "GW1-X").level, 2);
    let fine = check_manual("192.168.1.2:7878", "GW1-ABC");
    assert!(fine.ok);
    assert_eq!(fine.level, 0);
    let odd = check_manual("192.168.1.2:7878", "ABC");
    assert!(odd.ok);
    assert_eq!(odd.level, 1);
}

/// A platform without a screen or an event loop, so the dialog can act on a real window.
struct Headless;

impl Platform for Headless {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer))
    }
}

fn garage(role: AccessRole, address: &str) -> RemoteEntry {
    RemoteEntry {
        id: RemoteId("garage".to_owned()),
        name: "Garage".to_owned(),
        addresses: vec![address.to_owned()],
        role,
        ca_fingerprint: "ab".repeat(32),
        last_seen: None,
    }
}

/// A window with a wired switcher over the one saved coordinator "garage", whose entry the test
/// changes, and with every answer for the window held until the test applies it.
struct Paired {
    window: AppWindow,
    switcher: Switcher,
    env: ShellEnv,
    saved: Arc<Mutex<RemoteEntry>>,
    opened: Arc<Mutex<usize>>,
    held: Receiver<Apply>,
}

impl Paired {
    fn new() -> Self {
        slint::platform::set_platform(Box::new(Headless)).expect("a headless platform");
        let window = AppWindow::new().expect("a headless window");
        let local = LocalBackend::new();
        let active = ActiveBackend::new(local.clone());
        let saved = Arc::new(Mutex::new(garage(AccessRole::Monitor, "192.0.2.1:7878")));
        let opened = Arc::new(Mutex::new(0));
        let (list, entry, count) = (Arc::clone(&saved), Arc::clone(&saved), Arc::clone(&opened));
        let (tx, held) = mpsc::channel::<Apply>();
        let tx = Mutex::new(tx);
        let sources = Sources {
            saved: Box::new(move || vec![lock(&list).clone()]),
            open: Box::new(move |_| {
                *lock(&count) += 1;
                let caps = if lock(&entry).role == AccessRole::Admin {
                    Capabilities::admin()
                } else {
                    Capabilities::monitor()
                };
                let backend = FakeBackend::with_capabilities(CoordinatorState::Running, caps);
                backend.set_status(CoordinatorStatus::minimal(
                    "Garage",
                    "0",
                    45,
                    CoordinatorState::Running,
                ));
                Arc::new(backend)
            }),
            deliver: Box::new(move |_, apply| {
                let _ = lock(&tx).send(apply);
            }),
        };
        let switcher = switcher::wire_with(&window, &active, &local, sources);
        let env = ShellEnv {
            local,
            backend: active,
        };
        Self {
            window,
            switcher,
            env,
            saved,
            opened,
            held,
        }
    }

    /// Applies the next answer a helper thread has for the window; false when none arrives.
    fn apply_next(&self) -> bool {
        self.held
            .recv_timeout(Duration::from_secs(10))
            .map(|apply| apply(Some(&self.window)))
            .is_ok()
    }

    /// Refreshes the shell with the shown coordinator's snapshot; returns the banner.
    fn banner(&self, tracker: &mut ShellTracker) -> String {
        let status = self.env.backend.get().status();
        shell::refresh(&self.window, &self.env, &status, tracker);
        self.window
            .global::<ShellState>()
            .get_banner_text()
            .to_string()
    }
}

/// The successful reply of the pairing thread, taken in by the
/// dialog's tick, opens the shown coordinator anew, so its new access level and address apply;
/// a failed reply and a plain pick of the shown row keep the running backend. Fails when the
/// reply only selects the coordinator: the Monitor backend, its address and banner stay.
#[test]
fn a_successful_add_reply_upgrades_the_shown_coordinator() {
    let _hook = lock(&crate::admin::restart::TEST_LOCK);
    let paired = Paired::new();
    let shell = paired.window.global::<ShellState>();
    let state = paired.window.global::<AddState>();
    let mut tracker = ShellTracker::default();
    // The first saved list, then the pick: the backend and the list that follows it.
    assert!(paired.apply_next());
    paired.switcher.select_remote("garage");
    assert!(paired.apply_next() && paired.apply_next());
    let first: Arc<dyn CoordinatorBackend> = paired.env.backend.get();
    assert_eq!(first.capabilities().role, AccessRole::Monitor);
    assert_eq!(
        paired.banner(&mut tracker),
        "Managing Garage remotely · Monitor"
    );

    let ctx = Rc::new(Ctx::new(
        paired.window.as_weak(),
        Some(paired.switcher.clone()),
    ));
    state.on_forget_link({
        let ctx = Rc::clone(&ctx);
        move || ctx.link.forget()
    });

    // A plain pick of the shown row starts no thread, so there is nothing to wait for.
    paired.switcher.select_remote("garage");
    assert!(paired.held.try_recv().is_err());

    state.set_open(true);
    *ctx.secrets.borrow_mut() = vec![Zeroizing::new("GW1-SECRET".to_owned())];
    ctx.tx
        .send(Msg::Paired(Err("refused GW1-SECRET".to_owned())))
        .expect("the dialog listens");
    ctx.tick();
    assert!(state.get_open(), "a failed pairing closed the dialog");
    assert_eq!(state.get_error(), "refused …");
    assert!(paired.held.try_recv().is_err());
    assert!(Arc::ptr_eq(&first, &paired.env.backend.get()));
    assert_eq!(*lock(&paired.opened), 1);

    *lock(&paired.saved) = garage(AccessRole::Admin, "192.0.2.2:7878");
    ctx.link.set(&Zeroizing::new(ADMIN_LINK.to_owned()));
    state.set_link(shown_link(ADMIN_LINK).into());
    state.set_address("192.0.2.2:7878".into());
    state.set_code("GW1-SECRET".into());
    ctx.tx
        .send(Msg::Paired(Ok("garage".to_owned())))
        .expect("the dialog listens");
    ctx.tick();
    assert!(!state.get_open(), "the dialog stayed open");
    assert_eq!(state.get_link(), "");
    assert_eq!(state.get_address(), "");
    assert_eq!(state.get_code(), "");
    assert!(ctx.link.get().is_empty(), "the pasted link was kept");

    let answered = paired.apply_next();
    let second = paired.env.backend.get();
    assert!(
        !Arc::ptr_eq(&first, &second),
        "the running backend was kept"
    );
    assert_eq!(second.capabilities().role, AccessRole::Admin);
    assert_eq!(shell.get_coordinator_place(), "Remote · 192.0.2.2");
    assert_eq!(
        paired.banner(&mut tracker),
        "Managing Garage remotely · Admin"
    );
    assert!(answered);
    assert_eq!(*lock(&paired.opened), 2);
}
