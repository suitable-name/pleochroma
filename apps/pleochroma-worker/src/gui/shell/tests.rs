//! Tests for the shell's decisions: the pill, the counters, the banner words, the tray and the
//! "Run a coordinator here" step. The window itself is checked in `tests/gui_screens/shell_checks.rs`.

use super::*;
use pleochroma_net::admin::status::ShaderCacheState;

#[test]
fn badge_hides_zero() {
    assert_eq!(badge(0), "");
    assert_eq!(badge(3), "3");
}

#[test]
fn the_tray_status_line_counts_devices() {
    assert_eq!(tray_status_line("Stopped", 0), "Stopped");
    assert_eq!(tray_status_line("Running", 0), "Running");
    assert_eq!(tray_status_line("Running", 1), "Running · 1 device online");
    assert_eq!(tray_status_line("Running", 4), "Running · 4 devices online");
}

#[test]
fn the_pill_says_remote_only_for_a_remote_coordinator() {
    assert_eq!(pill(&CoordinatorState::Running, false).0, "Running");
    assert_eq!(pill(&CoordinatorState::Running, true).0, "Running · remote");
    assert_eq!(pill(&CoordinatorState::Starting, true).0, "Connecting…");
    assert_eq!(pill(&CoordinatorState::Starting, false).0, "Starting…");
    assert!(pill(&CoordinatorState::Starting, true).3);
    assert!(!pill(&CoordinatorState::Stopped, true).2);
}

#[test]
fn the_remote_banner_names_the_access_level() {
    assert_eq!(role_word(AccessRole::Admin), "Admin");
    assert_eq!(role_word(AccessRole::Monitor), "Monitor");
}

#[test]
fn a_busy_port_is_recognized_in_every_wording() {
    assert!(port_in_use("Address already in use (os error 98)"));
    assert!(port_in_use(
        "Only one usage of each socket address (protocol/network address/port) is normally permitted. (os error 10048)"
    ));
    assert!(!port_in_use("the certificate folder is missing"));
}

/// The words "in use" in another failure are not a busy port.
#[test]
fn a_failure_that_only_says_in_use_is_not_a_busy_port() {
    assert!(!port_in_use(
        "the library file is in use by another program"
    ));
    assert!(!port_in_use("the settings are in use"));
}

/// A failed remote shows the backend's reason alone, which already names the
/// coordinator; no prefix repeats it.
#[test]
fn the_remote_banner_says_a_failure_once() {
    for reason in [
        "Can't reach Garage server",
        "Garage server runs a different Pleochroma build (0.12.1). Use the same version on both.",
        "This coordinator is no longer saved on this computer.",
    ] {
        let (text, tone) = remote_banner_line(
            "Garage server",
            AccessRole::Admin,
            &CoordinatorState::Error(reason.to_owned()),
        );
        assert_eq!(text, reason);
        assert_eq!(tone, 2);
    }
    let (running, _) = remote_banner_line(
        "Garage server",
        AccessRole::Monitor,
        &CoordinatorState::Running,
    );
    assert_eq!(running, "Managing Garage server remotely · Monitor");
}

/// Two remotes with the same name and access level are told apart by the switch.
#[test]
fn two_remotes_with_one_name_and_role_have_different_keys() {
    assert_ne!(
        remote_key(1, "Garage", AccessRole::Admin),
        remote_key(2, "Garage", AccessRole::Admin)
    );
    assert_eq!(
        remote_key(1, "Garage", AccessRole::Admin),
        remote_key(1, "Garage", AccessRole::Admin)
    );
}

/// While a remote coordinator is shown, every tick still reads this computer's own
/// coordinator (which moves a finished start on and feeds the sleep blocker); while the own
/// one is shown, the snapshot the feed took is that read.
#[test]
fn this_computers_coordinator_is_driven_on_every_tick_whichever_is_shown() {
    use crate::{control::backend::CoordinatorBackend, test_support::gui::FakeBackend};
    let _hook = crate::blocks::lock::lock(&crate::admin::restart::TEST_LOCK);
    let shown: Arc<dyn CoordinatorBackend> = Arc::new(FakeBackend::new(CoordinatorState::Running));
    let env = ShellEnv {
        local: LocalBackend::new(),
        backend: ActiveBackend::new(shown),
    };
    let shown_status = env.backend.get().status();

    let own =
        drive_local(&env, &shown_status, true).expect("a remote is shown: the own status is read");
    assert_eq!(own.state, CoordinatorState::Stopped);
    assert!(drive_local(&env, &shown_status, false).is_none());
}

