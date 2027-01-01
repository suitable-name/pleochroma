//! The tray icon (Windows notification area, macOS menu bar, Linux status notifier item).
//!
//! It is Slint's own `SystemTrayIcon` (the `system-tray` feature, the same one Pleochroma Cut
//! turns on): `Shell_NotifyIcon` on Windows, an `NSStatusItem` on macOS and `ksni` (a pure D-Bus
//! status notifier item, no GTK) on Linux. The component below is a tray-rooted one with no
//! window: its menu holds Open Pleochroma Coordinator, the status line, Connect a phone
//! and Quit.
//!
//! # No tray host
//!
//! Windows and macOS always have one. A Linux desktop may not (no `StatusNotifierWatcher` on
//! the session bus, as on GNOME without its extension), or not yet (a login start that runs
//! before the desktop's panel): [`TrayReach`] follows the host on the session bus and keeps the answer current,
//! and the window decides at every close whether to hide or to minimize.
//!
//! The tray must be made on the UI thread, and its callbacks run there.

use std::sync::{
    Arc, Weak,
    atomic::{AtomicBool, Ordering},
};

use crate::blocks::thread_start::{SystemThreads, ThreadStarter};

#[cfg(all(unix, not(target_os = "macos")))]
mod host_bus;

/// The generated tray component.
mod host {
    // Edition 1.19: its changes (sizing of `if`/`for` children, state-only properties keeping
    // their default, nested binding loops reported) cannot reach this layout-free tray menu.
    slint::slint! {
        #[edition = "1.19"]
        export component TrayHost inherits SystemTrayIcon {
            in property <string> status-text: "Stopped";
            in property <bool> can-pair: false;
            in property <image> tray-icon;
            callback open();
            callback pair();
            callback quit();
            icon: root.tray-icon;
            tooltip: "Pleochroma Coordinator";
            clicked => { root.open(); }
            Menu {
                MenuItem {
                    title: "Open Pleochroma Coordinator";
                    activated => { root.open(); }
                }
                MenuItem {
                    title: root.status-text;
                    enabled: false;
                }
                MenuSeparator { }
                MenuItem {
                    title: "Connect a phone";
                    enabled: root.can-pair;
                    activated => { root.pair(); }
                }
                MenuSeparator { }
                MenuItem {
                    title: "Quit";
                    activated => { root.quit(); }
                }
            }
        }
    }
}

/// The application icon, the same picture as the window's.
const ICON_PNG: &[u8] = include_bytes!("../../assets/icon.png");

/// A live tray icon. Dropping it removes the icon.
pub struct Tray {
    host: host::TrayHost,
}

impl Tray {
    /// Puts the icon and its menu up. `open`, `pair` and `quit` run on the UI thread: the icon
    /// was clicked or "Open Pleochroma Coordinator" was chosen, "Connect a phone" was chosen,
    /// "Quit" was chosen.
    ///
    /// # Errors
    ///
    /// A message when the icon picture cannot be decoded or the component cannot be built.
    pub fn new(
        open: impl Fn() + 'static,
        pair: impl Fn() + 'static,
        quit: impl Fn() + 'static,
    ) -> Result<Self, String> {
        let host = host::TrayHost::new().map_err(|e| e.to_string())?;
        host.set_tray_icon(icon()?);
        host.on_open(open);
        host.on_pair(pair);
        host.on_quit(quit);
        Ok(Self { host })
    }

    /// Shows the status line and whether "Connect a phone" works now.
    pub fn set_status(&self, line: &str, can_pair: bool) {
        self.host.set_status_text(line.into());
        self.host.set_can_pair(can_pair);
    }
}

/// The tray picture as a Slint image.
fn icon() -> Result<slint::Image, String> {
    let decoded = image::load_from_memory(ICON_PNG)
        .map_err(|e| format!("could not read the tray icon: {e}"))?
        .to_rgba8();
    let buffer = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(
        decoded.as_raw(),
        decoded.width(),
        decoded.height(),
    );
    Ok(slint::Image::from_rgba8(buffer))
}

/// Where the tray host's comings and goings come from: the session bus on Linux, a script in a
/// test.
pub(crate) trait HostEvents: Send {
    /// Whether a tray host was up when the source was made.
    fn owned_at_start(&self) -> bool;

    /// Blocks until the host appears (`true`) or goes away (`false`); `None` once the source is
    /// closed (the bus connection ended), which ends the watch.
    fn next_change(&mut self) -> Option<bool>;
}

/// Opens the source of the host's changes: the session bus on every Unix desktop but macOS
/// (Linux and the BSDs); elsewhere the host always exists and no source is needed.
#[cfg(all(unix, not(target_os = "macos")))]
fn connect_events() -> Option<Box<dyn HostEvents>> {
    host_bus::connect()
}

/// Windows and macOS always have a tray host: nothing to watch.
#[cfg(not(all(unix, not(target_os = "macos"))))]
fn connect_events() -> Option<Box<dyn HostEvents>> {
    None
}

