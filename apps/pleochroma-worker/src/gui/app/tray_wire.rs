//! The tray icon's wiring and what closing the window does. The window itself, the shell and
//! the page wiring are in [`super`].
//!
//! The tray speaks for this computer: its Connect a phone shows this computer's coordinator
//! first and opens the pairing dialog only when that coordinator runs ([`pair_from_tray`]). What
//! closing does is decided at every close from the settings and from the tray host as it is at
//! that moment ([`close_choice`]).
//!
//! The tray and the status-line polling that keeps it current
//! ([`crate::gui::shell::start_tray_poll`]) belong to the program, not to a window: a close to
//! the tray keeps them, and the quit path drops them with the rest of the program's services
//! (`gui::app::run_with_instance`).

use super::{AppWindow, PairState, TRAY_NOTE_MARKER, quit, restore_window, window_settings};
use crate::{
    blocks::thread_start::spawn_named,
    control::backend::CoordinatorBackend,
    gui::{
        local::{CoordinatorFolder, LocalBackend},
        shell::{self, ShellTracker},
        switcher::Switcher,
        tray_note,
        util::timer,
    },
    platform::tray::{Tray, TrayReach},
};
use slint::{CloseRequestResponse, ComponentHandle};
use std::{
    cell::Cell,
    path::{Path, PathBuf},
    sync::Arc,
};

/// What the tray's Connect a phone acts on: the window and the coordinator it shows.
trait PairClick {
    /// Brings the window back from the tray or from minimized.
    fn restore(&self);
    /// Shows this computer's coordinator (a remote one may be shown).
    fn show_this_computer(&self);
    /// Opens the pairing dialog on the phone tab.
    fn open_pairing(&self);
}

/// The window and the switcher of the program.
struct TrayPairTarget<'a> {
    window: &'a AppWindow,
    switcher: &'a Switcher,
}

impl PairClick for TrayPairTarget<'_> {
    fn restore(&self) {
        restore_window(self.window);
    }

    fn show_this_computer(&self) {
        self.switcher.select_local();
    }

    fn open_pairing(&self) {
        self.window.global::<PairState>().invoke_open_requested(0);
    }
}

/// The tray's Connect a phone: the window comes back and shows this computer's coordinator
/// first, then the pairing dialog opens when `can_pair` says this computer's coordinator can
/// issue a code. The dialog never opens on the coordinator that happens to be shown.
fn pair_from_tray(target: &impl PairClick, can_pair: impl FnOnce() -> bool) {
    target.restore();
    target.show_this_computer();
    if can_pair() {
        target.open_pairing();
    }
}

/// Puts the tray icon up. The answer says whether the tray can bring the window back; it is
/// asked at every close, because a tray host may start after the window (a login start).
///
/// The tray item is made whether or not a host is on the bus yet: it shows by itself when one
/// starts. The tray speaks for this computer: its Connect a phone shows this computer's
/// coordinator first (`switcher`) and opens the pairing dialog only when that coordinator runs.
pub(super) fn install_tray(
    window: &AppWindow,
    tracker: &mut ShellTracker,
    switcher: &Switcher,
    local: &Arc<LocalBackend>,
) -> TrayReach {
    let open_weak = window.as_weak();
    let pair_weak = window.as_weak();
    let quit_weak = window.as_weak();
    let pair_switcher = switcher.clone();
    let pair_local = Arc::clone(local);
    let made = Tray::new(
        move || {
            if let Some(window) = open_weak.upgrade() {
                restore_window(&window);
            }
        },
        move || {
            if let Some(window) = pair_weak.upgrade() {
                let target = TrayPairTarget {
                    window: &window,
                    switcher: &pair_switcher,
                };
                pair_from_tray(&target, || {
                    shell::tray_can_pair(&pair_local.state(), &pair_local.capabilities())
                });
            }
        },
        move || quit(&quit_weak),
    );
    match made {
        Ok(tray) => {
            tracker.tray = Some(tray);
            let reach = TrayReach::made();
            if !reach.is_up() {
                tracing::info!(
                    "no tray host on this desktop yet: closing the window minimizes it until one starts"
                );
            }
            reach
        }
        Err(e) => {
            tracing::warn!("could not show the tray icon: {e}");
            TrayReach::absent()
        }
    }
}

/// What closing the window does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CloseAction {
    /// Quit the program.
    Quit,
    /// Hide the window; the tray keeps the coordinator reachable.
    Hide,
    /// Minimize the window (there is no tray to come back from).
    Minimize,
}