/// While a remote coordinator is shown, the shell's tick is what moves this computer's
/// own coordinator from `Starting` to `Running` (nothing else polls it). Starts a real local
/// coordinator, shows a fake remote and calls `drive_local` the way the tick does. Fails when
/// `drive_local` stops reading the own status while a remote is shown: the own state never
/// leaves `Starting`.
#[test]
fn a_started_own_coordinator_runs_while_a_remote_is_shown() {
    use crate::test_support::{
        TempDir,
        gui::FakeBackend,
        server::{empty_library, insecure_args},
        wait_for,
    };
    let _hook = crate::blocks::lock::lock(&crate::admin::restart::TEST_LOCK);
    let dir = TempDir::new("shell-drive-local");
    let shown: Arc<dyn CoordinatorBackend> = Arc::new(FakeBackend::new(CoordinatorState::Running));
    let env = ShellEnv {
        local: LocalBackend::new(),
        backend: ActiveBackend::new(shown),
    };
    env.local
        .start(insecure_args(empty_library(&dir, "library.sqlite")));
    let shown_status = env.backend.get().status();

    let running = wait_for(Duration::from_secs(20), || {
        drive_local(&env, &shown_status, true).is_some_and(|own| own.state.is_running())
    });
    env.local.shutdown_blocking();
    assert!(running, "the own coordinator never moved on from Starting");
}

/// A sleep blocker that counts the moment it is let go.
struct CountedBlocker(Arc<std::sync::atomic::AtomicUsize>);

impl Drop for CountedBlocker {
    fn drop(&mut self) {
        self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }
}

/// The shell's tick takes the sleep blocker for a busy coordinator of this computer
/// and lets it go when it is idle; nothing has to ask a getter for it. Fails when
/// `drive_local` stops feeding the status to the sleep blocker.
#[test]
fn the_shells_tick_takes_and_releases_the_sleep_blocker() {
    use crate::{
        control::backend::PeerRole,
        test_support::{gui::FakeBackend, wait_for},
    };
    use pleochroma_net::admin::status::DeviceStatus;
    use std::sync::atomic::{AtomicUsize, Ordering};

    let _hook = crate::blocks::lock::lock(&crate::admin::restart::TEST_LOCK);
    let _store = crate::settings::absent_for_test();
    let (taken, released) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let (counted, dropped) = (Arc::clone(&taken), Arc::clone(&released));
    let local = LocalBackend::with_acquirer(Arc::new(move || {
        counted.fetch_add(1, Ordering::SeqCst);
        Some(Box::new(CountedBlocker(Arc::clone(&dropped))) as Box<dyn Send>)
    }));
    let env = ShellEnv {
        local,
        backend: ActiveBackend::new(Arc::new(FakeBackend::new(CoordinatorState::Running))),
    };
    let idle = CoordinatorStatus::minimal("x", "0", 45, CoordinatorState::Running);
    let mut busy = idle.clone();
    let mut device = DeviceStatus::new("d", "ab".repeat(32), PeerRole::Viewer);
    device.online = true;
    busy.devices.push(device);

    assert!(drive_local(&env, &busy, false).is_none());
    assert!(
        wait_for(Duration::from_secs(20), || taken.load(Ordering::SeqCst)
            == 1),
        "a busy coordinator took no sleep blocker"
    );
    // The blocker is stored a moment after it is taken, so the idle tick repeats.
    assert!(
        wait_for(Duration::from_secs(20), || {
            let _ = drive_local(&env, &idle, false);
            released.load(Ordering::SeqCst) == 1
        }),
        "an idle coordinator kept the sleep blocker"
    );
}

/// `refresh` only hands the snapshot to its parts; from its signature to its closing
/// brace it stays under the length limit of a function.
#[test]
fn the_shell_refresh_stays_under_the_function_length_limit() {
    let source = include_str!("../shell.rs");
    let from = source.find("pub fn refresh(").expect("refresh is there");
    let body = &source[from..];
    let end = body.find("\n}").expect("refresh closes");
    let lines = body[..end].lines().count() + 1;
    assert!(
        lines <= 100,
        "refresh is {lines} lines from signature to brace"
    );
}

/// The settings the window follows are read when the coordinator announces a change,
/// not by polling; other events do not trigger a read.
#[test]
fn settings_are_read_when_a_change_is_announced() {
    let (tx, rx) = crate::control::events::event_channel();
    assert!(!settings_announced(&rx), "nothing was announced");
    assert!(tx.send(CoordinatorEvent::StateChanged(CoordinatorState::Running)));
    assert!(
        !settings_announced(&rx),
        "a state change is not a settings change"
    );
    assert!(tx.send(CoordinatorEvent::Warning {
        text: "x".to_owned(),
    }));
    assert!(tx.send(CoordinatorEvent::SettingsChanged {
        summary: "high contrast".to_owned(),
    }));
    assert!(settings_announced(&rx));
    assert!(!settings_announced(&rx), "the announcement was taken");
}

/// A remote that went down no longer shows a build at its last step.
#[test]
fn the_shader_card_follows_the_coordinator_only_while_it_runs() {
    let mut status = CoordinatorStatus::minimal("Garage", "0.12.0", 49, CoordinatorState::Running);
    status.shader_cache = ShaderCacheStatus {
        state: ShaderCacheState::Running,
        done: 12,
        total: 40,
        fresh: true,
    };
    assert_eq!(card_status(&status), status.shader_cache);
    status.state = CoordinatorState::Error("Can't reach Garage".to_owned());
    assert_eq!(card_status(&status).state, ShaderCacheState::Idle);
    status.state = CoordinatorState::Starting;
    assert_eq!(card_status(&status).state, ShaderCacheState::Idle);
}