/// Whether the tray can bring the window back right now: the tray item was made and a tray host
/// is on the session bus.
///
/// A login start can run before the desktop's `StatusNotifierWatcher` owns its name, so the
/// answer is not taken once at start: a background thread follows the bus's owner-change signal
/// of that name (the icon appears by itself when the host starts, and a host that goes away
/// turns closing back into minimizing), and the window asks it at every close. Cheap to clone.
#[derive(Clone, Debug)]
pub struct TrayReach {
    made: bool,
    host: Arc<AtomicBool>,
}

impl TrayReach {
    /// No tray item exists (it could not be made): the window can never be reached from the tray.
    #[must_use]
    pub fn absent() -> Self {
        Self {
            made: false,
            host: Arc::new(AtomicBool::new(false)),
        }
    }

    /// A tray item exists. Windows and macOS always have a host. On other desktops the host is
    /// followed on the session bus, for as long as a clone of the value lives; with no session
    /// bus the tray stays off.
    #[must_use]
    pub fn made() -> Self {
        Self::made_with(
            &SystemThreads,
            cfg!(any(windows, target_os = "macos")),
            connect_events,
        )
    }

    /// [`Self::made`] with its outside world as parameters: the `starter` of the watching
    /// thread, whether the system `always` has a host and `connect`, which opens the source of
    /// the host's changes (`None`: no bus, the tray stays off). Without a thread the answer is
    /// read once.
    fn made_with(
        starter: &impl ThreadStarter,
        always: bool,
        connect: impl FnOnce() -> Option<Box<dyn HostEvents>>,
    ) -> Self {
        let source = if always { None } else { connect() };
        let host = Arc::new(AtomicBool::new(
            always
                || source
                    .as_ref()
                    .is_some_and(|source| source.owned_at_start()),
        ));
        if let Some(mut source) = source {
            let watched = Arc::downgrade(&host);
            let spawned = starter.start("tray-host-watch", move || {
                watch_host(&watched, source.as_mut());
            });
            if let Err(e) = spawned {
                tracing::warn!("the tray host is not watched, it is read once: {e}");
            }
        }
        Self::following(host)
    }

    /// A tray item exists and `host` holds whether a tray host is up; whoever owns the flag keeps
    /// it current.
    #[must_use]
    pub const fn following(host: Arc<AtomicBool>) -> Self {
        Self { made: true, host }
    }

    /// Whether the tray can bring the window back now.
    #[must_use]
    pub fn is_up(&self) -> bool {
        self.made && self.host.load(Ordering::Relaxed)
    }
}