/// Chooses what closing does from the "close to tray" setting and whether a tray is up.
const fn close_action(close_to_tray: bool, tray_up: bool) -> CloseAction {
    if !close_to_tray {
        CloseAction::Quit
    } else if tray_up {
        CloseAction::Hide
    } else {
        CloseAction::Minimize
    }
}

/// What closing does now: the tray is asked at this moment, so a host that started after the
/// window opened counts, and one that went away does not.
fn close_choice(close_to_tray: bool, tray: &TrayReach) -> CloseAction {
    close_action(close_to_tray, tray.is_up())
}

/// What the close handler takes from outside the window.
pub struct CloseEnv {
    /// Whether closing leaves the coordinator running in the tray (the "close to tray" setting),
    /// asked at every close.
    pub close_to_tray: fn() -> bool,
    /// Whether the first-close note was shown before.
    pub noted: bool,
    /// The file that remembers the note was shown.
    pub marker: PathBuf,
    /// Writes `marker`; it runs on a helper thread, never in the handler.
    pub write_marker: Arc<dyn Fn(&Path) + Send + Sync>,
}

/// Writes the file that remembers the first-close note was shown.
fn write_marker(marker: &Path) {
    if let Some(dir) = marker.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(marker, "shown\n");
}

/// Replaces "closing stops everything" with the tray behavior.
pub(super) fn install_close_handler(
    window: &AppWindow,
    tray: TrayReach,
    folder: &CoordinatorFolder,
) {
    let marker = folder.data_dir().join(TRAY_NOTE_MARKER);
    let env = CloseEnv {
        close_to_tray: || window_settings().close_to_tray,
        noted: marker.exists(),
        marker,
        write_marker: Arc::new(write_marker),
    };
    install_close_handler_with(window, tray, env);
}