fn banner(text: &str, tone: i32) -> Banner {
    Banner {
        text: SharedString::from(text),
        tone,
    }
}

/// The shell's own banner goes up, and comes down only while it is what is showing.
/// Fails if `take_own_banner` stops comparing the text (a page's banner would be wiped).
#[test]
fn the_shell_takes_down_only_its_own_banner() {
    let mut tracker = ShellTracker::default();
    let mut shown = banner("", 0);
    assert!(put_own_banner(&mut shown, &mut tracker, "Starting", 0));
    assert_eq!(shown, banner("Starting", 0));
    assert!(take_own_banner(&shown.text, &mut tracker));
    assert!(tracker.own_banner.is_none(), "forgotten once taken down");

    // A page replaced the banner: the shell leaves it, and forgets its own.
    put_own_banner(&mut shown, &mut tracker, "Starting", 0);
    shown = banner("A page's own words", 1);
    assert!(!take_own_banner(&shown.text, &mut tracker));
    assert!(tracker.own_banner.is_none());
}

/// A clear without a set does nothing. Fails if `take_own_banner` empties the banner
/// whenever it is called.
#[test]
fn clearing_a_banner_that_was_never_set_does_nothing() {
    let mut tracker = ShellTracker::default();
    assert!(!take_own_banner(
        &SharedString::from("A page's own words"),
        &mut tracker
    ));
    assert!(!take_own_banner(&SharedString::new(), &mut tracker));
}

/// A start banner (tone below 2) leaves a settings notice standing, a problem replaces
/// it. Fails if the tone test is dropped or reversed.
#[test]
fn a_start_banner_leaves_the_settings_notice_and_a_problem_replaces_it() {
    let mut tracker = ShellTracker {
        notice: Some(SharedString::from("The settings file was set aside.")),
        ..ShellTracker::default()
    };
    let mut shown = banner("The settings file was set aside.", 1);

    assert!(!put_own_banner(&mut shown, &mut tracker, "Starting", 0));
    assert_eq!(shown, banner("The settings file was set aside.", 1));
    assert!(
        tracker.own_banner.is_none(),
        "nothing of the shell's own was put up"
    );

    assert!(put_own_banner(
        &mut shown,
        &mut tracker,
        "Could not start",
        2
    ));
    assert_eq!(shown, banner("Could not start", 2));
    assert_eq!(
        tracker.own_banner,
        Some(SharedString::from("Could not start"))
    );
}

/// A second set replaces the first, and one clear then takes the latest down. Fails if
/// the tracker keeps the first text instead of the latest.
#[test]
fn the_latest_own_banner_is_the_one_taken_down() {
    let mut tracker = ShellTracker::default();
    let mut shown = banner("", 0);
    put_own_banner(&mut shown, &mut tracker, "Starting", 0);
    put_own_banner(&mut shown, &mut tracker, "Could not start", 2);
    assert!(take_own_banner(&shown.text, &mut tracker));
    assert!(
        !take_own_banner(&shown.text, &mut tracker),
        "taken down once"
    );
}

/// A computer that runs no coordinator says what it does in words; the
/// pill shows the coordinator's state only when one runs here.
#[test]
fn a_computer_without_a_coordinator_says_what_it_does() {
    assert_eq!(mode_pill(RunMode::Here), None);
    assert_eq!(mode_pill(RunMode::Monitor), Some(("Monitoring only", 3)));
    assert_eq!(
        mode_pill(RunMode::Worker),
        Some(("Helping another coordinator", 3))
    );
}

/// "Run a coordinator here" asks first only while a join is active.
#[test]
fn run_here_asks_first_only_while_a_join_is_active() {
    assert_eq!(
        run_here_step(RunMode::Here, false),
        RunHereStep::AlreadyHere
    );
    assert_eq!(
        run_here_step(RunMode::Monitor, false),
        RunHereStep::SwitchNow
    );
    assert_eq!(
        run_here_step(RunMode::Worker, false),
        RunHereStep::SwitchNow,
        "a saved connection that is not joined needs no question"
    );
    assert_eq!(run_here_step(RunMode::Worker, true), RunHereStep::AskFirst);
}

/// The tray's Connect a phone is decided from this computer's coordinator
/// alone, whichever coordinator the window shows.
#[test]
fn the_tray_connects_a_phone_from_this_computers_state() {
    let local = Capabilities::local();
    assert!(tray_can_pair(&CoordinatorState::Running, &local));
    assert!(!tray_can_pair(&CoordinatorState::Stopped, &local));
    assert!(!tray_can_pair(&CoordinatorState::Starting, &local));
    // A monitor of a remote coordinator is not what the tray asks.
    assert!(!tray_can_pair(
        &CoordinatorState::Running,
        &Capabilities::monitor()
    ));
}