/// Follows the tray host through `source` until the source closes or nobody holds the answer
/// any more (checked at each change): each change is stored as it comes, with no timer.
fn watch_host(host: &Weak<AtomicBool>, source: &mut dyn HostEvents) {
    while let Some(owned) = source.next_change() {
        let Some(host) = host.upgrade() else {
            return;
        };
        host.store(owned, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        collections::VecDeque,
        sync::{Mutex, atomic::AtomicUsize},
    };

    /// The flag a test follows and the values it held at each ask.
    type Followed = (Arc<AtomicBool>, Arc<Mutex<Vec<bool>>>);

    /// A scripted source of host changes: it answers each `next_change` from `changes` and
    /// closes (`None`) when they are used up. No bus, no timer: the script drives every step.
    struct Script {
        start: bool,
        changes: VecDeque<bool>,
        /// How many times the watch asked for a change.
        asked: Arc<AtomicUsize>,
        /// The flag as it stood at each ask, when the test follows one.
        follows: Option<Followed>,
        /// The strong hold on the flag, dropped at the first ask when the test wants the
        /// tray to be gone by then.
        hold: Option<Arc<AtomicBool>>,
    }

    impl Script {
        fn new(start: bool, changes: &[bool]) -> Self {
            Self {
                start,
                changes: changes.iter().copied().collect(),
                asked: Arc::new(AtomicUsize::new(0)),
                follows: None,
                hold: None,
            }
        }
    }

    impl HostEvents for Script {
        fn owned_at_start(&self) -> bool {
            self.start
        }

        fn next_change(&mut self) -> Option<bool> {
            self.asked.fetch_add(1, Ordering::SeqCst);
            if let Some((host, seen)) = &self.follows {
                seen.lock()
                    .expect("not poisoned")
                    .push(host.load(Ordering::Relaxed));
            }
            drop(self.hold.take());
            self.changes.pop_front()
        }
    }

    fn source(script: Script) -> Box<dyn HostEvents> {
        Box::new(script)
    }

    #[test]
    fn the_icon_picture_decodes() {
        assert!(icon().is_ok());
    }

    fn reach(made: bool, host: bool) -> TrayReach {
        TrayReach {
            made,
            host: Arc::new(AtomicBool::new(host)),
        }
    }

    /// A host that appears after the window is found without a restart: one signal
    /// turns the flag on, and the watch ends when the source closes.
    #[test]
    fn a_tray_host_that_appears_after_the_window_is_found_without_a_restart() {
        // A login start ran before the panel: no host at start, one a moment later.
        let tray = reach(true, false);
        assert!(!tray.is_up());
        let mut script = Script::new(false, &[true]);
        watch_host(&Arc::downgrade(&tray.host), &mut script);
        assert!(tray.is_up(), "closing now hides the window to the tray");
        assert_eq!(
            script.asked.load(Ordering::SeqCst),
            2,
            "the second ask met the close"
        );
    }

    /// A host that is lost and then regained is followed both ways, every step
    /// driven by the source (the loop has no pause and no timer).
    #[test]
    fn a_host_that_is_lost_and_regained_is_followed_both_ways() {
        let tray = reach(true, true);
        let seen = Arc::new(Mutex::new(Vec::new()));
        let mut script = Script::new(true, &[false, true]);
        script.follows = Some((Arc::clone(&tray.host), Arc::clone(&seen)));
        watch_host(&Arc::downgrade(&tray.host), &mut script);
        // The flag at each ask: up, then lost, then regained; the third ask met the close.
        assert_eq!(*seen.lock().expect("not poisoned"), [true, false, true]);
        assert!(tray.is_up());
    }

    /// The watch ends at the next signal once the tray, the only holder of the flag,
    /// is gone, and does not read the signals behind it.
    #[test]
    fn the_watch_ends_at_the_next_signal_when_the_tray_is_gone() {
        let host = Arc::new(AtomicBool::new(false));
        let weak = Arc::downgrade(&host);
        let mut script = Script::new(false, &[true, false, true]);
        script.hold = Some(host);
        watch_host(&weak, &mut script);
        assert_eq!(script.asked.load(Ordering::SeqCst), 1);
        assert_eq!(script.changes.len(), 2, "the later signals were left alone");
    }

    /// A source that closes ends the watch with the answer as it was.
    #[test]
    fn a_source_that_closes_ends_the_watch() {
        let tray = reach(true, true);
        let mut script = Script::new(true, &[]);
        watch_host(&Arc::downgrade(&tray.host), &mut script);
        assert_eq!(script.asked.load(Ordering::SeqCst), 1);
        assert!(tray.is_up());
    }

    /// The tray runs no bus command line tool and keeps no poll interval.
    #[test]
    fn the_tray_host_is_not_polled_through_dbus_send() {
        let source = include_str!("tray.rs");
        for banned in [
            concat!("dbus", "-send"),
            concat!("HOST", "_POLL"),
            concat!("run", "_bounded"),
        ] {
            assert!(
                !source.contains(banned),
                "tray.rs still has `{banned}` outside its own check"
            );
        }
    }

    /// A starter that counts the starts and refuses them all.
    #[derive(Default)]
    struct CountingRefusal(std::sync::atomic::AtomicUsize);

    impl ThreadStarter for CountingRefusal {
        fn start<T, F>(&self, name: &str, _body: F) -> std::io::Result<std::thread::JoinHandle<T>>
        where
            F: FnOnce() -> T + Send + 'static,
            T: Send + 'static,
        {
            self.0.fetch_add(1, Ordering::SeqCst);
            Err(std::io::Error::other(format!("refused `{name}`")))
        }
    }

    /// The tray item starts the host watch where a host can come and go, and only there: not
    /// where the system always has a host (the source is not even opened), not without a bus.
    #[test]
    fn making_the_tray_starts_the_host_watch_once_unless_the_system_always_has_a_host() {
        let starter = CountingRefusal::default();
        let _ = TrayReach::made_with(&starter, false, || Some(source(Script::new(true, &[]))));
        assert_eq!(starter.0.load(Ordering::SeqCst), 1);
        let _ = TrayReach::made_with(&starter, true, || -> Option<Box<dyn HostEvents>> {
            panic!("a system that always has a host opens no source")
        });
        assert_eq!(
            starter.0.load(Ordering::SeqCst),
            1,
            "a system that always has a host needs no watch"
        );
        let tray = TrayReach::made_with(&starter, false, || None);
        assert!(!tray.is_up(), "no session bus: the tray stays off");
        assert_eq!(
            starter.0.load(Ordering::SeqCst),
            1,
            "and nothing is watched"
        );
    }

    /// A refused watch thread leaves the answer read once at start, up or down.
    #[test]
    fn a_refused_watch_thread_leaves_the_answer_read_at_start() {
        use crate::blocks::thread_start::RefusingThreads;
        let refusing = RefusingThreads::always();
        assert!(
            TrayReach::made_with(&refusing, false, || Some(source(Script::new(true, &[])))).is_up()
        );
        assert!(
            !TrayReach::made_with(&refusing, false, || Some(source(Script::new(false, &[]))))
                .is_up()
        );
        assert!(TrayReach::made_with(&refusing, true, || None).is_up());
    }

    #[test]
    fn without_a_tray_item_the_tray_is_never_up() {
        let tray = reach(false, true);
        assert!(!tray.is_up());
        assert!(!TrayReach::absent().is_up());
    }
}