/// [`install_close_handler`] with what it takes from outside the window given. Closing never
/// waits for a file: the marker is written on a helper thread while the note shows.
pub fn install_close_handler_with(window: &AppWindow, tray: TrayReach, env: CloseEnv) {
    let weak = window.as_weak();
    let noted = Cell::new(env.noted);
    let CloseEnv {
        close_to_tray,
        marker,
        write_marker,
        ..
    } = env;
    window.window().on_close_requested(move || {
        let Some(window) = weak.upgrade() else {
            return CloseRequestResponse::HideWindow;
        };
        // Decided now, not once at start: the tray host may have started since.
        match close_choice(close_to_tray(), &tray) {
            CloseAction::Quit => {
                let _ = slint::quit_event_loop();
                CloseRequestResponse::HideWindow
            }
            CloseAction::Minimize => {
                window.window().set_minimized(true);
                CloseRequestResponse::KeepWindowShown
            }
            CloseAction::Hide if noted.get() => {
                // A second close while the note is up ends the note at once.
                tray_note::end(&window);
                // A hidden window is not looked at: the status feed rests until it is shown.
                timer::pause();
                CloseRequestResponse::HideWindow
            }
            CloseAction::Hide => {
                noted.set(true);
                let (write, marker) = (Arc::clone(&write_marker), marker.clone());
                if let Err(e) = spawn_named("tray-note-marker", move || write(&marker)) {
                    tracing::warn!("could not start the write of the tray note marker: {e}");
                }
                tray_note::show(&window);
                CloseRequestResponse::KeepWindowShown
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        cell::RefCell,
        sync::atomic::{AtomicBool, Ordering},
    };

    #[test]
    fn closing_quits_hides_or_minimizes() {
        assert_eq!(close_action(false, true), CloseAction::Quit);
        assert_eq!(close_action(false, false), CloseAction::Quit);
        assert_eq!(close_action(true, true), CloseAction::Hide);
        assert_eq!(close_action(true, false), CloseAction::Minimize);
    }

    /// The choice follows the tray host as it is at each close: a host that starts after the
    /// window opened turns the next close into a hide, and one that goes away turns it back into
    /// a minimize. A choice made once at start fails the middle steps.
    #[test]
    fn closing_asks_the_tray_host_at_the_moment_of_the_close() {
        let host = Arc::new(AtomicBool::new(false));
        let tray = TrayReach::following(Arc::clone(&host));
        assert_eq!(close_choice(true, &tray), CloseAction::Minimize);
        host.store(true, Ordering::Relaxed);
        assert_eq!(close_choice(true, &tray), CloseAction::Hide);
        host.store(false, Ordering::Relaxed);
        assert_eq!(close_choice(true, &tray), CloseAction::Minimize);
        assert_eq!(close_choice(false, &tray), CloseAction::Quit);
    }

    /// Records the steps of a click in order.
    #[derive(Default)]
    struct Clicks(RefCell<Vec<&'static str>>);

    impl PairClick for Clicks {
        fn restore(&self) {
            self.0.borrow_mut().push("restore");
        }
        fn show_this_computer(&self) {
            self.0.borrow_mut().push("show this computer");
        }
        fn open_pairing(&self) {
            self.0.borrow_mut().push("open");
        }
    }

    /// With a remote coordinator shown, the click first shows this computer's coordinator and
    /// only then opens the dialog, so the code is made where the phone will connect.
    #[test]
    fn the_tray_pairs_on_this_computer_after_showing_it() {
        let clicks = Clicks::default();
        pair_from_tray(&clicks, || true);
        assert_eq!(
            *clicks.0.borrow(),
            ["restore", "show this computer", "open"]
        );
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

    /// The click target of the program, over a window that shows a remote
    /// coordinator: it shows this computer first and only then asks for the pairing dialog.
    /// Fails when the target leaves the remote coordinator shown.
    #[test]
    fn the_trays_click_target_shows_this_computer_before_the_dialog_opens() {
        use crate::{
            control::backend::CoordinatorState,
            gui::{
                app::{ActiveBackend, ShellState},
                switcher::{self, Apply, Sources},
            },
            settings::remotes::{RemoteEntry, RemoteId},
            test_support::gui::FakeBackend,
        };
        use std::{
            sync::{Mutex, mpsc},
            time::Duration,
        };

        let _hook = crate::blocks::lock::lock(&crate::admin::restart::TEST_LOCK);
        slint::platform::set_platform(Box::new(Headless)).expect("a headless platform");
        let window = AppWindow::new().expect("a headless window");
        let local = LocalBackend::new();
        let active = ActiveBackend::new(local.clone());
        let (tx, held) = mpsc::channel::<Apply>();
        let tx = Mutex::new(tx);
        let sources = Sources {
            saved: Box::new(|| {
                vec![RemoteEntry {
                    id: RemoteId("garage".to_owned()),
                    name: "Garage".to_owned(),
                    addresses: vec!["192.0.2.1:7878".to_owned()],
                    role: crate::control::backend::AccessRole::Admin,
                    ca_fingerprint: "ab".repeat(32),
                    last_seen: None,
                }]
            }),
            open: Box::new(|_| std::sync::Arc::new(FakeBackend::new(CoordinatorState::Running))),
            deliver: Box::new(move |_, apply| {
                let _ = crate::blocks::lock::lock(&tx).send(apply);
            }),
        };
        let switcher = switcher::wire_with(&window, &active, &local, sources);
        let apply_next = || {
            held.recv_timeout(Duration::from_secs(10))
                .expect("a helper thread answered")(Some(&window));
        };
        // The first list, then the pick: the backend and the list that follows it.
        apply_next();
        switcher.select_remote("garage");
        apply_next();
        apply_next();
        assert!(
            window.global::<ShellState>().get_remote(),
            "the remote is shown"
        );

        let asked = std::rc::Rc::new(Cell::new(None));
        let (noted, weak) = (std::rc::Rc::clone(&asked), window.as_weak());
        window.global::<PairState>().on_open_requested(move |_| {
            noted.set(
                weak.upgrade()
                    .map(|window| window.global::<ShellState>().get_remote()),
            );
        });

        let target = TrayPairTarget {
            window: &window,
            switcher: &switcher,
        };
        pair_from_tray(&target, || true);

        assert_eq!(
            asked.get(),
            Some(false),
            "the dialog was asked for while a remote coordinator was shown"
        );
        let this: std::sync::Arc<dyn CoordinatorBackend> = local;
        assert!(std::sync::Arc::ptr_eq(&this, &active.get()));
    }

    /// While this computer's coordinator cannot issue a code, the window still comes back on
    /// this computer's coordinator, but no dialog opens on whatever was shown.
    #[test]
    fn the_tray_opens_no_dialog_while_this_computer_cannot_pair() {
        let clicks = Clicks::default();
        pair_from_tray(&clicks, || false);
        assert_eq!(*clicks.0.borrow(), ["restore", "show this computer"]);
    }
}
